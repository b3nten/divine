# Script bridge ABI v14

The Rust host loads `RustCS.Bridge.dll` through `hostfxr` and requests `RustCS.Bridge, RustCS.Bridge` / `DispatchV14` with `UNMANAGEDCALLERSONLY_METHOD`. The entry point name is versioned: changing a parameter without changing that name could make a stale bundle unsafe to load.

```cs
[UnmanagedCallersOnly(CallConvs = new[] { typeof(CallConvCdecl) })]
public static unsafe long DispatchV14(int op, long id, byte* payload, int len, float dt, void* context,
    delegate* unmanaged[Cdecl]<void*, int, byte*, int, void> emit,
    delegate* unmanaged[Cdecl]<void*, byte*, int, byte**, int> invoke,
    void** columns, int width, int count, ulong* entities, void** resources, int resourceCount)
```

All calls are synchronous. Rust serializes entry across the process; no same-thread re-entry. Never block a callback waiting for another thread to enter the runtime. The managed bridge clears its thread-local pointers in `finally`. Neither side unwinds across the boundary. Errors use emit kind 1 and a negative status. Only trusted scripts are supported.

| op | input | success |
|---|---|---|
| 1: load | length-prefixed absolute path, then the remaining bytes as UTF-8 `Host` source | positive plugin ID after successful startup; kind 2 = 32-byte fingerprint + one cache-hit byte (0 or 1) |
| 2: update | plugin ID, `dt` in seconds | 0 |
| 3: release | plugin ID | 0 after removing registrations and requesting unload |
| 4: call script export | plugin ID, [typed request](interop.md) | 0 with one kind-2 response |
| 5: probe | same payload as 1 | 0, kind 2 = 32-byte fingerprint only; no compile, startup or cache mutation |
| 6: conditional load | expected 32-byte fingerprint followed by op 1 payload | like op 1 if snapshot matches, otherwise 0 with no result and no side effects |
| 7: [batch](batches.md) | plugin ID, name and two query descriptor fields, optional [resource descriptors](ecs.md), `dt` and borrowed data | 0 after the synchronous span callback returns |
| 8: check batch | plugin ID, name and all descriptors (same payload as 7) | 0 if the named batch export exists with exactly those descriptors; no callback invocation |
| 9: [ECS manifest](ecs.md) | plugin ID | 0 with a kind-2 UTF-8 schema and update contract |
| 10: [ECS startup](ecs.md) | plugin ID | 0 with a kind-2 buffer of initial spawn requests and resource values |
| 11: [ECS input](ecs.md#frame-input) | plugin ID and one versioned frame snapshot | 0 after validation and installation for that instance |
| 12: [ECS messages](ecs.md#buffered-messages) | plugin ID, system, descriptor and packed records | 0 after replacing the selected inbox |
| 13: [ECS observer](ecs.md#events-and-observers) | plugin ID, observer name, event descriptor and one record | 0 with optional kind-2 commands |

Only op 7 uses the last six arguments. The read-only pointer array `columns` contains `width` entries in query order. The host passes null for filters and absent optional columns. A query-free call uses zero columns and rows. Ordinary typed batches always pass two entries in writable, readable order. Dynamic calls may supply `count` borrowed, read-only entity tokens and receive [deferred command bytes](mixed.md) via kind 2. Other calls supply null pointers and zero. The host must keep all column, entity and resource pointers alive and uphold their Rust borrows until dispatch returns. The resource array is read-only. Each entry points to one checked value with the declared access mode. An error does not roll back writes.

The fingerprint covers generated bindings, ordered source paths and decoded contents of the exact in-memory snapshot used for compilation. Probes and loads share source discovery. An empty directory can be probed; a load with no sources is an error. Only successful compilations may cache PE/PDB bytes, never delegates or assemblies. Cache access is serialized by Rust; each load still initializes a fresh collectible instance. Rust polls at the host's frame boundary and debounces before conditional loading.

Rust owns `payload` for the call; `len` is its byte length, zero for 2 and 3. The opaque context belongs to Rust and is passed unchanged to `emit` and `invoke`. Both callbacks are synchronous and may run only on the calling thread during dispatch. `emit(context, kind, data, length)` borrows `length` bytes from .NET: 0 UTF-8 log, 1 UTF-8 error, 2 typed result. `invoke` calls back into the registry captured at load time; see [interop.md](interop.md) for byte format and reply lifetime.

Reload is implemented in Rust: load a new candidate, replace only on success, then release the previous ID. Required batch contracts are checked against the candidate with op 8 before replacing; a rejected candidate is released and the previous instance stays live. It does not undo external effects of startup. The desktop backend uses collectible contexts, Roslyn and reflection. A future static backend can reuse registration and the typed protocol, but will need generated entry points in place of loading managed assemblies at runtime.
