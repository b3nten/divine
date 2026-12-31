//! Remote Git status, diffs, staging, commits, branches and history.
//!
//! Every command runs `git` directly with an argument vector (never a shell)
//! against the workspace directory pinned by `super::root`. Discovery is
//! confined to the workspace: `GIT_CEILING_DIRECTORIES` stops the search at
//! the workspace's parent and the reported work-tree top level must equal the
//! canonical workspace root, so a workspace nested inside another repository
//! never acts on that parent repository. Client paths are relative,
//! normalised and must match entries reported by `git status` (or by the
//! commit being viewed) before they are passed to git after `--`.
//!
//! Commands run with prompts disabled, a wall-clock deadline and byte-capped
//! pipes; large diffs, logs and status listings are truncated and flagged.
//!
//! Routes (merged by the parent under the authenticated remote API):
//! - `GET  /v3/workspaces/{id}/git/status` — repository summary and files
//! - `GET  /v3/workspaces/{id}/git/diff?path=&scope=&commit=` — parsed diff
//! - `POST /v3/workspaces/{id}/git/stage` — stage paths or everything
//! - `POST /v3/workspaces/{id}/git/unstage` — unstage paths or everything
//! - `POST /v3/workspaces/{id}/git/discard` — discard unstaged/untracked files
//! - `POST /v3/workspaces/{id}/git/commit` — commit staged changes (or amend)
//! - `POST /v3/workspaces/{id}/git/switch` — switch to or create a branch
//! - `POST /v3/workspaces/{id}/git/init` — create a repository in the workspace
//! - `GET  /v3/workspaces/{id}/git/branches` — local branches
//! - `GET  /v3/workspaces/{id}/git/log?limit=&skip=` — recent history
//! - `GET  /v3/workspaces/{id}/git/commits/{hash}` — one commit with files
//!
//! Mutations answer with a fresh [`StatusReport`] so the app never has to
//! guess what changed. `diff` accepts `scope=staged|unstaged|untracked|commit`
//! and returns unified hunks parsed into coloured line kinds.

use super::{App, failure, json};
use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    response::Response,
    routing::{get, post},
};
use celeste_protocol::http::WORKSPACES;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Component, Path as FilePath, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Byte ceiling for `git status --porcelain=v2 -z -uall` output.
const STATUS_OUTPUT_MAX: usize = 4 * 1024 * 1024;
/// How many changed files one status report carries.
const STATUS_FILES_MAX: usize = 2_000;
/// Byte ceiling for `--numstat -z` output.
const NUMSTAT_OUTPUT_MAX: usize = 1024 * 1024;
/// Byte ceiling for the raw patch read from git.
const DIFF_OUTPUT_MAX: usize = 1024 * 1024;
/// How much patch text is parsed and returned per file.
const DIFF_BYTES_MAX: usize = 512 * 1024;
/// How many diff lines are parsed per file.
const DIFF_LINES_MAX: usize = 4_000;
/// Largest untracked file read to build a synthetic diff.
const UNTRACKED_READ_MAX: u64 = 256 * 1024;
/// Byte ceiling for `git log` output.
const LOG_OUTPUT_MAX: usize = 2 * 1024 * 1024;
const LOG_DEFAULT: u32 = 40;
const LOG_MAX: u32 = 100;
const LOG_SKIP_MAX: u32 = 5_000;
/// Byte ceiling for `git for-each-ref` output.
const BRANCHES_OUTPUT_MAX: usize = 512 * 1024;
/// How many changed files one commit detail lists.
const COMMIT_FILES_MAX: usize = 400;
/// How many paths one request may name.
const PATHS_MAX: usize = 500;
/// Largest accepted commit message.
const MESSAGE_MAX: usize = 16 * 1024;
/// How much stderr is kept for error messages.
const STDERR_MAX: usize = 32 * 1024;

const READ_TIMEOUT: Duration = Duration::from_secs(20);
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

/// Serialises mutations in this process so two taps cannot race for
/// `index.lock`; git still protects itself against other programs.
static GIT_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

pub(super) fn routes() -> Router<App> {
    let base = format!("{WORKSPACES}/{{id}}/git");
    Router::new()
        .route(&format!("{base}/status"), get(status))
        .route(&format!("{base}/diff"), get(diff))
        .route(&format!("{base}/stage"), post(stage))
        .route(&format!("{base}/unstage"), post(unstage))
        .route(&format!("{base}/discard"), post(discard))
        .route(&format!("{base}/commit"), post(commit))
        .route(&format!("{base}/switch"), post(switch))
        .route(&format!("{base}/init"), post(init))
        .route(&format!("{base}/branches"), get(branches))
        .route(&format!("{base}/log"), get(log))
        .route(&format!("{base}/commits/{{hash}}"), get(commit_detail))
}

// ---------------------------------------------------------------------------
// Wire models
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct StatusReport {
    is_repo: bool,
    message: Option<String>,
    repo: Option<RepoStatus>,
    files: Vec<FileStatus>,
    truncated: bool,
}

#[derive(Debug, Default, Serialize)]
struct RepoStatus {
    name: String,
    branch: Option<String>,
    head: Option<String>,
    head_subject: Option<String>,
    upstream: Option<String>,
    ahead: u32,
    behind: u32,
    unborn: bool,
    detached: bool,
    operation: Option<String>,
    staged: u32,
    unstaged: u32,
    untracked: u32,
    conflicted: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct DiffStat {
    additions: u32,
    deletions: u32,
    binary: bool,
}

#[derive(Debug, Serialize)]
struct FileStatus {
    path: String,
    orig_path: Option<String>,
    staged: Option<&'static str>,
    unstaged: Option<&'static str>,
    conflicted: bool,
    staged_stat: Option<DiffStat>,
    unstaged_stat: Option<DiffStat>,
}

#[derive(Deserialize)]
struct DiffQuery {
    #[serde(default)]
    path: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    commit: Option<String>,
}

#[derive(Debug, Serialize)]
struct DiffResponse {
    path: String,
    orig_path: Option<String>,
    scope: &'static str,
    status: &'static str,
    binary: bool,
    truncated: bool,
    additions: u32,
    deletions: u32,
    hunks: Vec<Hunk>,
    note: Option<String>,
}

#[derive(Debug, Serialize)]
struct Hunk {
    header: String,
    old_start: u32,
    old_lines: u32,
    new_start: u32,
    new_lines: u32,
    lines: Vec<DiffLine>,
}

#[derive(Debug, Serialize)]
struct DiffLine {
    kind: &'static str,
    old: Option<u32>,
    new: Option<u32>,
    text: String,
}

#[derive(Deserialize)]
struct PathsRequest {
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
struct CommitRequest {
    message: String,
    #[serde(default)]
    amend: bool,
}

#[derive(Debug, Serialize)]
struct CommitResponse {
    hash: String,
    status: StatusReport,
}

#[derive(Deserialize)]
struct SwitchRequest {
    branch: String,
    #[serde(default)]
    create: bool,
}

#[derive(Deserialize)]
struct LogQuery {
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    skip: Option<u32>,
}

#[derive(Debug, Serialize)]
struct LogResponse {
    commits: Vec<LogEntry>,
    has_more: bool,
}

#[derive(Debug, Serialize)]
struct LogEntry {
    hash: String,
    short: String,
    author: String,
    email: String,
    date: i64,
    subject: String,
    refs: Vec<String>,
    parents: Vec<String>,
}

#[derive(Debug, Serialize)]
struct CommitDetail {
    commit: LogEntry,
    body: String,
    committer: String,
    committed: i64,
    files: Vec<CommitFile>,
    truncated: bool,
}

#[derive(Clone, Debug, Serialize)]
struct CommitFile {
    path: String,
    orig_path: Option<String>,
    status: &'static str,
    additions: u32,
    deletions: u32,
    binary: bool,
}

#[derive(Debug, Serialize)]
struct BranchesResponse {
    branches: Vec<BranchInfo>,
}

#[derive(Debug, Serialize)]
struct BranchInfo {
    name: String,
    current: bool,
    head: String,
    upstream: Option<String>,
    track: Option<String>,
    updated: i64,
    subject: String,
}

// ---------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------

async fn status(State(s): State<App>, Path(id): Path<u64>) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        status_report(&root)
    })
    .await
}

async fn diff(
    State(s): State<App>,
    Path(id): Path<u64>,
    Query(query): Query<DiffQuery>,
) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        diff_report(&root, query)
    })
    .await
}

async fn stage(
    State(s): State<App>,
    Path(id): Path<u64>,
    body: std::result::Result<Json<PathsRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(error) => return failure(error),
    };
    json(move || {
        let root = super::root(&s, id)?;
        stage_changes(&root, request)
    })
    .await
}

async fn unstage(
    State(s): State<App>,
    Path(id): Path<u64>,
    body: std::result::Result<Json<PathsRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(error) => return failure(error),
    };
    json(move || {
        let root = super::root(&s, id)?;
        unstage_changes(&root, request)
    })
    .await
}

async fn discard(
    State(s): State<App>,
    Path(id): Path<u64>,
    body: std::result::Result<Json<PathsRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(error) => return failure(error),
    };
    json(move || {
        let root = super::root(&s, id)?;
        discard_changes(&root, request)
    })
    .await
}

async fn commit(
    State(s): State<App>,
    Path(id): Path<u64>,
    body: std::result::Result<Json<CommitRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(error) => return failure(error),
    };
    json(move || {
        let root = super::root(&s, id)?;
        commit_changes(&root, request)
    })
    .await
}

async fn switch(
    State(s): State<App>,
    Path(id): Path<u64>,
    body: std::result::Result<Json<SwitchRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(body) {
        Ok(request) => request,
        Err(error) => return failure(error),
    };
    json(move || {
        let root = super::root(&s, id)?;
        switch_branch(&root, request)
    })
    .await
}

async fn init(State(s): State<App>, Path(id): Path<u64>) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        init_repository(&root)
    })
    .await
}

async fn branches(State(s): State<App>, Path(id): Path<u64>) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        branches_report(&root)
    })
    .await
}

async fn log(State(s): State<App>, Path(id): Path<u64>, Query(query): Query<LogQuery>) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        log_report(&root, query)
    })
    .await
}

async fn commit_detail(State(s): State<App>, Path((id, hash)): Path<(u64, String)>) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        detail_report(&root, &hash)
    })
    .await
}

fn parse_body<T>(body: std::result::Result<Json<T>, JsonRejection>) -> io::Result<T> {
    match body {
        Ok(Json(value)) => Ok(value),
        Err(rejection) => Err(invalid(rejection.body_text())),
    }
}

// ---------------------------------------------------------------------------
// Errors and path guards
// ---------------------------------------------------------------------------

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn denied(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.into())
}

/// State conflicts (nothing staged, dirty checkout, unresolved conflicts)
/// surface as `409 Conflict`.
fn conflict(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, message.into())
}

fn not_found(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, message.into())
}

/// Split a workspace-relative path into normal components, refusing absolute
/// paths, `..` and NUL bytes. Mirrors the file browser's rules.
fn parts(path: &str) -> io::Result<Vec<String>> {
    if path.is_empty() {
        return Err(invalid("Missing file path."));
    }
    if path.contains('\0') {
        return Err(invalid("Path contains a NUL byte."));
    }
    if path.starts_with('/') {
        return Err(denied(format!(
            "{path}: expected a workspace-relative path"
        )));
    }
    let mut parts = Vec::new();
    for part in FilePath::new(path).components() {
        match part {
            Component::Normal(name) => {
                let name = name
                    .to_str()
                    .ok_or_else(|| invalid(format!("{path}: path is not valid UTF-8")))?;
                parts.push(name.to_string());
            }
            Component::CurDir => (),
            Component::ParentDir => {
                return Err(denied(format!("{path}: path escapes the workspace")));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(denied(format!(
                    "{path}: expected a workspace-relative path"
                )));
            }
        }
    }
    if parts.is_empty() {
        return Err(invalid(format!("{path}: expected a file path")));
    }
    Ok(parts)
}

fn clean_rel(path: &str) -> io::Result<String> {
    Ok(parts(path)?.join("/"))
}

fn clean_paths(paths: &[String]) -> io::Result<Vec<String>> {
    if paths.is_empty() {
        return Err(invalid("Choose at least one file."));
    }
    if paths.len() > PATHS_MAX {
        return Err(invalid(format!(
            "Too many files at once (limit {PATHS_MAX})."
        )));
    }
    let mut clean: Vec<String> = Vec::new();
    for path in paths {
        let path = clean_rel(path)?;
        if !clean.contains(&path) {
            clean.push(path);
        }
    }
    Ok(clean)
}

/// Git marks untracked directories that contain another repository with a
/// trailing slash (`? nested/`); match them against their normalised path.
fn same_path(entry: &str, path: &str) -> bool {
    entry == path || entry.strip_suffix('/') == Some(path)
}

fn check_hash(raw: &str) -> io::Result<String> {
    let hash = raw.trim();
    if !(4..=64).contains(&hash.len()) || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("Expected a commit hash."));
    }
    Ok(hash.to_ascii_lowercase())
}

