use reqwest::{Client, StatusCode, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{
    io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

// Public Grok CLI device client also used by OpenCode, Pi and fast-agent.
const DEFAULT_CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
const CLIENT_ID_ENV: &str = "CELESTE_GROK_CLIENT_ID";
const DEVICE_CODE_URL: &str = "https://auth.x.ai/oauth2/device/code";
const TOKEN_URL: &str = "https://auth.x.ai/oauth2/token";
const SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";
const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn denied(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.into())
}

fn now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

fn valid_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn valid_client_id(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

fn resolve_client_id(value: Result<String, std::env::VarError>) -> io::Result<String> {
    match value {
        Err(std::env::VarError::NotPresent) => Ok(DEFAULT_CLIENT_ID.to_owned()),
        Ok(id) if valid_client_id(id.trim()) => Ok(id.trim().to_owned()),
        _ => Err(invalid(
            "Invalid CELESTE_GROK_CLIENT_ID; unset it to use the default Grok client",
        )),
    }
}

fn http_client(timeout: Duration) -> io::Result<Client> {
    Client::builder()
        .redirect(Policy::none())
        .timeout(timeout)
        .build()
        .map_err(|_| io::Error::other("could not initialize Grok authorization client"))
}

#[derive(Clone, Copy)]
struct Timing {
    min_interval: Duration,
    slow_down: Duration,
    max_wait: Duration,
}

const PRODUCTION_TIMING: Timing = Timing {
    min_interval: Duration::from_secs(1),
    slow_down: Duration::from_secs(5),
    max_wait: Duration::from_secs(30 * 60),
};

/// Runs the Grok subscription device authorization flow.
///
/// `show` receives the verification URL and user code. The returned string is
/// the serialized [`Tokens`] credential bundle. Polling is bounded by the
/// device-code lifetime and stops when the returned future is dropped.
pub async fn authorize(show: impl FnOnce(&str, &str)) -> io::Result<String> {
    let client_id = resolve_client_id(std::env::var(CLIENT_ID_ENV))?;
    login(
        show,
        &client_id,
        DEVICE_CODE_URL,
        TOKEN_URL,
        PRODUCTION_TIMING,
    )
    .await
}

async fn login(
    show: impl FnOnce(&str, &str),
    client_id: &str,
    device_url: &str,
    token_url: &str,
    timing: Timing,
) -> io::Result<String> {
    let client = http_client(REQUEST_TIMEOUT)?;
    let form = [
        ("client_id", client_id),
        ("scope", SCOPE),
        ("referrer", "celeste"),
    ];
    let (status, bytes) = post_form(&client, device_url, &form).await?;
    if !status.is_success() {
        return Err(denied(format!(
            "Grok device authorization failed ({})",
            status.as_u16()
        )));
    }
    let device: DeviceCodeResponse = serde_json::from_slice(&bytes)
        .map_err(|_| invalid("invalid Grok device authorization response"))?;
    let parsed = reqwest::Url::parse(&device.verification_uri)
        .map_err(|_| invalid("invalid Grok device authorization response"))?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !valid_text(&device.verification_uri)
        || !valid_text(&device.device_code)
        || !valid_text(&device.user_code)
    {
        return Err(invalid("invalid Grok device authorization response"));
    }
    show(&device.verification_uri, &device.user_code);

    let expires = Duration::from_secs(device.expires_in.unwrap_or(900)).min(timing.max_wait);
    let deadline = tokio::time::Instant::now() + expires;
    let mut interval = Duration::from_secs(device.interval.unwrap_or(5)).max(timing.min_interval);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(device_expired());
        }
        tokio::time::sleep(interval.min(deadline - now)).await;
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(device_expired());
        }
        let poll = tokio::time::timeout(
            deadline - now,
            poll_token(&client, token_url, client_id, &device.device_code),
        );
        match poll.await {
            Ok(Ok(Poll::Pending)) => {}
            Ok(Ok(Poll::SlowDown)) => interval = interval.saturating_add(timing.slow_down),
            Ok(Ok(Poll::Success(tokens))) => return Ok(serde_json::to_string(&tokens)?),
            Ok(Err(error)) => return Err(error),
            Err(_) => return Err(device_expired()),
        }
    }
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    #[serde(alias = "verification_url")]
    verification_uri: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    interval: Option<u64>,
}

