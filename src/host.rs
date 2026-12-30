//! The only native interop in the prototype. Signatures follow the .NET 10
//! hostfxr.h and coreclr_delegates.h headers, then managed/ABI.md.
use crate::Error;
use libloading::Library;
use std::{
    ffi::{OsStr, c_void},
    path::Path,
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
type Dispatch = unsafe extern "C" fn(i32, i64, *const u8, i32, f32, Handle, Emit) -> i64;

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
            "load RustCS.Bridge.Dispatch",
            load(
                assembly.as_ptr(),
                native(OsStr::new("RustCS.Bridge, RustCS.Bridge")).as_ptr(),
                native(OsStr::new("Dispatch")).as_ptr(),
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
struct Output {
    logs: Vec<String>,
    errors: Vec<String>,
}

unsafe extern "C" fn emit(context: Handle, kind: i32, data: *const u8, len: i32) {
    // SAFETY: synchronous callback with a live Output, and UTF-8 bytes pinned
    // only for the call. A zero-length fixed C# array may have a null pointer.
    let output = unsafe { &mut *context.cast::<Output>() };
    let bytes = if len <= 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, len as usize) }
    };
    let messages = if kind == 0 {
        &mut output.logs
    } else {
        &mut output.errors
    };
    messages.push(String::from_utf8_lossy(bytes).into_owned());
}

pub(crate) enum Op {
    Load = 1,
    Update = 2,
    Release = 3,
}

pub(crate) fn call(
    op: Op,
    id: i64,
    path: Option<&Path>,
    dt: f32,
) -> Result<(i64, Vec<String>), Error> {
    static RUNTIME: OnceLock<Result<Mutex<Runtime>, Error>> = OnceLock::new();
    let runtime = RUNTIME
        .get_or_init(|| initialize().map(Mutex::new))
        .as_ref()
        .map_err(Clone::clone)?;
    let (path, len) = match path {
        Some(p) => {
            let s = p
                .to_str()
                .ok_or_else(|| Error("expected a UTF-8 script path".into()))?;
            (
                s.as_ptr(),
                i32::try_from(s.len()).map_err(|_| Error("path too long".into()))?,
            )
        }
        None => (ptr::null(), 0),
    };
    let mut output = Output::default();
    let guard = runtime.lock().unwrap();
    // SAFETY: the bridge only borrows path and output for this call. The mutex
    // serializes all access to the managed plugin registry, including releases.
    let result =
        unsafe { (guard.dispatch)(op as i32, id, path, len, dt, (&raw mut output).cast(), emit) };
    if result < 0 {
        if output.errors.is_empty() {
            return Err(Error(format!("bridge failed: {result}")));
        }
        return Err(Error(output.errors.join("\n")));
    }
    Ok((result, output.logs))
}