fn short_hash(full: &str) -> String {
    full.chars().take(7).collect()
}

// ---------------------------------------------------------------------------
// Running git
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct GitOutput {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: String,
    truncated: bool,
}

impl GitOutput {
    fn success(&self) -> bool {
        !self.truncated && self.code == Some(0)
    }
}

/// Run `git -C <root> <args>` with prompts disabled, a deadline, bounded
/// pipes and discovery confined to `root` (via `GIT_CEILING_DIRECTORIES`).
fn git(
    root: &FilePath,
    args: &[&str],
    stdout_max: usize,
    timeout: Duration,
    read_only: bool,
) -> io::Result<GitOutput> {
    run(root, args, stdout_max, timeout, read_only, root.parent())
}

fn run(
    root: &FilePath,
    args: &[&str],
    stdout_max: usize,
    timeout: Duration,
    read_only: bool,
    ceiling: Option<&FilePath>,
) -> io::Result<GitOutput> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_CEILING_DIRECTORIES",
        "GIT_EXTERNAL_DIFF",
        "GIT_OPTIONAL_LOCKS",
    ] {
        command.env_remove(name);
    }
    command
        // `--` stops option parsing but does not disable wildcard/magic pathspecs.
        // Tapping a file named `*.txt` must never stage or discard its siblings.
        .env_remove("GIT_GLOB_PATHSPECS")
        .env_remove("GIT_NOGLOB_PATHSPECS")
        .env_remove("GIT_ICASE_PATHSPECS")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", ":")
        .env("LC_ALL", "C")
        .env("LANG", "C");
    if read_only {
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
    if let Some(ceiling) = ceiling {
        command.env("GIT_CEILING_DIRECTORIES", ceiling);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(io::Error::other("Git is not installed on the server."));
        }
        Err(error) => return Err(error),
    };
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let overflow = Arc::new(AtomicBool::new(false));
    let stdout_buffer = Arc::new(Mutex::new(Vec::new()));
    let stderr_buffer = Arc::new(Mutex::new(Vec::new()));
    let (done_tx, done_rx) = std::sync::mpsc::channel::<(bool, bool)>();
    {
        let stdout_flag = Arc::clone(&overflow);
        let buffer = Arc::clone(&stdout_buffer);
        let done = done_tx.clone();
        std::thread::spawn(move || {
            let truncated = read_bounded(stdout, stdout_max, Some(&stdout_flag), &buffer);
            let _ = done.send((true, truncated));
        });
    }
    {
        let buffer = Arc::clone(&stderr_buffer);
        let done = done_tx.clone();
        std::thread::spawn(move || {
            read_bounded(stderr, STDERR_MAX, None, &buffer);
            let _ = done.send((false, false));
        });
    }
    drop(done_tx);

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        if overflow.load(Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };

    // Give the readers a short grace period to drain the pipes. A hook that
    // leaves a background process holding stdout open must not stall the
    // request: whatever arrived so far is used and flagged as truncated.
    let grace = if timed_out {
        Duration::from_millis(250)
    } else {
        deadline
            .saturating_duration_since(Instant::now())
            .clamp(Duration::from_millis(200), Duration::from_millis(500))
    };
    let wait_until = Instant::now() + grace;
    let mut stdout_finished = false;
    let mut stdout_truncated = false;
    let mut stderr_finished = false;
    while !(stdout_finished && stderr_finished) {
        let remaining = wait_until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match done_rx.recv_timeout(remaining) {
            Ok((true, truncated)) => {
                stdout_finished = true;
                stdout_truncated = truncated;
            }
            Ok((false, _)) => stderr_finished = true,
            Err(_) => break,
        }
    }
    if timed_out {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "git {} timed out after {} seconds.",
                args.first().copied().unwrap_or("command"),
                timeout.as_secs()
            ),
        ));
    }
    let stdout = stdout_buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let stderr = stderr_buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    Ok(GitOutput {
        code: status.and_then(|status| status.code()),
        stdout,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        truncated: stdout_truncated || !stdout_finished,
    })
}

/// Read a pipe up to `max` bytes into `buffer`. When `overflow` is supplied
/// the flag is set and the pipe closed as soon as more arrives, so the caller
/// can stop git.
fn read_bounded(
    mut pipe: impl Read,
    max: usize,
    overflow: Option<&AtomicBool>,
    buffer: &Mutex<Vec<u8>>,
) -> bool {
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) => return false,
            Ok(read) => {
                let mut out = buffer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let room = max.saturating_sub(out.len());
                if read > room {
                    out.extend_from_slice(&chunk[..room]);
                    if let Some(flag) = overflow {
                        flag.store(true, Ordering::Relaxed);
                    }
                    return true;
                }
                out.extend_from_slice(&chunk[..read]);
            }
            Err(_) => return false,
        }
    }
}

fn stderr_text(output: &GitOutput) -> String {
    let text = output.stderr.trim();
    let text = text
        .strip_prefix("fatal: ")
        .or_else(|| text.strip_prefix("error: "))
        .unwrap_or(text);
    let mut out: String = text.chars().take(2_000).collect();
    if text.chars().count() > 2_000 {
        out.push('…');
    }
    out
}

fn git_message(output: &GitOutput, fallback: &str) -> String {
    let detail = stderr_text(output);
    if !detail.is_empty() {
        detail
    } else if output.truncated {
        "Git produced too much output.".to_string()
    } else {
        fallback.to_string()
    }
}

// ---------------------------------------------------------------------------
// Repository discovery
// ---------------------------------------------------------------------------

struct Repo {
    root: PathBuf,
    git_dir: PathBuf,
}

enum RepoState {
    Ready(Repo),
    Missing(String),
}

fn canonical_root(root: &FilePath) -> io::Result<PathBuf> {
    let root = std::fs::canonicalize(root)?;
    if root.parent().is_none() {
        return Err(denied(
            "Refusing to use the filesystem root as a Git workspace.",
        ));
    }
    Ok(root)
}

/// The top level of a repository enclosing `root`, if any. Read-only and used
/// only to explain why a nested workspace is not handled by this module.
fn enclosing_repo(root: &FilePath) -> Option<PathBuf> {
    let output = run(
        root,
        &["rev-parse", "--show-toplevel"],
        16 * 1024,
        READ_TIMEOUT,
        true,
        None,
    )
    .ok()?;
    if !output.success() {
        return None;
    }
    let top = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if top.is_empty() {
        return None;
    }
    let top = std::fs::canonicalize(&top).unwrap_or_else(|_| PathBuf::from(top));
    (top != root).then_some(top)
}

fn parent_message(top: &FilePath) -> String {
    format!(
        "This folder is inside the Git repository at {}. Open that folder as a workspace to use Git.",
        top.display()
    )
}

fn repo_state(root: &FilePath) -> io::Result<RepoState> {
    let root = canonical_root(root)?;
    let output = git(
        &root,
        &["rev-parse", "--show-toplevel", "--absolute-git-dir"],
        16 * 1024,
        READ_TIMEOUT,
        true,
    )?;
    if output.success() {
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines();
        let toplevel = lines.next().unwrap_or("").trim();
        let git_dir = lines.next().unwrap_or("").trim();
        let top = std::fs::canonicalize(toplevel).unwrap_or_else(|_| PathBuf::from(toplevel));
        if top != root {
            return Ok(RepoState::Missing(parent_message(&top)));
        }
        if git_dir.is_empty() {
            return Err(io::Error::other("git did not report its directory."));
        }
        return Ok(RepoState::Ready(Repo {
            root,
            git_dir: PathBuf::from(git_dir),
        }));
    }
    let message = stderr_text(&output);
    if message
        .to_ascii_lowercase()
        .contains("not a git repository")
    {
        if let Some(top) = enclosing_repo(&root) {
            return Ok(RepoState::Missing(parent_message(&top)));
        }
        return Ok(RepoState::Missing(
            "This folder isn't a Git repository yet.".to_string(),
        ));
    }
    Ok(RepoState::Missing(if message.is_empty() {
        "Git couldn't open this folder.".to_string()
    } else {
        message
    }))
}

fn require_repo(root: &FilePath) -> io::Result<Repo> {
    match repo_state(root)? {
        RepoState::Ready(repo) => Ok(repo),
        RepoState::Missing(message) => Err(conflict(message)),
    }
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    GIT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

fn status_report(root: &FilePath) -> io::Result<StatusReport> {
    let repo = match repo_state(root)? {
        RepoState::Ready(repo) => repo,
        RepoState::Missing(message) => {
            return Ok(StatusReport {
                is_repo: false,
                message: Some(message),
                repo: None,
                files: Vec::new(),
                truncated: false,
            });
        }
    };
    let output = git(
        &repo.root,
        &["status", "--porcelain=v2", "-z", "--branch", "-uall"],
        STATUS_OUTPUT_MAX,
        READ_TIMEOUT,
        true,
    )?;
    if output.code != Some(0) && !output.truncated {
        return Err(invalid(git_message(&output, "git status failed")));
    }
    let bytes: &[u8] = if output.truncated {
        complete_nul(&output.stdout)
    } else {
        &output.stdout
    };
    let (mut summary, mut files, mut truncated) = parse_status(bytes);
    truncated |= output.truncated;
    summary.name = repo
        .root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repository".to_string());
    summary.operation = operation_state(&repo.git_dir).map(str::to_string);

    if files.iter().any(|file| file.staged.is_some()) {
        let stats = numstat(&repo, true);
        for file in &mut files {
            if file.staged.is_some() {
                file.staged_stat = stats.get(&file.path).copied();
            }
        }
    }
    let needs_unstaged_stats = files
        .iter()
        .any(|file| file.conflicted || matches!(file.unstaged, Some(kind) if kind != "untracked"));
    if needs_unstaged_stats {
        let stats = numstat(&repo, false);
        for file in &mut files {
            if file.conflicted || matches!(file.unstaged, Some(kind) if kind != "untracked") {
                file.unstaged_stat = stats.get(&file.path).copied();
            }
        }
    }
    for file in &files {
        if file.conflicted {
            summary.conflicted += 1;
        }
        if file.staged.is_some() {
            summary.staged += 1;
        }
        match file.unstaged {
            Some("untracked") => summary.untracked += 1,
            Some(_) if !file.conflicted => summary.unstaged += 1,
            _ => {}
        }
    }
    if !summary.unborn
        && summary.head.is_some()
        && let Ok(output) = git(
            &repo.root,
            &["log", "-1", "--no-show-signature", "--format=%s", "HEAD"],
            16 * 1024,
            READ_TIMEOUT,
            true,
        )
        && output.success()
    {
        let subject = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !subject.is_empty() {
            summary.head_subject = Some(subject);
        }
    }
    Ok(StatusReport {
        is_repo: true,
        message: None,
        repo: Some(summary),
        files,
        truncated,
    })
}

fn complete_nul(bytes: &[u8]) -> &[u8] {
    match bytes.iter().rposition(|&byte| byte == 0) {
        Some(position) => &bytes[..=position],
        None => &[],
    }
}

fn operation_state(git_dir: &FilePath) -> Option<&'static str> {
    let has = |name: &str| git_dir.join(name).exists();
    if has("rebase-merge") || has("rebase-apply") {
        Some("rebase")
    } else if has("MERGE_HEAD") {
        Some("merge")
    } else if has("CHERRY_PICK_HEAD") {
        Some("cherry-pick")
    } else if has("REVERT_HEAD") {
        Some("revert")
    } else if has("BISECT_LOG") {
        Some("bisect")
    } else {
        None
    }
}

fn change_kind(code: u8) -> Option<&'static str> {
    Some(match code {
        b'M' => "modified",
        b'T' => "typechange",
        b'A' => "added",
        b'D' => "deleted",
        b'R' => "renamed",
        b'C' => "copied",
        b'U' => "conflicted",
        _ => return None,
    })
}

fn xy_kinds(xy: &[u8]) -> (Option<&'static str>, Option<&'static str>) {
    if xy.len() < 2 {
        return (None, None);
    }
    (change_kind(xy[0]), change_kind(xy[1]))
}