enum Poll {
    Pending,
    SlowDown,
    Success(Tokens),
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
}

async fn poll_token(
    client: &Client,
    url: &str,
    client_id: &str,
    device_code: &str,
) -> io::Result<Poll> {
    let form = [
        ("grant_type", DEVICE_GRANT_TYPE),
        ("device_code", device_code),
        ("client_id", client_id),
    ];
    let (status, bytes) = post_form(client, url, &form).await?;
    if status.is_success()
        && let Ok(body) = serde_json::from_slice::<TokenResponse>(&bytes)
    {
        return Ok(Poll::Success(tokens_from_response(body, client_id, None)?));
    }
    if let Ok(error) = serde_json::from_slice::<OAuthError>(&bytes) {
        return oauth_error(&error.error);
    }
    if status.is_success() {
        Err(invalid("invalid Grok token response"))
    } else {
        Err(denied(format!(
            "Grok token request failed ({})",
            status.as_u16()
        )))
    }
}

fn oauth_error(code: &str) -> io::Result<Poll> {
    match code {
        "authorization_pending" => Ok(Poll::Pending),
        "slow_down" => Ok(Poll::SlowDown),
        "access_denied" => Err(denied("Grok authorization denied")),
        "expired_token" => Err(device_expired()),
        _ => Err(denied("Grok authorization failed")),
    }
}

fn device_expired() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "Grok device login timed out")
}

