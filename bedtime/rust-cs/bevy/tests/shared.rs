use bevy_app::App;
use rust_cs::{CSharp, CSharpPod};
use rust_cs_bevy::{
    DynamicBuilder, DynamicPlugin, ScriptComponents, ScriptReport, ScriptResources,
};
use std::{fs, time::Duration};

fn install(builder: DynamicBuilder, source: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    builder.generate_project(dir.path()).unwrap();
    // SAFETY: the fixtures never retain or alias borrowed views.
    let game = unsafe { builder.load(dir.path()) }
        .unwrap()
        .watch(Duration::ZERO, Duration::ZERO);
    let mut app = App::new();
    app.add_plugins(game);
    (dir, app)
}

const NESTED: &str = r#"using RustCS;
using RustCS.Ecs;
using System.Numerics;
public struct Pose { public Vector3 Translation; public Quaternion Rotation; }
[Component] public struct Player { public Pose Local; public Vector2 Aim; }
[Resource] public struct Camera { public Pose Target; public Vector4 Tint; }
[Message] public struct Motion { public Pose From; }
[Event] public struct Moved { public Pose To; }
static class Game {
    [System(Schedule.Startup)] static void Start() {
        Commands.InsertResource(new Camera { Tint = Vector4.One });
        Commands.Spawn(new Player { Local = new Pose {
            Translation = new Vector3(1, 2, 3), Rotation = Quaternion.Identity
        }, Aim = Vector2.UnitY });
    }
    [System(Schedule.Update)] static void Move(Query<Write<Player>> query) {
        foreach (var batch in query.Batches()) {
            ref var p = ref batch.Write<Player>()[0];
            p.Local.Translation += Vector3.Transform(new Vector3(p.Aim, 5), p.Local.Rotation);
            Commands.Trigger(new Moved { To = p.Local });
        }
    }
    [Observer] static void Send(On<Moved> e, MessageWriter<Motion> outbox) =>
        outbox.Write(new Motion { From = e.Value.To });
    [System(Schedule.PostUpdate)] static void Follow(MessageReader<Motion> inbox, ResMut<Camera> camera) {
        foreach (var motion in inbox.Read()) camera.Value.Target = motion.From;
    }
}"#;

#[test]
fn script_records_and_numerics_round_trip_through_all_ecs_payloads() {
    let (dir, mut app) = install(DynamicPlugin::builder(CSharp::new()), NESTED);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    let components = world.resource::<ScriptComponents>();
    let id = components.id("Player").unwrap();
    let player = world
        .archetypes()
        .iter()
        .find(|a| a.contains(id))
        .unwrap()
        .entities()[0]
        .id();
    assert_eq!(
        components
            .read_f32(world, player, "Player", "Local.Translation.Z")
            .unwrap(),
        8.
    );
    let camera = world.resource::<ScriptResources>().clone();
    assert_eq!(
        camera
            .read::<f32>(world, "Camera", "Target.Translation.Y")
            .unwrap(),
        3.
    );
    assert_eq!(
        camera
            .read::<f32>(world, "Camera", "Target.Rotation.W")
            .unwrap(),
        1.
    );
    camera
        .write(app.world_mut(), "Camera", "Tint.W", 0.5f32)
        .unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        NESTED.replace("Translation", "Origin"),
    )
    .unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        !report.reloaded && report.errors[0].contains("schema changed"),
        "{report:?}"
    );
    assert_eq!(
        camera.read::<f32>(app.world(), "Camera", "Tint.W").unwrap(),
        0.5
    );
    assert_eq!(
        camera
            .read::<f32>(app.world(), "Camera", "Target.Translation.Z")
            .unwrap(),
        13.
    );
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Coordinates {
    pub x: f32,
    pub y: f32,
}

rust_cs_bevy::bridge_component! {
    bevy_transform::components::Transform as Location {
        origin: crate::Coordinates {
            get: |t| Coordinates { x: t.translation.x, y: t.translation.y },
            set: |t, p| { t.translation.x = p.x; t.translation.y = p.y; }
        }
    }
}

#[test]
fn nested_generated_types_work_in_adapters_and_script_types() {
    let mut builder = DynamicPlugin::builder(CSharp::new());
    Location::register(&mut builder).unwrap();
    let (_dir, mut app) = install(
        builder,
        r#"using RustCS; using RustCS.Ecs;
[Resource] struct Step { public Coordinates Amount; }
static class Game {
    [System(Schedule.Startup)] static void Init() =>
        Commands.InsertResource(new Step { Amount = new Coordinates { X = 2 } });
    [System(Schedule.Update)] static void Move(Query<Write<Location>> q, Res<Step> step) {
        foreach (var batch in q.Batches())
            batch.Write<Location>()[0].Origin.X += step.Value.Amount.X;
    }
}"#,
    );
    let id = app
        .world_mut()
        .spawn(bevy_transform::components::Transform::from_xyz(1., 2., 3.))
        .id();
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        world
            .resource::<ScriptComponents>()
            .read_f32(world, id, "Location", "Origin.X")
            .unwrap(),
        3.
    );
}

