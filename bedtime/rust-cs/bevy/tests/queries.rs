use bevy_app::App;
use bevy_ecs::{entity_disabling::Disabled, prelude::*};
use bevy_transform::components::Transform;
use rust_cs::{CSharp, CSharpPod};
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptReport, ScriptResources};
use std::{fs, time::Duration};

#[repr(C)]
#[derive(Component, Clone, Copy, CSharpPod)]
struct Position {
    pub x: f32,
}

const GAME: &str = r#"using RustCS;
using RustCS.Ecs;
[Component] public struct Velocity { public float X; }
[Component] public struct Scale { public float X; }
[Component] public struct Mass { public float X; }
[Component] public struct Active { public int Id; }
[Component] public struct Frozen { public int Id; }
[Component] public struct Factor { public float X; }
[Resource] public struct Stats { public int Rows; public int Calls; }
public static class Game {
    [System(Schedule.Startup)] public static void Start() {
        Commands.InsertResource(new Stats());
        for (int i = 0; i < 2; ++i)
            Commands.Spawn(new Position { X = 1 }, new Velocity { X = 2 }, new Active(),
                new Mass { X = 3 }, new Factor { X = 4 });
        Commands.Spawn(new Position { X = 10 }, new Velocity { X = 5 }, new Active(),
            new Mass { X = 1 }, new Factor { X = 6 }, new Transform { X = 100 }, new Scale { X = 2 });
        Commands.Spawn(new Position { X = 20 }, new Velocity(), new Active(), new Frozen(), new Mass(), new Factor());
        Commands.Spawn(new Position { X = 30 }, new Velocity(), new Mass(), new Factor());
        Commands.Spawn(new Position { X = 40 }, new Velocity(), new Active(), new Mass(), new Factor());
    }

    [System(Schedule.Update)]
    public static void Move(Query<Write<Position>, Write<Velocity>, Read<Mass>, Read<Factor>,
        Optional<Read<Scale>>, Optional<Write<Transform>>, With<Active>, Without<Frozen>> q, ResMut<Stats> stats, Time t) {
        foreach (var b in q.Batches()) {
            var positions = b.Write<Position>();
            var velocities = b.Write<Velocity>();
            var mass = b.Read<Mass>();
            var factor = b.Read<Factor>();
            var scale = b.Read<Scale>();
            var transforms = b.Write<Transform>();
            if (b.Has<Scale>() != !scale.IsEmpty || b.Has<Transform>() != !transforms.IsEmpty ||
                !b.Has<Active>() || b.Has<Frozen>()) throw new System.Exception("invalid presence");
            stats.Value.Calls++;
            stats.Value.Rows += b.Length;
            for (int i = 0; i < b.Length; ++i) {
                velocities[i].X += mass[i].X * factor[i].X;
                positions[i].X += velocities[i].X * (scale.IsEmpty ? 1 : scale[i].X);
                if (!transforms.IsEmpty) transforms[i].X += positions[i].X;
            }
        }
    }
}"#;

fn install(game: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), game).unwrap();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_native::<Position>().unwrap();
    builder.register_transform().unwrap();
    // SAFETY: these scripts never retain the borrowed batch or resource data.
    let plugin = unsafe { builder.load(dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(plugin.watch(Duration::ZERO, Duration::ZERO));
    (dir, app)
}

#[test]
fn mixed_columns_optional_projections_filters_and_ticks() {
    let (_dir, mut app) = install(GAME);
    let world = app.world_mut();
    let mut ids: Vec<_> = world
        .query::<(Entity, &Position)>()
        .iter(world)
        .map(|(e, p)| (p.x as i32, e))
        .collect();
    ids.sort();
    world.entity_mut(ids[5].1).insert(Disabled);
    let registry = world.resource::<ScriptComponents>().clone();
    let ticks = |world: &World, id: Entity| {
        [
            "Position",
            "Velocity",
            "Mass",
            "Factor",
            "Scale",
            "Transform",
            "Active",
            "Frozen",
        ]
        .map(|name| {
            world
                .entity(id)
                .get_change_ticks_by_id(registry.id(name).unwrap())
                .map(|tick| tick.changed)
        })
    };
    let before: Vec<_> = ids.iter().map(|(_, id)| ticks(world, *id)).collect();
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!((report.rows, report.batches), (3, 2));
    let stats = world.resource::<ScriptResources>();
    assert_eq!(stats.read::<i32>(world, "Stats", "Rows").unwrap(), 3);
    assert_eq!(stats.read::<i32>(world, "Stats", "Calls").unwrap(), 2);
    for (i, (_, e)) in ids.iter().enumerate() {
        assert_eq!(
            world.get::<Position>(*e).unwrap().x,
            [15., 15., 32., 20., 30., 40.][i]
        );
        assert_eq!(
            registry.read_f32(world, *e, "Velocity", "X").unwrap(),
            [14., 14., 11., 0., 0., 0.][i]
        );
        let after = ticks(world, *e);
        for j in 0..after.len() {
            assert_eq!(
                before[i][j] != after[j],
                (i < 3 && j < 2) || (i == 2 && j == 5),
                "row {i} term {j}"
            );
        }
    }
    assert_eq!(
        world.get::<Transform>(ids[2].1).unwrap().translation.x,
        132.
    );
}

#[test]
fn errors_keep_all_writes_and_projected_values() {
    let source = GAME.replace(
        "if (!transforms.IsEmpty) transforms[i].X += positions[i].X;",
        "if (!transforms.IsEmpty) { transforms[i].X += positions[i].X; b.Write<Mass>(); }",
    );
    let (_dir, mut app) = install(&source);
    app.update();
    let world = app.world_mut();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors[0].contains("writable column"), "{report:?}");
    let (e, p, t) = world
        .query::<(Entity, &Position, &Transform)>()
        .iter(world)
        .next()
        .unwrap();
    assert_eq!((p.x, t.translation.x), (32., 132.));
    assert_eq!(
        world
            .resource::<ScriptComponents>()
            .read_f32(world, e, "Velocity", "X")
            .unwrap(),
        11.
    );
}

