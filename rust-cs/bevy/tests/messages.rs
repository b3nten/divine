use bevy_app::App;
use bevy_ecs::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptMessage, ScriptMessages, ScriptReport};
use std::{fs, time::Duration};

const GAME: &str = r#"using RustCS;
using RustCS.Ecs;
[Message] struct Hit { public int Damage; }
[Message] struct Heal { public int Amount; }
static class Game {
    [System(Schedule.PreUpdate)]
    static void Early(MessageReader<Hit> hits) {
        foreach (var hit in hits.Read()) Host.Log($"early {hit.Damage}");
    }
    [System(Schedule.Update)]
    static void Publish(MessageWriter<Hit> hits, Time time, MessageWriter<Heal> heals) {
        hits.Write(new Hit { Damage = 7 });
        heals.Write(new Heal { Amount = 3 });
        hits.Write(new Hit { Damage = 8 });
    }
    [System(Schedule.Update), After(nameof(Publish))]
    static void Late(MessageReader<Heal> heals, MessageReader<Hit> hits) {
        foreach (var hit in hits.Read()) Host.Log($"late {hit.Damage}");
        foreach (var heal in heals.Read()) Host.Log($"heal {heal.Amount}");
        if (!hits.Read().IsEmpty) throw new System.Exception("read twice");
    }
}"#;

fn load(source: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    // SAFETY: the fixtures use scoped views and retain no references.
    let plugin = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(plugin.watch(Duration::ZERO, Duration::ZERO));
    (dir, app)
}

fn send(app: &mut App, damage: i32) {
    let msg = app
        .world()
        .resource::<ScriptMessages>()
        .message("Hit", damage.to_ne_bytes())
        .unwrap();
    app.world_mut().write_message(msg);
}

fn check(app: &mut App, expected: &[&str]) {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(report.logs, expected);
}

#[test]
fn ordered_delivery_independent_cursors_and_compatible_reload() {
    let (dir, mut app) = load(GAME);
    let types = app.world().resource::<ScriptMessages>();
    assert!(types.message("Missing", [0; 4]).is_err());
    assert!(types.message("Hit", [0; 8]).is_err());
    send(&mut app, 1);
    check(
        &mut app,
        &["early 1", "late 1", "late 7", "late 8", "heal 3"],
    );
    let messages = app.world().resource::<Messages<ScriptMessage>>();
    let mut cursor = messages.get_cursor();
    let records: Vec<_> = cursor
        .read(messages)
        .map(|m| (m.name(), i32::from_ne_bytes(m.bytes().try_into().unwrap())))
        .collect();
    assert_eq!(records, [("Hit", 1), ("Hit", 7), ("Heal", 3), ("Hit", 8)]);
    let path = dir.path().join("Game.cs");
    fs::write(&path, GAME.replace("late ", "new ")).unwrap();
    check(
        &mut app,
        &["early 7", "early 8", "new 7", "new 8", "heal 3"],
    );
    assert!(app.world().resource::<ScriptReport>().reloaded);
    for bad in [GAME.replace("int Damage", "long Damage"), GAME.replace("MessageReader<Hit> hits) {\n        foreach (var hit in hits.Read()) Host.Log($\"early {hit.Damage}\");", "MessageWriter<Hit> hits) {")] {
        fs::write(&path, bad).unwrap();
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(!report.reloaded && report.errors[0].contains("schema changed"), "{report:?}");
        assert_eq!(report.logs, ["early 7", "early 8", "new 7", "new 8", "heal 3"]);
    }
}

