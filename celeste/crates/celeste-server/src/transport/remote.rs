//! The loopback and mobile listeners share Sessions, never credentials or
//! listener control. Only the loopback API can create a mobile pairing.
use super::*;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, SocketAddrV4};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use subtle::ConstantTimeEq;
use tokio_rustls::{TlsAcceptor, rustls};

#[cfg(test)]
mod tests;

pub(crate) const PAIRING_FILE: &str = "storage/remote.ron";

// The phone pins the exact certificate and connects to the original port.
// Keep the whole identity together, separate from loopback discovery.
#[derive(serde::Serialize, serde::Deserialize)]
struct Identity {
    address: SocketAddrV4,
    token: String,
    cert: Vec<u8>,
    key: Vec<u8>,
}

impl Identity {
    fn generate(address: SocketAddrV4) -> io::Result<Self> {
        let identity = rcgen::generate_simple_self_signed(vec![address.ip().to_string()])
            .map_err(io::Error::other)?;
        Ok(Self {
            address,
            token: secret()?,
            cert: identity.cert.der().to_vec(),
            key: identity.signing_key.serialize_der(),
        })
    }

    fn load(dir: &FilePath) -> io::Result<Option<Self>> {
        let file = match std::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(PAIRING_FILE))
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let meta = file.metadata()?;
        // SAFETY: geteuid has no preconditions.
        if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "remote pairing file must be private",
            ));
        }
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid saved pairing; run `celeste remote down` to revoke it before pairing again",
            )
        };
        let saved: Self = ron::de::from_reader(file).map_err(|_| invalid())?;
        if saved.address.port() == 0
            || saved.token.len() != 64
            || !saved.token.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        Ok(Some(saved))
    }
}

