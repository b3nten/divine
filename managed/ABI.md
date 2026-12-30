# Script bridge ABI v2

The Rust host loads `RustCS.Bridge.dll` through `hostfxr` and requests `RustCS.Bridge, RustCS.Bridge` / `DispatchV2` with `UNMANAGEDCALLERSONLY_METHOD`. The entry point name is versioned: changing a parameter without changing that name could make a stale bundle unsafe to load.

```cs
[UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
public static unsafe long DispatchV2(int op, long id, byte* payload, int len, float dt, void* context,
    delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emit,
    delegate* unmanaged[Cdecl]<void*, byte*, int, byte**, int> invoke)
```

All calls are synchronous. Rust serializes entry across the process; no same-thread re-entry. Never block a callback waiting for another thread to enter the runtime. The managed bridge clears its thread-local pointers in `finally`. Neither side unwinds across the boundary. Errors use emit kind 1 and a negative status. Only trusted scripts are supported.

| op | input | success |
|---|---|---|
| 1: load | length-prefixed absolute path, then the remaining bytes as UTF-8 `Host` source | positive plugin ID after successful startup |
| 2: update | plugin ID, `dt` in seconds | 0 |
| 3: release | plugin ID | 0 after removing registrations and requesting unload |
| 4: call script export | plugin ID, [typed request](interop.md) | 0 with one kind-2 response |

Rust owns `payload` for the call; `len` is its byte length, zero for 2 and 3. The opaque context belongs to Rust and is passed unchanged to `emit` and `invoke`. Both callbacks are synchronous and may run only on the calling thread during dispatch. `emit(context, kind, data, length)` borrows `length` bytes from .NET: 0 UTF-8 log, 1 UTF-8 error, 2 typed result. `invoke` calls back into the registry captured at load time; see [interop.md](interop.md) for byte format and reply lifetime.

Reload is implemented in Rust: load a new candidate, replace only on success, then release the previous ID. It does not undo external effects of startup. The desktop backend uses collectible contexts, Roslyn and reflection. A future static backend can reuse registration and the typed protocol, but will need generated entry points in place of loading managed assemblies at runtime.
