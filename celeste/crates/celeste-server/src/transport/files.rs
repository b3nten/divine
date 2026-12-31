//! Remote file browsing, bounded text reads, previews and guarded saves.
//!
//! Every request resolves its path one component at a time from a pinned
//! workspace root with `openat`/`O_NOFOLLOW`, so absolute paths, `..`,
//! symlinks and hard links are refused before any bytes are read. Reads are
//! capped (1 MiB for editable text, 64 KiB for text previews, 8 MiB for
//! base64 binary previews) and all filesystem work runs on `spawn_blocking`
//! through the transport's `json` helper.
//!
//! Routes (merged by the parent under the authenticated remote API):
//! - `GET  /v3/workspaces/{id}/files?path=&hidden=` — list a directory
//! - `GET  /v3/workspaces/{id}/files/text?path=` — editable UTF-8 document
//! - `GET  /v3/workspaces/{id}/files/preview?path=` — text/image/pdf/binary
//! - `POST /v3/workspaces/{id}/files/save` — guarded save or exclusive create
//!
//! Saving compares the caller's `base_revision` (SHA-256 of the bytes that
//! were read) with the file on disk and answers `409 Conflict` when the file
//! changed. `base_revision: null` creates a new file and fails if one exists.

use super::{App, failure, json};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State, rejection::JsonRejection},
    response::Response,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use celeste_protocol::http::WORKSPACES;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, IntoRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path as FilePath, PathBuf},
    sync::{LazyLock, Mutex},
};

/// Largest UTF-8 file that may be opened for editing or saved back.
const EDIT_MAX: u64 = 1024 * 1024;
/// How much of a larger text file a read-only preview receives.
const PREVIEW_TEXT_MAX: usize = 64 * 1024;
/// Largest binary payload sent base64-encoded for images, PDFs and Quick Look.
const PREVIEW_BINARY_MAX: u64 = 8 * 1024 * 1024;
/// Enough leading bytes to recognise PNG, JPEG, GIF, WebP and PDF signatures.
const SNIFF_BYTES: usize = 16;
/// How many directory entries are inspected before a listing is cut short.
const LIST_SCAN_MAX: usize = 20_000;
/// How many entries one listing returns.
const LIST_MAX: usize = 4_000;
/// JSON body ceiling for a save: worst-case escaping of 1 MiB of text.
const SAVE_BODY_LIMIT: usize = 8 * 1024 * 1024;

/// Serialises saves in this process so two concurrent requests cannot both
/// pass the revision check before either replaces the file. Writers outside
/// the server (the agent's own tools, another program) are still caught by
/// the revision comparison, though not atomically with the rename.
static SAVE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

pub(super) fn routes() -> Router<App> {
    let base = format!("{WORKSPACES}/{{id}}/files");
    Router::new()
        .route(&base, get(list))
        .route(&format!("{base}/text"), get(text))
        .route(&format!("{base}/preview"), get(preview))
        .route(
            &format!("{base}/save"),
            post(save).layer(DefaultBodyLimit::max(SAVE_BODY_LIMIT)),
        )
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    path: String,
    #[serde(default)]
    hidden: bool,
}

#[derive(Deserialize)]
struct PathQuery {
    #[serde(default)]
    path: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Eol {
    #[default]
    Lf,
    Crlf,
}

#[derive(Deserialize)]
struct SaveRequest {
    path: String,
    text: String,
    #[serde(default)]
    base_revision: Option<String>,
    #[serde(default)]
    eol: Eol,
    #[serde(default)]
    bom: bool,
}

#[derive(Debug, Serialize)]
struct Listing {
    path: String,
    entries: Vec<Entry>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct Entry {
    name: String,
    path: String,
    kind: &'static str,
    size: u64,
    modified: i64,
}

#[derive(Debug, Serialize)]
struct TextFile {
    path: String,
    text: String,
    revision: String,
    size: u64,
    modified: i64,
    eol: Eol,
    bom: bool,
    lines: usize,
}

#[derive(Debug, Serialize)]
struct Preview {
    path: String,
    kind: &'static str,
    size: u64,
    modified: i64,
    mime: Option<String>,
    text: Option<String>,
    data: Option<String>,
    truncated: bool,
    editable: bool,
    too_large: bool,
}

#[derive(Debug, Serialize)]
struct SaveResult {
    path: String,
    revision: String,
    size: u64,
    modified: i64,
    eol: Eol,
    bom: bool,
    created: bool,
}

async fn list(
    State(s): State<App>,
    Path(id): Path<u64>,
    Query(query): Query<ListQuery>,
) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        list_dir(root, &query.path, query.hidden)
    })
    .await
}

async fn text(
    State(s): State<App>,
    Path(id): Path<u64>,
    Query(query): Query<PathQuery>,
) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        read_text(root, &query.path)
    })
    .await
}

async fn preview(
    State(s): State<App>,
    Path(id): Path<u64>,
    Query(query): Query<PathQuery>,
) -> Response {
    json(move || {
        let root = super::root(&s, id)?;
        read_preview(root, &query.path)
    })
    .await
}

async fn save(
    State(s): State<App>,
    Path(id): Path<u64>,
    body: std::result::Result<Json<SaveRequest>, JsonRejection>,
) -> Response {
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => {
            return failure(io::Error::new(
                io::ErrorKind::InvalidInput,
                rejection.body_text(),
            ));
        }
    };
    json(move || {
        let root = super::root(&s, id)?;
        save_text(root, body)
    })
    .await
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn denied(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message.into())
}