async fn post_form(
    client: &Client,
    url: &str,
    form: &[(&str, &str)],
) -> io::Result<(StatusCode, Vec<u8>)> {
    let mut response = client
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|_| io::Error::other("could not reach Grok authorization endpoint"))?;
    let status = response.status();
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(invalid("oversized Grok authorization response"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| invalid("invalid Grok authorization response"))?
    {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(invalid("oversized Grok authorization response"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((status, bytes))
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    token_type: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at: Option<u64>,
    client_id: String,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GrokTokens")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl Tokens {
    pub fn parse(serialized: &str) -> io::Result<Self> {
        let tokens: Self =
            serde_json::from_str(serialized).map_err(|_| invalid("invalid Grok credential"))?;
        tokens.validate()?;
        Ok(tokens)
    }

    fn validate(&self) -> io::Result<()> {
        if !valid_text(&self.access_token)
            || self
                .refresh_token
                .as_deref()
                .is_some_and(|token| !valid_text(token))
            || !valid_client_id(&self.client_id)
        {
            return Err(invalid("invalid Grok credential"));
        }
        Ok(())
    }

    pub fn access_token(&self) -> &str {
        &self.access_token
    }

    pub async fn refresh_if_needed(&mut self) -> io::Result<bool> {
        self.refresh_if_needed_at(TOKEN_URL).await
    }

    async fn refresh_if_needed_at(&mut self, endpoint: &str) -> io::Result<bool> {
        let Some(expires) = self.expires_at else {
            return Ok(false);
        };
        if expires > now()?.saturating_add(60) {
            return Ok(false);
        }
        let client_id = self.client_id.clone();
        let refresh = self
            .refresh_token
            .clone()
            .ok_or_else(|| denied("Grok session expired; run `celeste provider add grok`"))?;
        let client = http_client(REQUEST_TIMEOUT)?;
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", &client_id),
            ("refresh_token", &refresh),
        ];
        let (status, bytes) = post_form(&client, endpoint, &form).await?;
        if !status.is_success() {
            return Err(denied(format!(
                "Grok token request failed ({})",
                status.as_u16()
            )));
        }
        let body: TokenResponse =
            serde_json::from_slice(&bytes).map_err(|_| invalid("invalid Grok token response"))?;
        *self = tokens_from_response(body, &client_id, Some(&*self))?;
        Ok(true)
    }
}

fn tokens_from_response(
    body: TokenResponse,
    client_id: &str,
    previous: Option<&Tokens>,
) -> io::Result<Tokens> {
    if body
        .token_type
        .as_deref()
        .is_some_and(|kind| !kind.eq_ignore_ascii_case("bearer"))
    {
        return Err(invalid("unsupported Grok token type"));
    }
    let refresh_token = body
        .refresh_token
        .filter(|token| !token.trim().is_empty())
        .or_else(|| previous.and_then(|tokens| tokens.refresh_token.clone()));
    let tokens = Tokens {
        access_token: body.access_token,
        refresh_token,
        expires_at: Some(now()?.saturating_add(body.expires_in.unwrap_or(3600))),
        client_id: client_id.to_owned(),
    };
    tokens.validate()?;
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::Form, response::Redirect, routing::post};
    use std::{
        collections::HashMap,
        net::Ipv4Addr,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };
    use tokio::net::TcpListener;

    type FormData = HashMap<String, String>;

    async fn serve(app: Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, server)
    }

    fn device_response() -> String {
        r#"{"device_code":"device-1","user_code":"USER-CODE","verification_uri":"https://accounts.x.ai/device","expires_in":60,"interval":0}"#.to_owned()
    }

    fn timing(min_ms: u64, slow_ms: u64, max_wait: Duration) -> Timing {
        Timing {
            min_interval: Duration::from_millis(min_ms),
            slow_down: Duration::from_millis(slow_ms),
            max_wait,
        }
    }

    fn fast_timing() -> Timing {
        timing(1, 5, Duration::from_secs(2))
    }

    #[test]
    fn client_id_defaults_only_when_override_is_absent() {
        assert_eq!(
            resolve_client_id(Err(std::env::VarError::NotPresent)).unwrap(),
            DEFAULT_CLIENT_ID
        );
        assert_eq!(
            resolve_client_id(Ok(" custom-id ".into())).unwrap(),
            "custom-id"
        );
        assert!(resolve_client_id(Ok("".into())).is_err());
        assert!(resolve_client_id(Ok("public client".into())).is_err());
    }

    #[tokio::test]
    async fn device_flow_shows_code_polls_and_retains_client_id() {
        let forms = Arc::new(Mutex::new(Vec::<FormData>::new()));
        let polls = Arc::new(AtomicUsize::new(0));
        let success = r#"{"access_token":"secret-access","refresh_token":"secret-refresh","expires_in":3600,"token_type":"Bearer"}"#;
        let (device_forms, token_forms, token_polls) =
            (forms.clone(), forms.clone(), polls.clone());
        let app = Router::new()
            .route(
                "/device",
                post(move |Form(form): Form<FormData>| {
                    let forms = device_forms.clone();
                    async move {
                        forms.lock().unwrap().push(form);
                        (StatusCode::OK, device_response())
                    }
                }),
            )
            .route(
                "/token",
                post(move |Form(form): Form<FormData>| {
                    let forms = token_forms.clone();
                    let polls = token_polls.clone();
                    async move {
                        forms.lock().unwrap().push(form);
                        match polls.fetch_add(1, Ordering::SeqCst) {
                            0 => (
                                StatusCode::BAD_REQUEST,
                                r#"{"error":"authorization_pending"}"#.to_owned(),
                            ),
                            1 => (
                                StatusCode::BAD_REQUEST,
                                r#"{"error":"slow_down"}"#.to_owned(),
                            ),
                            _ => (StatusCode::OK, success.to_owned()),
                        }
                    }
                }),
            );
        let (base, server) = serve(app).await;
        let serialized = login(
            |url, code| {
                assert_eq!(url, "https://accounts.x.ai/device");
                assert_eq!(code, "USER-CODE");
            },
            "public-client",
            &format!("{base}/device"),
            &format!("{base}/token"),
            fast_timing(),
        )
        .await
        .unwrap();
        let tokens = Tokens::parse(&serialized).unwrap();
        assert_eq!(tokens.access_token(), "secret-access");
        assert_eq!(tokens.refresh_token.as_deref(), Some("secret-refresh"));
        assert_eq!(tokens.client_id, "public-client");
        assert!(tokens.expires_at.unwrap() > now().unwrap() + 3000);
        let forms = forms.lock().unwrap();
        assert_eq!(forms.len(), 4);
        assert_eq!(forms[0]["client_id"], "public-client");
        assert_eq!(
            forms[0]["scope"],
            "openid profile email offline_access grok-cli:access api:access"
        );
        assert_eq!(forms[0]["referrer"], "celeste");
        for form in &forms[1..] {
            assert_eq!(form["grant_type"], DEVICE_GRANT_TYPE);
            assert_eq!(form["device_code"], "device-1");
            assert_eq!(form["client_id"], "public-client");
        }
        server.abort();
    }

    #[tokio::test]
    async fn endpoints_do_not_follow_redirects() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hit_target = hits.clone();
        let app = Router::new()
            .route(
                "/device",
                post(|| async { (StatusCode::OK, device_response()) }),
            )
            .route(
                "/device-redirect",
                post(|| async { Redirect::temporary("/target") }),
            )
            .route(
                "/token-redirect",
                post(|| async { Redirect::temporary("/target") }),
            )
            .route(
                "/target",
                post(move || {
                    let hits = hit_target.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        (StatusCode::OK, r#"{"access_token":"leak"}"#)
                    }
                }),
            );
        let (base, server) = serve(app).await;
        for (device, token) in [
            ("device-redirect", "token-redirect"),
            ("device", "token-redirect"),
        ] {
            let error = login(
                |_, _| {},
                "public-client",
                &format!("{base}/{device}"),
                &format!("{base}/{token}"),
                fast_timing(),
            )
            .await
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        server.abort();
    }

    #[tokio::test]
    async fn polling_maps_errors_and_rejects_invalid_device_responses() {
        let app = Router::new()
            .route(
                "/device",
                post(|| async { (StatusCode::OK, device_response()) }),
            )
            .route(
                "/denied",
                post(|| async { (StatusCode::BAD_REQUEST, r#"{"error":"access_denied"}"#) }),
            )
            .route(
                "/expired",
                post(|| async { (StatusCode::BAD_REQUEST, r#"{"error":"expired_token"}"#) }),
            )
            .route(
                "/server",
                post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "private body") }),
            )
            .route(
                "/malformed",
                post(|| async { (StatusCode::OK, "not-json") }),
            )
            .route(
                "/unknown",
                post(|| async { (StatusCode::BAD_REQUEST, r#"{"error":"bad_request"}"#) }),
            )
            .route(
                "/invalid-device",
                post(|| async { (StatusCode::OK, r#"{"device_code":"d","user_code":"u"}"#) }),
            );
        let (base, server) = serve(app).await;
        let device_url = format!("{base}/device");
        for (route, kind) in [
            ("denied", io::ErrorKind::PermissionDenied),
            ("expired", io::ErrorKind::TimedOut),
            ("server", io::ErrorKind::PermissionDenied),
            ("malformed", io::ErrorKind::InvalidInput),
            ("unknown", io::ErrorKind::PermissionDenied),
        ] {
            let error = login(
                |_, _| {},
                "public-client",
                &device_url,
                &format!("{base}/{route}"),
                fast_timing(),
            )
            .await
            .unwrap_err();
            assert_eq!(error.kind(), kind, "{route}");
            assert!(!error.to_string().contains("private"));
        }
        let error = login(
            |_, _| {},
            "public-client",
            &format!("{base}/invalid-device"),
            &format!("{base}/token"),
            fast_timing(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        server.abort();
    }

    #[tokio::test]
    async fn polling_is_bounded_and_stops_when_dropped() {
        let polls = Arc::new(AtomicUsize::new(0));
        let counter = polls.clone();
        let app = Router::new()
            .route(
                "/device",
                post(|| async { (StatusCode::OK, device_response()) }),
            )
            .route(
                "/token",
                post(move || {
                    let counter = counter.clone();
                    async move {
                        counter.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::BAD_REQUEST,
                            r#"{"error":"authorization_pending"}"#,
                        )
                    }
                }),
            );
        let (base, server) = serve(app).await;
        let device_url = format!("{base}/device");
        let token_url = format!("{base}/token");
        let bounded = timing(5, 5, Duration::from_millis(80));
        let started = tokio::time::Instant::now();
        let error = login(|_, _| {}, "public-client", &device_url, &token_url, bounded)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(polls.load(Ordering::SeqCst) >= 2);

        polls.store(0, Ordering::SeqCst);
        let long = timing(20, 20, Duration::from_secs(10));
        let result = tokio::time::timeout(
            Duration::from_millis(90),
            login(|_, _| {}, "public-client", &device_url, &token_url, long),
        )
        .await;
        assert!(result.is_err());
        let observed = polls.load(Ordering::SeqCst);
        assert!(observed >= 1);
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(polls.load(Ordering::SeqCst), observed);
        server.abort();
    }

    #[tokio::test]
    async fn refresh_uses_stored_client_id_and_preserves_or_replaces_tokens() {
        let forms = Arc::new(Mutex::new(Vec::<FormData>::new()));
        let requests = Arc::new(AtomicUsize::new(0));
        let (recorded, count) = (forms.clone(), requests.clone());
        let app = Router::new().route(
            "/token",
            post(move |Form(form): Form<FormData>| {
                let forms = recorded.clone();
                let requests = count.clone();
                async move {
                    forms.lock().unwrap().push(form);
                    match requests.fetch_add(1, Ordering::SeqCst) {
                        0 => (
                            StatusCode::OK,
                            r#"{"access_token":"at-2","expires_in":3600,"token_type":"Bearer"}"#
                                .to_owned(),
                        ),
                        1 => (
                            StatusCode::OK,
                            r#"{"access_token":"at-3","refresh_token":"rt-3","expires_in":3600}"#
                                .to_owned(),
                        ),
                        2 => (
                            StatusCode::UNAUTHORIZED,
                            r#"{"error":"invalid_grant","error_description":"private detail"}"#
                                .to_owned(),
                        ),
                        _ => (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "unexpected refresh".to_owned(),
                        ),
                    }
                }
            }),
        );
        let (base, server) = serve(app).await;
        let endpoint = format!("{base}/token");
        let mut tokens = Tokens::parse(
            r#"{"access_token":"at-1","refresh_token":"rt-1","expires_at":1,"client_id":"stored-client"}"#,
        )
        .unwrap();
        assert!(tokens.refresh_if_needed_at(&endpoint).await.unwrap());
        assert_eq!(tokens.access_token(), "at-2");
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt-1"));
        assert!(tokens.expires_at.unwrap() > now().unwrap() + 3000);

        tokens.expires_at = Some(1);
        assert!(tokens.refresh_if_needed_at(&endpoint).await.unwrap());
        assert_eq!(tokens.access_token(), "at-3");
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt-3"));
        assert_eq!(tokens.client_id, "stored-client");

        tokens.expires_at = Some(1);
        let error = tokens.refresh_if_needed_at(&endpoint).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(!error.to_string().contains("private"));
        assert_eq!(tokens.access_token(), "at-3");

        tokens.expires_at = Some(now().unwrap() + 3600);
        assert!(!tokens.refresh_if_needed_at(&endpoint).await.unwrap());
        let mut expired = Tokens {
            refresh_token: None,
            expires_at: Some(1),
            ..tokens.clone()
        };
        assert_eq!(
            expired
                .refresh_if_needed_at(&endpoint)
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        expired.expires_at = None;
        assert!(!expired.refresh_if_needed_at(&endpoint).await.unwrap());

        let forms = forms.lock().unwrap();
        assert_eq!(forms.len(), 3);
        for (form, expected) in forms.iter().zip(["rt-1", "rt-1", "rt-3"]) {
            assert_eq!(form["grant_type"], "refresh_token");
            assert_eq!(form["client_id"], "stored-client");
            assert_eq!(form["refresh_token"], expected);
        }
        server.abort();
    }

    #[test]
    fn credentials_are_validated_and_redacted() {
        let valid = Tokens {
            access_token: "secret-access".into(),
            refresh_token: Some("secret-refresh".into()),
            expires_at: Some(10),
            client_id: "public-client".into(),
        };
        assert!(valid.validate().is_ok());
        let parsed = Tokens::parse(&serde_json::to_string(&valid).unwrap()).unwrap();
        assert_eq!(parsed.access_token(), "secret-access");
        let debug = format!("{parsed:?}");
        assert!(!debug.contains("secret") && !debug.contains("public-client"));
        assert_eq!(
            serde_json::to_value(&parsed).unwrap()["client_id"],
            "public-client"
        );
        for bad in [
            Tokens {
                access_token: String::new(),
                ..valid.clone()
            },
            Tokens {
                access_token: "line\nbreak".into(),
                ..valid.clone()
            },
            Tokens {
                refresh_token: Some(String::new()),
                ..valid.clone()
            },
            Tokens {
                client_id: String::new(),
                ..valid.clone()
            },
            Tokens {
                client_id: "bad client".into(),
                ..valid.clone()
            },
        ] {
            assert!(bad.validate().is_err());
            assert!(Tokens::parse(&serde_json::to_string(&bad).unwrap()).is_err());
        }
        assert!(Tokens::parse("not-json").is_err());
        assert!(
            Tokens::parse(r#"{"access_token":"a","refresh_token":"r","expires_at":1}"#).is_err()
        );
    }
}
