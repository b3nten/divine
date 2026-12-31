//! Remote interactive terminal: an authenticated WebSocket attached to a real
//! PTY running the user's login shell in the workspace directory.
//!
//! This is full host access by design: commands run with the server user's
//! privileges, outside the agent sandbox, on the machine that runs Celeste.
//! The endpoint is only merged into the remote (Tailscale) listener, which is
//! authenticated and stays enabled from `celeste remote up` until `celeste remote down`.
//!
//! Route (merged by the parent under the authenticated remote API):
//! - `GET /v3/workspaces/{id}/terminal?cols=&rows=` — WebSocket upgrade
//!
//! Wire protocol (JSON text frames):
//! - client → server: `{"type":"input","data":"<base64 bytes>"}`,
//!   `{"type":"resize","cols":80,"rows":24}`
//! - server → client: `{"type":"ready","shell":"…","cwd":"…","cols":80,"rows":24}`,
//!   `{"type":"output","data":"<base64 bytes>"}`,
//!   `{"type":"exit","code":0}` (or `"signal":15`),
//!   `{"type":"error","message":"…"}`
//!
//! Resource use is bounded in both directions: output is read in 16 KiB
//! chunks and sent before reading more; client input is capped per frame and
//! queued in a bounded backlog; terminal dimensions are clamped. When the
//! socket closes, the client stalls, or the remote listener goes down, the
//! shell's entire session/process group is hung up and killed.

use super::{App, blocking, root};
use axum::{
    Extension, Router,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use celeste_protocol::http::WORKSPACES;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    env,
    ffi::{CStr, CString, OsStr, OsString},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{ffi::OsStrExt, fs::OpenOptionsExt, process::ExitStatusExt},
    },
    path::{Path as FilePath, PathBuf},
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::unix::AsyncFd,
    process::{Child, Command},
    sync::{OwnedSemaphorePermit, watch},
    time::timeout,
};

/// Initial terminal size when the client does not ask for one.
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
/// Hard limits for terminal dimensions accepted from the client.
const MIN_COLS: u16 = 1;
const MAX_COLS: u16 = 500;
const MIN_ROWS: u16 = 1;
const MAX_ROWS: u16 = 300;
/// Largest raw chunk read from the PTY and sent in one WebSocket message.
const OUTPUT_CHUNK: usize = 16 * 1024;
/// Largest decoded input accepted in one client message.
const INPUT_MAX: usize = 64 * 1024;
/// Largest base64 payload accepted for one input message (64 KiB raw).
const INPUT_B64_MAX: usize = 88 * 1024;
/// Bound on input bytes queued for the PTY but not yet written.
const PENDING_INPUT_MAX: usize = 256 * 1024;
/// WebSocket frame and message ceiling. A 16 KiB output chunk encodes to
/// about 22 KiB of JSON, so this leaves generous room while rejecting abuse.
const WS_MAX: usize = 128 * 1024;
/// How much final output may be drained after the shell exits.
const DRAIN_MAX: usize = 256 * 1024;
/// How long a WebSocket send may block before the client is considered gone.
const SEND_TIMEOUT: Duration = Duration::from_secs(20);
/// Grace period between SIGHUP and SIGKILL when tearing down the shell.
const HANGUP_GRACE: Duration = Duration::from_millis(350);

pub(super) fn routes() -> Router<App> {
    let base = format!("{WORKSPACES}/{{id}}/terminal");
    Router::new().route(&base, get(terminal))
}

#[derive(Deserialize, Default)]
struct TerminalQuery {
    cols: Option<u16>,
    rows: Option<u16>,
}

impl TerminalQuery {
    fn size(&self) -> (u16, u16) {
        clamp_size(
            self.cols.unwrap_or(DEFAULT_COLS),
            self.rows.unwrap_or(DEFAULT_ROWS),
        )
    }
}

fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (
        cols.clamp(MIN_COLS, MAX_COLS),
        rows.clamp(MIN_ROWS, MAX_ROWS),
    )
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    Input { data: String },
    Resize { cols: u16, rows: u16 },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerMessage<'a> {
    Ready {
        shell: &'a str,
        cwd: &'a str,
        cols: u16,
        rows: u16,
    },
    Output {
        data: String,
    },
    Exit {
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        signal: Option<i32>,
    },
    Error {
        message: String,
    },
}

