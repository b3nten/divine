use bevy_app::App;
use bevy_ecs::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptEvent, ScriptEvents, ScriptReport};
use std::{fs, time::Duration};

const GAME: &str = r#"using RustCS;
using RustCS.Ecs;
[Component] struct Loot { public int Amount; }
[Event] struct Hit { public int Damage; }
[Event] struct Burst { public int Power; }
[Message] struct Points { public int Value; }
static class Game {
    [System(Schedule.Update)] static void Attack() {
        Commands.Trigger(new Hit { Damage = 5 });
        Host.Log("attack");
    }
    [System(Schedule.Update), After(nameof(Attack))]
    static void End() => Host.Log("end");

    [Observer] static void Reward(On<Hit> hit, MessageWriter<Points> points) {
        Host.Log($"award {hit.Value.Damage}");
        points.Write(new Points { Value = 2 * hit.Value.Damage });
        Commands.Spawn(new Loot { Amount = hit.Value.Damage });
        Commands.Trigger(new Burst { Power = hit.Value.Damage + 1 });
    }
    [Observer] static void Audit(On<Hit> hit) => Host.Log($"audit {hit.Value.Damage}");
    [Observer] static void Particles(On<Burst> burst) => Host.Log($"burst {burst.Value.Power}");

    [System(Schedule.PostUpdate)] static void Score(MessageReader<Points> points) {
        foreach (var score in points.Read()) Host.Log($"score {score.Value}");
    }
    [System(Schedule.PostUpdate)] static void Treasure(Query<Read<Loot>> q) {
        foreach (var batch in q.Batches()) Host.Log($"loot {batch.Read<Loot>().Length}");
    }
}"#;

fn load(source: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    // SAFETY: fixtures retain no borrowed views.
    let plugin = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(plugin.watch(Duration::ZERO, Duration::ZERO));
    (dir, app)
}

#[derive(Resource, Default)]
struct Observed(Vec<(String, i32)>);

#[test]
fn deferred_trigger_native_fanout_chaining_messages_and_structural_effects() {
    let (_dir, mut app) = load(GAME);
    app.init_resource::<Observed>().add_observer(
        |event: On<ScriptEvent>, mut seen: ResMut<Observed>| {
            seen.0.push((
                event.name().into(),
                i32::from_ne_bytes(event.bytes().try_into().unwrap()),
            ));
        },
    );
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        report.logs,
        [
            "attack", "end", "audit 5", "award 5", "burst 6", "score 10", "loot 1"
        ]
    );
    assert_eq!(
        app.world().resource::<Observed>().0,
        [("Hit".into(), 5), ("Burst".into(), 6)]
    );
    let registry = app.world().resource::<ScriptEvents>();
    assert!(registry.event("Points", [0; 4]).is_err());
    assert!(registry.event("Hit", [0; 8]).is_err());
    let event = registry.event("Hit", 8i32.to_ne_bytes()).unwrap();
    app.world_mut().trigger(event);
    assert!(
        app.world()
            .resource::<ScriptReport>()
            .logs
            .ends_with(&["audit 8".into(), "award 8".into()])
    );
    app.world_mut().flush();
    assert_eq!(
        app.world().resource::<ScriptReport>().logs.last().unwrap(),
        "burst 9"
    );
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        report.logs,
        [
            "attack", "end", "audit 5", "award 5", "burst 6", "score 16", "score 10", "loot 3"
        ]
    );
}

#[test]
fn reload_replaces_handlers_once_and_rejects_incompatible_schemas() {
    let (dir, mut app) = load(GAME);
    let path = dir.path().join("Game.cs");
    app.update();
    fs::write(&path, GAME.replace("audit ", "updated ")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty(), "{report:?}");
    assert_eq!(
        report.logs,
        [
            "attack",
            "end",
            "updated 5",
            "award 5",
            "burst 6",
            "score 10",
            "loot 2"
        ]
    );
    for bad in [
        GAME.replace("int Power", "long Power"),
        GAME.replace("void Audit", "void Changed"),
    ] {
        fs::write(&path, bad).unwrap();
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(
            !report.reloaded && report.errors[0].contains("schema changed"),
            "{report:?}"
        );
        assert_eq!(report.logs[2], "updated 5");
    }
}

#[test]
fn observer_failure_drops_only_its_commands_and_trigger_cycles_are_bounded() {
    let (_dir, mut app) = load(
        &GAME
            .replace(
                "        Commands.Trigger(new Burst { Power = hit.Value.Damage + 1 });",
                "        throw new System.Exception(\"boom\");",
            )
            .replace("void Audit", "void Trace"),
    );
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!(report.logs, ["attack", "end", "audit 5"]);
    assert!(
        report.errors[0].contains("Game.Reward") && report.errors[0].contains("boom"),
        "{report:?}"
    );

    let (_dir, mut app) = load(
        r#"using RustCS.Ecs;
[Event] struct Loop { public int Count; }
static class Game {
    [System(Schedule.Update)] static void Start() => Commands.Trigger(new Loop());
    [Observer] static void Again(On<Loop> e) => Commands.Trigger(e.Value);
}"#,
    );
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].contains("exceeds 32"), "{report:?}");
}

#[test]
fn reject_invalid_observers_and_malformed_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Game.cs");
    for (source, expected) in [
        (
            GAME.replace("[Event] struct Hit", "struct Hit"),
            "registered [Event]",
        ),
        (
            GAME.replace("[Event] struct Hit", "[Component, Event] struct Hit"),
            "cannot also",
        ),
        (
            GAME.replace(
                "Audit(On<Hit> hit) => Host.Log($\"audit {hit.Value.Damage}\")",
                "Audit() => Host.Log(\"audit\")",
            ),
            "requires On<T>",
        ),
        (
            GAME.replace("Audit(On<Hit> hit)", "Audit(On<Hit> hit, Time time)"),
            "only accepts",
        ),
        (
            GAME.replace(
                "[Observer] static void Audit",
                "[Observer, System(Schedule.Update)] static void Audit",
            ),
            "cannot be scheduled",
        ),
    ] {
        fs::write(&path, source).unwrap();
        let err = unsafe { DynamicPlugin::load(CSharp::new(), &path) }
            .err()
            .unwrap();
        assert!(err.to_string().contains(expected), "{err}");
    }
    fs::write(&path, GAME).unwrap();
    let mut cs = CSharp::new();
    cs.enable_ecs();
    let mut script = cs.load(dir.path()).unwrap();
    for (name, descriptor, size) in [
        ("Game.Missing", "Hit{Damage:i}/4/0", 4),
        ("Game.Audit", "Hit{Damage:f}/4/0", 4),
        ("Game.Audit", "Hit{Damage:i}/4/0", 3),
        ("Game.Audit", "Hit{Damage:i}/4/0", 5),
    ] {
        assert!(
            script
                .call_ecs_observer(name, descriptor, &vec![0; size])
                .is_err()
        );
    }
}
