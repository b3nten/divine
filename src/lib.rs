//! In-process C# scripts for trusted desktop applications. See the README for
//! the directory layout and the synchronous RustCS.Host API.
mod host;

use host::{Op, call};
use std::{
    fmt,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

/// Copy this directory alongside a deployed executable as `rust-cs-bundle/`.
pub fn bundle_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let adjacent = exe.with_file_name("rust-cs-bundle");
        if adjacent.is_dir() {
            return adjacent;
        }
    }
    Path::new(env!("OUT_DIR")).join("rust-cs")
}

/// A live instance of one script or directory. Its managed state lasts until
/// drop or a successful reload. All plugins share a serialized .NET runtime.
#[derive(Debug)]
pub struct Plugin {
    path: PathBuf,
    id: i64,
    logs: Vec<String>,
}

impl Plugin {
    /// Compile and run the top-level C# code once. Scripts run with the
    /// privileges of this process: never load untrusted files or directories.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = std::path::absolute(path).map_err(|e| Error(e.to_string()))?;
        let (id, logs) = call(Op::Load, 0, Some(&path), 0.)?;
        Ok(Self { path, id, logs })
    }

    /// Run the registered C# callbacks with elapsed time in seconds.
    pub fn update(&mut self, dt: f32) -> Result<(), Error> {
        self.logs = call(Op::Update, self.id, None, dt)?.1;
        Ok(())
    }

    /// Replace this instance only if compilation and initialization succeed.
    /// Side effects outside the plugin (e.g. file writes) aren't rolled back.
    pub fn reload(&mut self) -> Result<(), Error> {
        *self = Self::load(&self.path)?;
        Ok(())
    }

    /// Messages from Host.Log during the most recent successful call.
    pub fn logs(&self) -> &[String] {
        &self.logs
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = call(Op::Release, self.id, None, 0.);
    }
}