fn exit_message(status: ExitStatus) -> ServerMessage<'static> {
    ServerMessage::Exit {
        code: status.code(),
        signal: status.signal(),
    }
}

async fn terminal(
    State(s): State<App>,
    Extension(permit): Extension<Arc<OwnedSemaphorePermit>>,
    Extension(mut shutdown): Extension<watch::Receiver<()>>,
    Path(id): Path<u64>,
    Query(query): Query<TerminalQuery>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade
        .max_frame_size(WS_MAX)
        .max_message_size(WS_MAX)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            let mut session = shutdown.clone();
            tokio::select! {
                _ = shutdown.changed() => (),
                _ = run(socket, s, id, query, &mut session) => (),
            }
        })
}

async fn run(
    mut socket: WebSocket,
    s: App,
    id: u64,
    query: TerminalQuery,
    shutdown: &mut watch::Receiver<()>,
) -> io::Result<()> {
    let (cols, rows) = query.size();
    if s.server.config().read_only_workspace.is_some() {
        return refuse(
            &mut socket,
            "the terminal is unavailable when read_only_workspace is configured",
        )
        .await;
    }
    let dir = match blocking(move || root(&s, id)).await {
        Ok(dir) => dir,
        Err(error) => return refuse(&mut socket, &error.to_string()).await,
    };
    let (program, login) = shell();
    let pty = match Pty::spawn(&program, &[], &dir, cols, rows, login) {
        Ok(pty) => pty,
        Err(error) => {
            let message = format!("could not start {}: {error}", program.display());
            return refuse(&mut socket, &message).await;
        }
    };
    let shell_name = program.to_string_lossy().into_owned();
    let cwd = dir.to_string_lossy().into_owned();
    let ready = ServerMessage::Ready {
        shell: &shell_name,
        cwd: &cwd,
        cols,
        rows,
    };
    pump(socket, shutdown, pty, ready).await
}

async fn refuse(socket: &mut WebSocket, message: &str) -> io::Result<()> {
    let _ = send_json(
        socket,
        &ServerMessage::Error {
            message: message.to_string(),
        },
    )
    .await;
    let _ = timeout(Duration::from_secs(5), socket.send(Message::Close(None))).await;
    Ok(())
}

async fn send_json(socket: &mut WebSocket, message: &ServerMessage<'_>) -> io::Result<()> {
    let text = serde_json::to_string(message)?;
    timeout(SEND_TIMEOUT, socket.send(Message::Text(text.into())))
        .await?
        .map_err(io::Error::other)?;
    Ok(())
}

/// Sends one message unless the remote listener is torn down first. Returns
/// `Ok(false)` when shutdown won, so the caller can stop immediately.
async fn send_or_shutdown(
    socket: &mut WebSocket,
    shutdown: &mut watch::Receiver<()>,
    message: &ServerMessage<'_>,
) -> io::Result<bool> {
    let text = serde_json::to_string(message)?;
    tokio::select! {
        _ = shutdown.changed() => Ok(false),
        result = timeout(SEND_TIMEOUT, socket.send(Message::Text(text.into()))) => {
            result?.map_err(io::Error::other)?;
            Ok(true)
        }
    }
}

/// How the pump loop ended, which decides whether an exit status is reported.
enum End {
    /// The socket, protocol, or remote listener ended the session.
    Closed,
    /// The PTY reached EOF (all slave descriptors were closed).
    Eof,
    /// The shell process itself exited.
    Exited(ExitStatus),
}