fn parse_status(bytes: &[u8]) -> (RepoStatus, Vec<FileStatus>, bool) {
    let mut summary = RepoStatus::default();
    let mut files: Vec<FileStatus> = Vec::new();
    let mut truncated = false;
    let tokens: Vec<&[u8]> = bytes.split(|&byte| byte == 0).collect();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        index += 1;
        if token.is_empty() {
            continue;
        }
        if token.starts_with(b"# ") {
            let line = String::from_utf8_lossy(token);
            let rest = &line[2..];
            if let Some(value) = rest.strip_prefix("branch.oid ") {
                if value.trim() == "(initial)" {
                    summary.unborn = true;
                } else {
                    summary.head = Some(short_hash(value.trim()));
                }
            } else if let Some(value) = rest.strip_prefix("branch.head ") {
                if value.trim() == "(detached)" {
                    summary.detached = true;
                } else {
                    summary.branch = Some(value.trim().to_string());
                }
            } else if let Some(value) = rest.strip_prefix("branch.upstream ") {
                summary.upstream = Some(value.trim().to_string());
            } else if let Some(value) = rest.strip_prefix("branch.ab ") {
                for part in value.split_whitespace() {
                    if let Some(count) = part.strip_prefix('+') {
                        summary.ahead = count.parse().unwrap_or(0);
                    } else if let Some(count) = part.strip_prefix('-') {
                        summary.behind = count.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        match token[0] {
            b'1' => {
                let mut fields = token.splitn(9, |&byte| byte == b' ');
                fields.next();
                let xy = fields.next().unwrap_or_default();
                for _ in 0..6 {
                    fields.next();
                }
                let Some(path) = fields.next() else { continue };
                if files.len() >= STATUS_FILES_MAX {
                    truncated = true;
                    break;
                }
                let (staged, unstaged) = xy_kinds(xy);
                files.push(FileStatus {
                    path: String::from_utf8_lossy(path).into_owned(),
                    orig_path: None,
                    staged,
                    unstaged,
                    conflicted: false,
                    staged_stat: None,
                    unstaged_stat: None,
                });
            }
            b'2' => {
                let mut fields = token.splitn(10, |&byte| byte == b' ');
                fields.next();
                let xy = fields.next().unwrap_or_default();
                for _ in 0..7 {
                    fields.next();
                }
                let Some(path) = fields.next() else { continue };
                let orig_path = tokens
                    .get(index)
                    .map(|token| String::from_utf8_lossy(token).into_owned());
                index += 1;
                if files.len() >= STATUS_FILES_MAX {
                    truncated = true;
                    break;
                }
                let (staged, unstaged) = xy_kinds(xy);
                files.push(FileStatus {
                    path: String::from_utf8_lossy(path).into_owned(),
                    orig_path,
                    staged,
                    unstaged,
                    conflicted: false,
                    staged_stat: None,
                    unstaged_stat: None,
                });
            }
            b'u' => {
                let mut fields = token.splitn(11, |&byte| byte == b' ');
                fields.next();
                fields.next();
                for _ in 0..8 {
                    fields.next();
                }
                let Some(path) = fields.next() else { continue };
                if files.len() >= STATUS_FILES_MAX {
                    truncated = true;
                    break;
                }
                files.push(FileStatus {
                    path: String::from_utf8_lossy(path).into_owned(),
                    orig_path: None,
                    staged: None,
                    unstaged: None,
                    conflicted: true,
                    staged_stat: None,
                    unstaged_stat: None,
                });
            }
            b'?' => {
                if token.len() < 3 {
                    continue;
                }
                if files.len() >= STATUS_FILES_MAX {
                    truncated = true;
                    break;
                }
                files.push(FileStatus {
                    path: String::from_utf8_lossy(&token[2..]).into_owned(),
                    orig_path: None,
                    staged: None,
                    unstaged: Some("untracked"),
                    conflicted: false,
                    staged_stat: None,
                    unstaged_stat: None,
                });
            }
            _ => {}
        }
    }
    (summary, files, truncated)
}

fn parse_count(bytes: &[u8]) -> u32 {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(0)
}

fn parse_numstat(bytes: &[u8]) -> HashMap<String, DiffStat> {
    let mut map = HashMap::new();
    let tokens: Vec<&[u8]> = bytes.split(|&byte| byte == 0).collect();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        index += 1;
        if token.is_empty() {
            continue;
        }
        let mut fields = token.splitn(3, |&byte| byte == b'\t');
        let added = fields.next().unwrap_or_default();
        let deleted = fields.next().unwrap_or_default();
        let path = fields.next().unwrap_or_default();
        let stat = DiffStat {
            additions: parse_count(added),
            deletions: parse_count(deleted),
            binary: added == b"-" && deleted == b"-",
        };
        let key = if path.is_empty() {
            // Rename or copy: the next two tokens are the old and new path.
            let new = tokens.get(index + 1);
            index += 2;
            match new {
                Some(new) => String::from_utf8_lossy(new).into_owned(),
                None => continue,
            }
        } else {
            String::from_utf8_lossy(path).into_owned()
        };
        map.insert(key, stat);
    }
    map
}

fn numstat(repo: &Repo, cached: bool) -> HashMap<String, DiffStat> {
    let mut args = vec!["diff"];
    if cached {
        args.push("--cached");
    }
    args.extend([
        "--numstat",
        "-z",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--find-renames",
    ]);
    match git(&repo.root, &args, NUMSTAT_OUTPUT_MAX, READ_TIMEOUT, true) {
        Ok(output) if output.success() => parse_numstat(&output.stdout),
        Ok(output) if output.truncated => parse_numstat(complete_nul(&output.stdout)),
        _ => HashMap::new(),
    }
}

// ---------------------------------------------------------------------------
// Diffs
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffScope {
    Staged,
    Unstaged,
    Untracked,
    Commit,
}

impl DiffScope {
    fn parse(raw: &str) -> io::Result<Self> {
        match raw {
            "staged" => Ok(Self::Staged),
            "unstaged" => Ok(Self::Unstaged),
            "untracked" => Ok(Self::Untracked),
            "commit" => Ok(Self::Commit),
            _ => Err(invalid(
                "Expected a diff scope of staged, unstaged, untracked or commit.",
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Unstaged => "unstaged",
            Self::Untracked => "untracked",
            Self::Commit => "commit",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Unstaged => "unstaged",
            Self::Untracked => "untracked",
            Self::Commit => "committed",
        }
    }

    fn matches(self, file: &FileStatus) -> bool {
        match self {
            Self::Staged => file.staged.is_some(),
            Self::Unstaged => file.unstaged.is_some() || file.conflicted,
            Self::Untracked => file.unstaged == Some("untracked"),
            Self::Commit => false,
        }
    }
}

fn diff_report(root: &FilePath, query: DiffQuery) -> io::Result<DiffResponse> {
    let scope = DiffScope::parse(&query.scope)?;
    let path = clean_rel(&query.path)?;
    let repo = require_repo(root)?;
    if scope == DiffScope::Commit {
        let hash = query
            .commit
            .as_deref()
            .ok_or_else(|| invalid("Missing commit hash."))?;
        let sha = resolve_commit(&repo, &check_hash(hash)?)?;
        let (files, _) = commit_files(&repo, &sha)?;
        let file = files.iter().find(|file| file.path == path).ok_or_else(|| {
            invalid(format!(
                "{path} is not changed in commit {}.",
                short_hash(&sha)
            ))
        })?;
        let args = show_diff_args(&sha, file.orig_path.as_deref(), &path);
        let output = run_diff(&repo, &args)?;
        return Ok(parse_diff(
            &output,
            &path,
            file.orig_path.clone(),
            file.status,
            scope.as_str(),
        ));
    }
    let report = status_report(&repo.root)?;
    if !report.is_repo {
        return Err(conflict(report.message.unwrap_or_else(|| {
            "This folder isn't a Git repository yet.".to_string()
        })));
    }
    let entry = report
        .files
        .iter()
        .find(|file| same_path(&file.path, &path) && scope.matches(file))
        .ok_or_else(|| invalid(format!("{path} has no {} changes.", scope.label())))?;
    match scope {
        DiffScope::Staged => {
            let kind = entry.staged.unwrap_or("modified");
            let args = diff_args(true, entry.orig_path.as_deref(), &path);
            let output = run_diff(&repo, &args)?;
            Ok(parse_diff(
                &output,
                &path,
                entry.orig_path.clone(),
                kind,
                scope.as_str(),
            ))
        }
        DiffScope::Unstaged if entry.conflicted => {
            let args = [
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                path.as_str(),
            ];
            let output = run_diff(&repo, &args)?;
            Ok(parse_diff(
                &output,
                &path,
                None,
                "conflicted",
                scope.as_str(),
            ))
        }
        DiffScope::Unstaged => {
            let kind = entry.unstaged.unwrap_or("modified");
            if kind == "untracked" {
                return untracked_diff(&repo.root, &path, scope.as_str());
            }
            let args = diff_args(false, entry.orig_path.as_deref(), &path);
            let output = run_diff(&repo, &args)?;
            Ok(parse_diff(
                &output,
                &path,
                entry.orig_path.clone(),
                kind,
                scope.as_str(),
            ))
        }
        DiffScope::Untracked => {
            if entry.unstaged != Some("untracked") {
                return Err(invalid(format!("{path} is not an untracked file.")));
            }
            untracked_diff(&repo.root, &path, scope.as_str())
        }
        DiffScope::Commit => unreachable!("handled above"),
    }
}

fn diff_args<'a>(cached: bool, orig: Option<&'a str>, path: &'a str) -> Vec<&'a str> {
    let mut args = vec!["diff"];
    if cached {
        args.push("--cached");
    }
    args.extend([
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--find-renames",
        "--",
    ]);
    if let Some(orig) = orig {
        args.push(orig);
    }
    args.push(path);
    args
}

fn show_diff_args<'a>(sha: &'a str, orig: Option<&'a str>, path: &'a str) -> Vec<&'a str> {
    let mut args = vec![
        "show",
        "--first-parent",
        "--format=",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--patch",
        "--find-renames",
        "--no-show-signature",
        sha,
        "--",
    ];
    if let Some(orig) = orig {
        args.push(orig);
    }
    args.push(path);
    args
}

fn run_diff(repo: &Repo, args: &[&str]) -> io::Result<GitOutput> {
    let output = git(&repo.root, args, DIFF_OUTPUT_MAX, READ_TIMEOUT, true)?;
    if !output.success() && !output.truncated {
        return Err(invalid(git_message(&output, "git diff failed")));
    }
    Ok(output)
}

fn untracked_diff(root: &FilePath, path: &str, scope: &'static str) -> io::Result<DiffResponse> {
    let full = root.join(path);
    let meta = std::fs::symlink_metadata(&full).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => not_found(format!("{path}: not found")),
        _ => error,
    })?;
    if meta.file_type().is_symlink() {
        return Err(denied(format!("{path}: links are not opened")));
    }
    if !meta.file_type().is_file() {
        return Err(denied(format!("{path}: only regular files are shown")));
    }
    if meta.nlink() > 1 {
        return Err(denied(format!("{path}: hard links are not opened")));
    }
    let real = std::fs::canonicalize(&full)?;
    if !real.starts_with(root) {
        return Err(denied(format!("{path}: path escapes the workspace")));
    }
    let mut file = std::fs::File::open(&real)?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(UNTRACKED_READ_MAX + 1)
        .read_to_end(&mut bytes)?;
    let mut truncated = false;
    if bytes.len() as u64 > UNTRACKED_READ_MAX {
        bytes.truncate(UNTRACKED_READ_MAX as usize);
        truncated = true;
    }
    if bytes.contains(&0) {
        return Ok(DiffResponse {
            path: path.to_string(),
            orig_path: None,
            scope,
            status: "untracked",
            binary: true,
            truncated,
            additions: 0,
            deletions: 0,
            hunks: Vec::new(),
            note: Some("Binary file — no text diff.".to_string()),
        });
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect()
    };
    if text.ends_with('\n') {
        lines.pop();
    }
    if truncated && !text.ends_with('\n') {
        lines.pop();
    }
    if lines.len() > DIFF_LINES_MAX {
        lines.truncate(DIFF_LINES_MAX);
        truncated = true;
    }
    let note = if truncated {
        Some("Diff truncated to keep the response small.".to_string())
    } else if lines.is_empty() {
        Some("Empty file.".to_string())
    } else {
        None
    };
    if lines.is_empty() {
        return Ok(DiffResponse {
            path: path.to_string(),
            orig_path: None,
            scope,
            status: "untracked",
            binary: false,
            truncated,
            additions: 0,
            deletions: 0,
            hunks: Vec::new(),
            note,
        });
    }
    let count = lines.len() as u32;
    let diff_lines = lines
        .into_iter()
        .enumerate()
        .map(|(index, line)| DiffLine {
            kind: "add",
            old: None,
            new: Some(index as u32 + 1),
            text: line.to_string(),
        })
        .collect();
    Ok(DiffResponse {
        path: path.to_string(),
        orig_path: None,
        scope,
        status: "untracked",
        binary: false,
        truncated,
        additions: count,
        deletions: 0,
        hunks: vec![Hunk {
            header: format!("@@ -0,0 +1,{count} @@"),
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: count,
            lines: diff_lines,
        }],
        note,
    })
}

fn parse_range(text: &str) -> (u32, u32) {
    let mut parts = text.splitn(2, ',');
    let start = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let count = parts.next().and_then(|part| part.parse().ok()).unwrap_or(1);
    (start, count)
}

