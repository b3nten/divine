# C#-declared components and systems: bridge v9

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

* ABI `DispatchV9` (see [mixed native queries](mixed.md)). **Op 9**: instance id, no payload. Emit kind 2 once: UTF-8 manifest, each line terminated by LF, no BOM. Component lines sorted by name `C\tHealth{Current:f,Maximum:f}/8/0,4\n` (full descriptor as in batches.md). Use `N` instead of `C` for explicitly bound native columns. Then update systems in deterministic order `U\tGameplay.Regenerate\tHealth\tRegeneration\n` using fully qualified declaring type and method name for batch export key. Unique component simple names `[A-Z][a-zA-Z0-9]*`, same for fields. Flat numeric fields only, same six tags as CSharpPod, no padding, no overlapping fields, default sequential CLR layout. Size and offsets must agree across the bridge. Reject unsupported signatures, invalid component fields, generics and duplicate/conflicting names. Startup methods run ONLY when explicitly requested with op 10. No automatic spawns on reload.
* **Op 10**: invoke `[System(Schedule.Startup)]` once to collect `Commands.Spawn(params object[] components)` into a buffer (no retained object references). Emit kind 2 once: i32 entity count, then for each entity i32 component count and for each component an i32-length-prefixed UTF-8 name followed by i32 byte length and raw component bytes. Nonempty component set, no duplicate type per entity. Little endian, no trailing bytes. Update-time commands use the separate deferred op 7 result. No additional scalar or value codecs needed.
* Op 7 as before. Each update handler is bound during discovery as a batch delegate on the owning plugin, with descriptors from op 9, validated at invocation. One callback per nonempty matching table, single-batch Query facade. No managed pointer retained after return. Old instance preserved when reload candidate's manifest differs; startup side effects never run on reload. Managed code change only (same signatures, order, schemas) may reload.
* Rust adapter `unsafe { DynamicPlugin::load(CSharp::new(), path) }?` from rust_cs_bevy. Automatically enables ECS mode. `watch(interval, debounce)`. One dynamic plugin per App. Runs in CSharpUpdate, reports via ScriptReport. Bevy owns the registered table components; Rust stores schema/ComponentId metadata and QueryState, not a second world. Use `world.resource::<ScriptComponents>().id("Health") -> Option<ComponentId>` and `.read_f32(world, entity, "Health", "Current") -> Result<f32, rust_cs::Error>` for diagnostics. Initial dynamic implementation runs in an exclusive Bevy system, with no world references escaping to scripts.