async fn pump(
    mut socket: WebSocket,
    shutdown: &mut watch::Receiver<()>,
    pty: Pty,
    ready: ServerMessage<'_>,
) -> io::Result<()> {
    let Pty {
        master,
        mut child,
        pgid,
        tty_dev,
    } = pty;
    // Kills the whole session if this future is dropped (remote down,
    // connection cap teardown, or any early return).
    let mut cleanup = KillOnDrop {
        pgid,
        tty_dev,
        armed: true,
    };

    if !send_or_shutdown(&mut socket, shutdown, &ready).await? {
        terminate_child(master, &mut child, pgid, tty_dev).await;
        cleanup.disarm();
        return Ok(());
    }

    let mut pending: VecDeque<u8> = VecDeque::new();
    let mut buf = vec![0u8; OUTPUT_CHUNK];
    let end = loop {
        tokio::select! {
            _ = shutdown.changed() => break End::Closed,
            message = socket.recv() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        if let Err(message) = apply_client_message(&text, &mut pending, &master) {
                            let error = ServerMessage::Error { message };
                            let _ = send_or_shutdown(&mut socket, shutdown, &error).await;
                            break End::Closed;
                        }
                    }
                    Some(Ok(Message::Binary(_))) => {
                        let error = ServerMessage::Error { message: "binary messages are not supported".into() };
                        let _ = send_or_shutdown(&mut socket, shutdown, &error).await;
                        break End::Closed;
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break End::Closed,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                }
            }
            readable = master.readable() => {
                let mut guard = readable?;
                match guard.try_io(|inner| read_fd(inner.get_ref().as_raw_fd(), &mut buf)) {
                    Ok(Ok(0)) => break End::Eof,
                    Ok(Ok(n)) => {
                        let data = BASE64.encode(&buf[..n]);
                        if !send_or_shutdown(&mut socket, shutdown, &ServerMessage::Output { data }).await? {
                            break End::Closed;
                        }
                    }
                    Ok(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Ok(Err(error)) => return Err(error),
                    Err(_would_block) => {}
                }
            }
            writable = master.writable(), if !pending.is_empty() => {
                let mut guard = writable?;
                let (front, _) = pending.as_slices();
                match guard.try_io(|inner| write_fd(inner.get_ref().as_raw_fd(), front)) {
                    Ok(Ok(0)) => return Err(io::Error::new(io::ErrorKind::WriteZero, "pty write returned 0")),
                    Ok(Ok(n)) => { pending.drain(..n); }
                    Ok(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Ok(Err(error)) if error.raw_os_error() == Some(libc::EIO) => {
                        // Slave side is gone; let the child's exit be reported.
                        pending.clear();
                        break End::Eof;
                    }
                    Ok(Err(error)) => return Err(error),
                    Err(_would_block) => {}
                }
            }
            status = child.wait() => {
                break End::Exited(status?);
            }
        }
    };

    let status = match end {
        End::Exited(status) => Some(status),
        End::Eof => match timeout(Duration::from_secs(2), child.wait()).await {
            Ok(Ok(status)) => Some(status),
            _ => None,
        },
        End::Closed => None,
    };

    if !matches!(end, End::Closed) {
        if matches!(end, End::Exited(_)) {
            let _ = drain_output(&mut socket, shutdown, &master, &mut buf).await;
        }
        if let Some(status) = status {
            let _ = send_or_shutdown(&mut socket, shutdown, &exit_message(status)).await;
        }
    }

    if terminate_child(master, &mut child, pgid, tty_dev).await {
        cleanup.disarm();
    }
    Ok(())
}