/// Stale revisions, vanished files and create collisions surface as 409.
fn conflict(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, message.into())
}

fn not_found(path: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{path}: not found"))
}

/// Turn an OS error into a transport error while keeping path context and
/// mapping link traversal to 403 and directory mismatches to 400.
fn at_error(path: &str, error: io::Error) -> io::Error {
    match error.raw_os_error() {
        Some(libc::ELOOP | libc::EMLINK) => denied(format!("{path}: links are not followed")),
        _ => match error.kind() {
            io::ErrorKind::NotFound => not_found(path),
            io::ErrorKind::PermissionDenied => denied(format!("{path}: permission denied")),
            io::ErrorKind::NotADirectory => invalid(format!("{path}: not a directory")),
            io::ErrorKind::IsADirectory => invalid(format!("{path}: is a directory")),
            kind => io::Error::new(kind, format!("{path}: {error}")),
        },
    }
}

fn cstring(part: &str) -> CString {
    CString::new(part).expect("path components contain no NUL")
}

/// Split a workspace-relative path into normal components, refusing absolute
/// paths, `..` and NUL bytes.
fn parts(path: &str) -> io::Result<Vec<String>> {
    if path.contains('\0') {
        return Err(invalid(format!("{path}: path contains a NUL byte")));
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
    Ok(parts)
}

#[derive(Clone, Copy, Debug)]
struct Stat {
    mode: u32,
    nlink: u64,
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
}

impl Stat {
    #[allow(clippy::unnecessary_cast)] // libc stat fields vary in width across Unix targets.
    fn from_raw(raw: libc::stat) -> Self {
        Self {
            mode: raw.st_mode as u32,
            nlink: raw.st_nlink as u64,
            dev: raw.st_dev as u64,
            ino: raw.st_ino as u64,
            size: raw.st_size.max(0) as u64,
            mtime: raw.st_mtime as i64,
        }
    }

    fn from_metadata(meta: &std::fs::Metadata) -> Self {
        Self {
            mode: meta.mode(),
            nlink: meta.nlink(),
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.size(),
            mtime: meta.mtime(),
        }
    }

    fn file_type(&self) -> u32 {
        self.mode & libc::S_IFMT as u32
    }

    fn is_dir(&self) -> bool {
        self.file_type() == libc::S_IFDIR as u32
    }

    fn kind(&self) -> &'static str {
        if self.is_dir() {
            "dir"
        } else if self.file_type() == libc::S_IFREG as u32 && self.nlink == 1 {
            "file"
        } else if self.file_type() == libc::S_IFLNK as u32 {
            "link"
        } else {
            "other"
        }
    }
}

/// `fstatat` without following the final component. `Ok(None)` means the
/// entry does not exist.
fn stat_at(parent: &File, name: &CStr) -> io::Result<Option<Stat>> {
    let mut raw = std::mem::MaybeUninit::<libc::stat>::uninit();
    let rc = unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            raw.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if rc != 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::NotFound {
            return Ok(None);
        }
        return Err(error);
    }
    Ok(Some(unsafe { Stat::from_raw(raw.assume_init()) }))
}

fn stat_file(file: &File) -> io::Result<Stat> {
    file.metadata().map(|meta| Stat::from_metadata(&meta))
}

/// Only plain regular files with a single link may be read or written.
fn check_regular(path: &str, stat: &Stat) -> io::Result<()> {
    let kind = stat.file_type();
    if kind == libc::S_IFREG as u32 {
        if stat.nlink == 1 {
            return Ok(());
        }
        return Err(denied(format!("{path}: hard links are not opened")));
    }
    if kind == libc::S_IFLNK as u32 {
        return Err(denied(format!("{path}: links are not followed")));
    }
    if kind == libc::S_IFDIR as u32 {
        return Err(invalid(format!("{path}: is a directory")));
    }
    Err(denied(format!(
        "{path}: only regular files without links are allowed"
    )))
}

/// A directory pinned by file descriptor. Every lookup walks from this
/// descriptor with `openat(O_NOFOLLOW)`, so a renamed or replaced path cannot
/// redirect a request somewhere else.
struct Jail {
    root: File,
}

impl Jail {
    fn open(path: PathBuf) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(invalid("workspace directory is not absolute"));
        }
        let root = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .map_err(|error| {
                // macOS reports ENOTDIR rather than ELOOP for a symlink opened
                // with O_DIRECTORY | O_NOFOLLOW, so inspect the path directly.
                let linked = std::fs::symlink_metadata(&path)
                    .is_ok_and(|meta| meta.file_type().is_symlink());
                if linked {
                    denied("workspace directory links are not followed")
                } else {
                    at_error(&path.to_string_lossy(), error)
                }
            })?;
        let meta = stat_file(&root).map_err(|error| at_error("workspace", error))?;
        let system = std::fs::metadata("/")?;
        if (meta.dev, meta.ino) == (system.dev(), system.ino()) {
            return Err(invalid("workspace cannot be the filesystem root"));
        }
        let current = std::fs::symlink_metadata(&path)
            .map_err(|error| at_error(&path.to_string_lossy(), error))?;
        if (current.dev(), current.ino()) != (meta.dev, meta.ino) {
            return Err(denied("workspace directory was replaced"));
        }
        Ok(Self { root })
    }

    fn open_dir(&self, parts: &[String], path: &str) -> io::Result<File> {
        let mut dir = self
            .root
            .try_clone()
            .map_err(|error| at_error(path, error))?;
        for part in parts {
            let name = cstring(part);
            let fd = unsafe {
                libc::openat(
                    dir.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err(classify_open(path, &dir, &name, io::Error::last_os_error()));
            }
            dir = unsafe { File::from_raw_fd(fd) };
        }
        Ok(dir)
    }

    fn open_file(&self, parts: &[String], path: &str) -> io::Result<(File, Stat)> {
        let Some((leaf, parents)) = parts.split_last() else {
            return Err(invalid(format!("{path}: expected a file path")));
        };
        let parent = self.open_dir(parents, path)?;
        open_regular(&parent, &cstring(leaf), path)
    }
}

