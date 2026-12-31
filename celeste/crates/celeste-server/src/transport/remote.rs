//! The loopback and mobile listeners share Sessions, never credentials or
//! listener control. Only the loopback API can create this in-memory lease.
use super::*;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, SocketAddrV4};
use subtle::ConstantTimeEq;
use tokio_rustls::{TlsAcceptor, rustls};

#[cfg(test)]
mod tests;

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

impl Drop for Lease {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Control = Arc<tokio::sync::Mutex<Option<Lease>>>;

pub(super) fn controls() -> Router<App> {
    Router::new()
        .route(REMOTE, get(status).post(up).delete(down))
        .layer(Extension(Control::default()))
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

async fn down(Extension(control): Extension<Control>) -> Json<()> {
    let mut guard = control.lock().await;
    if let Some(mut lease) = guard.take() {
        lease.task.abort();
        let _ = (&mut lease.task).await;
    }
    Json(())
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
    match start(app, ip).await {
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

async fn start(app: App, ip: Ipv4Addr) -> io::Result<Lease> {
    let socket = TcpListener::bind((ip, 0)).await?;
    let address = SocketAddrV4::new(ip, socket.local_addr()?.port());
    let identity =
        rcgen::generate_simple_self_signed(vec![ip.to_string()]).map_err(io::Error::other)?;
    let cert = identity.cert.der().clone();
    let fingerprint = fingerprint(cert.as_ref());
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
    let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(io::Error::other)?
    .with_no_client_auth()
    .with_single_cert(vec![cert], key.into())
    .map_err(io::Error::other)?;
    let tls = TlsAcceptor::from(Arc::new(tls));
    let pairing = Arc::new(Pairing {
        address,
        fingerprint,
        token: secret()?,
    });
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
