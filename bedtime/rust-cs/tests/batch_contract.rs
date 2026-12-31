use rust_cs::{CSharp, CSharpPod};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tempfile::tempdir;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Position {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Velocity {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Unregistered {
    pub value: f32,
}

fn host() -> CSharp {
    let mut cs = CSharp::new();
    cs.register_pod::<Position>().unwrap();
    cs.register_pod::<Velocity>().unwrap();
    cs
}

const LIVE: &str = r#"
    using RustCS;
    int ticks = 0;
    Host.Log("start");
    Host.Export("ticks", () => ticks);
    Host.OnUpdate(_ => { ++ticks; Host.Log("tick " + ticks); });
    Host.ExportBatch<Position, Velocity>("move", (p, v, dt) => {
        p[0].X += v[0].X * dt;
        Host.Log("moved");
    });
"#;

const MISSING: &str = r#"
    using RustCS;
    Host.Log("candidate");
    Host.Export("move", (Position p, Velocity v, float dt) => 0);
"#;

const SWAPPED: &str = r#"
    using RustCS;
    Host.Log("candidate");
    Host.ExportBatch<Velocity, Position>("move", (v, p, dt) => { });
"#;

fn with_mark(source: &str) -> String {
    source.replacen("using RustCS;", "using RustCS;\n    Host.Mark();", 1)
}

#[test]
fn require_batch_checks_signature_without_running_the_handler() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Move.cs"), LIVE).unwrap();
    let mut game = host().load(dir.path()).unwrap();
    assert_eq!(game.logs(), ["start"]);
    game.require_batch::<Position, Velocity>("move").unwrap();
    // Validation does not invoke the handler or replace startup logs.
    assert_eq!(game.logs(), ["start"]);
    assert_eq!(game.call::<i32>("ticks", ()).unwrap(), 0);

    let err = game
        .require_batch::<Velocity, Position>("move")
        .unwrap_err();
    assert!(err.to_string().contains("descriptor mismatch"), "{err}");
    let err = game
        .require_batch::<Position, Velocity>("missing")
        .unwrap_err();
    assert!(
        err.to_string().contains("Unknown batch export 'missing'"),
        "{err}"
    );
    let err = game
        .require_batch::<Position, Velocity>("ticks")
        .unwrap_err();
    assert!(
        err.to_string().contains("Unknown batch export 'ticks'"),
        "{err}"
    );
    let err = game.require_batch::<Position, Velocity>("  ").unwrap_err();
    assert!(err.to_string().contains("must not be blank"), "{err}");
    let err = game
        .require_batch::<Unregistered, Velocity>("move")
        .unwrap_err();
    assert!(
        err.to_string().contains("not registered for batches"),
        "{err}"
    );
    assert_eq!(game.call::<i32>("ticks", ()).unwrap(), 0);

    let mut p = [Position { x: 1., y: 2. }];
    let v = [Velocity { x: 3., y: 4. }];
    // A cached contract must never bypass the generic type check when
    // the caller supplies different slices under the same export name.
    // SAFETY: LIVE respects its spans. Wrong types must fail before dispatch.
    let wrong = unsafe { game.call_batch("move", &mut p, &[Position { x: 1., y: 2. }], 2.) };
    assert!(
        wrong
            .unwrap_err()
            .to_string()
            .contains("wrong column types")
    );
    assert_eq!(p[0].x, 1.);
    // SAFETY: LIVE only mutates p[0].X and reads v.
    unsafe { game.call_batch("move", &mut p, &v, 2.) }.unwrap();
    assert_eq!(p[0], Position { x: 7., y: 2. });
    assert_eq!(game.logs(), ["moved"]);
}

#[test]
fn manual_reload_rejects_bad_batch_contracts_and_preserves_live_state() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Move.cs");
    fs::write(&script, LIVE).unwrap();
    let mut game = host().load(dir.path()).unwrap();
    game.require_batch::<Position, Velocity>("move").unwrap();
    game.update(0.).unwrap();
    assert_eq!(game.logs(), ["tick 1"]);

    fs::write(&script, MISSING).unwrap();
    let err = game.reload().unwrap_err().to_string();
    assert!(err.contains("Unknown batch export 'move'"), "{err}");
    assert_eq!(game.logs(), ["tick 1"]);
    game.update(0.).unwrap();
    assert_eq!(game.logs(), ["tick 2"]);
    let mut p = [Position { x: 0., y: 0. }];
    let v = [Velocity { x: 2., y: 0. }];
    // SAFETY: LIVE only mutates p[0].X.
    unsafe { game.call_batch("move", &mut p, &v, 1.) }.unwrap();
    assert_eq!(p[0].x, 2.);
    assert_eq!(game.logs(), ["moved"]);

    fs::write(&script, SWAPPED).unwrap();
    let err = game.reload().unwrap_err().to_string();
    assert!(err.contains("descriptor mismatch"), "{err}");
    assert_eq!(game.logs(), ["moved"]);
    game.update(0.).unwrap();
    assert_eq!(game.logs(), ["tick 3"]);
    assert_eq!(game.call::<i32>("ticks", ()).unwrap(), 3);

    fs::write(&script, LIVE.replace("\"start\"", "\"fixed\"")).unwrap();
    game.reload().unwrap();
    assert_eq!(game.logs(), ["fixed"]);
    fs::write(&script, SWAPPED).unwrap();
    let err = game.reload().unwrap_err().to_string();
    assert!(err.contains("descriptor mismatch"), "{err}");
    assert_eq!(game.logs(), ["fixed"]);

    fs::write(&script, LIVE.replace("\"start\"", "\"recovered\"")).unwrap();
    game.reload().unwrap();
    assert_eq!(game.logs(), ["recovered"]);
}

