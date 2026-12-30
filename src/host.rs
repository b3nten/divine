//! The only native interop in the prototype. Signatures follow the .NET 10
//! hostfxr.h and coreclr_delegates.h headers, then managed/ABI.md.
use crate::{Error, interop::Registry};
use libloading::Library;
use std::{
    cell::RefCell,
    ffi::{OsStr, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{Mutex, OnceLock},
};

#[cfg(windows)]
type Char = u16;
#[cfg(not(windows))]
type Char = u8;

fn native(s: &OsStr) -> Vec<Char> {
    #[cfg(windows)]
    let mut v: Vec<_> = {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().collect()
    };
    #[cfg(not(windows))]
    let mut v = s.as_encoded_bytes().to_vec();
    v.push(0);
    v
}

#[repr(C)]
struct InitParams {
    size: usize,
    host_path: *const Char,
    dotnet_root: *const Char,
}

type Handle = *mut c_void;
type Init = unsafe extern "C" fn(*const Char, *const InitParams, *mut Handle) -> i32;
type GetDelegate = unsafe extern "C" fn(Handle, i32, *mut Handle) -> i32;
type Close = unsafe extern "C" fn(Handle) -> i32;
type LoadAssembly = unsafe extern "system" fn(
    *const Char,
    *const Char,
    *const Char,
    *const Char,
    Handle,
    *mut Handle,
) -> i32;
type Emit = unsafe extern "C" fn(Handle, i32, *const u8, i32);
type Invoke = unsafe extern "C" fn(Handle, *const u8, i32, *mut *const u8) -> i32;
type Dispatch = unsafe extern "C" fn(
    i32,
    i64,
    *const u8,
    i32,
    f32,
    Handle,
    Emit,
    Invoke,
    *const *mut u8,
    i32,
    i32,
    *const u64,
    *const *mut u8,
    i32,
) -> i64;

struct Runtime {
    _hostfxr: Library,
    dispatch: Dispatch,
}

fn check(action: &str, code: i32) -> Result<(), Error> {
    if code < 0 {
        return Err(Error(format!("{action} failed (0x{code:08x})")));
    }
    Ok(())
}

fn initialize() -> Result<Runtime, Error> {
    let bundle = crate::bundle_dir();
    let root = bundle.join("runtime");
    let library = root
        .join("host/fxr")
        .join(env!("RUST_CS_NET_VERSION"))
        .join(libloading::library_filename("hostfxr"));
    let config = native(
        bundle
            .join("managed/RustCS.Bridge.runtimeconfig.json")
            .as_os_str(),
    );
    let assembly = native(bundle.join("managed/RustCS.Bridge.dll").as_os_str());
    let root = native(root.as_os_str());
    let params = InitParams {
        size: size_of::<InitParams>(),
        host_path: ptr::null(),
        dotnet_root: root.as_ptr(),
    };
    let mut context = ptr::null_mut();
    let mut loader = ptr::null_mut();
    let mut entry = ptr::null_mut();
    const LOAD_ASSEMBLY_AND_GET_FUNCTION_POINTER: i32 = 5;
    const UNMANAGED_CALLERS_ONLY: *const Char = usize::MAX as *const Char;
    // SAFETY: The private bundle is part of the trusted application. Strings are
    // platform-encoded and NUL terminated, and the library stays loaded forever.
    unsafe {
        let lib =
            Library::new(&library).map_err(|e| Error(format!("{}: {e}", library.display())))?;
        let init = lib
            .get::<Init>(b"hostfxr_initialize_for_runtime_config")
            .map_err(symbol_error)?;
        let get = lib
            .get::<GetDelegate>(b"hostfxr_get_runtime_delegate")
            .map_err(symbol_error)?;
        let close = lib.get::<Close>(b"hostfxr_close").map_err(symbol_error)?;
        check(
            "initialize CoreCLR",
            init(config.as_ptr(), &params, &mut context),
        )?;
        let result = get(context, LOAD_ASSEMBLY_AND_GET_FUNCTION_POINTER, &mut loader);
        close(context);
        check("get assembly loader", result)?;
        if loader.is_null() {
            return Err(Error("null assembly loader".into()));
        }
        let load: LoadAssembly = std::mem::transmute(loader);
        check(
            "load RustCS.Bridge.DispatchV15",
            load(
                assembly.as_ptr(),
                native(OsStr::new("RustCS.Bridge, RustCS.Bridge")).as_ptr(),
                native(OsStr::new("DispatchV15")).as_ptr(),
                UNMANAGED_CALLERS_ONLY,
                ptr::null_mut(),
                &mut entry,
            ),
        )?;
        if entry.is_null() {
            return Err(Error("null bridge entry point".into()));
        }
        Ok(Runtime {
            _hostfxr: lib,
            dispatch: std::mem::transmute::<Handle, Dispatch>(entry),
        })
    }
}

fn symbol_error(e: libloading::Error) -> Error {
    Error(format!("load hostfxr API: {e}"))
}

#[derive(Default)]
pub(crate) struct Outcome {
    pub id: i64,
    pub logs: Vec<String>,
    pub result: Vec<u8>,
}

struct Context<'a> {
    registry: &'a Registry,
    outcome: Outcome,
    errors: Vec<String>,
    // Rust owns the current host reply until the next invocation or return.
    reply: Vec<u8>,
}