/// Drains output already buffered in the PTY after the shell exits. Bounded
/// in both bytes and time so a background process holding the slave open
/// cannot keep the session alive.
async fn drain_output(
    socket: &mut WebSocket,
    shutdown: &mut watch::Receiver<()>,
    master: &AsyncFd<OwnedFd>,
    buf: &mut [u8],
) -> io::Result<()> {
    let mut drained = 0usize;
    while drained < DRAIN_MAX {
        let mut guard = match timeout(Duration::from_millis(40), master.readable()).await {
            Ok(Ok(guard)) => guard,
            Ok(Err(error)) => return Err(error),
            Err(_) => break,
        };
        match guard.try_io(|inner| read_fd(inner.get_ref().as_raw_fd(), buf)) {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => {
                drained += n;
                let data = BASE64.encode(&buf[..n]);
                if !send_or_shutdown(socket, shutdown, &ServerMessage::Output { data }).await? {
                    return Ok(());
                }
            }
            Ok(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Ok(Err(error)) => return Err(error),
            Err(_would_block) => continue,
        }
    }
    Ok(())
}

/// Applies one decoded client message to the input backlog or the PTY size.
fn apply_client_message(
    text: &str,
    pending: &mut VecDeque<u8>,
    master: &AsyncFd<OwnedFd>,
) -> Result<(), String> {
    let message: ClientMessage =
        serde_json::from_str(text).map_err(|_| "invalid terminal message".to_string())?;
    match message {
        ClientMessage::Input { data } => {
            if data.len() > INPUT_B64_MAX {
                return Err("input message is too large".into());
            }
            let bytes = BASE64
                .decode(data.as_bytes())
                .map_err(|_| "input is not valid base64".to_string())?;
            if bytes.len() > INPUT_MAX {
                return Err("input message is too large".into());
            }
            if pending.len() + bytes.len() > PENDING_INPUT_MAX {
                return Err("input backlog is full".into());
            }
            pending.extend(bytes);
        }
        ClientMessage::Resize { cols, rows } => {
            let (cols, rows) = clamp_size(cols, rows);
            set_winsize(master.as_raw_fd(), cols, rows).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// A PTY master and the shell process attached to its slave side.
struct Pty {
    master: AsyncFd<OwnedFd>,
    child: Child,
    /// The shell is a session leader, so its process group id is its pid.
    pgid: i32,
    /// Controlling terminal device of the PTY slave, used on macOS to find
    /// every process attached to this terminal, including separate job
    /// process groups.
    tty_dev: u32,
}

impl Pty {
    fn spawn(
        program: &FilePath,
        args: &[&str],
        cwd: &FilePath,
        cols: u16,
        rows: u16,
        login: bool,
    ) -> io::Result<Self> {
        let (cols, rows) = clamp_size(cols, rows);
        let (master, slave, tty_dev) = open_pty(cols, rows)?;
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "Celeste")
            .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"))
            .env("SHELL", program)
            .env("PWD", cwd)
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave.try_clone()?))
            .kill_on_drop(true);
        if env::var_os("LC_ALL").is_none()
            && env::var_os("LC_CTYPE").is_none()
            && env::var_os("LANG").is_none()
        {
            let locale = if cfg!(target_os = "macos") {
                "en_US.UTF-8"
            } else {
                "C.UTF-8"
            };
            cmd.env("LANG", locale);
        }
        if login && let Some(name) = program.file_name() {
            let mut arg0 = OsString::from("-");
            arg0.push(name);
            cmd.arg0(arg0);
        }

        // The child becomes a session leader with the PTY slave as its
        // controlling terminal, so job control, Ctrl-C and SIGHUP work.
        let slave_fd = slave.as_raw_fd();
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let child = cmd.spawn()?;
        // The parent no longer needs the slave side; the child owns its stdio
        // descriptors. Dropping it here lets the master see EOF when the
        // shell (and anything it started) exits.
        drop(slave);
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("shell exited before it could be tracked"))?;
        let master = unsafe { AsyncFd::register(master) }?;
        Ok(Self {
            master,
            child,
            pgid: pid as i32,
            tty_dev,
        })
    }
}

#[cfg(test)]
impl Pty {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let (cols, rows) = clamp_size(cols, rows);
        set_winsize(self.master.as_raw_fd(), cols, rows)
    }

    async fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut guard = self.master.readable().await?;
            match guard.try_io(|inner| read_fd(inner.get_ref().as_raw_fd(), buf)) {
                Ok(result) => return result,
                Err(_would_block) => continue,
            }
        }
    }

    async fn write_all(&self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            let mut guard = self.master.writable().await?;
            match guard.try_io(|inner| write_fd(inner.get_ref().as_raw_fd(), data)) {
                Ok(Ok(0)) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "pty write returned 0",
                    ));
                }
                Ok(Ok(n)) => data = &data[n..],
                Ok(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Ok(Err(error)) => return Err(error),
                Err(_would_block) => continue,
            }
        }
        Ok(())
    }

    async fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait().await
    }

    async fn terminate(mut self) {
        terminate_child(self.master, &mut self.child, self.pgid, self.tty_dev).await;
    }
}

/// Allocates a PTY pair with the given initial size. `ptsname` returns a
/// process-global buffer, so allocation is serialized.
static OPEN_PTY: Mutex<()> = Mutex::new(());

