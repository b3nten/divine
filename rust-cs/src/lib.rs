//! In-process C# scripts for trusted desktop applications. See the README for
//! the directory layout and the synchronous RustCS.Host API.
// Allow the derive's `::rust_cs` path in this crate's own tests too.
#[cfg(test)]
extern crate self as rust_cs;

mod batch;
mod bindings;
mod ecs;
pub use ecs::{DynamicBatch, EntityId};
mod host;
mod interop;
mod reload;
mod shared;
mod store;
mod value;

pub use batch::{CSharpPod, PodBool};
pub use rust_cs_derive::{CSharpObject, CSharpPod, CSharpType, csharp};
pub use shared::{
    AssetId, CollectionId, CollectionKey, CollectionValue, SharedPin, SharedValues, StringId,
};
pub use store::{CSharpObject, Handle, ObjectStore};
pub use value::CSharpType;

// Expansion target for #[derive(CSharpType)]; not a stable manual codec API.
#[doc(hidden)]
pub mod __private {
    pub use crate::batch::{PodLayout, assert_pod_field};
    pub use crate::interop::{Cursor, Methods, ObjectMethods};
    pub use crate::value::{Field, field, read_field, write_field};
}

use reload::ReloadState;
use std::time::{Duration, Instant};

use host::{Op, call};
use interop::Registry;
pub use interop::{Arguments, HostFunction, ReturnValue};
use std::{
    fmt,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Error(pub(crate) String);

impl Error {
    /// Create an error with a display message.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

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
        #[cfg(target_os = "macos")]
        if let Some(contents) = exe
            .parent()
            .filter(|dir| dir.ends_with("Contents/MacOS"))
            .and_then(Path::parent)
        {
            let packaged = contents.join("Resources/rust-cs-bundle");
            if packaged.is_dir() {
                return packaged;
            }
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

    /// Expose a derived value type and its nested fields as C# structs. This
    /// is automatic for types used in registered Rust function signatures.
    pub fn register_type<T: CSharpType>(&mut self) -> Result<(), Error> {
        self.registry.register_type::<T>()
    }

    /// Register a shared column type for `Host.ExportBatch` and ordinary value calls.
    pub fn register_pod<T: CSharpPod>(&mut self) -> Result<(), Error> {
        self.register_type::<T>()
    }

    /// Register a Rust-owned type and its public `#[csharp]` methods. Repeated
    /// registrations on the same host return a clone of the original store.
    pub fn register_object_type<T: interop::ObjectMethods>(
        &mut self,
    ) -> Result<ObjectStore<T>, Error> {
        self.registry.register_object_type::<T>()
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

    /// Append trusted namespace or type declarations to runtime and editor bindings.
    /// The complete source participates in compilation and reload fingerprints.
    pub fn add_binding_source(&mut self, source: &str) {
        self.registry.binding_source.push_str(source);
        self.registry.binding_source.push('\n');
    }

    /// Return the C# source that will be compiled alongside user scripts.
    pub fn bindings(&self) -> String {
        bindings::source(&self.registry)
    }

    /// Write editor stubs in a script directory or beside a single .cs file.
    pub fn generate_project(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        bindings::project(&self.registry, path.as_ref())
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
        let mut host = self.clone();
        host.registry.shared = SharedValues::default();
        let out = call(&host.registry, Op::Load, 0, &payload, 0.)?;
        let (instance, hash) = Instance::from_load(&host.registry, out)?;
        let mut plugin = Plugin {
            path,
            host,
            payload,
            instance,
            watch: ReloadState::new(hash),
            batches: Vec::new(),
            manifest: None,
        };
        if self.registry.ecs {
            plugin.manifest = Some(plugin.read_manifest(plugin.instance.id)?);
        }
        Ok(plugin)
    }
}

/// A live instance of one script or directory. Its managed state lasts until
/// drop or a successful reload. All plugins share a serialized .NET runtime.
pub struct Plugin {
    host: CSharp,
    path: PathBuf,
    // Absolute path and generated bindings stay fixed across reloads.
    payload: Vec<u8>,
    instance: Instance,
    watch: ReloadState,
    // Batch signatures required by the host; checked on every replacement.
    batches: Vec<batch::BatchContract>,
    manifest: Option<String>,
}

struct Instance {
    id: i64,
    logs: Vec<String>,
    cache_hit: bool,
}

impl Instance {
    fn from_load(registry: &Registry, out: host::Outcome) -> Result<(Self, [u8; 32]), Error> {
        if out.id <= 0 || out.result.len() != 33 || out.result[32] > 1 {
            if out.id > 0 {
                let _ = call(registry, Op::Release, out.id, &[], 0.);
            }
            return Err(Error("invalid bridge load response".into()));
        }
        let hash = out.result[..32].try_into().unwrap();
        Ok((
            Self {
                id: out.id,
                logs: out.logs,
                cache_hit: out.result[32] == 1,
            },
            hash,
        ))
    }
}

impl fmt::Debug for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugin")
            .field("path", &self.path)
            .field("id", &self.instance.id)
            .finish_non_exhaustive()
    }
}

impl Plugin {
    /// Compile and run the top-level C# code once. Scripts run with the
    /// privileges of this process: never load untrusted files or directories.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        CSharp::new().load(path)
    }

    /// Access this instance's shared values. Compatible reloads retain them.
    pub fn shared_values(&self) -> &SharedValues {
        &self.host.registry.shared
    }

    /// Invoke a synchronous delegate registered via `Host.Export` in C#.
    /// Arguments are a tuple (`()` for none, `(value,)` for one). Both the
    /// argument and return types are checked before invoking the delegate.
    pub fn call<R: ReturnValue>(&mut self, name: &str, args: impl Arguments) -> Result<R, Error> {
        self.host.registry.check_call::<R, _>(&args)?;
        let request = interop::request::<R>(name, args)?;
        let out = call(
            &self.host.registry,
            Op::Call,
            self.instance.id,
            &request,
            0.,
        )?;
        let value = interop::response(&out.result)?;
        self.instance.logs = out.logs;
        Ok(value)
    }

    /// Run the registered C# callbacks with elapsed time in seconds.
    pub fn update(&mut self, dt: f32) -> Result<(), Error> {
        self.instance.logs = call(&self.host.registry, Op::Update, self.instance.id, &[], dt)?.logs;
        Ok(())
    }

    /// Replace this instance only if compilation, initialization and any
    /// [`Self::require_batch`] contracts succeed.
    /// Side effects outside the plugin (e.g. file writes) aren't rolled back.
    pub fn reload(&mut self) -> Result<(), Error> {
        let out = call(&self.host.registry, Op::Load, 0, &self.payload, 0.)?;
        self.install(out)
    }

    fn install(&mut self, out: host::Outcome) -> Result<(), Error> {
        let (candidate, hash) = Instance::from_load(&self.host.registry, out)?;
        if let Err(error) = self
            .validate_batches(candidate.id)
            .and_then(|()| self.validate_manifest(candidate.id))
        {
            let _ = call(&self.host.registry, Op::Release, candidate.id, &[], 0.);
            return Err(error);
        }
        self.watch.installed(hash);
        let old = std::mem::replace(&mut self.instance, candidate);
        let _ = call(&self.host.registry, Op::Release, old.id, &[], 0.);
        Ok(())
    }

    /// Configure how often [`Self::poll_reload`] scans sources and how long
    /// changes must remain stable. Defaults: 200 ms interval, 150 ms debounce.
    /// Use zero durations to check and apply changes on every poll.
    pub fn set_reload_timing(&mut self, interval: Duration, debounce: Duration) {
        self.watch.configure(interval, debounce);
    }

    /// Call at a frame boundary to opt into hot reloading. Returns `true` when
    /// a replacement has started, `false` if nothing was applied. Compilation,
    /// startup and required batch checks run synchronously. On error, keep
    /// updating the old plugin: the same broken revision is not retried until
    /// another edit or `reload()`.
    pub fn poll_reload(&mut self) -> Result<bool, Error> {
        let now = Instant::now();
        if !self.watch.due(now) {
            return Ok(false);
        }
        let probe = match call(&self.host.registry, Op::Probe, 0, &self.payload, 0.) {
            Ok(out) => out,
            Err(error) if self.watch.report_error(&error.0) => return Err(error),
            Err(_) => return Ok(false),
        };
        let hash = probe
            .result
            .try_into()
            .map_err(|_| Error("invalid source fingerprint".into()))?;
        if !self.watch.observe(now, hash) {
            return Ok(false);
        }
        // The editor can save again between the probe and the compile. Only
        // run startup if the snapshot still matches the debounced revision.
        let mut request = hash.to_vec();
        request.extend_from_slice(&self.payload);
        let out = call(&self.host.registry, Op::LoadIfCurrent, 0, &request, 0.)?;
        if out.id == 0 {
            self.watch.stale();
            return Ok(false);
        }
        self.install(out)?;
        Ok(true)
    }

    /// Whether the current instance reused cached assembly bytes. Startup
    /// always runs in a fresh context, including on a cache hit.
    pub fn cache_hit(&self) -> bool {
        self.instance.cache_hit
    }

    /// Messages from Host.Log during the most recent successful call.
    pub fn logs(&self) -> &[String] {
        &self.instance.logs
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let _ = call(&self.host.registry, Op::Release, self.instance.id, &[], 0.);
    }
}
