# Borrowed batch calls (bridge v20)

The first ECS-oriented call shape is one writable column and one read-only column, with the same element count and a float step. `#[repr(C)] #[derive(Clone, Copy, CSharpPod)]` on a nonempty named Rust struct also derives CSharpType. Use public i32, u32, i64, u64, f32, f64, PodBool, EntityId, StringId, AssetId, CollectionId or nested CSharpPod fields, with no padding or special alignment at any level. `cs.register_pod::<Position>()?` registers it; ordinary by-value calls still work. Generated C# uses Explicit StructLayout with Size and FieldOffset on all fields. IDE source has the same layout and API. Runtime structs also carry `[global::RustCS.RustPodAttribute("Position{X:f,Y:f}")]` with the exact existing `RustValueAttribute` schema, and the usual value codecs.

```cs
Host.ExportBatch<Position, Velocity>("move", (positions, velocities, dt) => {
    for (int i = 0; i < positions.Length; i++) positions[i].X += velocities[i].X * dt;
});
```

Generated Host forwards to `ScriptHost.ExportBatch<W, R>(string name, System.Action<System.Span<W>, System.ReadOnlySpan<R>, float> callback) where W : unmanaged where R : unmanaged`. Batch delegates are registered during startup only, named uniquely across ordinary and batch exports of one plugin. Validate async handlers, RustPodAttribute, explicit managed layout, size, contiguous offsets, field names and nested layouts once at registration. Build descriptor from actual fields (offset order), validate schema matches attribute, no static references to collectible types. At call time match both descriptors in order *before* constructing spans; no DynamicInvoke for spans. Do not retain pointers; clear registrations on release/startup failure.

`DispatchV20` accepts a borrowed array of column pointers, its width and a shared row count. Ordinary two-column calls use width 2. See [ECS queries](ecs.md) for other shapes. **Op 7** input: plugin id, dt, both borrowed pointers and shared element count, payload = three consecutive i32-byte-length-prefixed UTF-8 strings: export name, writable descriptor, readable descriptor. Descriptor is `<canonical schema>/<sizeof in decimal>/<comma-separated byte offsets in decimal>`, e.g. `Position{X:f,Y:f}/8/0,4`. No trailing bytes. Status 0 on success, negative + emit error on failure; normal logs and host callbacks work. Reject negative lengths, null buffers for nonempty input, byte sizes above i32::MAX per column, mismatches, or missing registrations. Zero-length spans valid.

**Op 8** validates the same three strings against the current plugin's registered batch without invoking it or supplying columns. `Plugin::require_batch` caches a successful contract and rechecks each candidate before replacing an instance. Rust checks the exact pair of type IDs before reusing the encoded request.

Rust calls `unsafe { plugin.call_batch("move", &mut positions, &velocities, dt) }?;`. Both slices have equal lengths. Borrowed synchronous call only; no escape, no mutation of the read-only data, no aliasing or concurrent access contrary to Rust borrows (including via callbacks). Only run trusted scripts honoring these conditions. Direct writes are visible even if a handler throws; no rollback. No pinning, per-row serialization or copy of either column.

Rust `PodBool` is a transparent byte wrapper. Its C# field is `bool` (schema `b`). All byte patterns are valid for the wrapper, and by-value codecs use canonical 0/1. Rust `bool` stays excluded from raw writable PODs.