fn parse_hunk_header(line: &str, combined: bool) -> (u32, u32, u32, u32) {
    let body = if combined {
        line.trim_start_matches("@@@").trim_start()
    } else {
        line.trim_start_matches("@@").trim_start()
    };
    let mut old_start = 0;
    let mut old_lines = 0;
    let mut new_start = 0;
    let mut new_lines = 0;
    let mut first_old = true;
    for token in body.split_whitespace() {
        if token.starts_with("@@") {
            break;
        }
        if let Some(rest) = token.strip_prefix('-') {
            let (start, count) = parse_range(rest);
            if first_old {
                old_start = start;
                old_lines = count;
                first_old = false;
            }
        } else if let Some(rest) = token.strip_prefix('+') {
            let (start, count) = parse_range(rest);
            new_start = start;
            new_lines = count;
        }
    }
    (old_start, old_lines, new_start, new_lines)
}

fn parse_diff(
    output: &GitOutput,
    path: &str,
    orig_path: Option<String>,
    status: &'static str,
    scope: &'static str,
) -> DiffResponse {
    let mut truncated = output.truncated || output.stdout.len() > DIFF_BYTES_MAX;
    let bytes = &output.stdout[..output.stdout.len().min(DIFF_BYTES_MAX)];
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    if truncated && !text.ends_with('\n') {
        // The byte cap cut a line in half; drop the partial tail.
        lines.pop();
    }
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut current: Option<Hunk> = None;
    let mut binary = false;
    let mut additions: u32 = 0;
    let mut deletions: u32 = 0;
    let mut parsed_lines = 0usize;
    let mut combined = false;
    let mut old_line = 0u32;
    let mut new_line = 0u32;
    for line in lines {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            binary = true;
            continue;
        }
        if line.starts_with("@@ ") || line.starts_with("@@@ ") {
            if let Some(hunk) = current.take() {
                hunks.push(hunk);
            }
            if parsed_lines >= DIFF_LINES_MAX {
                truncated = true;
                break;
            }
            combined = line.starts_with("@@@ ");
            let (old_start, old_lines, new_start, new_lines) = parse_hunk_header(line, combined);
            old_line = old_start;
            new_line = new_start;
            current = Some(Hunk {
                header: line.to_string(),
                old_start,
                old_lines,
                new_start,
                new_lines,
                lines: Vec::new(),
            });
            continue;
        }
        let Some(hunk) = current.as_mut() else {
            continue;
        };
        if parsed_lines >= DIFF_LINES_MAX {
            truncated = true;
            break;
        }
        if line.starts_with('\\') {
            hunk.lines.push(DiffLine {
                kind: "meta",
                old: None,
                new: None,
                text: line.to_string(),
            });
            continue;
        }
        let (kind, body) = if combined {
            let prefix_len = 2.min(line.len());
            let prefix = &line[..prefix_len];
            let kind = if prefix.contains('+') {
                "add"
            } else if prefix.contains('-') {
                "delete"
            } else {
                "context"
            };
            (kind, &line[prefix_len..])
        } else {
            match line.as_bytes().first() {
                Some(b'+') => ("add", &line[1..]),
                Some(b'-') => ("delete", &line[1..]),
                Some(b' ') => ("context", &line[1..]),
                None => ("context", ""),
                _ => ("meta", line),
            }
        };
        let (old, new) = match kind {
            "add" => {
                let new = Some(new_line);
                new_line = new_line.saturating_add(1);
                (None, new)
            }
            "delete" => {
                let old = Some(old_line);
                old_line = old_line.saturating_add(1);
                (old, None)
            }
            "context" => {
                let old = Some(old_line);
                let new = Some(new_line);
                old_line = old_line.saturating_add(1);
                new_line = new_line.saturating_add(1);
                (old, new)
            }
            _ => (None, None),
        };
        match kind {
            "add" => additions = additions.saturating_add(1),
            "delete" => deletions = deletions.saturating_add(1),
            _ => {}
        }
        hunk.lines.push(DiffLine {
            kind,
            old,
            new,
            text: body.to_string(),
        });
        parsed_lines += 1;
    }
    if let Some(hunk) = current.take() {
        hunks.push(hunk);
    }
    let note = if binary {
        Some("Binary file — no text diff.".to_string())
    } else if truncated {
        Some("Diff truncated to keep the response small.".to_string())
    } else if hunks.is_empty() {
        Some(
            match status {
                "added" | "untracked" => "Empty file.",
                "renamed" | "copied" => "Renamed without content changes.",
                "deleted" => "Deleted file.",
                _ => "No textual changes.",
            }
            .to_string(),
        )
    } else {
        None
    };
    DiffResponse {
        path: path.to_string(),
        orig_path,
        scope,
        status,
        binary,
        truncated,
        additions,
        deletions,
        hunks,
        note,
    }
}

// ---------------------------------------------------------------------------
// Commits, history and branches
// ---------------------------------------------------------------------------

fn resolve_commit(repo: &Repo, hash: &str) -> io::Result<String> {
    let spec = format!("{hash}^{{commit}}");
    let output = git(
        &repo.root,
        &["rev-parse", "--verify", "--quiet", &spec],
        1024,
        READ_TIMEOUT,
        true,
    )?;
    if !output.success() {
        return Err(not_found(format!("Commit {hash} was not found.")));
    }
    let full = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if full.is_empty() {
        return Err(not_found(format!("Commit {hash} was not found.")));
    }
    Ok(full)
}

fn commit_kind(letter: u8) -> &'static str {
    match letter {
        b'A' => "added",
        b'D' => "deleted",
        b'R' => "renamed",
        b'C' => "copied",
        b'T' => "typechange",
        _ => "modified",
    }
}

/// Files changed by a commit, diffed against its first parent (the commit
/// itself for a root commit) so merge commits show what the merge brought in.
fn commit_files(repo: &Repo, sha: &str) -> io::Result<(Vec<CommitFile>, bool)> {
    let name_status = git(
        &repo.root,
        &[
            "show",
            "--first-parent",
            "--name-status",
            "-z",
            "--format=",
            "--find-renames",
            "--no-show-signature",
            sha,
        ],
        1024 * 1024,
        READ_TIMEOUT,
        true,
    )?;
    if !name_status.success() && !name_status.truncated {
        return Err(invalid(git_message(&name_status, "git show failed")));
    }
    let bytes: &[u8] = if name_status.truncated {
        complete_nul(&name_status.stdout)
    } else {
        &name_status.stdout
    };
    let tokens: Vec<&[u8]> = bytes.split(|&byte| byte == 0).collect();
    let mut files: Vec<CommitFile> = Vec::new();
    let mut truncated = name_status.truncated;
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        index += 1;
        if token.is_empty() {
            continue;
        }
        let kind = commit_kind(token[0]);
        let (path, orig_path) = if token[0] == b'R' || token[0] == b'C' {
            let old = tokens.get(index);
            let new = tokens.get(index + 1);
            index += 2;
            match (old, new) {
                (Some(old), Some(new)) => (
                    String::from_utf8_lossy(new).into_owned(),
                    Some(String::from_utf8_lossy(old).into_owned()),
                ),
                _ => continue,
            }
        } else {
            let Some(path) = tokens.get(index) else {
                continue;
            };
            index += 1;
            (String::from_utf8_lossy(path).into_owned(), None)
        };
        if files.len() >= COMMIT_FILES_MAX {
            truncated = true;
            break;
        }
        files.push(CommitFile {
            path,
            orig_path,
            status: kind,
            additions: 0,
            deletions: 0,
            binary: false,
        });
    }
    let numstat_output = git(
        &repo.root,
        &[
            "show",
            "--first-parent",
            "--numstat",
            "-z",
            "--format=",
            "--find-renames",
            "--no-show-signature",
            sha,
        ],
        NUMSTAT_OUTPUT_MAX,
        READ_TIMEOUT,
        true,
    )?;
    if numstat_output.success() || numstat_output.truncated {
        let bytes: &[u8] = if numstat_output.truncated {
            complete_nul(&numstat_output.stdout)
        } else {
            &numstat_output.stdout
        };
        let stats = parse_numstat(bytes);
        for file in &mut files {
            if let Some(stat) = stats.get(&file.path) {
                file.additions = stat.additions;
                file.deletions = stat.deletions;
                file.binary = stat.binary;
            }
        }
        truncated |= numstat_output.truncated;
    }
    Ok((files, truncated))
}

fn parse_parents(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

fn parse_refs(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_date(text: &str) -> i64 {
    text.trim().parse().unwrap_or(0)
}

fn detail_report(root: &FilePath, hash: &str) -> io::Result<CommitDetail> {
    let repo = require_repo(root)?;
    let sha = resolve_commit(&repo, &check_hash(hash)?)?;
    let format = "%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%P%x1f%D%x1f%s%x1f%b";
    let output = git(
        &repo.root,
        &[
            "show",
            "-s",
            "--no-show-signature",
            &format!("--format={format}"),
            &sha,
        ],
        256 * 1024,
        READ_TIMEOUT,
        true,
    )?;
    if !output.success() {
        return Err(invalid(git_message(&output, "git show failed")));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<&str> = text.splitn(11, '\u{1f}').collect();
    if fields.len() < 11 {
        return Err(io::Error::other("Unexpected git show output."));
    }
    let (files, truncated) = commit_files(&repo, &sha)?;
    Ok(CommitDetail {
        commit: LogEntry {
            hash: fields[0].trim().to_string(),
            short: fields[1].trim().to_string(),
            author: fields[2].to_string(),
            email: fields[3].to_string(),
            date: parse_date(fields[4]),
            subject: fields[9].trim_end().to_string(),
            refs: parse_refs(fields[8]),
            parents: parse_parents(fields[7]),
        },
        body: fields[10].trim_end().to_string(),
        committer: fields[5].to_string(),
        committed: parse_date(fields[6]),
        files,
        truncated,
    })
}

fn log_report(root: &FilePath, query: LogQuery) -> io::Result<LogResponse> {
    let repo = require_repo(root)?;
    let limit = query.limit.unwrap_or(LOG_DEFAULT).clamp(1, LOG_MAX);
    let skip = query.skip.unwrap_or(0).min(LOG_SKIP_MAX);
    let head = git(
        &repo.root,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        1024,
        READ_TIMEOUT,
        true,
    )?;
    if !head.success() {
        return Ok(LogResponse {
            commits: Vec::new(),
            has_more: false,
        });
    }
    let max_count = format!("--max-count={}", limit + 1);
    let skip_arg = format!("--skip={skip}");
    let format = "--format=%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%P%x1f%D%x1f%s";
    let output = git(
        &repo.root,
        &[
            "log",
            "-z",
            "--no-show-signature",
            "--no-color",
            &max_count,
            &skip_arg,
            format,
            "HEAD",
        ],
        LOG_OUTPUT_MAX,
        READ_TIMEOUT,
        true,
    )?;
    if !output.success() && !output.truncated {
        return Err(invalid(git_message(&output, "git log failed")));
    }
    let bytes: &[u8] = if output.truncated {
        complete_nul(&output.stdout)
    } else {
        &output.stdout
    };
    let mut commits: Vec<LogEntry> = Vec::new();
    for record in bytes.split(|&byte| byte == 0) {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        let fields: Vec<&str> = text.splitn(8, '\u{1f}').collect();
        if fields.len() < 8 {
            continue;
        }
        commits.push(LogEntry {
            hash: fields[0].trim().to_string(),
            short: fields[1].trim().to_string(),
            author: fields[2].to_string(),
            email: fields[3].to_string(),
            date: parse_date(fields[4]),
            parents: parse_parents(fields[5]),
            refs: parse_refs(fields[6]),
            subject: fields[7].trim_end().to_string(),
        });
    }
    let mut has_more = false;
    if commits.len() > limit as usize {
        commits.truncate(limit as usize);
        has_more = true;
    }
    Ok(LogResponse { commits, has_more })
}

fn branches_report(root: &FilePath) -> io::Result<BranchesResponse> {
    let repo = require_repo(root)?;
    let format = "--format=%(HEAD)%00%(refname:short)%00%(objectname:short)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(committerdate:unix)%00%(contents:subject)";
    let output = git(
        &repo.root,
        &["for-each-ref", format, "refs/heads"],
        BRANCHES_OUTPUT_MAX,
        READ_TIMEOUT,
        true,
    )?;
    if !output.success() && !output.truncated {
        return Err(invalid(git_message(&output, "git for-each-ref failed")));
    }
    let bytes: &[u8] = if output.truncated {
        match output.stdout.iter().rposition(|&byte| byte == b'\n') {
            Some(position) => &output.stdout[..=position],
            None => &[],
        }
    } else {
        &output.stdout
    };
    let mut branches: Vec<BranchInfo> = Vec::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&[u8]> = line.split(|&byte| byte == 0).collect();
        if fields.len() < 7 {
            continue;
        }
        let text = |index: usize| String::from_utf8_lossy(fields[index]).into_owned();
        let upstream = text(3);
        let track = text(4);
        branches.push(BranchInfo {
            current: fields[0] == b"*",
            name: text(1),
            head: text(2),
            upstream: (!upstream.is_empty()).then_some(upstream),
            track: (!track.is_empty()).then_some(track),
            updated: parse_date(&text(5)),
            subject: text(6).trim_end().to_string(),
        });
    }
    branches.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then_with(|| b.updated.cmp(&a.updated))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(BranchesResponse { branches })
}

// ---------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------

fn find_stageable<'a>(report: &'a StatusReport, path: &str) -> io::Result<&'a FileStatus> {
    let entry = report
        .files
        .iter()
        .find(|file| same_path(&file.path, path) && (file.unstaged.is_some() || file.conflicted))
        .ok_or_else(|| invalid(format!("{path} has no changes to stage.")))?;
    Ok(entry)
}

