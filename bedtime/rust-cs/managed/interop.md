# Typed calls (bridge v20)

See [ABI.md](ABI.md) for dispatch operations and callback lifetimes. A script export invocation (op 4) and a call back into Rust (`invoke`) use the same wire format. This is a control interface for scalar and struct values, not a bulk ECS data transport.

- **Request**: length-prefixed name, expected return descriptor, one byte argument count (0–4), then each argument as a type descriptor followed immediately by its value. No trailing bytes.
- **Response**: return descriptor followed by its value. For `void` the response is just `v`.
- **Descriptors**: one-byte scalar tag, or `S` followed by a length-prefixed canonical [struct schema](structs.md). Struct fields are encoded in declaration order without additional tags. A schema beginning with `@` is a [Rust-owned object handle](objects.md), encoded as a single `ulong` rather than inline fields.
- **Tags**: ASCII `v` void (return only), `b` bool (one byte 0 or 1), `i` int, `u` uint, `l` long, `L` ulong, `e` opaque ECS entity token (eight bytes, distinct from ulong), `f` float, `d` double, `s` string. Numbers are little-endian. Strings are non-null UTF-8 prefixed by a little-endian signed i32 byte length, not `BinaryWriter.Write(string)`.
- **Callback**: `invoke(context, request, length, &reply)` returns a positive reply length on success, a negative byte count for UTF-8 errors, or zero for a protocol failure. Rust owns the reply until the next invoke or dispatch return. C# consumes it immediately.

Both sides check all tags, arity and expected result **before** invoking user code. There is no implicit numeric conversion across the boundary. Startup binds C# delegates by exact export name. The Rust registry keys use ASCII snake_case; generated wrappers expose PascalCase and pass the original key to `ScriptHost.Invoke`.

[`src/interop.rs`](../src/interop.rs) handles Rust type inference, signature metadata and encoding. [`src/bindings.rs`](../src/bindings.rs) renders the wrappers and IDE stubs from that metadata. The generated `RustCS.Host` lives in the script assembly, forwarding to `RustCS.ScriptHost` in the shared bridge. No script assembly types should be held in the bridge after release.

### Shared values

Tag `t` carries a little-endian u64 interned string ID. Shared storage requests use a reserved i32 name length of -1 and a one-byte operation. Op 1 consumes the remaining bytes as UTF-8 and returns the ID. Op 2 consumes exactly one ID and returns i32-length-prefixed UTF-8. Errors use the normal callback error path. Nonzero IDs are unique across stores and only resolve in their originating store.

Tag `a` carries a little-endian u64 host asset key. Zero means no asset. The host resolves keys in a typed registry and owns the underlying handles.

### Collections

Tag `k` carries a little-endian u64 collection ID. Shared ops 10–23 carry an ID and a length-prefixed UTF-8 signature followed by the operation payload. Signatures use `V<element>` or `M<key>|<value>`. Elements use decimal byte width, a colon and the scalar tag, enum schema or canonical record schema. For example, `M8:t|4:i` stores shared string keys and signed 32-bit values. Check the complete signature before accessing a collection. Values use fixed-width bytes with zeroed padding. Keys use canonical scalar bytes.

| Op | Request after signature | Success reply |
| --- | --- | --- |
| 10 create | ID zero, followed by zero or more reference offsets (see below) | New u64 ID |
| 11 count | Empty | i32 count |
| 12 append | Zero or more vector elements | 1 |
| 13 get | i32 index | Element |
| 14 set | i32 index and element | 1 |
| 15 remove at | i32 index | 1 |
| 16 put | Key and value | 1 |
| 17 find | Key | Boolean followed by value if present |
| 18 remove | Key | Boolean indicating removal |
| 19 clear | Empty | 1 |
| 20 release | Empty | 1 |
| 21 snapshot | Empty | 1 followed by vector contents or map keys |
| 22 put range | Zero or more key/value pairs | 1 |
| 23 entries | Empty | 1 followed by unordered key/value pairs |

Op 10 supplies a sorted list of u32 byte offsets and one boolean per offset (false for a string, true for a collection) within one vector element or map value. Rust checks alignment, separation and bounds. The map key signature identifies shared string keys separately. Rust-created collections derive equivalent offsets from POD metadata. Offsets allow tracing through nested records without reading numeric data as references.

Booleans and the success marker occupy one byte. An empty snapshot has only the marker.