#[test]
fn single_and_read_only_queries_observe_new_archetypes() {
    let (_dir, mut app) = install(
        r#"using RustCS; using RustCS.Ecs;
    [Component] public struct Tag { public float X; }
    public static class Game {
        [System(Schedule.Startup)] static void Start() => Commands.Spawn(new Position { X = 8 });
        [System(Schedule.Update)] static void A(Query<Read<Position>> q) {
            foreach (var b in q.Batches()) Commands.Insert(b.Entity(0), new Tag());
        }
        [System(Schedule.Update)] static void B(Query<Read<Tag>, Read<Position>> q) {
            foreach (var b in q.Batches()) Host.Log(b.Read<Position>()[0].X.ToString());
        }
    }"#,
    );
    let world = app.world_mut();
    let e = world
        .query_filtered::<Entity, With<Position>>()
        .iter(world)
        .next()
        .unwrap();
    let tick = world
        .entity(e)
        .get_change_ticks::<Position>()
        .unwrap()
        .changed;
    app.update();
    assert_eq!(app.world().resource::<ScriptReport>().rows, 1);
    app.update();
    assert_eq!(app.world().resource::<ScriptReport>().logs, ["8"]);
    assert_eq!(
        app.world()
            .entity(e)
            .get_change_ticks::<Position>()
            .unwrap()
            .changed,
        tick
    );
}

#[test]
fn reload_checks_every_term_before_matching_rows() {
    let source = r#"using RustCS; using RustCS.Ecs;
    [Component] public struct Tag { public int Id; }
    public static class Game {
        [System(Schedule.Update)] static void M(Query<Write<Position>, Optional<Read<Transform>>, Without<Tag>> q) {}
    }"#;
    let (dir, mut app) = install(source);
    for change in [
        source.replace("Without", "With"),
        source.replace("Read<", "Write<"),
        source.replace("Optional<Read<Transform>>", "Read<Transform>"),
    ] {
        fs::write(dir.path().join("Game.cs"), change).unwrap();
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(
            !report.reloaded && report.errors[0].contains("schema"),
            "{report:?}"
        );
    }
    fs::write(
        dir.path().join("Game.cs"),
        source.replace("q) {}", "q) { Host.Log(\"new\"); }"),
    )
    .unwrap();
    app.update();
    assert!(app.world().resource::<ScriptReport>().reloaded);
    app.world_mut().spawn(Position { x: 1. });
    app.update();
    assert_eq!(app.world().resource::<ScriptReport>().logs, ["new"]);
}

#[test]
fn invalid_query_terms_fail_discovery() {
    let dir = tempfile::tempdir().unwrap();
    for (terms, needle) in [
        ("Read<A>, Optional<Write<A>>", "distinct"),
        ("With<A>, Without<A>", "distinct"),
        ("Write<A>, With<A>", "distinct"),
        ("Optional<Read<A>>, Without<B>", "required"),
        ("Read<A>, Optional<With<B>>", "Invalid query term"),
        ("Write<A>, Read<int>", "not a registered"),
    ] {
        let script = format!(
            r#"using RustCS.Ecs;
        [Component] public struct A {{public float X;}}
        [Component] public struct B {{public float X;}}
        class Game {{ [System(Schedule.Update)] static void M(Query<{terms}> q) {{}} }}"#
        );
        fs::write(dir.path().join("Game.cs"), script).unwrap();
        // SAFETY: discovery never invokes these methods.
        let err = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(err.to_string().contains(needle), "{terms}: {err}");
    }
}

#[test]
fn preflight_checks_order_modes_and_optional_layouts() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS.Ecs;
        [Component] public struct A { public float X; }
        [Component] public struct B { public int Id; }
        [Component] public struct C { public long Value; }
        static class Game {
            [System(Schedule.Update)]
            static void Move(Query<Write<A>, With<B>, Optional<Write<C>>> q) {}
        }"#,
    )
    .unwrap();
    let mut host = CSharp::new();
    host.enable_ecs();
    let script = host.load(dir.path()).unwrap();
    let spec = "@WA{X:f}/4/0|+B{Id:i}/4/0|wC{Value:l}/8/0";
    let check = |query: &str| script.dynamic_batch("Game.Move", query, "");
    assert!(check(spec).is_ok());
    for bad in [
        spec.replace("WA", "RA"),
        spec.replace("+B", "-B"),
        spec.replace("wC", "WC"),
        spec.replace("Value:l", "Value:L"),
        spec.replace("/8/0", "/8/4"),
        "@WA{X:f}/4/0|wC{Value:l}/8/0|+B{Id:i}/4/0".to_string(),
    ] {
        assert!(check(&bad).is_err(), "{bad}");
    }
}