fn open_pty(cols: u16, rows: u16) -> io::Result<(OwnedFd, OwnedFd, u32)> {
    let _serial = OPEN_PTY.lock().unwrap_or_else(|poison| poison.into_inner());
    let fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let master = unsafe { OwnedFd::from_raw_fd(fd) };
    if unsafe { libc::grantpt(master.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::unlockpt(master.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let name = unsafe { libc::ptsname(master.as_raw_fd()) };
    if name.is_null() {
        return Err(io::Error::last_os_error());
    }
    // Copy before releasing the lock: ptsname's buffer is static.
    let name = unsafe { CStr::from_ptr(name) }.to_bytes().to_vec();
    let slave = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(FilePath::new(OsStr::from_bytes(&name)))?;
    let slave = OwnedFd::from(slave);
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(slave.as_raw_fd(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let tty_dev = stat.st_rdev as u32;
    set_cloexec(master.as_raw_fd())?;
    set_cloexec(slave.as_raw_fd())?;
    set_nonblocking(master.as_raw_fd())?;
    set_winsize(master.as_raw_fd(), cols, rows)?;
    Ok((master, slave, tty_dev))
}

fn set_winsize(fd: RawFd, cols: u16, rows: u16) -> io::Result<()> {
    let size = libc::winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let result = unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &size) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn set_cloexec(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Reads from the non-blocking PTY master. Linux reports `EIO` once the slave
/// side is closed; treat it as end of file like a zero-length read.
fn read_fd(fd: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::EIO) {
            return Ok(0);
        }
        return Err(error);
    }
    Ok(n as usize)
}

fn write_fd(fd: RawFd, data: &[u8]) -> io::Result<usize> {
    let n = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n as usize)
}

/// Last-resort teardown if the pump future is dropped before its normal
/// cleanup runs: hangs up and kills every process attached to the terminal.
struct KillOnDrop {
    pgid: i32,
    tty_dev: u32,
    armed: bool,
}

impl KillOnDrop {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if self.armed {
            let jobs = session_pids(self.pgid, self.tty_dev);
            signal_session(self.pgid, &jobs, libc::SIGHUP);
            signal_session(self.pgid, &jobs, libc::SIGKILL);
        }
    }
}

/// Hangs up the shell's session, waits briefly for it to exit, then kills
/// anything left in the session. Returns whether the shell was reaped.
async fn terminate_child(
    master: AsyncFd<OwnedFd>,
    child: &mut Child,
    pgid: i32,
    tty_dev: u32,
) -> bool {
    // Jobs may ignore SIGHUP or not have finished exec yet. Once the
    // leader exits macOS no longer reports them as children of the shell or
    // as owners of this tty, so retain the list throughout the grace period.
    let jobs = session_pids(pgid, tty_dev);
    signal_session(pgid, &jobs, libc::SIGHUP);
    // Darwin may wait in tty drain until the master closes. Don't hold
    // it while waiting for the shell to exit or reap its children.
    drop(master);
    let reaped = matches!(timeout(HANGUP_GRACE, child.wait()).await, Ok(Ok(_)));
    signal_session(pgid, &jobs, libc::SIGKILL);
    reaped
        || matches!(
            timeout(Duration::from_millis(500), child.wait()).await,
            Ok(Ok(_))
        )
}

/// Sends `signal` to the shell, its process group, and every other process
/// attached to the terminal. Interactive shells put each job in its own
/// process group, so process-group signals alone would leave background jobs
/// behind.
fn signal_session(sid: i32, jobs: &[i32], signal: i32) {
    let own = std::process::id() as i32;
    if sid <= 1 || sid == own {
        return;
    }
    for &pid in jobs {
        if pid > 1 && pid != own && pid != sid && unsafe { libc::getsid(pid) } == sid {
            unsafe {
                libc::kill(pid, signal);
            }
        }
    }
    unsafe {
        libc::kill(-sid, signal);
    }
}

fn session_pids(sid: i32, tty_dev: u32) -> Vec<i32> {
    let own = std::process::id() as i32;
    let mut pids: Vec<i32> = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let _ = tty_dev;
        pids.extend(linux_session_pids(sid));
    }
    #[cfg(target_os = "macos")]
    {
        pids.extend(macos_tty_pids(tty_dev));
        pids.extend(macos_descendants(sid));
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = tty_dev;
    }
    pids.retain(|&pid| pid > 1 && pid != own);
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// Linux: every process whose session id equals the shell's pid.
#[cfg(target_os = "linux")]
fn linux_session_pids(sid: i32) -> Vec<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Ok(pid) = name.parse::<i32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        // Fields after the parenthesised command: state, ppid, pgrp, session.
        let session = rest
            .split_whitespace()
            .nth(3)
            .and_then(|value| value.parse::<i32>().ok());
        if session == Some(sid) {
            pids.push(pid);
        }
    }
    pids
}