fn stage_changes(root: &FilePath, request: PathsRequest) -> io::Result<StatusReport> {
    let _guard = lock();
    let repo = require_repo(root)?;
    let args: Vec<String> = if request.all {
        if !request.paths.is_empty() {
            return Err(invalid("Choose paths or all, not both."));
        }
        vec!["add".into(), "-A".into(), "--".into(), ".".into()]
    } else {
        let paths = clean_paths(&request.paths)?;
        let report = status_report(&repo.root)?;
        if !report.is_repo {
            return Err(conflict(report.message.unwrap_or_else(|| {
                "This folder isn't a Git repository yet.".to_string()
            })));
        }
        for path in &paths {
            find_stageable(&report, path)?;
        }
        let mut args = vec!["add".to_string(), "--".to_string()];
        args.extend(paths);
        args
    };
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = git(&repo.root, &refs, 256 * 1024, WRITE_TIMEOUT, false)?;
    if !output.success() {
        return Err(conflict(git_message(&output, "git add failed")));
    }
    status_report(&repo.root)
}

fn unstage_changes(root: &FilePath, request: PathsRequest) -> io::Result<StatusReport> {
    let _guard = lock();
    let repo = require_repo(root)?;
    let specs: Vec<String> = if request.all {
        if !request.paths.is_empty() {
            return Err(invalid("Choose paths or all, not both."));
        }
        vec![".".into()]
    } else {
        let paths = clean_paths(&request.paths)?;
        let report = status_report(&repo.root)?;
        if !report.is_repo {
            return Err(conflict(report.message.unwrap_or_else(|| {
                "This folder isn't a Git repository yet.".to_string()
            })));
        }
        let mut specs: Vec<String> = Vec::new();
        for path in &paths {
            let entry = report
                .files
                .iter()
                .find(|file| {
                    same_path(&file.path, path) && (file.staged.is_some() || file.conflicted)
                })
                .ok_or_else(|| invalid(format!("{path} has no staged changes.")))?;
            if let Some(orig) = &entry.orig_path
                && !specs.contains(orig)
            {
                specs.push(orig.clone());
            }
            if !specs.contains(path) {
                specs.push(path.clone());
            }
        }
        specs
    };
    let mut args = vec!["reset", "-q", "HEAD", "--"];
    args.extend(specs.iter().map(String::as_str));
    let output = git(&repo.root, &args, 256 * 1024, WRITE_TIMEOUT, false)?;
    if !output.success() {
        return Err(conflict(git_message(&output, "git reset failed")));
    }
    status_report(&repo.root)
}

fn discard_changes(root: &FilePath, request: PathsRequest) -> io::Result<StatusReport> {
    let _guard = lock();
    let repo = require_repo(root)?;
    if request.all {
        return Err(invalid("Choose the files to discard."));
    }
    let paths = clean_paths(&request.paths)?;
    let report = status_report(&repo.root)?;
    if !report.is_repo {
        return Err(conflict(report.message.unwrap_or_else(|| {
            "This folder isn't a Git repository yet.".to_string()
        })));
    }
    let mut tracked: Vec<String> = Vec::new();
    let mut untracked: Vec<String> = Vec::new();
    for path in &paths {
        let entry = report
            .files
            .iter()
            .find(|file| {
                same_path(&file.path, path) && (file.unstaged.is_some() || file.conflicted)
            })
            .ok_or_else(|| invalid(format!("{path} has no changes to discard.")))?;
        if entry.conflicted {
            return Err(conflict(format!(
                "{path} has unresolved conflicts. Resolve it in the editor, then stage it."
            )));
        }
        if entry.path.ends_with('/') {
            return Err(conflict(format!(
                "{path} is a folder with its own Git repository. Remove it outside the app if you no longer need it."
            )));
        }
        match entry.unstaged {
            Some("untracked") => untracked.push(path.clone()),
            Some(_) => tracked.push(path.clone()),
            None => return Err(invalid(format!("{path} has no changes to discard."))),
        }
    }
    if !tracked.is_empty() {
        let mut args = vec!["restore", "--worktree", "--"];
        args.extend(tracked.iter().map(String::as_str));
        let output = git(&repo.root, &args, 256 * 1024, WRITE_TIMEOUT, false)?;
        if !output.success() {
            return Err(conflict(git_message(&output, "git restore failed")));
        }
    }
    if !untracked.is_empty() {
        let mut args = vec!["clean", "-f", "-q", "--"];
        args.extend(untracked.iter().map(String::as_str));
        let output = git(&repo.root, &args, 256 * 1024, WRITE_TIMEOUT, false)?;
        if !output.success() {
            return Err(conflict(git_message(&output, "git clean failed")));
        }
    }
    status_report(&repo.root)
}

fn validate_message(raw: &str) -> io::Result<String> {
    if raw.contains('\0') {
        return Err(invalid("Commit message contains a NUL byte."));
    }
    if raw.trim().is_empty() {
        return Err(invalid("Write a commit message first."));
    }
    if raw.len() > MESSAGE_MAX {
        return Err(invalid(format!(
            "Commit message is too long (limit {} KiB).",
            MESSAGE_MAX / 1024
        )));
    }
    Ok(raw.to_string())
}

fn commit_changes(root: &FilePath, request: CommitRequest) -> io::Result<CommitResponse> {
    let _guard = lock();
    let repo = require_repo(root)?;
    let message = validate_message(&request.message)?;
    let head = git(
        &repo.root,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        1024,
        READ_TIMEOUT,
        true,
    )?;
    let has_head = head.success();
    if request.amend && !has_head {
        return Err(conflict("There's no commit to amend yet."));
    }
    if !request.amend {
        let staged = git(
            &repo.root,
            &["diff", "--cached", "--quiet"],
            1024,
            READ_TIMEOUT,
            true,
        )?;
        if staged.success() {
            return Err(conflict(
                "Nothing staged to commit. Stage some changes first.",
            ));
        }
        if staged.code != Some(1) {
            return Err(conflict(git_message(
                &staged,
                "Couldn't check staged changes.",
            )));
        }
    }
    let message_arg = format!("--message={message}");
    let mut args: Vec<&str> = vec!["commit"];
    if request.amend {
        args.push("--amend");
    }
    args.push(&message_arg);
    let output = git(&repo.root, &args, 512 * 1024, WRITE_TIMEOUT, false)?;
    if !output.success() {
        return Err(conflict(git_message(&output, "git commit failed")));
    }
    let hash = git(
        &repo.root,
        &["rev-parse", "--short", "HEAD"],
        1024,
        READ_TIMEOUT,
        true,
    )
    .ok()
    .filter(GitOutput::success)
    .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
    .unwrap_or_default();
    let status = status_report(&repo.root)?;
    Ok(CommitResponse { hash, status })
}

fn validate_branch_name(repo: &Repo, raw: &str) -> io::Result<String> {
    let name = raw.trim();
    let bad = || invalid(format!("“{name}” isn't a valid branch name."));
    if name.is_empty() {
        return Err(invalid("Enter a branch name."));
    }
    if name.len() > 200 {
        return Err(invalid("Branch name is too long."));
    }
    if name.starts_with('-')
        || name == "HEAD"
        || name == "@"
        || name.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(bad());
    }
    let output = git(
        &repo.root,
        &["check-ref-format", "--branch", name],
        4096,
        READ_TIMEOUT,
        true,
    )?;
    if !output.success() {
        return Err(bad());
    }
    let resolved = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if resolved != name {
        // Refuses shorthand such as `@{-1}` that names a different branch.
        return Err(bad());
    }
    Ok(name.to_string())
}

fn switch_branch(root: &FilePath, request: SwitchRequest) -> io::Result<StatusReport> {
    let _guard = lock();
    let repo = require_repo(root)?;
    let name = validate_branch_name(&repo, &request.branch)?;
    if request.create {
        let output = git(
            &repo.root,
            &["switch", "--no-guess", "-c", &name],
            256 * 1024,
            WRITE_TIMEOUT,
            false,
        )?;
        if !output.success() {
            return Err(conflict(git_message(
                &output,
                "Couldn't create the branch.",
            )));
        }
    } else {
        let reference = format!("refs/heads/{name}");
        let exists = git(
            &repo.root,
            &["show-ref", "--verify", "--quiet", &reference],
            1024,
            READ_TIMEOUT,
            true,
        )?;
        if !exists.success() {
            return Err(conflict(format!("Branch {name} doesn't exist.")));
        }
        let output = git(
            &repo.root,
            &["switch", "--no-guess", &name],
            256 * 1024,
            WRITE_TIMEOUT,
            false,
        )?;
        if !output.success() {
            return Err(conflict(git_message(&output, "Couldn't switch branches.")));
        }
    }
    status_report(&repo.root)
}

