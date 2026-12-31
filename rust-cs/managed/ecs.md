# C#-declared components, resources and systems (bridge v20)

Opt-in `CSharp::enable_ecs(&mut self)` mode appends a generated Main to the Host source (included in the cache key) calling `global::RustCS.Ecs.Bootstrap.Register(global::System.Reflection.Assembly.GetExecutingAssembly());`. Scripts in this mode are classes/structs with no other Main or top-level statements. Source example:

```cs
using RustCS.Ecs;
[Component] public struct Health { public float Current; public float Maximum; }
[Component] public struct Regeneration { public float Rate; }
public static class Gameplay {
    [System(Schedule.Startup)] public static void Setup() {
        Commands.Spawn(new Health { Current = 10, Maximum = 100 }, new Regeneration { Rate = 3 });
    }
    [System(Schedule.Update)] public static void Regenerate(Query<Write<Health>, Read<Regeneration>> query, Time time) {
        foreach (var batch in query.Batches()) {
            var health = batch.Write<Health>();
            var regen = batch.Read<Regeneration>();
            for (int i = 0; i < health.Length; i++) health[i].Current += regen[i].Rate * time.DeltaSeconds;
        }
    }
}
```

## Manifest and reload

Op 9 of `DispatchV20` emits a kind-2 UTF-8 manifest with LF-terminated lines and no BOM. The host compares the entire manifest on reload before replacing the live instance. A compatible reload skips startup and keeps all Bevy values.

- Declare schemas in ordinal simple-name order across all kinds. Use `C\tHealth{Current:f,Maximum:f}/8/0,4\n` for a component, `N` for a [bound native component](mixed.md), `R` for a script resource, `S` for a Rust-owned resource, `M` for a message and `E` for an event. Names are unique across kinds. Field and type names match `[A-Z][A-Za-z0-9]*`. Both sides check the [numeric layout](batches.md), including size, alignment, offsets and absence of padding.
- Observer lines precede scheduled systems. System lines follow in dependency order with ordinal fully qualified names breaking ties. Startup callbacks use the same ordering algorithm but are executed separately. Each line has tab-separated fields for phase (`P` PreUpdate, `F` FixedUpdate, `U` Update, `L` PostUpdate), method name, two query fields and optional resource fields. Use empty query fields for a query-free system.
- For a required write followed by a required read with Time, the query fields hold the two component names. All other queries put `@` followed by one to eight pipe-separated terms in the first field and leave the second empty. Each term is a one-character mode followed by a simple component name. Modes are `W` write, `R` read, `w` optional write, `r` optional read, `+` with and `-` without. Require unique registered names and at least one `W`, `R` or `+`.
- Append one field per resource in parameter order. Prefix a writable name with `+` and a read-only name with `-`. Repeating a type is invalid. With resources or an extended query, append a final `T` when Time is present. For a standalone method with neither resources nor query append `V` and optionally `T`. The original two-name query with no resources implicitly receives Time. Append `I` after the time field if the method takes an Input parameter. Each update method accepts at most one Input.

Examples with escaped tabs and line endings follow.

```text
P\tControls.Check\t\t\tV\tI\n
U\tGame.Tick\t\t\t+GameState\t-Settings\tT\n
U\tGame.Move\tTransform\tVelocity\t-Settings\tT\n
U\tGameplay.Regenerate\tHealth\tRegeneration\n
F\tPhysics.Move\t@WPosition|WVelocity|rThrust|-Frozen\t\tT\n
```

## Shared layouts

The schema embeds each nested record inline, for example `Player{Local:Pose{Point:Vector2{X:f,Y:f},Scale:f},Id:i}/16/0,12`. The size and offsets after the slash describe the outer record. The bridge measures actual CLR field addresses and strides recursively. The host independently checks offsets, alignment and size, then indexes leaf fields by dotted paths. Both sides limit nesting to 32 record levels. The full recursive descriptor participates in preflight and reload.

Script-owned records use default sequential layout and public instance fields. Nested generated PODs retain their checked explicit layout. The supported System.Numerics vector and quaternion types use their actual instance fields. The adapter never reinterprets a Bevy math type as its System.Numerics counterpart.