#[test]
fn empty_query_unread_messages_expiry_and_multiple_tables() {
    let (_dir, mut app) = load(
        r#"using RustCS;
using RustCS.Ecs;
[Message] struct Hit { public int Damage; }
[Component] struct A { public int X; }
[Component] struct B { public int X; }
static class Game {
    static int tick;
    [System(Schedule.Update)]
    static void Add() {
        if (++tick == 2) { Commands.Spawn(new A()); Commands.Spawn(new A(), new B()); }
    }
    [System(Schedule.Update)]
    static void Check(Query<Read<A>> q, MessageReader<Hit> hits) {
        Host.Log("table");
        foreach(var hit in hits.Read()) Host.Log($"hit {hit.Damage}");
    }
    [System(Schedule.PostUpdate)]
    static void Skip(MessageReader<Hit> hits) {
        if (tick == 3) foreach(var hit in hits.Read()) Host.Log($"skip {hit.Damage}");
    }
}"#,
    );
    send(&mut app, 1);
    check(&mut app, &[]);
    // Deliver during the second update after Bevy message maintenance.
    // Neither an empty query nor a deliberately skipped Read consumes it.
    app.add_systems(
        bevy_app::PreUpdate,
        (|mut sent: Local<bool>,
          registry: Res<ScriptMessages>,
          mut out: MessageWriter<ScriptMessage>| {
            if !*sent {
                out.write(registry.message("Hit", 2i32.to_ne_bytes()).unwrap());
                *sent = true;
            }
        })
        .after(rust_cs_bevy::CSharpUpdate),
    );
    check(&mut app, &[]);
    check(&mut app, &["table", "hit 2", "table", "skip 2"]);
    check(&mut app, &["table", "table"]);
}

#[test]
fn failing_system_does_not_publish_or_consume() {
    let (_dir, mut app) = load(
        r#"using RustCS;
using RustCS.Ecs;
[Message] struct Hit { public int Damage; }
[Message] struct Done { public int Value; }
static class Game {
    static bool fail = true;
    [System(Schedule.Update)]
    static void Run(MessageReader<Hit> hits, MessageWriter<Done> done) {
        foreach (var hit in hits.Read()) done.Write(new Done { Value = hit.Damage });
        if (fail) { fail = false; throw new System.Exception("oops"); }
    }
    [System(Schedule.PostUpdate)]
    static void Read(MessageReader<Done> done) {
        foreach (var item in done.Read()) Host.Log($"done {item.Value}");
    }
}"#,
    );
    app.add_systems(
        bevy_app::PreUpdate,
        (|mut sent: Local<bool>,
          registry: Res<ScriptMessages>,
          mut out: MessageWriter<ScriptMessage>| {
            if !*sent {
                out.write(registry.message("Hit", 42i32.to_ne_bytes()).unwrap());
                *sent = true;
            }
        })
        .after(rust_cs_bevy::CSharpUpdate),
    );
    app.update();
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("oops"));
    check(&mut app, &["done 42"]);
    check(&mut app, &[]);
}

#[test]
fn reject_invalid_access_and_malformed_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Game.cs");
    for (source, expected) in [
        (
            GAME.replace("[Message] struct Hit", "struct Hit"),
            "unregistered message",
        ),
        (
            GAME.replace("Time time", "MessageReader<Hit> other"),
            "duplicate message",
        ),
        (
            GAME.replace("[Message] struct Hit", "[Message, Resource] struct Hit"),
            "cannot also",
        ),
    ] {
        fs::write(&file, source).unwrap();
        let err = unsafe { DynamicPlugin::load(CSharp::new(), &file) }
            .err()
            .unwrap();
        assert!(err.to_string().contains(expected), "{err}");
    }
    fs::write(&file, GAME).unwrap();
    let mut cs = CSharp::new();
    cs.enable_ecs();
    let mut script = cs.load(dir.path()).unwrap();
    assert!(
        script
            .set_ecs_messages("Game.Early", "Hit{Damage:f}/4/0", &[0; 4])
            .is_err()
    );
    assert!(
        script
            .set_ecs_messages("Game.Publish", "Hit{Damage:i}/4/0", &[0; 4])
            .is_err()
    );
    assert!(
        script
            .set_ecs_messages("Game.Early", "Hit{Damage:i}/4/0", &[0; 3])
            .is_err()
    );
}
