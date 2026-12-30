# Prototype bridge v1

Rust loads `RustCS.Bridge.dll` next to `Microsoft.CodeAnalysis.dll` and `Microsoft.CodeAnalysis.CSharp.dll` in `bundle/managed/`, via hostfxr's load_assembly_and_get_function_pointer. .NET 10, csc with /unsafe /nullable:enable /target:library, no implicit usings. Type `RustCS.Bridge, RustCS.Bridge`, static `Dispatch`, `[UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]`.

```cs
public static unsafe long Dispatch(int op, long id, byte* path, int len, float dt, void* context, delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emit)
```

* 1: load from absolute UTF-8 file or directory (len bytes), run synchronous top-level statements once, return positive unique id. Directory recursively includes .cs files except bin, obj and .git, deterministic order, one entry point. Scripts use `using RustCS; Host.Log(string); Host.OnUpdate(Action<float>);`. Ordinary C# console compilation, no async entry points.
* 2: update id, call its registered handlers with dt seconds, return 0.
* 3: release id and request collectible unload, return 0. No managed refs may survive in bridge.
* Negative return means failure. Never unwind across boundary. Emit `emit(context, kind, utf8, length)` synchronously on calling thread only, kind 0 log, 1 error (including path + location for compiler errors). Do not retain pointers after return. Other than load, path is null/0. Rust serializes all dispatch calls and buffers emitted text.
* Reload is Rust-side: load candidate, swap if successful, release old id. No state migration. Trusted scripts only.
