use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptReport};
use std::fs;
use tempfile::{TempDir, tempdir};

const COMMANDS: &str = r#"using RustCS;
using RustCS.Ecs;
[Component] public struct Health { public float Current; } [Component] public struct Regen { public float Rate; } [Component] public struct Armor { public float Value; }
public static class Game {
    static bool first = true;
    [System(Schedule.Startup)] public static void Setup() {
        Commands.Spawn(new Health { Current = 10 }, new Regen { Rate = 1 }, new Armor { Value = 5 }); Commands.Spawn(new Health { Current = 20 }, new Regen { Rate = 2 }, new Armor { Value = 6 });
        Commands.Spawn(new Health { Current = 30 }, new Regen { Rate = 3 }, new Armor { Value = 7 });
    }
    [System(Schedule.Update)] public static void Alpha(Query<Write<Health>, Read<Regen>> q, Time t) {
        foreach (var b in q.Batches()) {
            var h = b.Write<Health>();
            for (int i = 0; i < h.Length; i++) {
                var e = b.Entity(i);
                if (h[i].Current == 10) { Commands.Insert(e, new Health { Current = 11 }); Commands.Remove<Armor>(e); }
                else if (h[i].Current == 20) { Commands.Insert(e, new Armor { Value = 9 }); Commands.Remove<Regen>(e); }
            }
        }
        if (first) { Commands.Spawn(new Health { Current = 40 }, new Regen { Rate = 4 }, new Armor { Value = 8 }); first = false; }
    }
    [System(Schedule.Update)] public static void Beta(Query<Write<Health>, Read<Regen>> q, Time t) {
        foreach (var b in q.Batches()) {
            var h = b.Write<Health>();
            for (int i = 0; i < h.Length; i++) Host.Log(((int)h[i].Current).ToString());
        }
    }
}
"#;

const STALE: &str = r#"using RustCS;
using RustCS.Ecs;
[Component] public struct Health { public float Current; } [Component] public struct Regen { public float Rate; }
public static class Game {
    static Entity target;
    static int phase;
    [System(Schedule.Startup)] public static void Setup() {
        Commands.Spawn(new Health { Current = 100 }, new Regen { Rate = 1 }); Commands.Spawn(new Health { Current = 200 }, new Regen { Rate = 2 });
    }
    [System(Schedule.Update)] public static void Tick(Query<Write<Health>, Read<Regen>> q, Time t) {
        foreach (var b in q.Batches()) {
            var h = b.Write<Health>();
            for (int i = 0; i < h.Length; i++) {
                if (phase == 0 && h[i].Current == 100) target = b.Entity(i);
                if (phase == 4) {
                    Host.Log(((int)h[i].Current).ToString());
                    if (h[i].Current == 101) Commands.Despawn(b.Entity(i));
                }
            }
        }
        if (phase == 0) Commands.Spawn(new Health { Current = 101 }, new Regen { Rate = 9 });
        else if (phase == 1) Commands.Despawn(target);
        else if (phase == 2) Commands.Insert(target, new Health { Current = 999 });
        else if (phase == 3) Commands.Remove<Regen>(target);
        phase++;
    }
}
"#;

const THROW: &str = r#"using RustCS;
using RustCS.Ecs;
[Component] public struct Health { public float Current; } [Component] public struct Regen { public float Rate; } [Component] public struct Armor { public float Value; }
public static class Game {
    [System(Schedule.Startup)] public static void Setup() { Commands.Spawn(new Health { Current = 1 }, new Regen { Rate = 2 }, new Armor { Value = 3 }); }
    [System(Schedule.Update)] public static void Tick(Query<Write<Health>, Read<Regen>> q, Time t) {
        foreach (var b in q.Batches()) {
            var h = b.Write<Health>();
            for (int i = 0; i < h.Length; i++) {
                if (h[i].Current >= 40) continue;
                h[i].Current = 42;
                var e = b.Entity(i);
                Commands.Spawn(new Health { Current = 7 }, new Regen { Rate = 7 }); Commands.Despawn(e);
                throw new System.Exception("boom");
            }
        }
    }
}
"#;

