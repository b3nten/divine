use bevy_app::App;
use bevy_ecs::world::World;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptDelta, ScriptReport, ScriptResources};
use std::{fs, time::Duration};
use tempfile::tempdir;

const GAME: &str = r#"using RustCS.Ecs;
[Resource] public struct State { public long Frames; public double Elapsed; }
[Resource] public struct Settings { public float Speed; public int Start; }
public static class Game {
    [System(Schedule.Startup)] static void Init() {
        Commands.InsertResource(new Settings { Speed = 2, Start = 5 });
        Commands.InsertResource(new State { Frames = 10 });
    }
    [System(Schedule.Update)] static void Step(ResMut<State> state, Res<Settings> settings, Time time) {
        state.Value.Frames++;
        state.Value.Elapsed += settings.Value.Speed * time.DeltaSeconds;
    }
}"#;

fn install(source: &str) -> (tempfile::TempDir, App) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    // SAFETY: these fixtures only use the views during synchronous updates.
    let plugin = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    let mut app = App::new();
    app.insert_resource(ScriptDelta(0.5))
        .add_plugins(plugin.watch(Duration::ZERO, Duration::ZERO));
    (dir, app)
}

#[test]
fn resource_only_systems_share_bevy_values_ticks_and_rust_writes() {
    let (_dir, mut app) = install(GAME);
    let r = app.world().resource::<ScriptResources>().clone();
    let state = r.id("State").unwrap();
    let settings = r.id("Settings").unwrap();
    assert!(app.world().contains_resource_by_id(state));
    assert!(
        app.world()
            .resource::<ScriptComponents>()
            .id("State")
            .is_none()
    );
    assert_eq!(r.read::<i64>(app.world(), "State", "Frames").unwrap(), 10);
    assert_eq!(r.read::<i32>(app.world(), "Settings", "Start").unwrap(), 5);
    assert!(r.read::<u64>(app.world(), "State", "Frames").is_err());
    assert!(r.read::<i64>(&World::new(), "State", "Frames").is_err());
    assert!(r.write(app.world_mut(), "Settings", "Speed", 3i32).is_err());
    let changed = |app: &App, id| {
        app.world()
            .get_resource_change_ticks_by_id(id)
            .unwrap()
            .changed
    };
    let before = (changed(&app, state), changed(&app, settings));
    app.update();
    assert_ne!(changed(&app, state), before.0);
    assert_eq!(changed(&app, settings), before.1);
    assert_eq!(r.read::<f64>(app.world(), "State", "Elapsed").unwrap(), 1.);
    r.write(app.world_mut(), "Settings", "Speed", 6f32).unwrap();
    assert_ne!(changed(&app, settings), before.1);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!((report.rows, report.batches), (0, 0));
    assert_eq!(r.read::<i64>(app.world(), "State", "Frames").unwrap(), 12);
    assert_eq!(r.read::<f64>(app.world(), "State", "Elapsed").unwrap(), 4.);
    let before = changed(&app, state);
    assert!(app.world_mut().remove_resource_by_id(settings));
    app.update();
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("missing resource Settings"));
    assert_eq!(changed(&app, state), before);
}

#[test]
fn reload_keeps_values_and_rejects_layout_and_access_changes() {
    let (dir, mut app) = install(GAME);
    let r = app.world().resource::<ScriptResources>().clone();
    let elapsed = |app: &App| r.read::<f64>(app.world(), "State", "Elapsed").unwrap();
    app.update();
    let faster = GAME
        .replace("Speed = 2", "Speed = 99")
        .replace("+= settings", "+= 2 * settings");
    let file = dir.path().join("Game.cs");
    fs::write(&file, &faster).unwrap();
    app.update();
    assert!(app.world().resource::<ScriptReport>().reloaded);
    assert_eq!(elapsed(&app), 3.);
    for (i, bad) in [
        faster.replace("long Frames", "ulong Frames"),
        faster.replace("Res<Settings>", "ResMut<Settings>"),
        faster.replace("struct State {", "struct State { public double Extra;"),
    ]
    .iter()
    .enumerate()
    {
        fs::write(&file, bad).unwrap();
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(
            !report.reloaded && report.errors[0].contains("schema"),
            "{:?}",
            report.errors
        );
        assert_eq!(elapsed(&app), 5. + 2. * i as f64);
    }
}