Boolean leaves use tag `b`, size and alignment 1, and bytes 0 or 1. Script-owned records containing flags or entity tokens use natural field alignment and round their stride up to the largest field alignment. The host derives offsets recursively and checks the transmitted values. Managed writers explicitly clear gaps and validate flags. Incoming observer and reader records are checked before use. Native PODs remain padding-free.

Entity fields use tag `e`, size and alignment 8. Only the bridge's `RustCS.Ecs.Entity` is recognized as this scalar. Rust uses a transparent `EntityId` over u64 for shared memory, including zero for an empty reference. Resolve a nonempty token with Bevy's fallible bit conversion and check the entity generation in the originating world. A token never grants a borrow.

The leaf `a` stores an eight-byte opaque asset key. The leaf `t` stores an eight-byte StringId, with zero denoting empty text. Its backing store belongs to the plugin and survives assembly replacement.

A `k` leaf stores a CollectionId. Typed script collection fields use `!` followed by the uppercase hex encoding of their UTF-8 [collection signature](interop.md). Both have size and alignment 8. Changing the collection kind, keys, values or nested element layout changes the reload contract. The adapter propagates changes to all registered mutable owners at phase boundaries. An optional end-of-frame sweep traces retained tokens, including those in buffered messages and collections.

An inline `Option<T>` uses the ordinary nested schema `Option{HasValue:b,Value:<element>}` with CLR-checked offsets. Assign default to clear the flag and payload together.

A script enum leaf is `~<backing>:<name>;Member=value;...`. Flags use `^` instead of `~`. Members are sorted by ordinal name and use canonical decimal values. The backing tags are `c/C` (signed/unsigned 8-bit), `h/H` (16-bit), `i/u` (32-bit) and `l/L` (64-bit). Rust validates widths, ranges and ordering and exposes only the underlying integers. Enum fields permit natural alignment in script-owned records.

## Startup

Op 10 calls startup methods once during initial load. The kind-2 buffer starts with a little-endian i32 entity count and one record per spawn. Each record contains a positive i32 item count followed by each item's i32-length-prefixed UTF-8 name and i32-length-prefixed raw bytes. If the manifest declares any `R` resources, append exactly one further record containing every `R` resource once. Reject `S` entries in that record. Components and resources use separate schema maps. Validate names, sizes, uniqueness, completeness and end of input before touching the world.

The adapter registers each script-defined resource with its own world-local descriptor and inserts its value and Bevy's IsResource marker on a singleton entity. ScriptResources retains metadata only. Missing values are errors.

Generated `[NativeResource]` types use the checked POD descriptor and `S` tag. Validate against the builder's explicit resource mappings before installation. Bevy owns each value and its ID. Projected views use one typed buffer per system parameter, staged on first use and committed on exit for writable access. Read-only mappings reject mutable requests. A Rust type can bind only once across native components and resources to keep resource and query borrows disjoint.

## Frame input

If any method requests input, the adapter sends op 11 once in PreUpdate after InputSystems and reload, before running any script method. It replaces that instance's immutable snapshot only after validation. Identical frames reuse the previous object. A failed transfer stops dynamic work for that frame. The snapshot has no native references. All batches and fixed steps within the frame read the same values.

Version 1 uses little-endian numbers and no alignment padding. The order of keys, buttons and axes is defined in [Input.cs](Input.cs) and checked against the [Bevy adapter](../bevy/src/input.rs). Each digital byte uses bit 0 for pressed, bit 1 for just pressed and bit 2 for just released. The other five bits must be zero.

| Field | Wire representation |
|---|---|
| Format version | u8 equal to 1 |
| Keyboard and mouse | 194 key bytes followed by 5 mouse button bytes |
| Cursor | u8 presence flag (0 or 1), then two f32 coordinates, zero when absent |
| Motion and scroll | two f32 motion values, two f32 scroll values, u8 scroll unit (0 lines, 1 pixels) |
| Pads | nonnegative i32 count followed by exactly that many records |