fn load(source: &str) -> (TempDir, App) {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    let mut app = App::new();
    app.add_plugins(unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap());
    (dir, app)
}

fn values(app: &App, name: &str, field: &str) -> Vec<f32> {
    let (world, sc) = (app.world(), app.world().resource::<ScriptComponents>());
    let mut v: Vec<f32> = world
        .archetypes()
        .iter()
        .flat_map(|a| a.entities())
        .map(|e| e.id())
        .filter_map(|e| sc.read_f32(world, e, name, field).ok())
        .collect();
    v.sort_by(f32::total_cmp);
    v
}

fn find(app: &App, name: &str, field: &str, want: f32) -> Entity {
    let (world, sc) = (app.world(), app.world().resource::<ScriptComponents>());
    world
        .archetypes()
        .iter()
        .flat_map(|a| a.entities())
        .map(|e| e.id())
        .find(|&e| sc.read_f32(world, e, name, field).ok() == Some(want))
        .unwrap()
}

#[test]
fn deferred_commands_apply_after_systems_and_spawn_insert_remove() {
    let (_dir, mut app) = load(COMMANDS);
    assert_eq!(values(&app, "Health", "Current"), [10., 20., 30.]);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let mut logs = report.logs.clone();
    logs.sort();
    assert_eq!(logs, ["10", "20", "30"]);
    assert_eq!(values(&app, "Health", "Current"), [11., 20., 30., 40.]);
    assert_eq!(values(&app, "Regen", "Rate"), [1., 3., 4.]);
    assert_eq!(values(&app, "Armor", "Value"), [7., 8., 9.]);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let mut logs = report.logs.clone();
    logs.sort();
    assert_eq!(logs, ["11", "30", "40"]);
    assert_eq!(values(&app, "Health", "Current"), [11., 20., 30., 40.]);
}

#[test]
fn despawn_recycles_slot_but_stale_handles_never_hit_replacement() {
    let (_dir, mut app) = load(STALE);
    let old = find(&app, "Health", "Current", 100.);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    // Bevy doesn't promise immediate reuse on ordinary spawn. Reserve this
    // exact slot across despawn so we can prove generation checks, not merely
    // that the old entity no longer exists.
    let new = app.world_mut().despawn_no_free(old).unwrap();
    app.world_mut().spawn_empty_at(new).unwrap();
    assert_eq!(old.index(), new.index());
    assert_ne!(old.generation(), new.generation());
    let spawned = find(&app, "Health", "Current", 101.);
    for _ in 0..3 {
        app.update();
        let report = app.world().resource::<ScriptReport>();
        assert!(report.errors[0].contains("stale entity"));
        assert!(app.world().get_entity(new).is_ok());
        assert_eq!(values(&app, "Health", "Current"), [101., 200.]);
        assert_eq!(values(&app, "Regen", "Rate"), [2., 9.]);
    }
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let mut logs = report.logs.clone();
    logs.sort();
    assert_eq!(logs, ["101", "200"]);
    assert!(app.world().get_entity(spawned).is_err());
}

#[test]
fn throwing_handler_discards_commands_but_keeps_direct_writes() {
    let (_dir, mut app) = load(THROW);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        report.errors.iter().any(|e| e.contains("boom")),
        "{:?}",
        report.errors
    );
    assert_eq!(values(&app, "Health", "Current"), [42.]);
    assert_eq!(values(&app, "Regen", "Rate"), [2.]);
    assert_eq!(values(&app, "Armor", "Value"), [3.]);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert_eq!(values(&app, "Health", "Current"), [42.]);
    assert_eq!(values(&app, "Regen", "Rate"), [2.]);
    assert_eq!(values(&app, "Armor", "Value"), [3.]);
}