fn classify_open(path: &str, parent: &File, name: &CStr, error: io::Error) -> io::Error {
    match error.raw_os_error() {
        Some(libc::ELOOP) => denied(format!("{path}: links are not followed")),
        Some(libc::ENOTDIR) => {
            let link = stat_at(parent, name)
                .ok()
                .flatten()
                .is_some_and(|stat| stat.file_type() == libc::S_IFLNK as u32);
            if link {
                denied(format!("{path}: links are not followed"))
            } else {
                invalid(format!("{path}: not a directory"))
            }
        }
        _ => at_error(path, error),
    }
}

/// Open a regular file without following links and confirm that the opened
/// descriptor is the same inode that was inspected.
fn open_regular(parent: &File, name: &CStr, path: &str) -> io::Result<(File, Stat)> {
    let stat = stat_at(parent, name)
        .map_err(|error| at_error(path, error))?
        .ok_or_else(|| not_found(path))?;
    check_regular(path, &stat)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOCTTY,
        )
    };
    if fd < 0 {
        return Err(classify_open(
            path,
            parent,
            name,
            io::Error::last_os_error(),
        ));
    }
    let file = unsafe { File::from_raw_fd(fd) };
    let opened = stat_file(&file).map_err(|error| at_error(path, error))?;
    check_regular(path, &opened)?;
    if (opened.dev, opened.ino) != (stat.dev, stat.ino) {
        return Err(denied(format!(
            "{path}: file changed while it was being opened"
        )));
    }
    Ok((file, opened))
}

fn read_limited(file: File, limit: u64, path: &str) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| at_error(path, error))?;
    if bytes.len() as u64 > limit {
        return Err(invalid(format!(
            "{path}: exceeds the {} limit",
            size_text(limit)
        )));
    }
    Ok(bytes)
}

fn revision(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} bytes")
    }
}

fn uses_crlf(text: &str) -> bool {
    let count = text.matches('\n').count();
    count > 0 && text.matches("\r\n").count() * 2 >= count
}