#[test]
fn watched_reload_rejects_bad_batch_once_and_keeps_old_instance_until_next_edit() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Move.cs");
    fs::write(&script, LIVE).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let counter = starts.clone();
    let mut cs = host();
    cs.register_function("mark", move || {
        counter.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    let mut game = cs.load(dir.path()).unwrap();
    game.set_reload_timing(Duration::ZERO, Duration::ZERO);
    game.require_batch::<Position, Velocity>("move").unwrap();
    game.update(0.).unwrap();
    assert_eq!(game.logs(), ["tick 1"]);

    fs::write(&script, with_mark(MISSING)).unwrap();
    let err = game.poll_reload().unwrap_err().to_string();
    assert!(err.contains("Unknown batch export 'move'"), "{err}");
    assert_eq!(starts.load(Ordering::Relaxed), 1);
    assert_eq!(game.logs(), ["tick 1"]);
    assert!(!game.poll_reload().unwrap());
    assert_eq!(starts.load(Ordering::Relaxed), 1);
    game.update(0.).unwrap();
    assert_eq!(game.logs(), ["tick 2"]);

    fs::write(&script, with_mark(SWAPPED)).unwrap();
    let err = game.poll_reload().unwrap_err().to_string();
    assert!(err.contains("descriptor mismatch"), "{err}");
    assert_eq!(starts.load(Ordering::Relaxed), 2);
    assert_eq!(game.logs(), ["tick 2"]);
    assert!(!game.poll_reload().unwrap());
    assert_eq!(starts.load(Ordering::Relaxed), 2);

    fs::write(&script, LIVE.replace("\"start\"", "\"fixed\"")).unwrap();
    assert!(game.poll_reload().unwrap());
    assert_eq!(starts.load(Ordering::Relaxed), 2);
    assert_eq!(game.logs(), ["fixed"]);
    let mut p = [Position { x: 0., y: 0. }];
    let v = [Velocity { x: 2., y: 0. }];
    // SAFETY: LIVE only mutates p[0].X.
    unsafe { game.call_batch("move", &mut p, &v, 1.) }.unwrap();
    assert_eq!(p[0].x, 2.);
    assert_eq!(game.logs(), ["moved"]);

    fs::write(&script, with_mark(SWAPPED)).unwrap();
    let err = game.poll_reload().unwrap_err().to_string();
    assert!(err.contains("descriptor mismatch"), "{err}");
    assert_eq!(starts.load(Ordering::Relaxed), 3);
    assert_eq!(game.logs(), ["moved"]);
    assert!(!game.poll_reload().unwrap());
    assert_eq!(starts.load(Ordering::Relaxed), 3);

    fs::write(&script, LIVE.replace("\"start\"", "\"recovered\"")).unwrap();
    assert!(game.poll_reload().unwrap());
    assert_eq!(game.logs(), ["recovered"]);
}

#[test]
fn every_required_batch_is_enforced_on_reload() {
    const BOTH: &str = r#"
        using RustCS;
        Host.Log("both");
        Host.ExportBatch<Position, Velocity>("move", (p, v, dt) => { });
        Host.ExportBatch<Velocity, Position>("turn", (v, p, dt) => { });
    "#;
    const ONLY_MOVE: &str = r#"
        using RustCS;
        Host.Log("move only");
        Host.ExportBatch<Position, Velocity>("move", (p, v, dt) => { });
    "#;
    let dir = tempdir().unwrap();
    let script = dir.path().join("Game.cs");
    fs::write(&script, BOTH).unwrap();
    let mut game = host().load(&script).unwrap();
    game.require_batch::<Position, Velocity>("move").unwrap();
    game.require_batch::<Velocity, Position>("turn").unwrap();
    assert_eq!(game.logs(), ["both"]);

    fs::write(&script, ONLY_MOVE).unwrap();
    let err = game.reload().unwrap_err().to_string();
    assert!(err.contains("Unknown batch export 'turn'"), "{err}");
    assert_eq!(game.logs(), ["both"]);

    fs::write(&script, BOTH.replace("\"both\"", "\"recovered\"")).unwrap();
    game.reload().unwrap();
    assert_eq!(game.logs(), ["recovered"]);
}