/// macOS: processes whose controlling terminal is our PTY slave.
#[cfg(target_os = "macos")]
fn macos_tty_pids(tty_dev: u32) -> Vec<i32> {
    // PROC_TTY_ONLY from <sys/proc_info.h>.
    const PROC_TTY_ONLY: u32 = 3;
    let mut buffer = vec![0 as libc::pid_t; 8192];
    let returned = unsafe {
        libc::proc_listpids(
            PROC_TTY_ONLY,
            tty_dev,
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(&buffer[..]) as libc::c_int,
        )
    };
    if returned <= 0 {
        return Vec::new();
    }
    // libproc returns either a pid count or a byte count depending on the
    // entry point; zero-filled trailing slots make the count interpretation
    // safe either way.
    let count = (returned as usize).min(buffer.len());
    buffer[..count].to_vec()
}

/// macOS: recursive children of the shell, as a fallback and to cover jobs
/// that changed terminal settings.
#[cfg(target_os = "macos")]
fn macos_descendants(root: i32) -> Vec<i32> {
    let mut seen = std::collections::HashSet::new();
    let mut queue = VecDeque::from([root]);
    let mut pids = Vec::new();
    while let Some(pid) = queue.pop_front() {
        if pid <= 1 || !seen.insert(pid) {
            continue;
        }
        pids.push(pid);
        let mut buffer = [0 as libc::pid_t; 256];
        let returned = unsafe {
            libc::proc_listchildpids(
                pid,
                buffer.as_mut_ptr().cast(),
                std::mem::size_of_val(&buffer[..]) as libc::c_int,
            )
        };
        if returned <= 0 {
            continue;
        }
        let count = (returned as usize).min(buffer.len());
        for &child in &buffer[..count] {
            if child > 1 {
                queue.push_back(child);
            }
        }
    }
    pids
}

/// Picks the user's shell and whether to start it as a login shell. macOS
/// terminals open login shells (sourcing `.zprofile`); Linux terminals
/// normally open non-login interactive shells (sourcing `.bashrc`/`.zshrc`).
fn shell() -> (PathBuf, bool) {
    let candidate = env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|path| executable(path))
        .or_else(passwd_shell)
        .filter(|path| executable(path))
        .unwrap_or_else(|| PathBuf::from("/bin/sh"));
    (candidate, cfg!(target_os = "macos"))
}

fn executable(path: &FilePath) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    libc_access(&c_path)
}

