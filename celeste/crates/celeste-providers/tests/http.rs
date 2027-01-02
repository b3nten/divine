use celeste_core::{CompletionRequest, Model};
use celeste_providers::{ProviderId, ProviderModel};
#[test]
fn provider_debug_omits_keys_headers_and_custom_endpoints() {
    let provider = ProviderId::OpenAi
        .config()
        .with_key("private-key")
        .with_endpoint("private-endpoint")
        .with_header("chatgpt-account-id", "private-account");
    assert!(!format!("{provider:?}").contains("private"));
}

async fn serve(
    stream: String,
) -> (
    std::net::SocketAddr,
    tokio::task::JoinHandle<(String, String)>,
) {
    serve_reply("200 OK", stream).await
}

async fn serve_reply(
    status: &'static str,
    stream: String,
) -> (
    std::net::SocketAddr,
    tokio::task::JoinHandle<(String, String)>,
) {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut data = Vec::new();
        let mut chunk = [0_u8; 4096];
        let header_end = loop {
            let read = socket.read(&mut chunk).await.unwrap();
            assert_ne!(read, 0);
            data.extend_from_slice(&chunk[..read]);
            if let Some(position) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                break position;
            }
        };
        let head = String::from_utf8_lossy(&data[..header_end]).to_string();
        let length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        while data.len() < header_end + 4 + length {
            let read = socket.read(&mut chunk).await.unwrap();
            assert_ne!(read, 0);
            data.extend_from_slice(&chunk[..read]);
        }
        let body = String::from_utf8_lossy(&data[header_end + 4..]).to_string();
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{stream}",
            stream.len()
        );
        socket.write_all(reply.as_bytes()).await.unwrap();
        (head, body)
    });

    (addr, server)
}

#[tokio::test]
async fn http_failures_preserve_diagnostics_without_retrying_quota_or_auth_errors() {
    use celeste_core::{ModelError, model::ProviderErrorKind as Kind};
    for (status, code, expected) in [
        (
            "429 Too Many Requests\r\nRetry-After: 20\r\nx-request-id: request-a",
            "rate_limit",
            Kind::RateLimited,
        ),
        (
            "429 Too Many Requests\r\nRetry-After: 1",
            "insufficient_quota",
            Kind::InsufficientCredits,
        ),
        (
            "400 Bad Request",
            "context_length_exceeded",
            Kind::ContextExceeded,
        ),
        ("401 Unauthorized", "bad_key", Kind::Authentication),
    ] {
        let (addr, server) = serve_reply(
            status,
            serde_json::json!({"error":{"code":code,"message":"rejected"}}).to_string(),
        )
        .await;
        let config = ProviderId::Mistral
            .config()
            .with_endpoint(format!("http://{addr}"))
            .with_key("private");
        let model = ProviderModel::new(config, "test").unwrap();
        let err = model
            .complete(&CompletionRequest::user("test"))
            .await
            .unwrap_err();
        assert!(!err.to_string().contains("private"));
        let ModelError::Provider {
            kind,
            request_id,
            retry_after,
            ..
        } = err
        else {
            panic!()
        };
        assert_eq!(kind, expected);
        if kind == Kind::RateLimited {
            assert_eq!(request_id.as_deref(), Some("request-a"));
            assert_eq!(retry_after, Some(std::time::Duration::from_secs(20)));
        }
        server.await.unwrap();
    }
}

#[tokio::test]
async fn codex_sends_headers_and_responses_payload_to_the_backend() {
    let events = [
        serde_json::json!({
            "type": "response.created",
            "response": {"id": "resp_1", "status": "in_progress"}
        }),
        serde_json::json!({
            "type": "response.output_text.delta",
            "content_index": 0,
            "delta": "hi",
            "output_index": 0
        }),
        serde_json::json!({
            "type": "response.completed",
            "response": {
                "id": "resp_1",
                "status": "completed",
                "model": "gpt-5-codex",
                "output": [{
                    "type": "message",
                    "id": "msg_1",
                    "status": "completed",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": "hi"}]
                }],
                "usage": {"input_tokens": 2, "output_tokens": 1}
            }
        }),
    ];
    let mut stream = String::new();
    for event in events {
        stream.push_str("data: ");
        stream.push_str(&event.to_string());
        stream.push_str("\n\n");
    }
    let (addr, server) = serve_reply("200 OK\r\nx-codex-turn-state: sticky-turn-42", stream).await;
    let model = ProviderModel::new(
        ProviderId::Codex
            .config()
            .with_endpoint(format!("http://{addr}/backend-api/codex/"))
            .with_key("secret-key")
            .with_header("chatgpt-account-id", "acct-1"),
        "gpt-5-codex",
    )
    .unwrap();
    let stream = model
        .stream(
            &CompletionRequest::user("hello")
                .with_system("be helpful")
                .with_session_id("sess-uuid-1")
                .with_turn_state("sticky-turn-41"),
        )
        .await
        .unwrap();
    assert_eq!(stream.turn_state(), Some("sticky-turn-42"));
    let answer = stream.finish().await.unwrap();
    assert_eq!(answer.text(), "hi");
    let (head, body) = server.await.unwrap();
    let lower = head.to_ascii_lowercase();
    assert!(head.starts_with("POST /backend-api/codex/responses HTTP/1.1"));
    assert!(lower.contains("authorization: bearer secret-key"));
    assert!(lower.contains("originator: celeste"));
    assert!(lower.contains("chatgpt-account-id: acct-1"));
    assert!(lower.contains("session-id: sess-uuid-1"));
    assert!(lower.contains("x-client-request-id: sess-uuid-1"));
    assert!(lower.contains("x-codex-turn-state: sticky-turn-41"));
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["model"], "gpt-5-codex");
    assert_eq!(json["stream"], true);
    assert_eq!(json["store"], false);
    assert_eq!(json["prompt_cache_key"], "sess-uuid-1");
    assert!(json.get("instructions").is_none());
    assert!(json.get("max_output_tokens").is_none());
    assert_eq!(
        json["input"][0],
        serde_json::json!({"role": "developer", "content": "be helpful"})
    );
    assert_eq!(json["input"][1]["content"], "hello");
}