#[test]
fn once_per_frame_commands_and_table_systems_share_resources() {
    let (_dir, mut app) = install(
        r#"using RustCS.Ecs;
[Resource] public struct Counter { public int Count; }
[Resource] public struct Clock { public uint Frame; }
[Component] public struct A { public float X; }
[Component] public struct B { public float X; }
[Component] public struct C { public float X; }
public static class Game {
    [System(Schedule.Startup)] static void Init() {
        Commands.InsertResource(new Clock());
        Commands.InsertResource(new Counter());
    }
    [System(Schedule.Update)] static void Begin(ResMut<Clock> clock) {
        if (++clock.Value.Frame == 1) {
            Commands.Spawn(new A(), new B());
            Commands.Spawn(new A(), new B(), new C());
        }
    }
    [System(Schedule.Update)] static void Move(Res<Clock> clock, Query<Write<A>, Read<B>> q, ResMut<Counter> counter) {
        foreach (var batch in q.Batches()) {
            batch.Write<A>()[0].X += clock.Value.Frame;
            counter.Value.Count += batch.Length;
        }
    }
}"#,
    );
    let r = app.world().resource::<ScriptResources>().clone();
    let counter = r.id("Counter").unwrap();
    let tick = app
        .world()
        .get_resource_change_ticks_by_id(counter)
        .unwrap()
        .changed;
    app.update();
    assert_eq!(
        tick,
        app.world()
            .get_resource_change_ticks_by_id(counter)
            .unwrap()
            .changed
    );
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!((report.rows, report.batches), (2, 2));
    assert_eq!(r.read::<u32>(app.world(), "Clock", "Frame").unwrap(), 2);
    assert_eq!(r.read::<i32>(app.world(), "Counter", "Count").unwrap(), 2);
    let world = app.world();
    let components = world.resource::<ScriptComponents>();
    let values: Vec<_> = world
        .archetypes()
        .iter()
        .flat_map(|a| a.entities())
        .filter_map(|e| components.read_f32(world, e.id(), "A", "X").ok())
        .collect();
    assert_eq!(values, [2., 2.]);
}

#[test]
fn throw_keeps_resource_write_and_discards_commands() {
    let source = GAME
        .replace(
            "[Resource] public struct State",
            "[Component] public struct Tag { public int X; } [Resource] public struct State",
        )
        .replace(
            "state.Value.Elapsed += settings.Value.Speed * time.DeltaSeconds;",
            r#"Commands.Spawn(new Tag()); throw new System.Exception("stop here");"#,
        );
    let (_dir, mut app) = install(&source);
    let count = app.world().entities().count_spawned();
    let r = app.world().resource::<ScriptResources>().clone();
    for frame in 1..=2 {
        app.update();
        assert!(app.world().resource::<ScriptReport>().errors[0].contains("stop here"));
        assert_eq!(
            r.read::<i64>(app.world(), "State", "Frames").unwrap(),
            10 + frame
        );
        assert_eq!(app.world().entities().count_spawned(), count);
    }
}

#[test]
fn invalid_resource_declarations_and_access_fail_before_install() {
    let dir = tempdir().unwrap();
    for (source, expected) in [
        (
            GAME.replace("Commands.InsertResource(new State { Frames = 10 });", ""),
            "Missing startup resource",
        ),
        (
            GAME.replace(
                "Frames = 10 });",
                "Frames = 10 }); Commands.InsertResource(new State());",
            ),
            "Duplicate startup resource",
        ),
        (
            GAME.replace("Time time", "Res<State> other, Time time"),
            "duplicate resource",
        ),
        (
            GAME.replace(
                "[Resource] public struct State",
                "[Component] public struct State",
            ),
            "unregistered resource",
        ),
        (
            GAME.replace(
                "[Resource] public struct State",
                "[Component, Resource] public struct State",
            ),
            "cannot also be",
        ),
        (
            GAME.replace(
                "Commands.InsertResource(new State",
                "Commands.Spawn(new State",
            ),
            "not a registered component",
        ),
        (GAME.replace("long Frames", "int Frames"), "padding"),
        (GAME.replace("ResMut<State>", "Res<State>"), "CS8332"),
    ] {
        fs::write(dir.path().join("Game.cs"), source).unwrap();
        // SAFETY: fixtures do not escape any borrowed data.
        let err = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(
            err.to_string().contains(expected),
            "expected {expected}, got {err}"
        );
    }
}

#[test]
fn resource_preflight_checks_order_access_and_layout() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), GAME).unwrap();
    let mut host = CSharp::new();
    host.enable_ecs();
    let script = host.load(dir.path()).unwrap();
    let state = (true, "State{Frames:l,Elapsed:d}/16/0,8");
    let settings = (false, "Settings{Speed:f,Start:i}/8/0,4");
    let check =
        |params: &[(bool, &str)]| script.dynamic_batch_with_resources("Game.Step", "", "", params);
    assert!(check(&[state, settings]).is_ok());
    assert!(check(&[settings, state]).is_err());
    assert!(check(&[(false, state.1), settings]).is_err());
    assert!(check(&[(true, "State{Frames:L,Elapsed:d}/16/0,8"), settings]).is_err());
    assert!(check(&[state]).is_err());
    assert!(check(&[state, settings, settings]).is_err());
}

#[test]
fn updates_cannot_replace_borrowed_resources() {
    let source = GAME.replace(
        "state.Value.Frames++;",
        "Commands.InsertResource(new State { Frames = 99 });",
    );
    let (_dir, mut app) = install(&source);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors[0].contains("only allowed during startup"));
    assert_eq!(
        world
            .resource::<ScriptResources>()
            .read::<i64>(world, "State", "Frames")
            .unwrap(),
        10
    );
}
