use bevy_app::prelude::*;
use bevy_ecs::{component::Mutable, entity_disabling::Disabled, prelude::*};
use rust_cs::{CSharp, CSharpPod, Error};
use rust_cs_bevy::{CSharpPlugin, CSharpUpdate, ScriptDelta, ScriptReport};
use std::{fs, path::Path};
use tempfile::tempdir;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Position {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Velocity {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Component, Clone, Copy, CSharpPod)]
#[component(storage = "SparseSet")]
struct Sparse {
    pub x: f32,
    pub y: f32,
}

#[derive(Component)]
struct Tag;

const MOVE: &str = r#"
using RustCS;
Host.ExportBatch<Position, Velocity>("move", (p, v, dt) => {
    Host.Log(p.Length.ToString());
    for (int i = 0; i < p.Length; i++) { p[i].X += v[i].X * dt; p[i].Y += v[i].Y * dt; }
});
"#;

const THROW: &str = r#"
using RustCS;
Host.ExportBatch<Position, Velocity>("move", (p, v, dt) => {
    if (dt < 0) { p[0].X += 1000; throw new System.Exception("bad delta"); }
    for (int i = 0; i < p.Length; i++) { p[i].X += v[i].X * dt; p[i].Y += v[i].Y * dt; }
    Host.Log(p.Length.ToString());
});
"#;

fn pos(x: f32, y: f32) -> Position {
    Position { x, y }
}
fn vel(x: f32, y: f32) -> Velocity {
    Velocity { x, y }
}

fn at(app: &App, entity: Entity) -> Position {
    *app.world().get::<Position>(entity).unwrap()
}

#[derive(Resource, Default)]
struct Seen(Vec<Entity>, Vec<Entity>, Vec<Entity>);

fn observe(
    positions: Query<Entity, Changed<Position>>,
    velocities: Query<Entity, Changed<Velocity>>,
    disabled: Query<Entity, (Changed<Position>, With<Disabled>)>,
    mut seen: ResMut<Seen>,
) {
    seen.0 = positions.iter().collect();
    seen.1 = velocities.iter().collect();
    seen.2 = disabled.iter().collect();
}

fn sorted(mut entities: Vec<Entity>) -> Vec<Entity> {
    entities.sort();
    entities
}

fn logged_lengths(report: &ScriptReport) -> Vec<usize> {
    let mut lengths: Vec<usize> = report.logs.iter().map(|s| s.parse().unwrap()).collect();
    lengths.sort();
    lengths
}

fn app_with(script: &str) -> (tempfile::TempDir, App) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Move.cs"), script).unwrap();
    let plugin =
        unsafe { CSharpPlugin::<Position, Velocity>::load(CSharp::new(), dir.path(), "move") }
            .unwrap();
    let mut app = App::new();
    app.add_plugins(plugin);
    app.insert_resource(ScriptDelta(0.5));
    app.insert_resource(Seen::default());
    app.add_systems(Update, observe.after(CSharpUpdate));
    (dir, app)
}

#[test]
fn moves_tables_follows_archetypes_and_marks_only_writable_rows_changed() {
    let (_dir, mut app) = app_with(MOVE);
    let w = app.world_mut();
    let a0 = w.spawn((pos(0., 0.), vel(2., -4.))).id();
    let a1 = w.spawn((pos(10., 20.), vel(-2., 4.))).id();
    let b0 = w.spawn((pos(0., 0.), vel(1., 1.), Tag)).id();
    let b1 = w.spawn((pos(0., 0.), vel(2., 2.), Tag)).id();
    let b2 = w.spawn((pos(0., 0.), vel(3., 3.), Tag)).id();
    let only_pos = w.spawn(pos(7., 8.)).id();
    let only_vel = w.spawn(vel(9., 9.)).id();
    let disabled = w.spawn((pos(5., 6.), vel(1., 1.), Disabled)).id();

    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (5, 2));
    assert_eq!(logged_lengths(report), [2, 3]);
    assert!(report.errors.is_empty() && !report.reloaded);
    assert_eq!(at(&app, a0), pos(1., -2.));

    // Second update after spawn: insertion ticks are stale, so only writable rows changed.
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (5, 2));
    let seen = app.world().resource::<Seen>();
    assert_eq!(sorted(seen.0.clone()), sorted(vec![a0, a1, b0, b1, b2]));
    assert!(seen.1.is_empty() && seen.2.is_empty());
    assert_eq!(at(&app, a0), pos(2., -4.));
    assert_eq!(at(&app, a1), pos(8., 24.));
    assert_eq!(at(&app, b2), pos(3., 3.));
    assert_eq!(at(&app, only_pos), pos(7., 8.));
    assert_eq!(app.world().get::<Velocity>(only_vel), Some(&vel(9., 9.)));
    assert_eq!(at(&app, disabled), pos(5., 6.));

    // Archetype changes: a0 joins table B, a1 leaves the query, empty table A is skipped.
    app.world_mut().entity_mut(a0).insert(Tag);
    app.world_mut().entity_mut(a1).remove::<Velocity>();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (4, 1));
    assert_eq!(at(&app, a0), pos(3., -6.));
    assert_eq!(at(&app, a1), pos(8., 24.));

    // a0 returns to a repopulated table A; table B is now empty.
    app.world_mut().entity_mut(a0).remove::<Tag>();
    app.world_mut().despawn_all::<With<Tag>>();
    let e2 = app.world_mut().spawn((pos(10., 10.), vel(2., 4.))).id();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (2, 1));
    assert_eq!(logged_lengths(report), [2]);
    assert_eq!(at(&app, a0), pos(4., -8.));
    assert_eq!(at(&app, e2), pos(11., 12.));

    // No matches: only partial/disabled entities remain and diagnostics reset.
    app.world_mut().despawn_all::<With<Velocity>>();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (0, 0));
    assert!(report.logs.is_empty() && report.errors.is_empty());
}