#[test]
fn nested_reference_fields_and_invalid_layouts_fail_before_startup() {
    let dir = tempfile::tempdir().unwrap();
    for inner in [
        "public string Label;",
        "public float X; public double Y;",
        "private int X;",
        "public int X { get; set; }",
    ] {
        let source = format!(
            "using RustCS.Ecs; struct Inner {{ {inner} }} [Component] struct Outer {{ public Inner Data; }}"
        );
        fs::write(dir.path().join("Game.cs"), source).unwrap();
        let err = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(err.to_string().contains("Data"), "{err}");
    }
}

#[test]
fn booleans_use_actual_managed_offsets_in_nested_and_padded_records() {
    let (_dir, mut app) = install(
        DynamicPlugin::builder(CSharp::new()),
        r#"using RustCS;
using RustCS.Ecs;
public struct Flags { public bool Visible; public float Scale; public bool Solid; }
[Component] struct Body { public Flags State; public bool Asleep; }
[Resource] struct Settings { public bool Active; public Flags State; }
[Message] struct Result { public bool Visible; public int Count; }
[Event] struct Check { public bool Active; }
static class Game {
    [System(Schedule.Startup)] static void Init() {
        Commands.Spawn(new Body { State = new Flags { Visible = true, Scale = 3, Solid = true } });
        Commands.Spawn(new Body { State = new Flags { Scale = 6, Solid = true } });
        Commands.InsertResource(new Settings { Active = true });
    }
    [System(Schedule.Update)] static void Test(Query<Write<Body>> q, ResMut<Settings> settings) {
        foreach (var batch in q.Batches()) {
            var bodies = batch.Write<Body>();
            for (int i = 0; i < bodies.Length; i++) {
                bodies[i].Asleep = !settings.Value.Active;
                if (bodies[i].State.Visible) settings.Value.State = bodies[i].State;
                Commands.Trigger(new Check { Active = bodies[i].State.Solid });
            }
        }
    }
    [Observer] static void OnCheck(On<Check> e, MessageWriter<Result> writer) =>
        writer.Write(new Result { Visible = e.Value.Active, Count = 8 });
    [System(Schedule.PostUpdate)] static void Finish(MessageReader<Result> reader) {
        foreach (var msg in reader.Read()) Host.Log($"{msg.Visible} {msg.Count}");
    }
}"#,
    );
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert_eq!(report.logs, ["True 8", "True 8"], "{report:?}");
    let resources = world.resource::<ScriptResources>().clone();
    assert_eq!(
        resources
            .read::<f32>(world, "Settings", "State.Scale")
            .unwrap(),
        3.
    );
    assert!(
        resources
            .read::<bool>(world, "Settings", "State.Solid")
            .unwrap()
    );
    assert!(resources.read::<u32>(world, "Settings", "Active").is_err());
    let events = world.resource::<rust_cs_bevy::ScriptEvents>();
    assert!(events.event("Check", [2]).is_err());
    let messages = world.resource::<rust_cs_bevy::ScriptMessages>();
    assert!(messages.message("Result", [255; 8]).is_err());
    let queue = world.resource::<bevy_ecs::message::Messages<rust_cs_bevy::ScriptMessage>>();
    assert_eq!(
        queue.get_cursor().read(queue).next().unwrap().bytes(),
        [1, 0, 0, 0, 8, 0, 0, 0]
    );
    resources
        .write(app.world_mut(), "Settings", "Active", false)
        .unwrap();
    app.update();
    let world = app.world();
    let components = world.resource::<ScriptComponents>();
    let id = components.id("Body").unwrap();
    let bodies = world
        .archetypes()
        .iter()
        .find(|a| a.contains(id))
        .unwrap()
        .entities();
    for body in bodies {
        assert!(
            components
                .read::<bool>(world, body.id(), "Body", "Asleep")
                .unwrap()
        );
    }
}

