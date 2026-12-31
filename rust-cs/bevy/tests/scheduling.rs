use bevy_app::{App, PreUpdate};
use bevy_ecs::prelude::*;
use bevy_time::{Fixed, Time, TimePlugin, TimeUpdateStrategy};
use rust_cs::CSharp;
use rust_cs_bevy::{CSharpUpdate, DynamicPlugin, ScriptDelta, ScriptReport};
use std::{fs, time::Duration};

const GAME: &str = r#"using RustCS;
using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup), Before(nameof(Init))] static void Z() => Host.Log("first");
    [System(Schedule.Startup)] static void Init() => Host.Log("init");
    [System(Schedule.PreUpdate)] static void BeforeFrame() => Host.Log("pre");
    [System(Schedule.FixedUpdate)] static void Step(Time t) => Host.Log($"fixed {(int)(1000*t.DeltaSeconds)}");
    [System(Schedule.Update), After(nameof(Move))] static void Collide() => Host.Log("collide");
    [System(Schedule.Update), Before(nameof(Move))] static void ZInput() => Host.Log("input");
    [System(Schedule.Update)] static void Move(Time t) => Host.Log($"move {(int)(1000*t.DeltaSeconds)}");
    [System(Schedule.PostUpdate)] static void Draw() => Host.Log("post");
}"#;

fn load(source: &str) -> (tempfile::TempDir, DynamicPlugin) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    // SAFETY: fixtures never retain any borrowed views.
    let plugin = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    (dir, plugin.watch(Duration::ZERO, Duration::ZERO))
}

#[test]
fn phases_dependencies_fixed_steps_and_reload() {
    let (dir, game) = load(GAME);
    let mut app = App::new();
    app.add_plugins((TimePlugin, game))
        .insert_resource(Time::<Fixed>::from_seconds(0.01))
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(2))
        .insert_resource(ScriptDelta(0.05))
        .add_systems(
            PreUpdate,
            (|mut report: ResMut<ScriptReport>| report.logs.push("rust".into()))
                .after(CSharpUpdate),
        );
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        report.logs.starts_with(&["first".into(), "init".into()]),
        "{report:?}"
    );
    app.update();
    let expected = [
        "pre", "rust", "fixed 10", "fixed 10", "input", "move 50", "collide", "post",
    ];
    assert_eq!(app.world().resource::<ScriptReport>().logs, expected);
    let path = dir.path().join("Game.cs");
    for bad in [
        GAME.replace("Schedule.PostUpdate", "Schedule.Update"),
        GAME.replace("After(nameof(Move))", "Before(nameof(Move))"),
        GAME.replace(
            "Before(nameof(Move))",
            "Before(nameof(Move)), After(nameof(Collide))",
        ),
    ] {
        fs::write(&path, bad).unwrap();
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(!report.reloaded && report.errors.len() == 1, "{report:?}");
        assert_eq!(report.logs, expected);
    }
    fs::write(path, GAME.replace("fixed ", "tick ")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty());
    assert_eq!(
        report.logs,
        [
            "pre", "rust", "tick 10", "tick 10", "input", "move 50", "collide", "post"
        ]
    );
}

#[test]
fn bad_dependencies_are_load_errors() {
    let dir = tempfile::tempdir().unwrap();
    for (source, needle) in [
        (
            GAME.replace("After(nameof(Move))", "After(\"Missing\")"),
            "unknown",
        ),
        (
            GAME.replace("After(nameof(Move))", "After(nameof(Draw))"),
            "different schedules",
        ),
        (
            GAME.replace("After(nameof(Move))", "After(nameof(Collide))"),
            "cycle",
        ),
        (
            GAME.replace("After(nameof(Move))", "After(\"Other\")")
                + r#"
        class X { [System(Schedule.Update)] static void Other() {} }
        class Y { [System(Schedule.Update)] static void Other() {} }"#,
            "ambiguous",
        ),
    ] {
        fs::write(dir.path().join("Game.cs"), source).unwrap();
        // SAFETY: no data borrows occur during discovery.
        let err = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(err.to_string().contains(needle), "{err}");
    }
}

#[test]
fn commands_flush_between_phases_and_errors_stop_the_frame() {
    let (_dir, game) = load(
        r#"using RustCS; using RustCS.Ecs;
    [Component] public struct A { public float X; }
    [Component] public struct B { public float X; }
    static class Game {
        static bool first = true;
        [System(Schedule.PreUpdate)] static void Spawn() => Commands.Spawn(new A(), new B());
        [System(Schedule.Update)] static void Move(Query<Write<A>, Read<B>> q, Time t) {
            if (first) {
                first = false;
                Commands.Spawn(new A(), new B());
                throw new System.Exception("failed step");
            }
        }
        [System(Schedule.PostUpdate)] static void Done() => Host.Log("done");
    }"#,
    );
    let mut app = App::new();
    app.add_plugins(game);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.logs.is_empty() && report.errors[0].contains("failed step"));
    assert_eq!(report.rows, 1);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!(report.rows, 2);
    assert_eq!(report.logs, ["done"]);
}