fn list_dir(root: PathBuf, path: &str, hidden: bool) -> io::Result<Listing> {
    let jail = Jail::open(root)?;
    let parts = parts(path)?;
    let dir = jail.open_dir(&parts, path)?;
    let clean = parts.join("/");
    let mut entries = Vec::new();
    let mut truncated = false;
    let duplicate = dir.try_clone().map_err(|error| at_error(path, error))?;
    let raw = duplicate.into_raw_fd();
    let stream = unsafe { libc::fdopendir(raw) };
    if stream.is_null() {
        let error = io::Error::last_os_error();
        // fdopendir leaves the descriptor open when it fails.
        unsafe { libc::close(raw) };
        return Err(at_error(path, error));
    }
    let stream = DirStream(stream);
    loop {
        if let Some(slot) = errno_slot() {
            unsafe { *slot = 0 };
        }
        let entry = unsafe { libc::readdir(stream.0) };
        if entry.is_null() {
            if let Some(slot) = errno_slot()
                && unsafe { *slot } != 0
            {
                return Err(at_error(path, io::Error::last_os_error()));
            }
            break;
        }
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        let Ok(name) = name.to_str() else { continue };
        if name == "." || name == ".." {
            continue;
        }
        if !hidden && name.starts_with('.') {
            continue;
        }
        let Ok(stat) = stat_at(&dir, &cstring(name)) else {
            continue;
        };
        let Some(stat) = stat else { continue };
        entries.push(Entry {
            name: name.to_string(),
            path: if clean.is_empty() {
                name.to_string()
            } else {
                format!("{clean}/{name}")
            },
            kind: stat.kind(),
            size: if stat.is_dir() { 0 } else { stat.size },
            modified: stat.mtime,
        });
        if entries.len() >= LIST_SCAN_MAX {
            truncated = true;
            break;
        }
    }
    drop(stream);
    entries.sort_by(|a, b| {
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    if entries.len() > LIST_MAX {
        entries.truncate(LIST_MAX);
        truncated = true;
    }
    Ok(Listing {
        path: clean,
        entries,
        truncated,
    })
}

fn rank(kind: &str) -> u8 {
    match kind {
        "dir" => 0,
        "file" => 1,
        "link" => 2,
        _ => 3,
    }
}

struct DirStream(*mut libc::DIR);

impl Drop for DirStream {
    fn drop(&mut self) {
        unsafe { libc::closedir(self.0) };
    }
}

#[cfg(target_os = "linux")]
fn errno_slot() -> Option<*mut libc::c_int> {
    Some(unsafe { libc::__errno_location() })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn errno_slot() -> Option<*mut libc::c_int> {
    Some(unsafe { libc::__error() })
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios")))]
fn errno_slot() -> Option<*mut libc::c_int> {
    None
}

fn read_text(root: PathBuf, path: &str) -> io::Result<TextFile> {
    let jail = Jail::open(root)?;
    let parts = parts(path)?;
    if parts.is_empty() {
        return Err(invalid(format!("{path}: expected a file path")));
    }
    let clean = parts.join("/");
    let (file, meta) = jail.open_file(&parts, path)?;
    if meta.size > EDIT_MAX {
        return Err(invalid(format!(
            "{path}: {} is too large to edit (limit {})",
            size_text(meta.size),
            size_text(EDIT_MAX)
        )));
    }
    let bytes = read_limited(file, EDIT_MAX, path).map_err(|error| {
        if error.kind() == io::ErrorKind::InvalidInput {
            invalid(format!(
                "{path}: grew past the {} editing limit",
                size_text(EDIT_MAX)
            ))
        } else {
            error
        }
    })?;
    let (text, eol, bom) = decode_text(&bytes, path)?;
    let lines = text.lines().count();
    Ok(TextFile {
        path: clean,
        text,
        revision: revision(&bytes),
        size: bytes.len() as u64,
        modified: meta.mtime,
        eol,
        bom,
        lines,
    })
}

fn decode_text(bytes: &[u8], path: &str) -> io::Result<(String, Eol, bool)> {
    let (bom, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let raw =
        std::str::from_utf8(body).map_err(|_| invalid(format!("{path}: not a UTF-8 text file")))?;
    if raw.contains('\0') {
        return Err(invalid(format!("{path}: is a binary file")));
    }
    let eol = if uses_crlf(raw) { Eol::Crlf } else { Eol::Lf };
    Ok((raw.replace("\r\n", "\n"), eol, bom))
}

fn encode_text(body: &SaveRequest) -> String {
    let lf = body.text.replace("\r\n", "\n");
    let mut out = String::with_capacity(lf.len() + 3);
    if body.bom {
        out.push('\u{feff}');
    }
    match body.eol {
        Eol::Lf => out.push_str(&lf),
        Eol::Crlf => out.push_str(&lf.replace('\n', "\r\n")),
    }
    out
}

fn read_preview(root: PathBuf, path: &str) -> io::Result<Preview> {
    let jail = Jail::open(root)?;
    let parts = parts(path)?;
    if parts.is_empty() {
        return Err(invalid(format!("{path}: expected a file path")));
    }
    let clean = parts.join("/");
    let (mut file, meta) = jail.open_file(&parts, path)?;
    let size = meta.size;
    let modified = meta.mtime;
    let mut head = Vec::with_capacity(SNIFF_BYTES);
    (&mut file)
        .take(SNIFF_BYTES as u64)
        .read_to_end(&mut head)
        .map_err(|error| at_error(path, error))?;
    if let Some(mime) = image_signature(&head) {
        return binary_preview(file, head, size, modified, &clean, "image", mime);
    }
    if head.starts_with(b"%PDF-") {
        return binary_preview(file, head, size, modified, &clean, "pdf", "application/pdf");
    }
    let want = PREVIEW_TEXT_MAX.saturating_sub(head.len());
    (&mut file)
        .take(want as u64)
        .read_to_end(&mut head)
        .map_err(|error| at_error(path, error))?;
    if let Some((text, truncated)) = text_prefix(&head, size) {
        return Ok(Preview {
            path: clean,
            kind: "text",
            size,
            modified,
            mime: Some("text/plain".to_string()),
            text: Some(text),
            data: None,
            truncated,
            editable: size <= EDIT_MAX,
            too_large: false,
        });
    }
    let mime = mime_for(path).unwrap_or("application/octet-stream");
    binary_preview(file, head, size, modified, &clean, "binary", mime)
}

fn binary_preview(
    file: File,
    mut data: Vec<u8>,
    size: u64,
    modified: i64,
    path: &str,
    kind: &'static str,
    mime: &str,
) -> io::Result<Preview> {
    let mut preview = Preview {
        path: path.to_string(),
        kind,
        size,
        modified,
        mime: Some(mime.to_string()),
        text: None,
        data: None,
        truncated: false,
        editable: false,
        too_large: false,
    };
    if size > PREVIEW_BINARY_MAX {
        preview.too_large = true;
        return Ok(preview);
    }
    let remaining = PREVIEW_BINARY_MAX - data.len() as u64;
    let mut extra = Vec::new();
    file.take(remaining + 1)
        .read_to_end(&mut extra)
        .map_err(|error| at_error(path, error))?;
    if extra.len() as u64 > remaining {
        preview.too_large = true;
        return Ok(preview);
    }
    data.extend_from_slice(&extra);
    preview.size = data.len() as u64;
    preview.data = Some(BASE64.encode(&data));
    Ok(preview)
}

fn image_signature(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Decode the leading bytes as UTF-8 text. Returns `None` for binary data;
/// `truncated` is true when the file continues past the bytes inspected.
fn text_prefix(prefix: &[u8], size: u64) -> Option<(String, bool)> {
    if prefix.contains(&0) {
        return None;
    }
    let truncated = size > prefix.len() as u64;
    let text = match std::str::from_utf8(prefix) {
        Ok(text) => text,
        Err(error) if error.error_len().is_none() && truncated => {
            // The read cap cut a multi-byte character in half.
            std::str::from_utf8(&prefix[..error.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Some((text.replace("\r\n", "\n"), truncated))
}

fn mime_for(path: &str) -> Option<&'static str> {
    let extension = FilePath::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" | "heif" => "image/heic",
        "pdf" => "application/pdf",
        "txt" | "text" | "log" | "md" | "markdown" => "text/plain",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" | "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" | "pptx" => {
            "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        }
        _ => return None,
    })
}

fn save_text(root: PathBuf, body: SaveRequest) -> io::Result<SaveResult> {
    let jail = Jail::open(root.clone())?;
    let parts = parts(&body.path)?;
    let Some((leaf, parents)) = parts.split_last() else {
        return Err(invalid(format!("{}: expected a file path", body.path)));
    };
    let clean = parts.join("/");
    if body.text.contains('\0') {
        return Err(invalid(format!(
            "{}: text cannot contain NUL bytes",
            body.path
        )));
    }
    let contents = encode_text(&body);
    if contents.len() as u64 > EDIT_MAX {
        return Err(invalid(format!(
            "{}: text is too large to save (limit {})",
            body.path,
            size_text(EDIT_MAX)
        )));
    }
    let bytes = contents.as_bytes();
    let _guard = SAVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let parent = jail.open_dir(parents, &body.path)?;
    let name = cstring(leaf);
    let existing = stat_at(&parent, &name).map_err(|error| at_error(&body.path, error))?;
    let created = existing.is_none();
    match existing {
        Some(stat) => {
            check_regular(&body.path, &stat)?;
            let Some(base) = body.base_revision.as_deref() else {
                return Err(conflict(format!("{}: file already exists", body.path)));
            };
            let (file, opened) = open_regular(&parent, &name, &body.path)?;
            if opened.size > EDIT_MAX {
                return Err(conflict(format!(
                    "{}: file changed on disk since it was opened",
                    body.path
                )));
            }
            let current = read_limited(file, EDIT_MAX, &body.path).map_err(|error| {
                if error.kind() == io::ErrorKind::InvalidInput {
                    conflict(format!(
                        "{}: file changed on disk since it was opened",
                        body.path
                    ))
                } else {
                    error
                }
            })?;
            if current.len() as u64 != opened.size || revision(&current) != base {
                return Err(conflict(format!(
                    "{}: file changed on disk since it was opened",
                    body.path
                )));
            }
            // Reuse celeste-tools' pinned atomic replace (temp file in the
            // same directory, mode preserved, links refused).
            let workspace = tools_workspace(&root)?;
            workspace.write(&clean, &contents).map_err(tool_error)?;
        }
        None => {
            if body.base_revision.is_some() {
                return Err(conflict(format!(
                    "{}: file no longer exists on disk",
                    body.path
                )));
            }
            create_file(&parent, &name, bytes, &body.path)?;
        }
    }
    let saved = stat_at(&parent, &name)
        .map_err(|error| at_error(&body.path, error))?
        .ok_or_else(|| not_found(&body.path))?;
    Ok(SaveResult {
        path: clean,
        revision: revision(bytes),
        size: bytes.len() as u64,
        modified: saved.mtime,
        eol: body.eol,
        bom: body.bom,
        created,
    })
}

/// A `celeste_tools::Workspace` whose canonical root still matches the
/// directory the database names. `Workspace::new` canonicalises, so this also
/// refuses a workspace path that has been replaced by a symlink.
fn tools_workspace(root: &std::path::Path) -> io::Result<celeste_tools::Workspace> {
    let workspace = celeste_tools::Workspace::new(root)?;
    if workspace.path() != root {
        return Err(denied("workspace directory was replaced"));
    }
    Ok(workspace)
}

fn tool_error(error: celeste_core::ToolError) -> io::Error {
    use celeste_core::{FailureKind, ToolError};
    match error {
        ToolError::InvalidArguments(message) => invalid(message),
        ToolError::Denied(message) => denied(message),
        ToolError::Failed { kind, message } => {
            let kind = match kind {
                FailureKind::NotFound => io::ErrorKind::NotFound,
                FailureKind::PermissionDenied => io::ErrorKind::PermissionDenied,
                FailureKind::IsADirectory | FailureKind::NotADirectory => {
                    io::ErrorKind::InvalidInput
                }
                _ => io::ErrorKind::Other,
            };
            io::Error::new(kind, message)
        }
        other => io::Error::other(other.to_string()),
    }
}

/// Create a brand-new file exclusively. Missing parents are not created and
/// an existing entry (including a link) is never overwritten.
fn create_file(parent: &File, name: &CStr, bytes: &[u8], path: &str) -> io::Result<()> {
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o666 as libc::c_int,
        )
    };
    if fd < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::AlreadyExists {
            return Err(conflict(format!("{path}: file already exists")));
        }
        return Err(at_error(path, error));
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    if let Err(error) = file.write_all(bytes) {
        drop(file);
        unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) };
        return Err(at_error(path, error));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        (dir, root.canonicalize().unwrap())
    }

    fn save_request(
        path: &str,
        text: &str,
        base_revision: Option<&str>,
        eol: Eol,
        bom: bool,
    ) -> SaveRequest {
        SaveRequest {
            path: path.to_string(),
            text: text.to_string(),
            base_revision: base_revision.map(str::to_string),
            eol,
            bom,
        }
    }

    #[test]
    fn browsing_lists_directories_first_and_flags_links() {
        let (_dir, root) = setup();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("b.txt"), "b").unwrap();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        std::fs::write(root.join(".hidden"), "h").unwrap();
        symlink(root.join("a.txt"), root.join("link.txt")).unwrap();
        symlink(root.join("missing"), root.join("dangling")).unwrap();
        std::fs::write(root.join("sub").join("child.rs"), "fn main() {}").unwrap();

        let listing = list_dir(root.clone(), "", false).unwrap();
        assert_eq!(listing.path, "");
        let names: Vec<&str> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["sub", "a.txt", "b.txt", "dangling", "link.txt"]);
        assert_eq!(listing.entries[0].kind, "dir");
        assert_eq!(listing.entries[0].path, "sub");
        assert_eq!(listing.entries[0].size, 0);
        assert_eq!(listing.entries[1].kind, "file");
        assert_eq!(listing.entries[1].size, 1);
        assert_eq!(listing.entries[3].kind, "link");
        assert_eq!(listing.entries[4].kind, "link");
        assert!(!listing.truncated);

        let hidden = list_dir(root.clone(), "", true).unwrap();
        let names: Vec<&str> = hidden
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["sub", ".hidden", "a.txt", "b.txt", "dangling", "link.txt"]
        );

        let sub = list_dir(root.clone(), "sub", false).unwrap();
        assert_eq!(sub.path, "sub");
        assert_eq!(sub.entries.len(), 1);
        assert_eq!(sub.entries[0].path, "sub/child.rs");

        // Traversal, absolute paths and non-directories are rejected.
        for path in ["../", "sub/../..", "/etc", "sub/../../x"] {
            let error = list_dir(root.clone(), path, false).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{path}");
        }
        let file = list_dir(root.clone(), "a.txt", false).unwrap_err();
        assert_eq!(file.kind(), io::ErrorKind::InvalidInput);
        let missing = list_dir(root.clone(), "missing", false).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn text_reads_normalize_line_endings_and_report_revisions() {
        let (dir, root) = setup();
        std::fs::write(root.join("crlf.txt"), "one\r\ntwo\r\n").unwrap();
        let doc = read_text(root.clone(), "crlf.txt").unwrap();
        assert_eq!(doc.text, "one\ntwo\n");
        assert_eq!(doc.eol, Eol::Crlf);
        assert!(!doc.bom);
        assert_eq!(doc.lines, 2);
        assert_eq!(doc.size, 10);
        assert_eq!(doc.revision, revision(b"one\r\ntwo\r\n"));

        std::fs::write(root.join("bom.txt"), b"\xEF\xBB\xBFhello\n").unwrap();
        let doc = read_text(root.clone(), "bom.txt").unwrap();
        assert_eq!(doc.text, "hello\n");
        assert!(doc.bom);
        assert_eq!(doc.eol, Eol::Lf);
        assert_eq!(doc.revision, revision(b"\xEF\xBB\xBFhello\n"));

        std::fs::write(root.join("empty.txt"), "").unwrap();
        let doc = read_text(root.clone(), "empty.txt").unwrap();
        assert_eq!(doc.text, "");
        assert_eq!(doc.lines, 0);

        std::fs::write(root.join("binary.bin"), [0, 1, 2, 3]).unwrap();
        let binary = read_text(root.clone(), "binary.bin").unwrap_err();
        assert_eq!(binary.kind(), io::ErrorKind::InvalidInput);
        std::fs::write(root.join("latin1.txt"), [0x66, 0x6f, 0xff]).unwrap();
        let latin1 = read_text(root.clone(), "latin1.txt").unwrap_err();
        assert_eq!(latin1.kind(), io::ErrorKind::InvalidInput);

        // Too large to edit, without loading the file.
        let big = std::fs::File::create(root.join("big.log")).unwrap();
        big.set_len(EDIT_MAX + 1).unwrap();
        let error = read_text(root.clone(), "big.log").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("too large to edit"), "{error}");

        // Links, hard links and directories are refused.
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        symlink(&outside, root.join("link.txt")).unwrap();
        std::fs::hard_link(&outside, root.join("hard.txt")).unwrap();
        std::fs::create_dir(root.join("folder")).unwrap();
        let link = read_text(root.clone(), "link.txt").unwrap_err();
        assert_eq!(link.kind(), io::ErrorKind::PermissionDenied);
        let hard = read_text(root.clone(), "hard.txt").unwrap_err();
        assert_eq!(hard.kind(), io::ErrorKind::PermissionDenied);
        let folder = read_text(root.clone(), "folder").unwrap_err();
        assert_eq!(folder.kind(), io::ErrorKind::InvalidInput);
        symlink(root.join("folder"), root.join("dirlink")).unwrap();
        let through = read_text(root.clone(), "dirlink/crlf.txt").unwrap_err();
        assert_eq!(through.kind(), io::ErrorKind::PermissionDenied);
        let nul = read_text(root.clone(), "crlf\0.txt").unwrap_err();
        assert_eq!(nul.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn saving_guards_against_stale_overwrites() {
        let (_dir, root) = setup();
        std::fs::write(root.join("note.txt"), "first\n").unwrap();
        let opened = read_text(root.clone(), "note.txt").unwrap();
        let saved = save_text(
            root.clone(),
            save_request(
                "note.txt",
                "second\n",
                Some(&opened.revision),
                Eol::Lf,
                false,
            ),
        )
        .unwrap();
        assert!(!saved.created);
        assert_ne!(saved.revision, opened.revision);
        assert_eq!(saved.size, 7);
        assert_eq!(
            std::fs::read_to_string(root.join("note.txt")).unwrap(),
            "second\n"
        );

        // A stale revision is refused and leaves the file alone.
        let stale = save_text(
            root.clone(),
            save_request(
                "note.txt",
                "stale\n",
                Some(&opened.revision),
                Eol::Lf,
                false,
            ),
        )
        .unwrap_err();
        assert_eq!(stale.kind(), io::ErrorKind::WouldBlock);
        assert!(stale.to_string().contains("changed on disk"), "{stale}");
        assert_eq!(
            std::fs::read_to_string(root.join("note.txt")).unwrap(),
            "second\n"
        );

        // A change made by another writer is detected too.
        std::fs::write(root.join("note.txt"), "outside\n").unwrap();
        let conflict = save_text(
            root.clone(),
            save_request("note.txt", "mine\n", Some(&saved.revision), Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(conflict.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            std::fs::read_to_string(root.join("note.txt")).unwrap(),
            "outside\n"
        );

        // Saving with the current revision succeeds again.
        let current = read_text(root.clone(), "note.txt").unwrap();
        save_text(
            root.clone(),
            save_request(
                "note.txt",
                "third\n",
                Some(&current.revision),
                Eol::Lf,
                false,
            ),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("note.txt")).unwrap(),
            "third\n"
        );
    }

    #[test]
    fn saving_preserves_format_and_refuses_unsafe_targets() {
        let (dir, root) = setup();
        let saved = save_text(
            root.clone(),
            save_request("win.txt", "one\ntwo\n", None, Eol::Crlf, true),
        )
        .unwrap();
        assert!(saved.created);
        assert_eq!(
            std::fs::read(root.join("win.txt")).unwrap(),
            b"\xEF\xBB\xBFone\r\ntwo\r\n"
        );
        let reopened = read_text(root.clone(), "win.txt").unwrap();
        assert_eq!(reopened.text, "one\ntwo\n");
        assert_eq!(reopened.eol, Eol::Crlf);
        assert!(reopened.bom);
        assert_eq!(reopened.revision, saved.revision);

        // Creating an existing file without a revision conflicts.
        let exists = save_text(
            root.clone(),
            save_request("win.txt", "x", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(exists.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            std::fs::read(root.join("win.txt")).unwrap(),
            b"\xEF\xBB\xBFone\r\ntwo\r\n"
        );

        // A revision for a file that vanished conflicts instead of recreating.
        let stale = "00".repeat(32);
        let vanished = save_text(
            root.clone(),
            save_request("gone.txt", "x", Some(&stale), Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(vanished.kind(), io::ErrorKind::WouldBlock);
        assert!(!root.join("gone.txt").exists());

        // Executable mode survives an atomic replace.
        let script = root.join("script.sh");
        std::fs::write(&script, "old\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o751)).unwrap();
        let opened = read_text(root.clone(), "script.sh").unwrap();
        save_text(
            root.clone(),
            save_request("script.sh", "new\n", Some(&opened.revision), Eol::Lf, false),
        )
        .unwrap();
        assert_eq!(
            std::fs::metadata(&script).unwrap().permissions().mode() & 0o777,
            0o751
        );
        assert_eq!(std::fs::read_to_string(&script).unwrap(), "new\n");

        // Oversized text and missing parents are rejected.
        let huge = save_text(
            root.clone(),
            save_request(
                "huge.txt",
                &"x".repeat(EDIT_MAX as usize + 1),
                None,
                Eol::Lf,
                false,
            ),
        )
        .unwrap_err();
        assert_eq!(huge.kind(), io::ErrorKind::InvalidInput);
        assert!(!root.join("huge.txt").exists());

        // CRLF expansion counts toward the edit limit, so a saved file can
        // always be reopened.
        let half = EDIT_MAX as usize / 2;
        let expanded = save_text(
            root.clone(),
            save_request("crlf-big.txt", &"x\n".repeat(half), None, Eol::Crlf, false),
        )
        .unwrap_err();
        assert_eq!(expanded.kind(), io::ErrorKind::InvalidInput);
        assert!(!root.join("crlf-big.txt").exists());

        // NUL bytes would turn the file into an uneditable binary.
        let nul = save_text(
            root.clone(),
            save_request("nul.txt", "a\0b", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(nul.kind(), io::ErrorKind::InvalidInput);
        assert!(!root.join("nul.txt").exists());
        let missing = save_text(
            root.clone(),
            save_request("no/such/dir/file.txt", "x", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert!(!root.join("no").exists());

        // Links are never written through, and traversal is refused.
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "original").unwrap();
        symlink(&outside, root.join("link.txt")).unwrap();
        let link = save_text(
            root.clone(),
            save_request("link.txt", "changed", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(link.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "original");
        let escape = save_text(
            root.clone(),
            save_request("../outside.txt", "changed", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(escape.kind(), io::ErrorKind::PermissionDenied);
        let absolute = save_text(
            root.clone(),
            save_request(outside.to_str().unwrap(), "changed", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(absolute.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "original");
    }

    #[test]
    fn previews_classify_text_images_pdfs_and_binaries() {
        let (_dir, root) = setup();
        std::fs::write(root.join("note.txt"), "one\r\ntwo\r\n").unwrap();
        let preview = read_preview(root.clone(), "note.txt").unwrap();
        assert_eq!(preview.kind, "text");
        assert_eq!(preview.text.as_deref(), Some("one\ntwo\n"));
        assert!(preview.editable);
        assert!(!preview.truncated);
        assert!(preview.data.is_none());

        // Long text previews only the first 64 KiB but stays editable up to 1 MiB.
        let long = "line\n".repeat((PREVIEW_TEXT_MAX / 5) + 200);
        std::fs::write(root.join("long.txt"), &long).unwrap();
        let preview = read_preview(root.clone(), "long.txt").unwrap();
        assert_eq!(preview.kind, "text");
        assert!(preview.truncated);
        assert!(preview.editable);
        assert_eq!(preview.text.unwrap().len(), PREVIEW_TEXT_MAX);

        std::fs::write(root.join("huge.txt"), "x".repeat(EDIT_MAX as usize + 10)).unwrap();
        let preview = read_preview(root.clone(), "huge.txt").unwrap();
        assert_eq!(preview.kind, "text");
        assert!(!preview.editable);
        assert!(preview.truncated);
        assert_eq!(preview.text.unwrap().len(), PREVIEW_TEXT_MAX);

        // A read cap that splits a multi-byte character keeps the valid prefix.
        let accented = format!("a{}", "é".repeat(PREVIEW_TEXT_MAX));
        std::fs::write(root.join("accents.txt"), &accented).unwrap();
        let preview = read_preview(root.clone(), "accents.txt").unwrap();
        assert_eq!(preview.kind, "text");
        assert_eq!(preview.text.unwrap().len(), PREVIEW_TEXT_MAX - 1);

        // Images and PDFs are returned base64 encoded with a mime type.
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        std::fs::write(root.join("pixel.png"), &png).unwrap();
        let preview = read_preview(root.clone(), "pixel.png").unwrap();
        assert_eq!(preview.kind, "image");
        assert_eq!(preview.mime.as_deref(), Some("image/png"));
        assert_eq!(BASE64.decode(preview.data.unwrap()).unwrap(), png);

        let pdf = b"%PDF-1.7\n1 0 obj\n".to_vec();
        std::fs::write(root.join("doc.pdf"), &pdf).unwrap();
        let preview = read_preview(root.clone(), "doc.pdf").unwrap();
        assert_eq!(preview.kind, "pdf");
        assert_eq!(preview.mime.as_deref(), Some("application/pdf"));
        assert_eq!(BASE64.decode(preview.data.unwrap()).unwrap(), pdf);

        let binary = vec![0u8, 159, 146, 150, 1, 2, 3];
        std::fs::write(root.join("blob.bin"), &binary).unwrap();
        let preview = read_preview(root.clone(), "blob.bin").unwrap();
        assert_eq!(preview.kind, "binary");
        assert_eq!(BASE64.decode(preview.data.unwrap()).unwrap(), binary);

        // Anything over the preview cap reports its size without sending data.
        let mut big = std::fs::File::create(root.join("big.png")).unwrap();
        big.write_all(&png).unwrap();
        big.set_len(PREVIEW_BINARY_MAX + 1).unwrap();
        let preview = read_preview(root.clone(), "big.png").unwrap();
        assert_eq!(preview.kind, "image");
        assert!(preview.too_large);
        assert!(preview.data.is_none());

        let mut big = std::fs::File::create(root.join("big.bin")).unwrap();
        big.write_all(&[0u8, 1, 2, 3]).unwrap();
        big.set_len(PREVIEW_BINARY_MAX + 1).unwrap();
        let preview = read_preview(root.clone(), "big.bin").unwrap();
        assert_eq!(preview.kind, "binary");
        assert!(preview.too_large);
        assert!(preview.data.is_none());

        std::fs::create_dir(root.join("folder")).unwrap();
        let folder = read_preview(root.clone(), "folder").unwrap_err();
        assert_eq!(folder.kind(), io::ErrorKind::InvalidInput);
        let escape = read_preview(root.clone(), "../note.txt").unwrap_err();
        assert_eq!(escape.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_symlinked_workspace_root_is_refused() {
        let (dir, root) = setup();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        let moved = dir.path().join("moved");
        std::fs::rename(&root, &moved).unwrap();
        symlink(&moved, &root).unwrap();
        let listing = list_dir(root.clone(), "", false).unwrap_err();
        assert_eq!(listing.kind(), io::ErrorKind::PermissionDenied);
        let doc = read_text(root.clone(), "a.txt").unwrap_err();
        assert_eq!(doc.kind(), io::ErrorKind::PermissionDenied);
        let saved = save_text(
            root.clone(),
            save_request("a.txt", "changed", None, Eol::Lf, false),
        )
        .unwrap_err();
        assert_eq!(saved.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(moved.join("a.txt")).unwrap(), "a");
        let system_root = Jail::open(PathBuf::from("/"));
        assert!(system_root.is_err());
    }
}
