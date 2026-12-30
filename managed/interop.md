# Typed calls (bridge v3)

See [ABI.md](ABI.md) for dispatch operations and callback lifetimes. A script export invocation (op 4) and a call back into Rust (`invoke`) use the same wire format. This is a control interface for a few scalar values, not a bulk ECS data transport.

- **Request**: length-prefixed name, one byte expected return tag, one byte argument count (0–4), then each argument as a one-byte type tag followed immediately by its value. No trailing bytes.
- **Response**: one byte return tag followed by its value. For `void` the response is just `v`.
- **Tags**: ASCII `v` void (return only), `b` bool (one byte 0 or 1), `i` int, `u` uint, `l` long, `L` ulong, `f` float, `d` double, `s` string. Numbers are little-endian. Strings are non-null UTF-8 prefixed by a little-endian signed i32 byte length, not `BinaryWriter.Write(string)`.
- **Callback**: `invoke(context, request, length, &reply)` returns a positive reply length on success, a negative byte count for UTF-8 errors, or zero for a protocol failure. Rust owns the reply until the next invoke or dispatch return. C# consumes it immediately.

Both sides check all tags, arity and expected result **before** invoking user code. There is no implicit numeric conversion across the boundary. Startup binds C# delegates by exact export name. The Rust registry keys use ASCII snake_case; generated wrappers expose PascalCase and pass the original key to `ScriptHost.Invoke`.

[`src/interop.rs`](../src/interop.rs) handles Rust type inference, signature metadata and encoding. [`src/bindings.rs`](../src/bindings.rs) renders the wrappers and IDE stubs from that metadata. The generated `RustCS.Host` lives in the script assembly, forwarding to `RustCS.ScriptHost` in the shared bridge. No script assembly types should be held in the bridge after release.