#[test]
fn stored_entities_survive_reload_and_reject_recycled_slots() {
    use rust_cs::EntityId;
    use rust_cs_bevy::resolve_entity;
    let source = r#"using RustCS; using RustCS.Ecs;
[Component] public struct Pilot { public float X; }
public struct Source { public Entity Owner; public int Team; }
[Component] public struct Shot { public Source Origin; public float Speed; }
[Resource] public struct Target { public bool Armed; public Entity Pilot; }
[Event] public struct Fired { public Entity Pilot; }
[Message] public struct Hit { public Entity Victim; public int Amount; }
static class Game {
    [System(Schedule.Startup)] static void Setup() {
        Commands.Spawn(new Pilot());
        Commands.InsertResource(new Target());
    }
    [System(Schedule.Update)]
    static void Fire(Query<Read<Pilot>> q, ResMut<Target> target) {
        if (!target.Value.Pilot.IsEmpty) return;
        foreach (var batch in q.Batches()) {
            var entity = batch.Entity(0);
            target.Value.Pilot = entity;
            Commands.Spawn(new Shot { Origin = new Source { Owner = entity, Team = 2 }, Speed = 7 });
            Commands.Trigger(new Fired { Pilot = entity });
        }
    }
    [Observer] static void OnFired(On<Fired> e, MessageWriter<Hit> hits) =>
        hits.Write(new Hit { Victim = e.Value.Pilot, Amount = 3 });
    [System(Schedule.PostUpdate)]
    static void Check(Query<Read<Shot>> q, ResMut<Target> target, MessageReader<Hit> hits) {
        foreach (var batch in q.Batches()) {
            var owner = batch.Read<Shot>()[0].Origin.Owner;
            foreach (var hit in hits.Read()) {
                if (owner != hit.Victim || owner != target.Value.Pilot || hit.Amount != 3)
                    throw new System.Exception("token mismatch");
                target.Value.Armed = true;
                Host.Log("armed");
                return;
            }
            if (!target.Value.Armed) Commands.Despawn(owner);
        }
    }
}"#;
    let (dir, mut app) = install(DynamicPlugin::builder(CSharp::new()), source);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert_eq!(report.logs, ["armed"], "{report:?}");
    let res = world.resource::<ScriptResources>().clone();
    let token = res.read::<EntityId>(world, "Target", "Pilot").unwrap();
    assert!(!token.is_empty());
    assert!(res.read::<u64>(world, "Target", "Pilot").is_err());
    assert_eq!(resolve_entity(world, EntityId::default()), None);
    let pilot = resolve_entity(world, token).unwrap();
    let components = world.resource::<ScriptComponents>();
    let shot_id = components.id("Shot").unwrap();
    let shot = world
        .archetypes()
        .iter()
        .find(|a| a.contains(shot_id))
        .unwrap()
        .entities()[0]
        .id();
    assert_eq!(
        components
            .read::<EntityId>(world, shot, "Shot", "Origin.Owner")
            .unwrap(),
        token
    );
    fs::write(dir.path().join("Game.cs"), source.replace("armed", "ready")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty(), "{report:?}");
    assert_eq!(resolve_entity(app.world(), token), Some(pilot));
    // Hold the slot explicitly. Normal Bevy spawns need not reuse it.
    let replacement = app.world_mut().despawn_no_free(pilot).unwrap();
    app.world_mut().spawn_empty_at(replacement).unwrap();
    res.write(app.world_mut(), "Target", "Armed", false)
        .unwrap();
    assert_eq!(replacement.index(), pilot.index());
    assert_ne!(replacement, pilot);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        report.errors[0].contains("stale entity handle"),
        "{report:?}"
    );
    assert!(app.world().get_entity(replacement).is_ok());
    assert_eq!(resolve_entity(app.world(), token), None);
    let new_token = EntityId::from_bits(replacement.to_bits());
    res.write(app.world_mut(), "Target", "Pilot", new_token)
        .unwrap();
    assert_eq!(resolve_entity(app.world(), new_token), Some(replacement));
}

