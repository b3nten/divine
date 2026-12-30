//! In-process C# scripts for trusted desktop applications. See the README for
//! the directory layout and the synchronous RustCS.Host API.
mod bindings;
mod host;
mod interop;

use host::{Op, call};
use interop::Registry;
pub use interop::{Arguments, HostFunction, ReturnValue};
use std::{
    fmt,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Error(pub(crate) String);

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

/// Host functions for a set of scripts. Each load snapshots the current bindings.
#[derive(Clone, Default)]
pub struct CSharp {
    registry: Registry,
}

impl CSharp {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a Rust callback, e.g. `add_score` becomes `Host.AddScore` in C#.
    /// Callbacks run synchronously. Don't wait on another C# call from inside one.
    pub fn register_function<A: Arguments, R: ReturnValue>(
        &mut self,
        name: &str,
        f: impl HostFunction<A, R>,
    ) -> Result<(), Error> {
        self.registry.register(name, f)
    }

    /// Return the C# source that will be compiled alongside user scripts.
    pub fn bindings(&self) -> String {
        bindings::source(&self.registry)
    }

    /// Write an optional editor project and stubs; not needed for runtime compilation.
    pub fn generate_project(&self, dir: impl AsRef<Path>) -> Result<(), Error> {
        bindings::project(&self.registry, dir.as_ref())
    }

    /// Compile and initialize a trusted .cs file or directory.
    pub fn load(&self, path: impl AsRef<Path>) -> Result<Plugin, Error> {
        let path = std::path::absolute(path).map_err(|e| Error(e.to_string()))?;
        let text = path
            .to_str()
            .ok_or_else(|| Error("expected a UTF-8 script path".into()))?;
        let len = i32::try_from(text.len()).map_err(|_| Error("path too long".into()))?;
        let mut payload = len.to_le_bytes().to_vec();
        payload.extend_from_slice(text.as_bytes());
        payload.extend_from_slice(self.bindings().as_bytes());
        let out = call(&self.registry, Op::Load, 0, &payload, 0.)?;
        Ok(Plugin {
            path,
            host: self.clone(),
            id: out.id,
            logs: out.logs,
        })
    }
}

/// A live instance of one script or directory. Its managed state lasts until
/// drop or a successful reload. All plugins share a serialized .NET runtime.
pub struct Plugin {
    host: CSharp,
    path: PathBuf,
    id: i64,
    logs: Vec<String>,
}

impl fmt::Debug for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugin")
            .field("path", &self.path)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Plugin {
    /// Compile and run the top-level C# code once. Scripts run with the
    /// privileges of this process: never load untrusted files or directories.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        CSharp::new().load(path)
    }

    /// Invoke a synchronous delegate registered via `Host.Export` in C#.
    /// Arguments are a tuple (`()` for none, `(value,)` for one). Both the
    /// argument and return types are checked before invoking the delegate.
    pub fn call<R: ReturnValue>(&mut self, name: &str, args: impl Arguments) -> Result<R, Error> {
        let request = interop::request::<R>(name, args)?;
        let out = call(&self.host.registry, Op::Call, self.id, &request, 0.)?;
        let value = interop::response(&out.result)?;
        self.logs = out.logs;
        Ok(value)
    }

    /// Run the registered C# callbacks with elapsed time in seconds.
    pub fn update(&mut self, dt: f32) -> Result<(), Error> {
        self.logs = call(&self.host.registry, Op::Update, self.id, &[], dt)?.logs;
        Ok(())
    }

    /// Replace this instance only if compilation and initialization succeed.
    /// Side effects outside the plugin (e.g. file writes) aren't rolled back.
    pub fn reload(&mut self) -> Result<(), Error> {
        *self = self.host.load(&self.path)?;
        Ok(())
    }

    /// Messages from Host.Log during the most recent successful call.
    pub fn logs(&self) -> &[String] {
        &self.logs
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = call(&self.host.registry, Op::Release, self.id, &[], 0.);
    }
}