Each 127-byte pad record contains the u64 Bevy entity bits, 19 digital bytes, 19 f32 analog button values and six f32 axes. The header is 230 bytes. Reject invalid flags, versions and lengths, including truncated or trailing records. Input membership in each system signature is part of the reload contract.

## Invocation

Ops 8 (preflight) and 7 (invoke) use the [batch payload](batches.md) with empty column descriptor strings for a query-free system. For an exact required write/read pair use the two full layout descriptors, independent of Time. For any other query use the extended syntax above with full layout descriptors replacing the names. Include filters in the signature. Append one length-prefixed string per resource containing the access prefix and full descriptor, in manifest order. Check every descriptor and reject trailing bytes. The bridge creates a typed dynamic method per system at load so stack-only views never require boxing.

Op 7 checks column array width, nullability and byte extents before creating any views. Filter pointers must be null. Missing optional data maps to an empty span. Required data covers the full row count. The host checks table membership and binds each present column directly, except the explicitly projected Transform. All writable columns receive Bevy change ticks before invocation.

Op 7 also receives a borrowed pointer array and count matching the resources. Each pointer is non-null, aligned and valid for one value. All IDs are distinct. Writable values are exclusive, read-only values shared, and no pointers may escape or be accessed through callbacks. Bevy marks mutable resources changed on dispatch. Query-free systems receive zero rows once per schedule invocation. Query systems run per nonempty matching table. Both can emit [deferred commands](mixed.md). Exceptions preserve writes and discard pending commands for the current schedule invocation and stop remaining dynamic work for the frame.

## Buffered messages

Append a tab-separated field for each message parameter in declaration order after any input field. Use `<Points` for a reader and `>Points` for a writer. A message type may occur only once per system.

Op 12 replaces one reader's inbox. Two i32-length-prefixed UTF-8 strings identify the system key and full message descriptor. The remaining bytes are zero or more packed records of exactly that layout. Reject unknown readers and partial records. Each system prepares fresh inboxes before any query calls.

Op 7 extends the [command stream](mixed.md) with tag 5 for publication (length-prefixed name and length-prefixed record) and tag 6 for consumption (length-prefixed name). Validate access and sizes before committing. After all tables succeed, advance only acknowledged cursors and publish writes in order to Bevy's `Messages<ScriptMessage>`. A read drains the current inbox across all tables. No acknowledgements or writes from a failed system survive. Earlier successful publications are independent of deferred structural commands.

## Events and observers

After the schema declarations, emit one `O` line per observer in ordinal order by fully qualified method name. The fields following `O` are the method name, simple event name and zero or more distinct message writer fields. For example, `O\tCombat.Reward\tHit\t>Points\n`. Method keys are unique across observers and scheduled systems.

Command tag 7 queues a trigger with an i32-length-prefixed event name followed by a length-prefixed event record. The adapter checks the layout and releases its instance lock and all ECS borrows before calling Bevy's `World::trigger`. Native code can trigger the same `ScriptEvent` directly.

Op 13 dispatches one observer. The payload contains two i32-length-prefixed UTF-8 strings (method key and full event descriptor), then exactly one packed event record. The bridge validates the key, descriptor and byte count before constructing `On<T>`. Observer output uses the op 7 command stream, with no reader acknowledgements. The Bevy observer queues each successful callback's actions for deferred application. A failed callback returns an error independently. The adapter caps nested script triggers at 32 levels.

## Enum states

A `G` manifest record uses the resource layout with one enum field named `Value`. Startup supplies its declared initial member in the resource payload. The system manifest appends `?EnumName=Member` tokens after message accesses, sorted by enum name. The host resolves these once to Bevy resource IDs and enum bytes. Conditions are conjunctive and checked before accessing a system's data or consuming messages. Startup and observers cannot be gated. State resources permit read-only system access.

Deferred command tag 11 carries two length-prefixed UTF-8 strings, the enum name and member name. The host validates both and applies the transition in command order at the phase boundary. Assigning the existing value leaves its change tick alone. State declarations and conditions participate in reload compatibility. Inline Timer and Cooldown values use ordinary nested record layouts.