#[test]
fn enum_backings_flags_and_discriminants_participate_in_reload() {
    let source = r#"using RustCS; using RustCS.Ecs;
public enum Mode : byte { Idle, Run = 10 }
[System.Flags] public enum Actions : ushort { Move = 1, Jump = 256 }
public enum Result : long { Lost = -2, Won = 99 }
[Component] struct Player { public Mode State; public Actions Allowed; }
[Resource] struct Round { public Result Last; public Mode Current; }
static class Game {
    [System(Schedule.Startup)] static void Start() {
        Commands.Spawn(new Player { State = Mode.Run, Allowed = Actions.Move | Actions.Jump });
        Commands.InsertResource(new Round { Last = Result.Lost });
    }
    [System(Schedule.Update)] static void Step(Query<Read<Player>> q, ResMut<Round> round) {
        foreach (var b in q.Batches()) {
            var player = b.Read<Player>()[0];
            if ((player.Allowed & Actions.Jump) != 0) round.Value.Current = player.State;
            Host.Log(round.Value.Last.ToString());
        }
    }
}"#;
    let (dir, mut app) = install(DynamicPlugin::builder(CSharp::new()), source);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert_eq!(report.logs, ["Lost"], "{report:?}");
    let resources = world.resource::<ScriptResources>().clone();
    assert_eq!(resources.read::<u8>(world, "Round", "Current").unwrap(), 10);
    assert!(resources.read::<i32>(world, "Round", "Current").is_err());
    resources
        .write(app.world_mut(), "Round", "Last", 99i64)
        .unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        source.replace("Run = 10", "Run = 11"),
    )
    .unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        !report.reloaded && report.errors[0].contains("schema changed"),
        "{report:?}"
    );
    assert_eq!(report.logs, ["Won"]);
}

#[test]
fn shared_strings_are_interned_per_plugin_and_survive_reload() {
    use rust_cs::StringId;
    use rust_cs_bevy::ScriptValues;
    let source = r#"using RustCS; using RustCS.Ecs;
[Resource] struct State { public SharedString Name; public int Count; }
[Component] struct Label { public SharedString Text; }
static class Game {
    [System(Schedule.Startup)] static void Init() {
        Commands.InsertResource(new State { Name = "café 🚀" });
        Commands.Spawn(new Label { Text = "café 🚀" });
    }
    [System(Schedule.Update)] static void Show(Query<Read<Label>> q, ResMut<State> state) {
        foreach (var b in q.Batches()) {
            if (b.Read<Label>()[0].Text != "café 🚀") throw new System.Exception("bad label");
            Host.Log("name " + state.Value.Name.Value);
            state.Value.Count++;
        }
    }
}"#;
    let (dir, mut app) = install(DynamicPlugin::builder(CSharp::new()), source);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert_eq!(report.logs, ["name café 🚀"], "{report:?}");
    let values = world.resource::<ScriptValues>().clone();
    let registry = world.resource::<ScriptResources>().clone();
    let id = registry.read::<StringId>(world, "State", "Name").unwrap();
    assert_eq!(id, values.intern("café 🚀").unwrap());
    assert_eq!(values.resolve(id).unwrap().as_ref(), "café 🚀");
    assert!(rust_cs::SharedValues::default().resolve(id).is_err());
    assert_eq!(values.intern("").unwrap(), StringId::default());
    registry
        .write(
            app.world_mut(),
            "State",
            "Name",
            values.intern("pilot").unwrap(),
        )
        .unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        source.replace("name ", "hello "),
    )
    .unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty(), "{report:?}");
    assert_eq!(report.logs, ["hello pilot"]);
}

#[cfg(feature = "assets")]
#[test]
fn asset_handles_resolve_only_in_their_registry_and_survive_reload() {
    use bevy_asset::{Assets, LoadedFolder};
    use rust_cs::AssetId;
    let mut builder = DynamicPlugin::builder(CSharp::new());
    let folders = builder.register_assets::<LoadedFolder>("folder").unwrap();
    let other = builder.register_assets::<LoadedFolder>("other").unwrap();
    let mut assets = Assets::default();
    let first = assets.add(LoadedFolder { handles: vec![] });
    let key = folders.insert("level", first.clone()).unwrap();
    other.insert("level", first.clone()).unwrap();
    assert!(other.resolve(key).is_none());
    let source = r#"using RustCS; using RustCS.Ecs;
[Resource] struct Scene { public AssetHandle Folder; }
static class Game {
    [System(Schedule.Startup)] static void Init() {
        Commands.InsertResource(new Scene { Folder = Host.Folder("level") });
    }
    [System(Schedule.Update)] static void Check(Res<Scene> scene) {
        var folder = scene.Value.Folder;
        if (folder.IsEmpty || folder != Host.Folder("level") ||
            folder == Host.Other("level") || !Host.Folder("missing").IsEmpty)
            throw new System.Exception("invalid handle");
        Host.Log("OK");
    }
}"#;
    let (dir, mut app) = install(builder, source);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert_eq!(report.logs, ["OK"], "{report:?}");
    let id = world
        .resource::<ScriptResources>()
        .read::<AssetId>(world, "Scene", "Folder")
        .unwrap();
    assert_eq!(id, key);
    assert_eq!(folders.resolve(id), Some(first.clone()));
    let second = assets.add(LoadedFolder { handles: vec![] });
    assert_eq!(folders.insert("level", second.clone()).unwrap(), id);
    fs::write(dir.path().join("Game.cs"), source.replace("OK", "again")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty(), "{report:?}");
    assert_eq!(report.logs, ["again"]);
    assert_eq!(folders.resolve(id), Some(second.clone()));
    assert_eq!(folders.remove("level"), Some(second));
    assert_ne!(folders.insert("level", first).unwrap(), id);
    assert!(folders.resolve(id).is_none());
}