#[test]
fn partial_write_error_stops_marks_changed_and_retries_next_frame() {
    let (_dir, mut app) = app_with(THROW);
    let w = app.world_mut();
    let a0 = w.spawn((pos(0., 0.), vel(2., 4.))).id();
    let a1 = w.spawn((pos(0., 0.), vel(2., 4.))).id();
    let b0 = w.spawn((pos(0., 0.), vel(2., 4.), Tag)).id();
    let b1 = w.spawn((pos(0., 0.), vel(2., 4.), Tag)).id();
    let b2 = w.spawn((pos(0., 0.), vel(2., 4.), Tag)).id();
    let _only_pos = w.spawn(pos(3., 4.)).id();
    let _disabled = w.spawn((pos(5., 6.), vel(2., 4.), Disabled)).id();
    let matching = [a0, a1, b0, b1, b2];

    app.update();
    assert_eq!(at(&app, a0), pos(1., 2.));

    app.insert_resource(ScriptDelta(-1.0));
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].contains("bad delta"));
    let hit = matching
        .iter()
        .copied()
        .find(|&e| at(&app, e).x > 900.)
        .expect("one table should be partially written before the throw");
    let failed = if matching[..2].contains(&hit) {
        &matching[..2]
    } else {
        &matching[2..]
    };
    assert_eq!(at(&app, hit), pos(1001., 2.));
    for &e in matching.iter().filter(|&&e| e != hit) {
        assert_eq!(at(&app, e), pos(1., 2.));
    }
    // Bevy marks the entire failing table changed, though only row 0 was written.
    let seen = app.world().resource::<Seen>();
    assert_eq!(sorted(seen.0.clone()), sorted(failed.to_vec()));
    assert!(seen.1.is_empty() && seen.2.is_empty());

    app.insert_resource(ScriptDelta(0.5));
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (5, 2));
    assert_eq!(logged_lengths(report), [2, 3]);
    assert!(report.errors.is_empty());
    assert_eq!(at(&app, hit), pos(1002., 4.));
    assert_eq!(at(&app, if hit == a0 { a1 } else { a0 }), pos(2., 4.));
    assert_eq!(at(&app, if hit == b0 { b1 } else { b0 }), pos(2., 4.));
    let seen = app.world().resource::<Seen>();
    assert_eq!(sorted(seen.0.clone()), sorted(matching.to_vec()));
    assert!(seen.1.is_empty() && seen.2.is_empty());
}

#[test]
fn rejects_same_type_and_sparse_pairs_at_load() {
    fn reject<W, R>(dir: &Path) -> Error
    where
        W: Component<Mutability = Mutable> + CSharpPod,
        R: Component + CSharpPod,
    {
        unsafe { CSharpPlugin::<W, R>::load(CSharp::new(), dir, "move") }
            .err()
            .expect("expected load rejection")
    }
    let dir = tempdir().unwrap();
    for (name, types) in [
        ("same", "Position, Position"),
        ("sparse_w", "Sparse, Velocity"),
        ("sparse_r", "Position, Sparse"),
    ] {
        let path = dir.path().join(name);
        fs::create_dir(&path).unwrap();
        let body =
            format!("using RustCS;\nHost.ExportBatch<{types}>(\"move\", (a, b, t) => {{ }});");
        fs::write(path.join("Move.cs"), body).unwrap();
    }
    for error in [
        reject::<Position, Position>(&dir.path().join("same")),
        reject::<Sparse, Velocity>(&dir.path().join("sparse_w")),
        reject::<Position, Sparse>(&dir.path().join("sparse_r")),
    ] {
        assert!(!error.to_string().contains("error CS"), "{error}");
    }
}

#[test]
fn reload_validates_before_install_and_keeps_entities_across_edits() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("Watch.cs");
    let initial = MOVE.replace(
        "using RustCS;",
        r#"using RustCS;
        Host.Log("start");
        int frames = 0;
        Host.OnUpdate(dt => Host.Log($"frame {++frames}"));"#,
    );
    fs::write(&path, &initial).unwrap();
    // SAFETY: all test revisions obey the synchronous column borrows.
    let plugin = unsafe { CSharpPlugin::<Position, Velocity>::load(CSharp::new(), &path, "move") }
        .unwrap()
        .watch(std::time::Duration::ZERO, std::time::Duration::ZERO);
    let mut app = App::new();
    app.insert_resource(ScriptDelta(1.)).add_plugins(plugin);
    app.update();
    assert_eq!(
        app.world().resource::<ScriptReport>().logs,
        ["start", "frame 1"]
    );
    // A valid program, but not a replacement for this particular Bevy system.
    fs::write(&path, MOVE.replace("\"move\"", "\"renamed\"")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].contains("move"));
    assert!(!report.reloaded);
    assert_eq!(report.logs, ["frame 2"]);
    let a = app.world_mut().spawn((pos(4., 0.), vel(1., 0.))).id();
    let b = app.world_mut().spawn((pos(9., 0.), vel(1., 0.), Tag)).id();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty());
    assert_eq!(report.logs, ["frame 3", "1", "1"]);
    assert_eq!(at(&app, a).x, 5.);
    fs::write(&path, initial.replace("v[i].X * dt", "2 * v[i].X * dt")).unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty());
    assert_eq!(report.logs, ["start", "frame 1", "1", "1"]);
    assert_eq!(at(&app, a).x, 7.);
    assert_eq!(at(&app, b).x, 12.);
}