fn libc_access(path: &CStr) -> bool {
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

fn passwd_shell() -> Option<PathBuf> {
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let status = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };
    if status != 0 || result.is_null() || entry.pw_shell.is_null() {
        return None;
    }
    let bytes = unsafe { CStr::from_ptr(entry.pw_shell) }.to_bytes();
    if bytes.is_empty() {
        return None;
    }
    Some(PathBuf::from(OsStr::from_bytes(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::Instant;

    fn shell_pty(dir: &FilePath, cols: u16, rows: u16) -> Pty {
        Pty::spawn(FilePath::new("/bin/sh"), &[], dir, cols, rows, false).unwrap()
    }

    async fn read_until(pty: &Pty, needle: &str, limit: Duration) -> String {
        let deadline = Instant::now() + limit;
        let mut output = String::new();
        let mut buf = [0u8; 4096];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!("timed out waiting for {needle:?}; saw {output:?}");
            }
            match timeout(remaining, pty.read_some(&mut buf)).await {
                Ok(Ok(0)) => panic!("pty closed while waiting for {needle:?}; saw {output:?}"),
                Ok(Ok(n)) => {
                    output.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if output.contains(needle) {
                        return output;
                    }
                }
                Ok(Err(error)) => panic!("pty read failed: {error}; saw {output:?}"),
                Err(_) => panic!("timed out waiting for {needle:?}; saw {output:?}"),
            }
        }
    }

    async fn read_to_end(pty: &Pty, limit: Duration) -> String {
        let deadline = Instant::now() + limit;
        let mut output = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "timed out draining pty");
            match timeout(remaining, pty.read_some(&mut buf)).await {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => output.extend_from_slice(&buf[..n]),
                Ok(Err(error)) => panic!("pty read failed: {error}"),
                Err(_) => panic!("timed out draining pty"),
            }
        }
        String::from_utf8_lossy(&output).into_owned()
    }

    async fn read_child_pid(pty: &Pty, limit: Duration) -> i32 {
        let deadline = Instant::now() + limit;
        let mut output = String::new();
        let mut buf = [0u8; 4096];
        loop {
            if let Some(pid) = output.split("KIDPID=").skip(1).find_map(|tail| {
                let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
                if tail.len() == digits.len() {
                    return None;
                }
                digits.parse::<i32>().ok()
            }) {
                return pid;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "timed out waiting for child pid; saw {output:?}"
            );
            match timeout(remaining, pty.read_some(&mut buf)).await {
                Ok(Ok(0)) => panic!("pty closed while waiting for child pid; saw {output:?}"),
                Ok(Ok(n)) => output.push_str(&String::from_utf8_lossy(&buf[..n])),
                Ok(Err(error)) => panic!("pty read failed: {error}; saw {output:?}"),
                Err(_) => panic!("timed out waiting for child pid; saw {output:?}"),
            }
        }
    }

    fn encode_input(bytes: &[u8]) -> String {
        serde_json::json!({"type": "input", "data": BASE64.encode(bytes)}).to_string()
    }

    #[test]
    fn sizes_are_clamped_to_sane_bounds() {
        assert_eq!(clamp_size(0, 0), (1, 1));
        assert_eq!(clamp_size(80, 24), (80, 24));
        assert_eq!(clamp_size(u16::MAX, u16::MAX), (MAX_COLS, MAX_ROWS));
        assert_eq!(
            TerminalQuery::default().size(),
            (DEFAULT_COLS, DEFAULT_ROWS)
        );
        assert_eq!(
            TerminalQuery {
                cols: Some(1000),
                rows: None
            }
            .size(),
            (MAX_COLS, DEFAULT_ROWS)
        );
    }

    #[test]
    fn protocol_messages_have_the_documented_shape() {
        let input: ClientMessage =
            serde_json::from_str(r#"{"type":"input","data":"aGk="}"#).unwrap();
        match input {
            ClientMessage::Input { data } => assert_eq!(data, "aGk="),
            _ => panic!("expected input"),
        }
        let resize: ClientMessage =
            serde_json::from_str(r#"{"type":"resize","cols":100,"rows":40}"#).unwrap();
        match resize {
            ClientMessage::Resize { cols, rows } => assert_eq!((cols, rows), (100, 40)),
            _ => panic!("expected resize"),
        }
        assert!(serde_json::from_str::<ClientMessage>(r#"{"type":"nope"}"#).is_err());

        let ready = serde_json::to_value(ServerMessage::Ready {
            shell: "/bin/zsh",
            cwd: "/tmp",
            cols: 80,
            rows: 24,
        })
        .unwrap();
        assert_eq!(
            ready,
            serde_json::json!({"type":"ready","shell":"/bin/zsh","cwd":"/tmp","cols":80,"rows":24})
        );
        let output = serde_json::to_value(ServerMessage::Output {
            data: "aGk=".into(),
        })
        .unwrap();
        assert_eq!(output, serde_json::json!({"type":"output","data":"aGk="}));
        let exit = serde_json::to_value(ServerMessage::Exit {
            code: Some(0),
            signal: None,
        })
        .unwrap();
        assert_eq!(exit, serde_json::json!({"type":"exit","code":0}));
        let signal = serde_json::to_value(ServerMessage::Exit {
            code: None,
            signal: Some(15),
        })
        .unwrap();
        assert_eq!(signal, serde_json::json!({"type":"exit","signal":15}));
        let error = serde_json::to_value(ServerMessage::Error {
            message: "no".into(),
        })
        .unwrap();
        assert_eq!(error, serde_json::json!({"type":"error","message":"no"}));
    }

    #[tokio::test]
    async fn shell_starts_in_the_workspace_and_exits_with_its_status() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_path_buf();
        let pty = shell_pty(&cwd, 80, 24);
        pty.write_all(b"pwd; printf 'done-marker\\n'; exit 7\n")
            .await
            .unwrap();
        let output = read_to_end(&pty, Duration::from_secs(8)).await;
        assert!(
            output.contains(&cwd.display().to_string()),
            "expected cwd in output: {output:?}"
        );
        assert!(output.contains("done-marker"), "output: {output:?}");
        let mut pty = pty;
        let status = pty.wait().await.unwrap();
        assert_eq!(status.code(), Some(7));
        pty.terminate().await;
    }

    #[tokio::test]
    async fn resize_updates_the_pty_window_size() {
        let dir = tempfile::tempdir().unwrap();
        let pty = shell_pty(dir.path(), 80, 24);
        pty.write_all(b"stty size\n").await.unwrap();
        let first = read_until(&pty, "24 80", Duration::from_secs(8)).await;
        assert!(first.contains("24 80"), "output: {first:?}");

        pty.resize(120, 40).unwrap();
        pty.write_all(b"stty size\n").await.unwrap();
        let second = read_until(&pty, "40 120", Duration::from_secs(8)).await;
        assert!(second.contains("40 120"), "output: {second:?}");
        pty.terminate().await;
    }

    #[tokio::test]
    async fn client_messages_queue_input_and_apply_resize() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_path_buf();
        let pty = shell_pty(&cwd, 80, 24);
        let mut pending = VecDeque::new();

        let command = encode_input(b"stty size\n");
        apply_client_message(&command, &mut pending, &pty.master).unwrap();
        assert!(!pending.is_empty());
        let bytes: Vec<u8> = pending.drain(..).collect();
        pty.write_all(&bytes).await.unwrap();
        read_until(&pty, "24 80", Duration::from_secs(8)).await;

        apply_client_message(
            r#"{"type":"resize","cols":1000,"rows":0}"#,
            &mut pending,
            &pty.master,
        )
        .unwrap();
        assert!(pending.is_empty());
        pty.write_all(b"stty size\n").await.unwrap();
        let output = read_until(&pty, &format!("1 {MAX_COLS}"), Duration::from_secs(8)).await;
        assert!(
            output.contains(&format!("1 {MAX_COLS}")),
            "output: {output:?}"
        );
        pty.terminate().await;
    }

    #[test]
    fn client_messages_are_bounded_and_validated() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let dir = tempfile::tempdir().unwrap();
        let pty = shell_pty(dir.path(), 80, 24);
        let mut pending = VecDeque::new();

        assert!(apply_client_message("not json", &mut pending, &pty.master).is_err());
        assert!(
            apply_client_message(
                r#"{"type":"input","data":"%%% not base64 %%%"}"#,
                &mut pending,
                &pty.master
            )
            .is_err()
        );

        let too_big = BASE64.encode(vec![b'a'; INPUT_MAX + 1]);
        let message = serde_json::json!({"type": "input", "data": too_big}).to_string();
        assert!(apply_client_message(&message, &mut pending, &pty.master).is_err());
        assert!(pending.is_empty());

        // Fill the backlog to its limit; the next chunk must be refused
        // rather than growing without bound.
        let chunk = BASE64.encode(vec![b'b'; 16 * 1024]);
        let message = serde_json::json!({"type": "input", "data": chunk}).to_string();
        for _ in 0..(PENDING_INPUT_MAX / (16 * 1024)) {
            apply_client_message(&message, &mut pending, &pty.master).unwrap();
        }
        assert_eq!(pending.len(), PENDING_INPUT_MAX);
        assert!(apply_client_message(&message, &mut pending, &pty.master).is_err());
        assert_eq!(pending.len(), PENDING_INPUT_MAX);
        drop(pty);
    }

    #[tokio::test]
    async fn disconnect_teardown_kills_shell_and_background_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let pty = shell_pty(dir.path(), 80, 24);
        pty.write_all(b"sleep 60 & echo KIDPID=$!\n").await.unwrap();
        let pid = read_child_pid(&pty, Duration::from_secs(8)).await;
        assert!(
            unsafe { libc::kill(pid, 0) } == 0,
            "background job should be alive"
        );

        pty.terminate().await;

        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            if !alive {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "background job {pid} survived teardown"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    #[test]
    fn shell_is_an_absolute_executable() {
        let (program, _) = shell();
        assert!(program.is_absolute(), "shell: {}", program.display());
        assert!(program.is_file(), "shell: {}", program.display());
        assert!(executable(&program));
        assert!(!executable(FilePath::new("sh")));
        assert!(!executable(FilePath::new("/definitely/not/a/shell")));
    }
}
