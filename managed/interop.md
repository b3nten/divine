# Typed calls: v2 integration contract

One trusted synchronous runtime, many isolated plugin instances. The Rust `CSharp` builder owns a `Registry` of `Fn + Send + Sync + 'static` host functions. `cs.load(path)` snapshots the registry and compiles one generated bindings tree alongside the script trees. `Plugin::load(path)` uses an empty registry. No callbacks are retained by .NET between Dispatch calls. Plugin method `call::<R>(name, args: impl Arguments)` returns `Result<R, Error>`; args are Rust tuples with 0–4 entries. Wrong signature must fail *before* executing a callback (including return type). Registration is explicit in both directions, with unique names. Rust host function names use ASCII lower_snake_case ([a-z][a-z0-9]* joined by single underscores), mapped to PascalCase, e.g. `get_x` -> `GetX`. Reject collisions, reserved built-ins Log, OnUpdate, Export, Host and Object methods. Script export names are arbitrary non-blank case-sensitive strings, unchanged.

### Wire

Extend Dispatch with a final callback parameter `delegate* unmanaged[Cdecl]<void*, byte*, int, byte**, int> invoke` (opaque context, request ptr, request byte length, out reply ptr). Rust returns a **positive** number of reply bytes for success, **negative** count of UTF-8 error bytes for failure. Zero is invalid. Reply pointer valid only until the next invoke or Dispatch return; C# copies/decodes immediately. No retained pointers. Catch exceptions/panics, forbid re-entry. Emit kind 0 log, 1 error, 2 binary result (exactly one for op 4). The existing path/len arguments become payload/len.

- Op 1 payload: `string` absolute path followed by raw UTF-8 generated `Host` source. Add this as `RustCS.Host.g.cs` syntax tree. Exclude `.rust-cs` dirs during source discovery. Op 2,3 unchanged.
- Op 4: invoke a script export. Payload is the same request format as invoking Rust. Successful result via emit kind 2. Other errors via normal kind 1 and negative status.
- Request: length-prefixed `string` name, one byte expected return tag, one byte arg count, then each arg as one byte type tag followed immediately by its value. No trailing bytes. Response: one byte tag followed by value. Tags ASCII: `v` void (result only, no value), `b` bool (one byte 0/1), `i` i32/int, `u` u32/uint, `l` i64/long, `L` u64/ulong, `f` f32/float, `d` f64/double, `s` String/string. All numbers little endian, strings non-null UTF-8 prefixed by little-endian signed i32 byte length.

### Managed and generated code

Bridge.cs provides public `RustCS.ScriptHost` (rename existing Host and its uses), with static `void Log(string message)`, `void OnUpdate(Action<float> callback)`, `void Export(string name, Delegate callback)` and `object? Invoke(string name, Type result, params object[] args)` for host calls. Validate exported signatures (no async/ref/out/unsupported types), startup registrations only, per-plugin ownership. Share the bridge assembly in collectible ALC. No public `Host` in Bridge.cs itself.

src/bindings.rs generates `namespace RustCS { public static class Host { ... } }` as a separate source tree. Wrappers for Log, OnUpdate, Export forward to ScriptHost. Typed generated methods call `ScriptHost.Invoke("original_rust_name", typeof(int), arg0, arg1)` cast result or discard for void. Use fully qualified types where needed. Optional IDE stubs have exactly same signatures, throw NotSupportedException, no bridge dependency. Generate `RustCS.Generated.csproj` in requested directory and `.rust-cs/Host.g.cs` only on explicit request, avoid overwriting user files. Runtime never reads either.

### Rust module contracts

Parent owns src/lib.rs, host.rs, tests, examples, docs. `crate::Error(pub(crate) String)` implements Debug, Clone, Display, std::error::Error. No new dependencies.

src/interop.rs owns wire codec, traits and registry. Expose `pub trait Arguments`, `pub trait ReturnValue` including `()`, `pub trait HostFunction<A, R>` inferred from typed closures. `pub(crate) struct Registry` derives Clone+Default; API `fn register<A,R>(&mut self, name: &str, f: impl HostFunction<A,R>) -> Result<(),Error>` (no other bounds), `fn invoke(&self, request: &[u8]) -> Result<Vec<u8>,Error>`, `fn signatures(&self) -> impl Iterator<Item=&Signature>` deterministic order. `pub(crate) struct Signature {pub name: String, pub method: String, pub args: Vec<&'static str>, pub result: &'static str}` where name is original and types are C# keywords. Free `pub(crate) fn request<R: ReturnValue>(name: &str, args: impl Arguments) -> Result<Vec<u8>,Error>` and `pub(crate) fn response<R: ReturnValue>(bytes: &[u8]) -> Result<R,Error>`. No unsafe code.

src/bindings.rs owns `pub(crate) fn source(registry: &crate::interop::Registry) -> String` and `pub(crate) fn project(registry: &crate::interop::Registry, dir: &std::path::Path) -> Result<(),crate::Error>`. Owner can add module tests. Parent exposes `CSharp::generate_project(&self, dir: impl AsRef<Path>) -> Result<(),Error>`.