unsafe extern "C" fn emit(context: Handle, kind: i32, data: *const u8, len: i32) {
    // SAFETY: synchronous callback with a live Context; C# pins the buffer
    // during this call. An empty fixed array may have a null pointer.
    let ctx = unsafe { &mut *context.cast::<Context<'_>>() };
    let bytes = if len <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len as usize) }
    };
    match kind {
        0 => ctx
            .outcome
            .logs
            .push(String::from_utf8_lossy(bytes).into_owned()),
        2 => ctx.outcome.result.extend_from_slice(bytes),
        _ => ctx.errors.push(String::from_utf8_lossy(bytes).into_owned()),
    }
}

unsafe extern "C" fn invoke(
    context: Handle,
    data: *const u8,
    len: i32,
    out: *mut *const u8,
) -> i32 {
    if data.is_null() || len <= 0 || out.is_null() {
        return 0;
    }
    // SAFETY: same synchronous contract as emit. Managed code supplies a valid
    // out pointer and consumes the response before invoking us again.
    let ctx = unsafe { &mut *context.cast::<Context<'_>>() };
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    let reply = catch_unwind(AssertUnwindSafe(|| ctx.registry.invoke(bytes)));
    let (sign, bytes) = match reply {
        Ok(Ok(bytes)) => (1, bytes),
        Ok(Err(error)) => (-1, error.0.into_bytes()),
        Err(panic) => {
            // Even dropping a custom panic payload can run user code.
            if !panic.is::<String>() && !panic.is::<&str>() {
                std::mem::forget(panic);
            }
            (-1, b"Rust host callback panicked".to_vec())
        }
    };
    let Ok(len) = i32::try_from(bytes.len()) else {
        return 0;
    };
    ctx.reply = bytes;
    unsafe { *out = ctx.reply.as_ptr() };
    sign * len
}

#[derive(Clone, Copy)]
pub(crate) enum Op {
    Load = 1,
    Update = 2,
    Release = 3,
    Call = 4,
    Probe = 5,
    LoadIfCurrent = 6,
    Batch = 7,
    ValidateBatch = 8,
    EcsManifest = 9,
    EcsStartup = 10,
    EcsInput = 11,
    EcsMessages = 12,
    EcsObserver = 13,
}

thread_local! {
    // Never take the process-wide runtime mutex recursively. A callback may
    // drop another plugin; defer that release until after returning to Rust.
    static DEFERRED: RefCell<Option<Vec<i64>>> = const { RefCell::new(None) };
}

pub(crate) fn call(
    registry: &Registry,
    op: Op,
    id: i64,
    bytes: &[u8],
    dt: f32,
) -> Result<Outcome, Error> {
    dispatch(registry, op, id, bytes, dt, Columns::default())
}

#[derive(Default)]
struct Columns {
    data: *const *mut u8,
    width: i32,
    count: i32,
    entities: *const u64,
    resources: *const *mut u8,
    resource_count: i32,
}

// The caller verifies equal lengths, byte limits, descriptors and the safety
// contract of Plugin::call_batch. Neither address is integer-encoded.
pub(crate) unsafe fn batch<W: crate::CSharpPod, R: crate::CSharpPod>(
    registry: &Registry,
    id: i64,
    bytes: &[u8],
    dt: f32,
    writable: &mut [W],
    readable: &[R],
) -> Result<Outcome, Error> {
    let data = [
        writable.as_mut_ptr().cast(),
        readable.as_ptr().cast_mut().cast(),
    ];
    let columns = Columns {
        data: data.as_ptr(),
        width: 2,
        count: i32::try_from(writable.len()).map_err(|_| Error("too many batch rows".into()))?,
        ..Columns::default()
    };
    dispatch(registry, Op::Batch, id, bytes, dt, columns)
}

/// Caller guarantees each present column covers all rows of the declared layout,
/// and all column and resource accesses respect the checked borrow modes.
pub(crate) unsafe fn dynamic_batch(
    registry: &Registry,
    id: i64,
    bytes: &[u8],
    dt: f32,
    addresses: &[*mut u8],
    rows: (i32, *const u64),
    resources: &[*mut u8],
) -> Result<Outcome, Error> {
    dispatch(
        registry,
        Op::Batch,
        id,
        bytes,
        dt,
        Columns {
            data: if addresses.is_empty() {
                ptr::null()
            } else {
                addresses.as_ptr()
            },
            width: i32::try_from(addresses.len()).map_err(|_| Error("too many columns".into()))?,
            count: rows.0,
            entities: rows.1,
            resources: if resources.is_empty() {
                ptr::null()
            } else {
                resources.as_ptr()
            },
            resource_count: i32::try_from(resources.len())
                .map_err(|_| Error("too many resources".into()))?,
        },
    )
}

// Checks that the loaded plugin has this named batch export with exactly these
// descriptors. Does not invoke its handler.
pub(crate) fn validate_batch(registry: &Registry, id: i64, bytes: &[u8]) -> Result<Outcome, Error> {
    call(registry, Op::ValidateBatch, id, bytes, 0.)
}

fn dispatch(
    registry: &Registry,
    op: Op,
    id: i64,
    bytes: &[u8],
    dt: f32,
    columns: Columns,
) -> Result<Outcome, Error> {
    static RUNTIME: OnceLock<Result<Mutex<Runtime>, Error>> = OnceLock::new();
    let runtime = RUNTIME
        .get_or_init(|| initialize().map(Mutex::new))
        .as_ref()
        .map_err(Clone::clone)?;
    let len = i32::try_from(bytes.len()).map_err(|_| Error("bridge payload too large".into()))?;
    if DEFERRED.with_borrow(Option::is_some) {
        if matches!(op, Op::Release) {
            DEFERRED.with_borrow_mut(|queue| queue.as_mut().unwrap().push(id));
            return Ok(Outcome::default());
        }
        return Err(Error("cannot re-enter C# from a host callback".into()));
    }
    let guard = runtime.lock().unwrap();
    DEFERRED.set(Some(Vec::new()));
    let mut ctx = Context {
        registry,
        outcome: Outcome::default(),
        errors: Vec::new(),
        reply: Vec::new(),
    };
    // SAFETY: bytes, ctx and any borrowed columns outlive synchronous dispatch.
    // Batch callers guarantee live, disjoint column and resource borrows.
    // Both callbacks run synchronously, never concurrently or recursively.
    let result = unsafe {
        (guard.dispatch)(
            op as i32,
            id,
            bytes.as_ptr(),
            len,
            dt,
            (&raw mut ctx).cast(),
            emit,
            invoke,
            columns.data,
            columns.width,
            columns.count,
            columns.entities,
            columns.resources,
            columns.resource_count,
        )
    };
    let deferred = DEFERRED.take().unwrap();
    drop(guard);
    if !deferred.is_empty() {
        let empty = Registry::default();
        for id in deferred {
            let _ = call(&empty, Op::Release, id, &[], 0.);
        }
    }
    if result < 0 {
        if ctx.errors.is_empty() {
            return Err(Error(format!("bridge failed: {result}")));
        }
        return Err(Error(ctx.errors.join("\n")));
    }
    ctx.outcome.id = result;
    Ok(ctx.outcome)
}