fn init_repository(root: &FilePath) -> io::Result<StatusReport> {
    let _guard = lock();
    let root = canonical_root(root)?;
    if let RepoState::Ready(_) = repo_state(&root)? {
        return Err(conflict("This folder is already a Git repository."));
    }
    let output = git(&root, &["init", "-q"], 256 * 1024, WRITE_TIMEOUT, false)?;
    if !output.success() {
        return Err(conflict(git_message(&output, "git init failed")));
    }
    status_report(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let no_hooks = dir.path().join("no-hooks");
        std::fs::create_dir(&no_hooks).unwrap();
        git_ok(&root, &["init", "-q", "-b", "main"]);
        git_ok(&root, &["config", "user.name", "Tester"]);
        git_ok(&root, &["config", "user.email", "tester@example.com"]);
        git_ok(&root, &["config", "commit.gpgsign", "false"]);
        git_ok(&root, &["config", "core.autocrlf", "false"]);
        git_ok(
            &root,
            &["config", "core.hooksPath", no_hooks.to_str().unwrap()],
        );
        Fixture { _dir: dir, root }
    }

    fn git_ok(root: &FilePath, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "tester@example.com")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "tester@example.com")
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write(root: &FilePath, path: &str, text: &str) {
        let full = root.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(full, text).unwrap();
    }

    fn commit_all(fx: &Fixture, message: &str) {
        git_ok(&fx.root, &["add", "-A"]);
        git_ok(&fx.root, &["commit", "-q", "-m", message]);
    }

    fn file<'a>(report: &'a StatusReport, path: &str) -> &'a FileStatus {
        report
            .files
            .iter()
            .find(|file| file.path == path)
            .unwrap_or_else(|| panic!("{path} missing from {:?}", report.files))
    }

    fn diff_query(path: &str, scope: &str) -> DiffQuery {
        DiffQuery {
            path: path.to_string(),
            scope: scope.to_string(),
            commit: None,
        }
    }

    fn path_list(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| path.to_string()).collect()
    }

    #[test]
    fn status_reports_branch_files_and_stats() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\ntwo\nthree\n");
        write(&fx.root, "b.txt", "keep\n");
        write(&fx.root, "sub/c.txt", "nested\n");
        commit_all(&fx, "initial commit");

        // Unstaged edit.
        write(&fx.root, "a.txt", "one\nTWO\nthree\nfour\n");
        // Staged addition.
        write(&fx.root, "new.txt", "brand new\n");
        git_ok(&fx.root, &["add", "new.txt"]);
        // Staged and then edited again.
        write(&fx.root, "b.txt", "staged\n");
        git_ok(&fx.root, &["add", "b.txt"]);
        write(&fx.root, "b.txt", "staged\nmore\n");
        // Untracked file.
        write(&fx.root, "u.txt", "untracked\n");

        let report = status_report(&fx.root).unwrap();
        assert!(report.is_repo);
        assert!(report.message.is_none());
        assert!(!report.truncated);
        let repo = report.repo.as_ref().unwrap();
        assert_eq!(repo.name, "repo");
        assert_eq!(repo.branch.as_deref(), Some("main"));
        assert_eq!(repo.head.as_ref().map(String::len), Some(7));
        assert_eq!(repo.head_subject.as_deref(), Some("initial commit"));
        assert!(!repo.unborn);
        assert!(!repo.detached);
        assert_eq!(repo.staged, 2);
        assert_eq!(repo.unstaged, 2);
        assert_eq!(repo.untracked, 1);
        assert_eq!(repo.conflicted, 0);
        assert!(repo.operation.is_none());

        let a = file(&report, "a.txt");
        assert_eq!(a.staged, None);
        assert_eq!(a.unstaged, Some("modified"));
        assert_eq!(
            a.unstaged_stat,
            Some(DiffStat {
                additions: 2,
                deletions: 1,
                binary: false
            })
        );
        assert_eq!(a.staged_stat, None);

        let b = file(&report, "b.txt");
        assert_eq!(b.staged, Some("modified"));
        assert_eq!(b.unstaged, Some("modified"));
        assert_eq!(b.staged_stat.unwrap().additions, 1);
        assert_eq!(b.staged_stat.unwrap().deletions, 1);
        assert_eq!(b.unstaged_stat.unwrap().additions, 1);
        assert_eq!(b.unstaged_stat.unwrap().deletions, 0);

        let new = file(&report, "new.txt");
        assert_eq!(new.staged, Some("added"));
        assert_eq!(new.unstaged, None);
        assert_eq!(new.staged_stat.unwrap().additions, 1);

        let u = file(&report, "u.txt");
        assert_eq!(u.staged, None);
        assert_eq!(u.unstaged, Some("untracked"));
        assert_eq!(u.unstaged_stat, None);

        // Staged deletion.
        git_ok(&fx.root, &["rm", "-q", "sub/c.txt"]);
        let report = status_report(&fx.root).unwrap();
        let c = file(&report, "sub/c.txt");
        assert_eq!(c.staged, Some("deleted"));
        assert_eq!(c.staged_stat.unwrap().deletions, 1);

        // Unborn repository.
        let empty = fixture();
        write(&empty.root, "first.txt", "hello\n");
        let report = status_report(&empty.root).unwrap();
        let repo = report.repo.as_ref().unwrap();
        assert!(repo.unborn);
        assert_eq_branch(repo);
        assert!(repo.head.is_none());
        assert!(repo.head_subject.is_none());
        assert_eq!(repo.staged, 0);

        // A directory without a repository.
        let plain = tempfile::tempdir().unwrap();
        let report = status_report(plain.path()).unwrap();
        assert!(!report.is_repo);
        assert!(report.files.is_empty());
        assert!(
            report
                .message
                .as_deref()
                .unwrap()
                .contains("isn't a Git repository"),
            "{:?}",
            report.message
        );
    }

    fn assert_eq_branch(repo: &RepoStatus) {
        assert_eq!(repo.branch.as_deref(), Some("main"));
        assert!(!repo.detached);
    }

    #[test]
    fn diffs_are_parsed_for_every_scope() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\ntwo\nthree\n");
        write(&fx.root, "old.txt", "rename me\nline two\nline three\n");
        commit_all(&fx, "initial");

        write(&fx.root, "a.txt", "one\nTWO\nthree\nfour\n");
        let diff = diff_report(&fx.root, diff_query("a.txt", "unstaged")).unwrap();
        assert_eq!(diff.path, "a.txt");
        assert_eq!(diff.scope, "unstaged");
        assert_eq!(diff.status, "modified");
        assert!(!diff.binary);
        assert!(!diff.truncated);
        assert_eq!(diff.additions, 2);
        assert_eq!(diff.deletions, 1);
        assert!(diff.note.is_none());
        assert_eq!(diff.hunks.len(), 1);
        let hunk = &diff.hunks[0];
        assert_eq!(hunk.header, "@@ -1,3 +1,4 @@");
        assert_eq!((hunk.old_start, hunk.old_lines), (1, 3));
        assert_eq!((hunk.new_start, hunk.new_lines), (1, 4));
        let kinds: Vec<&str> = hunk.lines.iter().map(|line| line.kind).collect();
        assert_eq!(kinds, ["context", "delete", "add", "context", "add"]);
        assert_eq!(hunk.lines[0].old, Some(1));
        assert_eq!(hunk.lines[0].new, Some(1));
        assert_eq!(hunk.lines[0].text, "one");
        assert_eq!(hunk.lines[1].old, Some(2));
        assert_eq!(hunk.lines[1].new, None);
        assert_eq!(hunk.lines[1].text, "two");
        assert_eq!(hunk.lines[2].old, None);
        assert_eq!(hunk.lines[2].new, Some(2));
        assert_eq!(hunk.lines[2].text, "TWO");
        assert_eq!(hunk.lines[4].new, Some(4));
        assert_eq!(hunk.lines[4].text, "four");

        // Staged addition.
        write(&fx.root, "new.txt", "brand new\nsecond\n");
        git_ok(&fx.root, &["add", "new.txt"]);
        let diff = diff_report(&fx.root, diff_query("new.txt", "staged")).unwrap();
        assert_eq!(diff.status, "added");
        assert_eq!(diff.scope, "staged");
        assert_eq!(diff.additions, 2);
        assert_eq!(diff.deletions, 0);
        assert_eq!(diff.hunks[0].lines[0].kind, "add");
        assert_eq!(diff.hunks[0].lines[0].new, Some(1));
        assert_eq!(diff.hunks[0].lines[1].text, "second");

        // Staged rename keeps its old path so git can show the rename.
        git_ok(&fx.root, &["mv", "old.txt", "renamed.txt"]);
        write(&fx.root, "renamed.txt", "rename me\nline TWO\nline three\n");
        git_ok(&fx.root, &["add", "renamed.txt"]);
        let report = status_report(&fx.root).unwrap();
        let renamed = file(&report, "renamed.txt");
        assert_eq!(renamed.staged, Some("renamed"));
        assert_eq!(renamed.orig_path.as_deref(), Some("old.txt"));
        let diff = diff_report(&fx.root, diff_query("renamed.txt", "staged")).unwrap();
        assert_eq!(diff.status, "renamed");
        assert_eq!(diff.orig_path.as_deref(), Some("old.txt"));
        assert_eq!(diff.additions, 1);
        assert_eq!(diff.deletions, 1);
        assert_eq!(diff.hunks.len(), 1);

        // Untracked files become synthetic additions.
        write(&fx.root, "notes.txt", "first\nsecond\n");
        let diff = diff_report(&fx.root, diff_query("notes.txt", "untracked")).unwrap();
        assert_eq!(diff.status, "untracked");
        assert_eq!(diff.additions, 2);
        assert_eq!(diff.hunks.len(), 1);
        assert_eq!(diff.hunks[0].lines.len(), 2);
        assert_eq!(diff.hunks[0].lines[1].text, "second");
        assert_eq!(diff.hunks[0].lines[1].new, Some(2));

        // Untracked empty and binary files.
        write(&fx.root, "empty.txt", "");
        let diff = diff_report(&fx.root, diff_query("empty.txt", "untracked")).unwrap();
        assert!(diff.hunks.is_empty());
        assert_eq!(diff.additions, 0);
        assert_eq!(diff.note.as_deref(), Some("Empty file."));

        std::fs::write(fx.root.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        let diff = diff_report(&fx.root, diff_query("blob.bin", "untracked")).unwrap();
        assert!(diff.binary);
        assert!(diff.hunks.is_empty());
        assert!(diff.note.unwrap().contains("Binary"));

        // Tracked binary file.
        std::fs::write(fx.root.join("tracked.bin"), [0u8, 1, 2]).unwrap();
        git_ok(&fx.root, &["add", "tracked.bin"]);
        git_ok(&fx.root, &["commit", "-q", "-m", "binary"]);
        std::fs::write(fx.root.join("tracked.bin"), [0u8, 9, 9, 9]).unwrap();
        let diff = diff_report(&fx.root, diff_query("tracked.bin", "unstaged")).unwrap();
        assert!(diff.binary);
        assert!(diff.hunks.is_empty());

        // Untracked links are never read.
        let outside = fx._dir.path().join("outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        symlink(&outside, fx.root.join("link.txt")).unwrap();
        std::fs::hard_link(&outside, fx.root.join("hard.txt")).unwrap();
        let link = diff_report(&fx.root, diff_query("link.txt", "untracked")).unwrap_err();
        assert_eq!(link.kind(), io::ErrorKind::PermissionDenied);
        let hard = diff_report(&fx.root, diff_query("hard.txt", "untracked")).unwrap_err();
        assert_eq!(hard.kind(), io::ErrorKind::PermissionDenied);

        // Unknown paths, wrong scopes and escapes are refused.
        let missing = diff_report(&fx.root, diff_query("missing.txt", "unstaged")).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::InvalidInput);
        let wrong = diff_report(&fx.root, diff_query("notes.txt", "staged")).unwrap_err();
        assert_eq!(wrong.kind(), io::ErrorKind::InvalidInput);
        let escape = diff_report(&fx.root, diff_query("../outside.txt", "unstaged")).unwrap_err();
        assert_eq!(escape.kind(), io::ErrorKind::PermissionDenied);
        let absolute = diff_report(&fx.root, diff_query("/etc/passwd", "unstaged")).unwrap_err();
        assert_eq!(absolute.kind(), io::ErrorKind::PermissionDenied);
        let scope = diff_report(&fx.root, diff_query("a.txt", "bogus")).unwrap_err();
        assert_eq!(scope.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn diffs_truncate_large_output_and_show_conflicts() {
        let fx = fixture();
        write(&fx.root, "small.txt", "a\n");
        commit_all(&fx, "initial");

        // Many lines: the hunk is cut at the line limit.
        let big = "line\n".repeat(DIFF_LINES_MAX + 500);
        write(&fx.root, "small.txt", &big);
        let diff = diff_report(&fx.root, diff_query("small.txt", "unstaged")).unwrap();
        assert!(diff.truncated);
        // The cap counts every line in the hunk: one deletion plus the adds.
        assert_eq!(diff.hunks[0].lines.len(), DIFF_LINES_MAX);
        assert_eq!(diff.additions, DIFF_LINES_MAX as u32 - 1);
        assert_eq!(diff.deletions, 1);
        assert!(diff.note.unwrap().contains("truncated"));

        // Very long lines: the byte limit cuts the patch and drops the tail.
        let wide = format!("{}\n{}\n", "x".repeat(400_000), "y".repeat(400_000));
        write(&fx.root, "wide.txt", &wide);
        git_ok(&fx.root, &["add", "wide.txt"]);
        let diff = diff_report(&fx.root, diff_query("wide.txt", "staged")).unwrap();
        assert!(diff.truncated);
        assert!(diff.additions <= 1);
        assert_eq!(diff.hunks.len(), 1);

        // Untracked files larger than the read cap are cut and flagged.
        let huge = "row\n".repeat(100_000);
        write(&fx.root, "huge.log", &huge);
        let diff = diff_report(&fx.root, diff_query("huge.log", "untracked")).unwrap();
        assert!(diff.truncated);
        assert_eq!(diff.additions, DIFF_LINES_MAX as u32);

        // Conflicts: status marks the file, diff shows conflict markers, and
        // staging resolves it.
        let merge = fixture();
        write(&merge.root, "f.txt", "a\nb\nc\n");
        commit_all(&merge, "root");
        git_ok(&merge.root, &["switch", "-q", "-c", "feature"]);
        write(&merge.root, "f.txt", "a\nFEATURE\nc\n");
        commit_all(&merge, "feature");
        git_ok(&merge.root, &["switch", "-q", "main"]);
        write(&merge.root, "f.txt", "a\nMAIN\nc\n");
        commit_all(&merge, "main");
        let output = Command::new("git")
            .arg("-C")
            .arg(&merge.root)
            .args(["merge", "feature"])
            .output()
            .unwrap();
        assert!(!output.status.success());

        let report = status_report(&merge.root).unwrap();
        let repo = report.repo.as_ref().unwrap();
        assert_eq!(repo.conflicted, 1);
        assert_eq!(repo.operation.as_deref(), Some("merge"));
        let conflicted = file(&report, "f.txt");
        assert!(conflicted.conflicted);
        assert_eq!(conflicted.staged, None);
        assert_eq!(conflicted.unstaged, None);

        let diff = diff_report(&merge.root, diff_query("f.txt", "unstaged")).unwrap();
        assert_eq!(diff.status, "conflicted");
        let text: Vec<&str> = diff
            .hunks
            .iter()
            .flat_map(|hunk| hunk.lines.iter())
            .map(|line| line.text.as_str())
            .collect();
        assert!(text.iter().any(|line| line.contains("<<<<<<<")));
        assert!(text.iter().any(|line| line.contains("MAIN")));
        assert!(text.iter().any(|line| line.contains("FEATURE")));

        // Discarding a conflicted file is refused; staging it resolves it.
        let refused = discard_changes(
            &merge.root,
            PathsRequest {
                paths: path_list(&["f.txt"]),
                all: false,
            },
        )
        .unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::WouldBlock);
        write(&merge.root, "f.txt", "a\nRESOLVED\nc\n");
        let report = stage_changes(
            &merge.root,
            PathsRequest {
                paths: path_list(&["f.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert_eq!(report.repo.as_ref().unwrap().conflicted, 0);
        assert_eq!(file(&report, "f.txt").staged, Some("modified"));
    }

    #[test]
    fn staging_unstaging_and_discarding_respect_state() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\ntwo\n");
        write(&fx.root, "b.txt", "keep\n");
        write(&fx.root, "move.txt", "move me\nline\n");
        commit_all(&fx, "initial");

        write(&fx.root, "a.txt", "one\nTWO\n");
        write(&fx.root, "b.txt", "changed\n");
        write(&fx.root, "new.txt", "new\n");
        write(&fx.root, "dir/nested.txt", "nested\n");

        // Stage a single untracked file, then unstage it.
        let report = stage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["new.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert_eq!(file(&report, "new.txt").staged, Some("added"));
        assert_eq!(file(&report, "a.txt").staged, None);
        let report = unstage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["new.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert_eq!(file(&report, "new.txt").staged, None);
        assert_eq!(file(&report, "new.txt").unstaged, Some("untracked"));

        // Unstage of a staged rename resets both the old and the new path.
        git_ok(&fx.root, &["mv", "move.txt", "moved.txt"]);
        let report = status_report(&fx.root).unwrap();
        assert_eq!(file(&report, "moved.txt").staged, Some("renamed"));
        let report = unstage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["moved.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert_eq!(file(&report, "moved.txt").staged, None);
        assert_eq!(file(&report, "moved.txt").unstaged, Some("untracked"));
        // Resetting the index restores the old path as a worktree deletion;
        // the file itself stays where `git mv` put it.
        assert_eq!(file(&report, "move.txt").staged, None);
        assert_eq!(file(&report, "move.txt").unstaged, Some("deleted"));
        assert!(!fx.root.join("move.txt").exists());
        assert!(fx.root.join("moved.txt").exists());

        // Stage everything, then unstage everything.
        let report = stage_changes(
            &fx.root,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap();
        assert!(report.files.iter().all(|file| file.unstaged.is_none()));
        assert!(report.files.iter().all(|file| file.staged.is_some()));
        assert_eq!(
            report.repo.as_ref().unwrap().staged,
            report.files.len() as u32
        );
        let report = unstage_changes(
            &fx.root,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap();
        assert!(report.files.iter().all(|file| file.staged.is_none()));
        assert_eq!(report.repo.as_ref().unwrap().staged, 0);

        // Discarding a tracked edit restores the index version.
        write(&fx.root, "a.txt", "one\nTWO\n");
        let report = discard_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["a.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert!(!report.files.iter().any(|file| file.path == "a.txt"));
        assert_eq!(
            std::fs::read_to_string(fx.root.join("a.txt")).unwrap(),
            "one\ntwo\n"
        );

        // Discarding an untracked file removes it.
        let report = discard_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["dir/nested.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert!(!fx.root.join("dir/nested.txt").exists());
        assert!(
            !report
                .files
                .iter()
                .any(|file| file.path == "dir/nested.txt")
        );

        // Discard with staged and unstaged edits only drops the worktree part.
        write(&fx.root, "b.txt", "staged\n");
        git_ok(&fx.root, &["add", "b.txt"]);
        write(&fx.root, "b.txt", "staged and more\n");
        let report = discard_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["b.txt"]),
                all: false,
            },
        )
        .unwrap();
        let b = file(&report, "b.txt");
        assert_eq!(b.staged, Some("modified"));
        assert_eq!(b.unstaged, None);
        assert_eq!(
            std::fs::read_to_string(fx.root.join("b.txt")).unwrap(),
            "staged\n"
        );

        // Invalid requests are refused before git runs.
        let cases: [(&[&str], bool); 5] = [
            (&["missing.txt"], false),
            (&["../escape.txt"], false),
            (&[".git/config"], false),
            (&[], false),
            (&["b.txt"], true),
        ];
        for (bad, all) in cases {
            let error = stage_changes(
                &fx.root,
                PathsRequest {
                    paths: path_list(bad),
                    all,
                },
            )
            .unwrap_err();
            assert!(
                matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied
                ),
                "stage accepted {bad:?}: {error}"
            );
        }
        let escape = unstage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["/etc/passwd"]),
                all: false,
            },
        )
        .unwrap_err();
        assert_eq!(escape.kind(), io::ErrorKind::PermissionDenied);
        let discard_all = discard_changes(
            &fx.root,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap_err();
        assert_eq!(discard_all.kind(), io::ErrorKind::InvalidInput);
        // A staged-only file cannot be discarded or re-staged.
        let clean_discard = discard_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["b.txt"]),
                all: false,
            },
        )
        .unwrap_err();
        assert_eq!(clean_discard.kind(), io::ErrorKind::InvalidInput);
        let clean_stage = stage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["b.txt"]),
                all: false,
            },
        )
        .unwrap_err();
        assert_eq!(clean_stage.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn runaway_commands_time_out_and_lingering_pipes_do_not_stall() {
        let fx = fixture();
        // A slow command is stopped at the deadline.
        let started = Instant::now();
        let error = run(
            &fx.root,
            &["-c", "alias.celeste-slow=!sleep 5", "celeste-slow"],
            1024,
            Duration::from_millis(250),
            true,
            fx.root.parent(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(3));

        // A background process that keeps stdout open cannot stall the caller.
        let started = Instant::now();
        let output = run(
            &fx.root,
            &[
                "-c",
                "alias.celeste-leak=!sh -c 'sleep 5 & echo hi'",
                "celeste-leak",
            ],
            1024,
            Duration::from_secs(3),
            true,
            fx.root.parent(),
        )
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(output.truncated);
    }

    #[test]
    fn embedded_repositories_are_reported_but_never_cleaned() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\n");
        commit_all(&fx, "initial");
        std::fs::create_dir(fx.root.join("nested")).unwrap();
        git_ok(&fx.root.join("nested"), &["init", "-q", "-b", "main"]);
        write(&fx.root.join("nested"), "inner.txt", "inner\n");

        let report = status_report(&fx.root).unwrap();
        let nested = report
            .files
            .iter()
            .find(|file| file.path.starts_with("nested"))
            .unwrap();
        assert_eq!(nested.unstaged, Some("untracked"));

        let diff = diff_report(&fx.root, diff_query("nested", "unstaged")).unwrap_err();
        assert_eq!(diff.kind(), io::ErrorKind::PermissionDenied);
        let discard = discard_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["nested"]),
                all: false,
            },
        )
        .unwrap_err();
        assert_eq!(discard.kind(), io::ErrorKind::WouldBlock);
        assert!(fx.root.join("nested/inner.txt").exists());
        let stage = stage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["nested"]),
                all: false,
            },
        )
        .unwrap_err();
        assert_eq!(stage.kind(), io::ErrorKind::WouldBlock);
        assert!(fx.root.join("nested/inner.txt").exists());
    }

    #[test]
    fn awkward_file_names_are_passed_as_arguments() {
        let fx = fixture();
        write(&fx.root, "sp ace.txt", "one\n");
        write(&fx.root, "café.txt", "two\n");
        write(&fx.root, "--help.txt", "three\n");
        commit_all(&fx, "initial");

        write(&fx.root, "sp ace.txt", "one\ntwo\n");
        write(&fx.root, "café.txt", "two\nthree\n");
        write(&fx.root, "--help.txt", "three\nfour\n");
        write(&fx.root, "new file.txt", "fresh\n");
        write(&fx.root, "*.txt", "literal\n");

        let report = status_report(&fx.root).unwrap();
        assert_eq!(file(&report, "sp ace.txt").unstaged, Some("modified"));
        assert_eq!(file(&report, "café.txt").unstaged, Some("modified"));
        assert_eq!(file(&report, "--help.txt").unstaged, Some("modified"));
        assert_eq!(file(&report, "new file.txt").unstaged, Some("untracked"));

        let diff = diff_report(&fx.root, diff_query("--help.txt", "unstaged")).unwrap();
        assert_eq!(diff.additions, 1);
        let report = stage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["--help.txt", "sp ace.txt", "new file.txt", "*.txt"]),
                all: false,
            },
        )
        .unwrap();
        assert_eq!(file(&report, "--help.txt").staged, Some("modified"));
        assert_eq!(file(&report, "sp ace.txt").staged, Some("modified"));
        assert_eq!(file(&report, "new file.txt").staged, Some("added"));
        assert_eq!(file(&report, "café.txt").staged, None);

        let commit = commit_changes(
            &fx.root,
            CommitRequest {
                message: "Weird names".to_string(),
                amend: false,
            },
        )
        .unwrap();
        assert!(!commit.hash.is_empty());
        assert_eq!(commit.status.files.len(), 1);
        assert_eq!(commit.status.files[0].path, "café.txt");
    }

    #[test]
    fn commits_amend_and_handle_unborn_repositories() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\n");
        commit_all(&fx, "initial");

        // Nothing staged.
        write(&fx.root, "a.txt", "two\n");
        let nothing = commit_changes(
            &fx.root,
            CommitRequest {
                message: "nope".to_string(),
                amend: false,
            },
        )
        .unwrap_err();
        assert_eq!(nothing.kind(), io::ErrorKind::WouldBlock);
        assert!(nothing.to_string().contains("Nothing staged"));

        // Empty or NUL messages are rejected.
        for message in ["", "   \n\t ", "bad\0message"] {
            let error = commit_changes(
                &fx.root,
                CommitRequest {
                    message: message.to_string(),
                    amend: false,
                },
            )
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }

        // Stage and commit.
        stage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["a.txt"]),
                all: false,
            },
        )
        .unwrap();
        let result = commit_changes(
            &fx.root,
            CommitRequest {
                message: "second commit\n\nwith a body".to_string(),
                amend: false,
            },
        )
        .unwrap();
        assert_eq!(result.hash.len(), 7);
        assert!(result.status.files.is_empty());
        let repo = result.status.repo.as_ref().unwrap();
        assert_eq!(repo.head_subject.as_deref(), Some("second commit"));
        assert_eq!(repo.staged, 0);

        // Amend rewrites the tip and keeps the count.
        write(&fx.root, "a.txt", "three\n");
        stage_changes(
            &fx.root,
            PathsRequest {
                paths: path_list(&["a.txt"]),
                all: false,
            },
        )
        .unwrap();
        let amended = commit_changes(
            &fx.root,
            CommitRequest {
                message: "second commit, amended".to_string(),
                amend: true,
            },
        )
        .unwrap();
        assert_ne!(amended.hash, result.hash);
        assert_eq!(
            amended
                .status
                .repo
                .as_ref()
                .unwrap()
                .head_subject
                .as_deref(),
            Some("second commit, amended")
        );
        let log = log_report(
            &fx.root,
            LogQuery {
                limit: Some(10),
                skip: None,
            },
        )
        .unwrap();
        assert_eq!(log.commits.len(), 2);

        // Amend needs an existing commit.
        let unborn = fixture();
        write(&unborn.root, "a.txt", "one\n");
        let error = commit_changes(
            &unborn.root,
            CommitRequest {
                message: "amend nothing".to_string(),
                amend: true,
            },
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);

        // First commit in an unborn repository.
        let report = stage_changes(
            &unborn.root,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap();
        assert!(report.repo.as_ref().unwrap().unborn);
        let first = commit_changes(
            &unborn.root,
            CommitRequest {
                message: "first ever".to_string(),
                amend: false,
            },
        )
        .unwrap();
        assert!(!first.status.repo.as_ref().unwrap().unborn);
        assert_eq!(
            first.status.repo.as_ref().unwrap().head_subject.as_deref(),
            Some("first ever")
        );
        let log = log_report(
            &unborn.root,
            LogQuery {
                limit: None,
                skip: None,
            },
        )
        .unwrap();
        assert_eq!(log.commits.len(), 1);
        assert!(!log.has_more);
    }

    #[test]
    fn branches_switch_create_and_validate_names() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\n");
        commit_all(&fx, "initial");
        write(&fx.root, "a.txt", "two\n");
        commit_all(&fx, "second");

        // Create and switch to a new branch.
        let report = switch_branch(
            &fx.root,
            SwitchRequest {
                branch: "feature/login".to_string(),
                create: true,
            },
        )
        .unwrap();
        assert_eq!(
            report.repo.as_ref().unwrap().branch.as_deref(),
            Some("feature/login")
        );
        let branches = branches_report(&fx.root).unwrap().branches;
        assert_eq!(branches.len(), 2);
        let current = &branches[0];
        assert!(current.current);
        assert_eq!(current.name, "feature/login");
        assert_eq!(current.head.len(), 7);
        assert_eq!(current.subject, "second");
        assert!(branches.iter().any(|b| b.name == "main" && !b.current));

        // Creating an existing branch fails without changing anything.
        let exists = switch_branch(
            &fx.root,
            SwitchRequest {
                branch: "main".to_string(),
                create: true,
            },
        )
        .unwrap_err();
        assert_eq!(exists.kind(), io::ErrorKind::WouldBlock);

        // Give the feature branch its own commit, then return to main.
        write(&fx.root, "a.txt", "feature\n");
        commit_all(&fx, "feature work");
        let report = switch_branch(
            &fx.root,
            SwitchRequest {
                branch: "main".to_string(),
                create: false,
            },
        )
        .unwrap();
        assert_eq!(
            report.repo.as_ref().unwrap().branch.as_deref(),
            Some("main")
        );
        assert_eq!(
            std::fs::read_to_string(fx.root.join("a.txt")).unwrap(),
            "two\n"
        );

        // Missing branches and bad names are refused.
        let missing = switch_branch(
            &fx.root,
            SwitchRequest {
                branch: "nope".to_string(),
                create: false,
            },
        )
        .unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::WouldBlock);
        let long_name = "long".repeat(60);
        for bad in [
            "",
            "   ",
            "-bad",
            "HEAD",
            "@",
            "has space",
            "bad..name",
            "bad~1",
            "bad:name",
            "bad?name",
            "bad*name",
            "bad[name",
            "bad\\name",
            "bad.lock",
            "trailing/",
            "@{-1}",
            "line\nbreak",
            long_name.as_str(),
        ] {
            let error = switch_branch(
                &fx.root,
                SwitchRequest {
                    branch: bad.to_string(),
                    create: true,
                },
            )
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
        assert_eq!(
            status_report(&fx.root)
                .unwrap()
                .repo
                .unwrap()
                .branch
                .as_deref(),
            Some("main")
        );

        // A dirty worktree that would be overwritten blocks the switch.
        write(&fx.root, "a.txt", "uncommitted\n");
        let blocked = switch_branch(
            &fx.root,
            SwitchRequest {
                branch: "feature/login".to_string(),
                create: false,
            },
        )
        .unwrap_err();
        assert_eq!(blocked.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            status_report(&fx.root)
                .unwrap()
                .repo
                .unwrap()
                .branch
                .as_deref(),
            Some("main")
        );
        assert_eq!(
            std::fs::read_to_string(fx.root.join("a.txt")).unwrap(),
            "uncommitted\n"
        );
    }

    #[test]
    fn history_paginates_and_shows_commit_files() {
        let fx = fixture();
        write(&fx.root, "a.txt", "one\n");
        write(&fx.root, "keep.txt", "keep\n");
        commit_all(&fx, "root commit");

        write(&fx.root, "a.txt", "one\ntwo\n");
        commit_all(&fx, "second commit\n\nDetailed body\nsecond line");

        git_ok(&fx.root, &["mv", "keep.txt", "kept.txt"]);
        write(&fx.root, "kept.txt", "keep\nmore\n");
        commit_all(&fx, "rename keep");

        let log = log_report(
            &fx.root,
            LogQuery {
                limit: Some(2),
                skip: None,
            },
        )
        .unwrap();
        assert_eq!(log.commits.len(), 2);
        assert!(log.has_more);
        assert_eq!(log.commits[0].subject, "rename keep");
        assert_eq!(log.commits[1].subject, "second commit");
        assert!(
            log.commits[0]
                .refs
                .iter()
                .any(|r| r.contains("HEAD -> main"))
        );
        assert_eq!(log.commits[0].author, "Tester");
        assert_eq!(log.commits[0].email, "tester@example.com");
        assert_eq!(log.commits[0].parents.len(), 1);
        assert!(log.commits[0].date > 0);
        assert_eq!(log.commits[0].short.len(), 7);

        let log = log_report(
            &fx.root,
            LogQuery {
                limit: Some(2),
                skip: Some(2),
            },
        )
        .unwrap();
        assert_eq!(log.commits.len(), 1);
        assert!(!log.has_more);
        assert_eq!(log.commits[0].subject, "root commit");

        // Commit detail for the root commit.
        let root_hash = log.commits[0].hash.clone();
        let detail = detail_report(&fx.root, &root_hash).unwrap();
        assert_eq!(detail.commit.subject, "root commit");
        assert!(detail.commit.parents.is_empty());
        assert_eq!(detail.files.len(), 2);
        let a = detail.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert_eq!(a.status, "added");
        assert_eq!((a.additions, a.deletions), (1, 0));
        assert!(!a.binary);

        // Commit detail for the second commit includes the body and stats.
        let log = log_report(
            &fx.root,
            LogQuery {
                limit: Some(10),
                skip: None,
            },
        )
        .unwrap();
        let second = log
            .commits
            .iter()
            .find(|c| c.subject == "second commit")
            .unwrap();
        let detail = detail_report(&fx.root, &second.short).unwrap();
        assert_eq!(detail.commit.hash, second.hash);
        assert_eq!(detail.body, "Detailed body\nsecond line");
        assert_eq!(detail.committer, "Tester");
        assert_eq!(detail.files.len(), 1);
        assert_eq!(
            (detail.files[0].additions, detail.files[0].deletions),
            (1, 0)
        );

        // Commit-scoped diff reuses the parsed patch.
        let diff = diff_report(
            &fx.root,
            DiffQuery {
                path: "a.txt".to_string(),
                scope: "commit".to_string(),
                commit: Some(second.hash.clone()),
            },
        )
        .unwrap();
        assert_eq!(diff.scope, "commit");
        assert_eq!(diff.status, "modified");
        assert_eq!(diff.additions, 1);
        assert_eq!(diff.hunks[0].lines.last().unwrap().text, "two");

        // Rename commit: old and new path are both reported and diffable.
        let rename = log
            .commits
            .iter()
            .find(|c| c.subject == "rename keep")
            .unwrap();
        let detail = detail_report(&fx.root, &rename.hash).unwrap();
        let moved = detail.files.iter().find(|f| f.path == "kept.txt").unwrap();
        assert_eq!(moved.status, "renamed");
        assert_eq!(moved.orig_path.as_deref(), Some("keep.txt"));
        assert_eq!((moved.additions, moved.deletions), (1, 0));
        let diff = diff_report(
            &fx.root,
            DiffQuery {
                path: "kept.txt".to_string(),
                scope: "commit".to_string(),
                commit: Some(rename.hash.clone()),
            },
        )
        .unwrap();
        assert_eq!(diff.status, "renamed");
        assert_eq!(diff.orig_path.as_deref(), Some("keep.txt"));
        assert_eq!(diff.additions, 1);

        // Bad hashes and paths.
        let bad = detail_report(&fx.root, "not-a-hash").unwrap_err();
        assert_eq!(bad.kind(), io::ErrorKind::InvalidInput);
        let missing = detail_report(&fx.root, "deadbeef").unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        let not_in_commit = diff_report(
            &fx.root,
            DiffQuery {
                path: "a.txt".to_string(),
                scope: "commit".to_string(),
                commit: Some(rename.hash.clone()),
            },
        )
        .unwrap_err();
        assert_eq!(not_in_commit.kind(), io::ErrorKind::InvalidInput);
        let no_hash = diff_report(
            &fx.root,
            DiffQuery {
                path: "a.txt".to_string(),
                scope: "commit".to_string(),
                commit: None,
            },
        )
        .unwrap_err();
        assert_eq!(no_hash.kind(), io::ErrorKind::InvalidInput);

        // Merge commits are diffed against their first parent.
        git_ok(&fx.root, &["switch", "-q", "-c", "side"]);
        write(&fx.root, "side.txt", "side\n");
        commit_all(&fx, "side work");
        git_ok(&fx.root, &["switch", "-q", "main"]);
        write(&fx.root, "main.txt", "main\n");
        commit_all(&fx, "main work");
        git_ok(
            &fx.root,
            &["merge", "-q", "--no-ff", "side", "-m", "merge side"],
        );
        let log = log_report(
            &fx.root,
            LogQuery {
                limit: Some(1),
                skip: None,
            },
        )
        .unwrap();
        let merge = &log.commits[0];
        assert_eq!(merge.subject, "merge side");
        assert_eq!(merge.parents.len(), 2);
        let detail = detail_report(&fx.root, &merge.hash).unwrap();
        let names: Vec<&str> = detail.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["side.txt"]);
        let diff = diff_report(
            &fx.root,
            DiffQuery {
                path: "side.txt".to_string(),
                scope: "commit".to_string(),
                commit: Some(merge.hash.clone()),
            },
        )
        .unwrap();
        assert_eq!(diff.additions, 1);
        assert_eq!(diff.hunks[0].lines[0].text, "side");
    }

    #[test]
    fn a_workspace_inside_a_parent_repository_is_never_touched() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("parent");
        let nested = parent.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        git_ok(&parent, &["init", "-q", "-b", "main"]);
        git_ok(&parent, &["config", "user.name", "Tester"]);
        git_ok(&parent, &["config", "user.email", "tester@example.com"]);
        write(&parent, "top.txt", "top\n");
        write(&parent, "nested/inner.txt", "inner\n");
        git_ok(&parent, &["add", "-A"]);
        git_ok(&parent, &["commit", "-q", "-m", "parent root"]);
        let head_before = git_ok(&parent, &["rev-parse", "HEAD"]);

        // Status explains the enclosing repository instead of using it.
        let report = status_report(&nested).unwrap();
        assert!(!report.is_repo);
        assert!(report.files.is_empty());
        let message = report.message.unwrap();
        assert!(message.contains("inside the Git repository"), "{message}");
        assert!(message.contains("parent"), "{message}");

        // Every mutation is refused.
        let stage = stage_changes(
            &nested,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap_err();
        assert_eq!(stage.kind(), io::ErrorKind::WouldBlock);
        let unstage = unstage_changes(
            &nested,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap_err();
        assert_eq!(unstage.kind(), io::ErrorKind::WouldBlock);
        let commit = commit_changes(
            &nested,
            CommitRequest {
                message: "should not happen".to_string(),
                amend: false,
            },
        )
        .unwrap_err();
        assert_eq!(commit.kind(), io::ErrorKind::WouldBlock);
        let diff = diff_report(&nested, diff_query("nested/inner.txt", "unstaged")).unwrap_err();
        assert_eq!(diff.kind(), io::ErrorKind::WouldBlock);
        let branches = branches_report(&nested).unwrap_err();
        assert_eq!(branches.kind(), io::ErrorKind::WouldBlock);
        let log = log_report(
            &nested,
            LogQuery {
                limit: None,
                skip: None,
            },
        )
        .unwrap_err();
        assert_eq!(log.kind(), io::ErrorKind::WouldBlock);

        // Editing inside the nested folder leaves the parent repository's
        // index and history alone; only the parent's own worktree sees the
        // files because they live inside it.
        write(&nested, "inner.txt", "changed\n");
        write(&nested, "extra.txt", "extra\n");
        let staged_in_parent = Command::new("git")
            .arg("-C")
            .arg(&parent)
            .args(["diff", "--cached", "--quiet"])
            .status()
            .unwrap();
        assert!(
            staged_in_parent.success(),
            "parent repository gained staged changes"
        );
        assert_eq!(git_ok(&parent, &["rev-parse", "HEAD"]), head_before);
        assert_eq!(
            git_ok(&parent, &["rev-list", "--count", "HEAD"]).trim(),
            "1"
        );

        // A symlink pointing at the nested folder is treated the same way.
        let link = dir.path().join("link");
        symlink(&nested, &link).unwrap();
        let report = status_report(&link).unwrap();
        assert!(!report.is_repo);
        assert!(
            report
                .message
                .unwrap()
                .contains("inside the Git repository")
        );

        // Explicitly initialising the nested folder makes it its own repo.
        let report = init_repository(&nested).unwrap();
        assert!(report.is_repo);
        let repo = report.repo.as_ref().unwrap();
        assert!(repo.branch.is_some());
        assert!(repo.unborn);
        assert_eq!(repo.staged, 0);
        let already = init_repository(&nested).unwrap_err();
        assert_eq!(already.kind(), io::ErrorKind::WouldBlock);
        // The parent still has its original history and no staged changes.
        assert_eq!(git_ok(&parent, &["rev-parse", "HEAD"]), head_before);
        let parent_status = git_ok(&parent, &["status", "--porcelain=v2", "--branch"]);
        assert!(
            parent_status.contains("# branch.head main"),
            "{parent_status}"
        );
    }

    #[test]
    fn initialising_an_empty_workspace_creates_a_working_repository() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("fresh");
        std::fs::create_dir(&root).unwrap();
        write(&root, "notes.txt", "hello\n");

        let report = init_repository(&root).unwrap();
        assert!(report.is_repo);
        let repo = report.repo.as_ref().unwrap();
        assert!(repo.unborn);
        assert!(repo.branch.is_some());
        assert_eq!(repo.untracked, 1);
        assert_eq!(file(&report, "notes.txt").unstaged, Some("untracked"));

        // A fresh repository has no identity of its own; configure one for
        // the commit (normally it comes from the user's git config).
        git_ok(&root, &["config", "user.name", "Tester"]);
        git_ok(&root, &["config", "user.email", "tester@example.com"]);
        git_ok(&root, &["config", "commit.gpgsign", "false"]);

        let staged = stage_changes(
            &root,
            PathsRequest {
                paths: Vec::new(),
                all: true,
            },
        )
        .unwrap();
        assert_eq!(file(&staged, "notes.txt").staged, Some("added"));
        let committed = commit_changes(
            &root,
            CommitRequest {
                message: "Start tracking notes".to_string(),
                amend: false,
            },
        )
        .unwrap();
        assert!(!committed.hash.is_empty());
        let repo = committed.status.repo.as_ref().unwrap();
        assert!(!repo.unborn);
        assert!(repo.branch.is_some());
        assert!(!repo.detached);
    }
}