#[test]
fn shared_collections_keep_aliases_and_element_contracts_across_reload() {
    use rust_cs::{CollectionId, StringId};
    use rust_cs_bevy::ScriptValues;
    use std::collections::HashMap;
    let source = r#"using RustCS; using RustCS.Ecs;
public struct Item { public bool Rare; public int Price; }
[Resource] struct Inventory {
    public Vec<int> Scores;
    public HashMap<SharedString,int> Counts;
    public Vec<Item> Items;
}
[Component] struct Alias { public Vec<int> Scores; }
static class Game {
    [System(Schedule.Startup)] static void Init() {
        var inventory = new Inventory {
            Scores = new Vec<int>(), Counts = new HashMap<SharedString,int>(), Items = new Vec<Item>()
        };
        inventory.Scores.AddRange(5, 2, 3);
        inventory.Scores.RemoveAt(1);
        inventory.Scores[0] = 9;
        inventory.Counts["gold"] = 2;
        inventory.Counts["discard"] = 0;
        if (!inventory.Counts.Remove("discard") || inventory.Counts.ContainsKey("discard"))
            throw new System.Exception("remove");
        inventory.Items.Push(new Item { Rare = true, Price = 5 });
        Commands.InsertResource(inventory);
        Commands.Spawn(new Alias { Scores = inventory.Scores });
    }
    [System(Schedule.Update)] static void Run(ResMut<Inventory> inventory, Query<Read<Alias>> q) {
        var inv = inventory.Value;
        inv.Scores.Push(7);
        inv.Counts["gold"]++;
        if (inv.Counts.Keys[0] != "gold" || inv.Counts.Count != 1 || !inv.Items[0].Rare)
            throw new System.Exception("bad values");
        foreach (var batch in q.Batches()) {
            var scores = batch.Read<Alias>()[0].Scores;
            Host.Log($"v1 {scores.Count} {scores.ToArray()[0]} {inv.Counts["gold"]}");
        }
    }
}"#;
    let (dir, mut app) = install(DynamicPlugin::builder(CSharp::new()), source);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert_eq!(report.logs, ["v1 3 9 3"], "{report:?}");
    let values = world.resource::<ScriptValues>().clone();
    let resources = world.resource::<ScriptResources>();
    let id = |field| {
        resources
            .read::<CollectionId>(world, "Inventory", field)
            .unwrap()
    };
    let scores = id("Scores");
    let counts = id("Counts");
    let gold = values.intern("gold").unwrap();
    assert_eq!(values.vec::<i32>(scores).unwrap(), [9, 3, 7]);
    assert_eq!(
        values.map::<StringId, i32>(counts).unwrap(),
        HashMap::from([(gold, 3)])
    );
    assert_eq!(
        values.map::<String, i32>(counts).unwrap(),
        HashMap::from([("gold".to_owned(), 3)])
    );
    assert!(values.vec::<u32>(scores).is_err());
    assert!(
        values
            .replace_map(counts, HashMap::from([(gold, 5_u32)]))
            .is_err()
    );
    values
        .replace_map(counts, HashMap::from([("gold".to_owned(), 10)]))
        .unwrap();
    values.replace_vec(scores, vec![12]).unwrap();
    fs::write(dir.path().join("Game.cs"), source.replace("v1", "v2")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty(), "{report:?}");
    assert_eq!(report.logs, ["v2 2 12 11"]);
    fs::write(
        dir.path().join("Game.cs"),
        source.replace("int Price", "uint Price"),
    )
    .unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        !report.reloaded && report.errors[0].contains("schema changed"),
        "{report:?}"
    );
    assert_eq!(report.logs, ["v2 3 12 12"]);
}

#[test]
fn unsupported_collection_types_fail_before_startup() {
    for field in ["HashMap<float,int>", "Vec<decimal>", "Vec<Vec<decimal>>"] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("Game.cs"),
            format!("using RustCS.Ecs; [Resource] struct State {{ public {field} Data; }}"),
        )
        .unwrap();
        // SAFETY: no callbacks or borrowed data in this fixture.
        let err = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("HashMap key")
                || err.to_string().contains("collection element"),
            "{field}: {err}"
        );
    }
}