pub(crate) fn revoke(dir: &FilePath) -> io::Result<()> {
    match std::fs::remove_file(dir.join(PAIRING_FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn fingerprint(cert: &[u8]) -> String {
    Sha256::digest(cert)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Lease {
    pairing: Arc<Pairing>,
    task: tokio::task::JoinHandle<io::Result<()>>,
}

impl Lease {
    async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Control = Arc<tokio::sync::Mutex<Option<Lease>>>;

pub(super) async fn controls(app: App, tasks: &mut JoinSet<()>) -> Router<App> {
    let control = Control::default();
    if app.server.config().read_only_workspace.is_none() {
        // Serialize restoration with up/down, without making local startup wait
        // for the Tailscale CLI. A failed restore leaves the pairing for up.
        let mut guard = control.clone().lock_owned().await;
        tasks.spawn(async move {
            match restore(app, tailscale_ip()).await {
                Ok(lease) => *guard = lease,
                Err(e) => eprintln!("Could not restore Celeste remote access: {e}"),
            }
        });
    }
    Router::new()
        .route(REMOTE, get(status).post(up).delete(down))
        .layer(Extension(control))
}

async fn restore(
    app: App,
    ip: impl Future<Output = io::Result<Ipv4Addr>>,
) -> io::Result<Option<Lease>> {
    let Some(saved) = Identity::load(app.server.config_dir())? else {
        return Ok(None);
    };
    start(app, ip.await?, Some(saved)).await.map(Some)
}

async fn status(Extension(control): Extension<Control>) -> Json<Option<SocketAddrV4>> {
    let guard = control.lock().await;
    Json(
        guard
            .as_ref()
            .filter(|l| !l.task.is_finished())
            .map(|l| l.pairing.address),
    )
}

async fn down(State(app): State<App>, Extension(control): Extension<Control>) -> Response {
    let mut guard = control.lock().await;
    let result = revoke(app.server.config_dir());
    if let Some(lease) = guard.take() {
        lease.stop().await;
    }
    match result {
        Ok(()) => Json(()).into_response(),
        Err(e) => failure(e),
    }
}

async fn up(State(app): State<App>, Extension(control): Extension<Control>) -> Response {
    if app.server.config().read_only_workspace.is_some() {
        return failure(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "remote shell access is incompatible with read_only_workspace",
        ));
    }
    let mut guard = control.lock().await;
    if let Some(lease) = guard.as_ref().filter(|l| !l.task.is_finished()) {
        return Json(lease.pairing.clone()).into_response();
    }
    let ip = match tailscale_ip().await {
        Ok(ip) => ip,
        Err(e) => return failure(e),
    };
    let saved = match Identity::load(app.server.config_dir()) {
        Ok(saved) => saved,
        Err(e) => return failure(e),
    };
    match start(app, ip, saved).await {
        Ok(lease) => {
            let result = Json(lease.pairing.clone()).into_response();
            *guard = Some(lease);
            result
        }
        Err(e) => failure(e),
    }
}

fn tailnet(ip: Ipv4Addr) -> bool {
    matches!(ip.octets(), [100, 64..=127, ..])
}

async fn tailscale_ip() -> io::Result<Ipv4Addr> {
    // Unit tests exercise the full daemon lifecycle on loopback only.
    if cfg!(test) {
        return Ok(Ipv4Addr::LOCALHOST);
    }
    let app = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
    let program = if cfg!(target_os = "macos") && FilePath::new(app).is_file() {
        app
    } else {
        "tailscale"
    };
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(["ip", "-4"]).kill_on_drop(true);
    let result = timeout(Duration::from_secs(6), cmd.output())
        .await?
        .map_err(|e| {
            io::Error::other(format!(
                "Install Tailscale and ensure its CLI is available to the server: {e}"
            ))
        })?;
    if result.status.success()
        && let Ok(ip) = String::from_utf8_lossy(&result.stdout).trim().parse()
        && tailnet(ip)
    {
        return Ok(ip);
    }
    Err(io::Error::other(
        "Connect Tailscale first (expected a single `tailscale ip -4` in 100.64.0.0/10)",
    ))
}

fn mobile() -> Router<App> {
    conversations()
        .merge(files::routes())
        .merge(terminal::routes())
        .merge(git::routes())
}

async fn start(app: App, ip: Ipv4Addr, saved: Option<Identity>) -> io::Result<Lease> {
    let (socket, identity) = match saved {
        Some(saved) => {
            if *saved.address.ip() != ip {
                return Err(io::Error::other(
                    "Tailscale address changed; run `celeste remote down` then `celeste remote up` to pair again",
                ));
            }
            (TcpListener::bind(saved.address).await?, saved)
        }
        None => {
            let socket = TcpListener::bind((ip, 0)).await?;
            let address = SocketAddrV4::new(ip, socket.local_addr()?.port());
            let identity = Identity::generate(address)?;
            save(&app.server.config_dir().join(PAIRING_FILE), &identity)?;
            (socket, identity)
        }
    };
    let pairing = Arc::new(Pairing {
        address: identity.address,
        fingerprint: fingerprint(&identity.cert),
        token: identity.token,
    });
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(identity.key);
    let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(io::Error::other)?
    .with_no_client_auth()
    .with_single_cert(vec![identity.cert.into()], key.into())
    .map_err(io::Error::other)?;
    let tls = TlsAcceptor::from(Arc::new(tls));
    let auth = Arc::new(format!("Bearer {}", pairing.token));
    let routes = mobile()
        .with_state(app)
        .layer(middleware::from_fn_with_state(auth, authorize));
    let task = tokio::spawn(serve(socket, routes, tls));
    Ok(Lease { pairing, task })
}

async fn authorize(State(auth): State<Arc<String>>, request: Request, next: Next) -> Response {
    let Some(value) = request.headers().get(AUTHORIZATION) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !bool::from(value.as_bytes().ct_eq(auth.as_bytes())) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut response = timeout(Duration::from_secs(90), next.run(request))
        .await
        .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response());
    response
        .headers_mut()
        .insert(CACHE_CONTROL, "no-store".parse().unwrap());
    response
}

async fn serve(socket: TcpListener, routes: Router, tls: TlsAcceptor) -> io::Result<()> {
    // Dropping this future cancels HTTP/TLS tasks and wakes upgraded sockets.
    let (_lifetime, shutdown) = watch::channel(());
    let routes = routes.layer(Extension(shutdown));
    let capacity = Arc::new(Semaphore::new(32));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = tasks.join_next(), if !tasks.is_empty() => (),
            conn = socket.accept() => {
                let (stream, peer) = conn?;
                let IpAddr::V4(ip) = peer.ip() else { continue };
                if !(tailnet(ip) || cfg!(test) && ip.is_loopback()) { continue; }
                let Ok(permit) = capacity.clone().try_acquire_owned() else { continue };
                let _ = stream.set_nodelay(true);
                let tls = tls.clone();
                let service = routes.clone().layer(Extension(Arc::new(permit)));
                tasks.spawn(async move {
                    let Ok(Ok(stream)) = timeout(Duration::from_secs(8), tls.accept(stream)).await else { return };
                    let _ = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(10))
                        .max_buf_size(32 * 1024)
                        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(service))
                        .with_upgrades().await;
                });
            }
        }
    }
}