#[tokio::test]
async fn chat_handles_multiline_events_comments_and_usage_after_finish() {
    let stream = concat!(
        ": processing\r\n\r\n",
        "event: message\r\ndata: {\"choices\":\r\n",
        "data: [{\"delta\":{\"content\":\"héllo\"},\"finish_reason\":\"stop\"}]}\r\n\r\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":3}}\n\n",
        "data: [DONE]\n\n"
    );
    for provider in [
        ProviderId::Mistral,
        ProviderId::OpenRouter,
        ProviderId::Fireworks,
        ProviderId::DeepSeek,
    ] {
        let (addr, server) = serve(stream.into()).await;
        let config = provider
            .config()
            .with_key("key")
            .with_endpoint(format!("http://{addr}/v1"));
        let model = ProviderModel::new(config, "org/model").unwrap();
        let answer = model
            .complete(&CompletionRequest::user("hello"))
            .await
            .unwrap();
        assert_eq!(answer.text(), "héllo");
        assert_eq!(answer.usage.unwrap().total(), 5);
        let (headers, body) = server.await.unwrap();
        assert!(headers.starts_with("POST /v1/chat/completions HTTP/1.1"));
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["model"], "org/model");
        assert_eq!(body["messages"][0]["content"], "hello");
    }
}

#[tokio::test]
async fn xai_and_grok_send_responses_payload_to_their_endpoints() {
    let stream = include_str!("fixtures/grok_responses.sse").to_owned();
    for provider in [ProviderId::Xai, ProviderId::Grok] {
        let (addr, server) = serve(stream.clone()).await;
        let credential = if provider == ProviderId::Grok {
            "subscription-token"
        } else {
            "api-key"
        };
        let model = ProviderModel::new(
            provider
                .config()
                .with_endpoint(format!("http://{addr}/v1"))
                .with_key(credential),
            "grok-4.7",
        )
        .unwrap();
        let answer = model
            .complete(
                &CompletionRequest::user("hello")
                    .with_system("be helpful")
                    .with_session_id("sess-1")
                    .with_reasoning(celeste_core::Reasoning::High),
            )
            .await
            .unwrap();
        assert_eq!(answer.text(), "hi");
        assert_eq!(answer.reasoning().as_deref(), Some("plan"));
        let (head, body) = server.await.unwrap();
        let lower = head.to_ascii_lowercase();
        assert!(head.starts_with("POST /v1/responses HTTP/1.1"), "{head}");
        assert_eq!(lower.matches("authorization:").count(), 1);
        assert!(lower.contains(&format!("authorization: bearer {credential}")));
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["model"], "grok-4.7");
        assert_eq!(json["stream"], true);
        assert_eq!(json["store"], false);
        assert_eq!(json["instructions"], "be helpful");
        assert_eq!(json["input"][0]["content"], "hello");
        assert_eq!(json["prompt_cache_key"], "sess-1");
        assert_eq!(json["reasoning"]["effort"], "high");
    }
}

#[tokio::test]
async fn grok_requires_sign_in_and_never_falls_back_to_xai_env() {
    use celeste_core::{ModelError, model::ProviderErrorKind as Kind};
    assert!(
        ProviderId::Grok
            .implementation()
            .defaults()
            .variables
            .is_empty()
    );
    let grok = ProviderModel::new(
        ProviderId::Grok
            .config()
            .with_endpoint("http://127.0.0.1:9/v1"),
        "grok-4.7",
    )
    .unwrap();
    let err = grok
        .complete(&CompletionRequest::user("hello"))
        .await
        .unwrap_err();
    assert!(
        matches!(
            &err,
            ModelError::Provider {
                kind: Kind::InvalidResponse,
                message,
                ..
            } if message == "requires sign-in"
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn partial_responses_and_in_band_errors_never_confirm_a_completion() {
    for stream in [
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"partial\"}\n\n",
        "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"failed\"}}}\n\n",
        "data: invalid\n\n",
    ] {
        let (addr, server) = serve(stream.into()).await;
        let config = ProviderId::OpenAi
            .config()
            .with_key("key")
            .with_endpoint(format!("http://{addr}/v1"));
        let model = ProviderModel::new(config, "test").unwrap();
        assert!(
            model
                .complete(&CompletionRequest::user("hi"))
                .await
                .is_err()
        );
        let (headers, _) = server.await.unwrap();
        assert!(headers.starts_with("POST /v1/responses HTTP/1.1"));
    }
}
