# C#-declared components, resources and systems (bridge v11)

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

Op 9 of `DispatchV11` emits a kind-2 UTF-8 manifest with LF-terminated lines and no BOM. The host compares the entire manifest on reload before replacing the live instance. A compatible reload skips startup and keeps all Bevy values.

- Declare schemas in ordinal simple-name order across all three kinds. Use `C\tHealth{Current:f,Maximum:f}/8/0,4\n` for a component, `N` for a [bound native component](mixed.md) and `R` for a script resource. Names are unique across kinds. Field and type names match `[A-Z][A-Za-z0-9]*`. Both sides check the [numeric layout](batches.md), including size, alignment, offsets and absence of padding.
- System lines follow in dependency order with ordinal fully qualified names breaking ties. Startup callbacks use the same ordering algorithm but are executed separately. Each line has tab-separated fields for phase (`P` PreUpdate, `F` FixedUpdate, `U` Update, `L` PostUpdate), method name, two query fields and optional resource fields. Use empty query fields for a query-free system.
- For a required write followed by a required read with Time, the query fields hold the two component names. All other queries put `@` followed by one to eight pipe-separated terms in the first field and leave the second empty. Each term is a one-character mode followed by a simple component name. Modes are `W` write, `R` read, `w` optional write, `r` optional read, `+` with and `-` without. Require unique registered names and at least one `W`, `R` or `+`.
- Append one field per resource in parameter order. Prefix a writable name with `+` and a read-only name with `-`. Repeating a type is invalid. With resources or an extended query, append a final `T` when Time is present. For a standalone method with neither resources nor query append `V` and optionally `T`. The original two-name query with no resources implicitly receives Time.

Examples with escaped tabs and line endings follow.

```text
U\tGame.Tick\t\t\t+GameState\t-Settings\tT\n
U\tGame.Move\tTransform\tVelocity\t-Settings\tT\n
U\tGameplay.Regenerate\tHealth\tRegeneration\n
F\tPhysics.Move\t@WPosition|WVelocity|rThrust|-Frozen\t\tT\n
```

## Startup

Op 10 calls startup methods once during initial load. The kind-2 buffer starts with a little-endian i32 entity count and one record per spawn. Each record contains a positive i32 item count followed by each item's i32-length-prefixed UTF-8 name and i32-length-prefixed raw bytes. If the manifest declares any resources, append exactly one further record containing every resource once. Components and resources use separate schema maps. Validate names, sizes, uniqueness, completeness and end of input before touching the world.

The adapter registers each resource with its own world-local descriptor and inserts its value and Bevy's IsResource marker on a singleton entity. ScriptResources retains metadata only. Missing values are errors.

## Invocation

Ops 8 (preflight) and 7 (invoke) use the [batch payload](batches.md) with empty column descriptor strings for a query-free system. For an exact required write/read pair use the two full layout descriptors, independent of Time. For any other query use the extended syntax above with full layout descriptors replacing the names. Include filters in the signature. Append one length-prefixed string per resource containing the access prefix and full descriptor, in manifest order. Check every descriptor and reject trailing bytes. The bridge creates a typed dynamic method per system at load so stack-only views never require boxing.

Op 7 checks column array width, nullability and byte extents before creating any views. Filter pointers must be null. Missing optional data maps to an empty span. Required data covers the full row count. The host checks table membership and binds each present column directly, except the explicitly projected Transform. All writable columns receive Bevy change ticks before invocation.

Op 7 also receives a borrowed pointer array and count matching the resources. Each pointer is non-null, aligned and valid for one value. All IDs are distinct. Writable values are exclusive, read-only values shared, and no pointers may escape or be accessed through callbacks. Bevy marks mutable resources changed on dispatch. Query-free systems receive zero rows once per schedule invocation. Query systems run per nonempty matching table. Both can emit [deferred commands](mixed.md). Exceptions preserve writes and discard pending commands for the current schedule invocation and stop remaining dynamic work for the frame.
