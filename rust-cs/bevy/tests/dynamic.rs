use bevy_app::prelude::*;
use bevy_ecs::{component::ComponentId, entity_disabling::Disabled, prelude::*};
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptDelta, ScriptReport};
use std::{fs, path::Path, time::Duration};
use tempfile::tempdir;

#[derive(Component)]
struct Tag;

const BASIC: &str = r#"using RustCS.Ecs;
[Component] public struct Health { public float Current; }
[Component] public struct Regeneration { public float Rate; }
public static class Gameplay {
    [System(Schedule.Startup)] public static void Setup() {
        Commands.Spawn(new Health { Current = 10 }, new Regeneration { Rate = 3 });
        Commands.Spawn(new Health { Current = 20 }, new Regeneration { Rate = 4 });
        Commands.Spawn(new Health { Current = 7 });
        Commands.Spawn(new Regeneration { Rate = 100 });
        Commands.Spawn(new Health { Current = 30 }, new Regeneration { Rate = 5 });
    }
    [System(Schedule.Update)] public static void Regenerate(Query<Write<Health>, Read<Regeneration>> q, Time t) {
        foreach (var b in q.Batches()) { var h = b.Write<Health>(); var r = b.Read<Regeneration>(); for (int i = 0; i < h.Length; i++) h[i].Current += r[i].Rate * t.DeltaSeconds; }
    }
}
"#;

const MULTI: &str = r#"using RustCS.Ecs;
[Component] public struct Health { public float Current; }
[Component] public struct Regeneration { public float Rate; }
public static class Gameplay {
    [System(Schedule.Startup)] public static void Setup() {
        Commands.Spawn(new Health { Current = 10 }, new Regeneration { Rate = 0 });
        Commands.Spawn(new Health { Current = 20 }, new Regeneration { Rate = 0 });
        Commands.Spawn(new Health { Current = 7 });
    }
    [System(Schedule.Update)] public static void Beta(Query<Write<Health>, Read<Regeneration>> query, Time time) {
        foreach (var b in query.Batches()) { var h = b.Write<Health>(); for (int i = 0; i < h.Length; i++) h[i].Current += 1; }
    }
    [System(Schedule.Update)] public static void Alpha(Query<Write<Health>, Read<Regeneration>> query, Time time) {
        foreach (var b in query.Batches()) { var h = b.Write<Health>(); for (int i = 0; i < h.Length; i++) h[i].Current *= 2; }
    }
}
"#;

const WATCH: &str = r#"using RustCS.Ecs;
[Component] public struct Health { public float Current; }
[Component] public struct Regeneration { public float Rate; }
public static class Gameplay {
    [System(Schedule.Startup)] public static void Setup() {
        Commands.Spawn(new Health { Current = 10 }, new Regeneration { Rate = 1 });
        Commands.Spawn(new Health { Current = 20 }, new Regeneration { Rate = 1 });
    }
    [System(Schedule.Update)] public static void Regenerate(Query<Write<Health>, Read<Regeneration>> query, Time time) {
        foreach (var b in query.Batches()) { var h = b.Write<Health>(); var r = b.Read<Regeneration>(); for (int i = 0; i < h.Length; i++) h[i].Current += r[i].Rate * time.DeltaSeconds; }
    }
}
"#;

fn write(dir: &Path, source: &str) {
    fs::write(dir.join("Game.cs"), source).unwrap();
}

fn app_with(dir: &Path, delta: f32) -> App {
    let mut app = App::new();
    app.insert_resource(ScriptDelta(delta)).add_plugins(
        // SAFETY: fixtures only borrow the queried columns synchronously.
        unsafe { DynamicPlugin::load(CSharp::new(), dir) }.unwrap(),
    );
    app
}

fn values(app: &App, component: &str, field: &str) -> Vec<f32> {
    let world = app.world();
    let scripts = world.resource::<ScriptComponents>();
    let mut values: Vec<f32> = world
        .archetypes()
        .iter()
        .flat_map(|archetype| archetype.entities())
        .map(|entity| entity.id())
        .filter_map(|entity| scripts.read_f32(world, entity, component, field).ok())
        .collect();
    values.sort_by(f32::total_cmp);
    values
}

fn find(app: &App, component: &str, field: &str, value: f32) -> Entity {
    let world = app.world();
    let scripts = world.resource::<ScriptComponents>();
    world
        .archetypes()
        .iter()
        .flat_map(|archetype| archetype.entities())
        .map(|entity| entity.id())
        .find(|&entity| scripts.read_f32(world, entity, component, field).ok() == Some(value))
        .expect("entity with component value")
}

fn ticks(app: &App, entity: Entity, component: ComponentId) -> Option<(u32, u32)> {
    app.world()
        .entity(entity)
        .get_change_ticks_by_id(component)
        .map(|ticks| (ticks.added.get(), ticks.changed.get()))
}

fn entities(app: &App) -> Vec<Entity> {
    let world = app.world();
    let scripts = world.resource::<ScriptComponents>();
    let mut entities: Vec<Entity> = world
        .archetypes()
        .iter()
        .flat_map(|archetype| archetype.entities())
        .map(|entity| entity.id())
        .filter(|&entity| scripts.read_f32(world, entity, "Health", "Current").is_ok())
        .collect();
    entities.sort();
    entities
}

#[test]
fn startup_rows_move_and_only_writable_rows_change() {
    let dir = tempdir().unwrap();
    write(dir.path(), BASIC);
    let mut app = app_with(dir.path(), 0.5);
    let world = app.world();
    let sc = world.resource::<ScriptComponents>();
    let health = sc.id("Health").expect("Health registered");
    let regen = sc.id("Regeneration").expect("Regeneration registered");
    assert!(sc.id("Missing").is_none());
    // Startup ran during installation, before the first update.
    assert_eq!(values(&app, "Health", "Current"), [7., 10., 20., 30.]);
    assert_eq!(values(&app, "Regeneration", "Rate"), [3., 4., 5., 100.]);
    let partial = find(&app, "Health", "Current", 7.);
    assert!(sc.read_f32(world, partial, "Regeneration", "Rate").is_err());
    assert!(sc.read_f32(world, partial, "Health", "Missing").is_err());
    let tracked = [
        find(&app, "Health", "Current", 10.),
        find(&app, "Health", "Current", 20.),
        partial,
        find(&app, "Health", "Current", 30.),
    ];
    app.world_mut().entity_mut(tracked[1]).insert(Tag);
    app.world_mut().entity_mut(tracked[3]).insert(Disabled);
    let snapshot = |app: &App| -> Vec<_> {
        tracked
            .iter()
            .map(|&e| (ticks(app, e, health), ticks(app, e, regen)))
            .collect()
    };
    let before = snapshot(&app);

    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (2, 2));
    assert!(report.errors.is_empty() && !report.reloaded);
    assert_eq!(values(&app, "Health", "Current"), [7., 11.5, 22., 30.]);
    assert_eq!(values(&app, "Regeneration", "Rate"), [3., 4., 5., 100.]);
    let after = snapshot(&app);
    for (i, (&(h0, r0), &(h1, r1))) in before.iter().zip(&after).enumerate() {
        let (h0, h1) = (h0.unwrap(), h1.unwrap());
        assert_eq!((h1.0, r1), (h0.0, r0));
        assert_eq!(h1.1 != h0.1, i < 2, "writable change tick");
    }
    // A second frame marks writable rows again; read-only, partial and disabled rows stay put.
    app.update();
    assert_eq!(values(&app, "Health", "Current"), [7., 13., 24., 30.]);
    for (i, (&(h0, r0), &(h1, r1))) in after.iter().zip(snapshot(&app).iter()).enumerate() {
        let (h0, h1) = (h0.unwrap(), h1.unwrap());
        assert_eq!((h1.0, r1), (h0.0, r0));
        assert_eq!(h1.1 != h0.1, i < 2);
    }
}

#[test]
fn multiple_systems_run_lexically_and_sum_rows() {
    let dir = tempdir().unwrap();
    write(dir.path(), MULTI);
    let mut app = app_with(dir.path(), 1.);
    assert_eq!(values(&app, "Health", "Current"), [7., 10., 20.]);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (4, 2));
    assert!(report.errors.is_empty() && !report.reloaded);
    // Alpha doubles before Beta increments, regardless of declaration order.
    assert_eq!(values(&app, "Health", "Current"), [7., 21., 41.]);
}

#[test]
fn watch_reloads_keep_the_world_and_reject_bad_candidates() {
    let dir = tempdir().unwrap();
    write(dir.path(), WATCH);
    let mut app = App::new();
    app.insert_resource(ScriptDelta(1.)).add_plugins(
        // SAFETY: fixtures only borrow the queried columns synchronously.
        unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .unwrap()
            .watch(Duration::ZERO, Duration::ZERO),
    );
    let world = entities(&app);
    assert_eq!(values(&app, "Health", "Current"), [10., 20.]);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (2, 1));
    assert!(report.errors.is_empty() && !report.reloaded);
    assert_eq!(values(&app, "Health", "Current"), [11., 21.]);

    let doubled = WATCH.replace("r[i].Rate", "2 * r[i].Rate");
    write(dir.path(), &doubled);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.reloaded && report.errors.is_empty());
    assert_eq!((report.rows, report.batches), (2, 1));
    assert_eq!(values(&app, "Health", "Current"), [13., 23.]);
    assert_eq!(entities(&app), world);

    let bad_signature = doubled.replace("Time time) {", "Time time, int extra) {");
    write(dir.path(), &bad_signature);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(!report.reloaded);
    assert_eq!(report.errors.len(), 1);
    assert!(!report.errors[0].is_empty());
    assert_eq!((report.rows, report.batches), (2, 1));
    assert_eq!(values(&app, "Health", "Current"), [15., 25.]);

    let drifted = doubled.replace("float Rate; }", "float Rate; public float Bonus; }");
    write(dir.path(), &drifted);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(!report.reloaded);
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].to_lowercase().contains("schema"));
    assert_eq!((report.rows, report.batches), (2, 1));
    assert_eq!(values(&app, "Health", "Current"), [17., 27.]);
    assert_eq!(entities(&app), world);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty() && !report.reloaded);
    assert_eq!(values(&app, "Health", "Current"), [19., 29.]);
}

#[test]
fn invalid_schemas_and_ambiguous_systems_never_install() {
    let dir = tempdir().unwrap();
    let cases = [
        (
            WATCH
                .replace("float Rate", "string Rate")
                .replace("Rate = 1", "Rate = null")
                .replace("r[i].Rate", "1"),
            "unsupported type",
        ),
        (
            format!(
                "{WATCH}\nnamespace Extra {{ [Component] public struct Health {{ public float X; }} }}"
            ),
            "Duplicate component",
        ),
        (
            WATCH.replace("Time time)", "Time time, int extra)"),
            "must take",
        ),
        (
            WATCH
                .replace("Read<Regeneration>", "Read<Health>")
                .replace("r[i].Rate", "r[i].Current"),
            "distinct",
        ),
        (
            WATCH.replace("float Rate;", "float Rate; public double Bonus;"),
            "padding",
        ),
        (
            WATCH.replace("new Regeneration { Rate = 1 }", "new Health()"),
            "Duplicate component",
        ),
        (
            "using RustCS.Ecs; System.Console.WriteLine(1);".to_owned(),
            "top-level",
        ),
    ];
    for (source, expected) in cases {
        write(dir.path(), &source);
        // SAFETY: none of these fixtures retains or aliases data.
        let error = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .expect("invalid candidate accepted");
        assert!(
            error.to_string().contains(expected),
            "expected {expected}: {error}"
        );
    }
}

#[test]
fn aligned_wide_columns_and_partial_writes() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        r#"using RustCS.Ecs;
        [Component] public struct Wide { public long Count; public double Size; public float X; public uint Index; }
        [Component] public struct Rate { public ulong Value; }
        public static class Game {
            [System(Schedule.Startup)] public static void Setup() {
                for (uint i = 0; i < 2; ++i)
                    Commands.Spawn(new Wide { Count = 5, Size = 2.5, X = 8, Index = i }, new Rate { Value = 2 });
            }
            [System(Schedule.Update)] public static void Tick(Query<Write<Wide>, Read<Rate>> query, Time time) {
                foreach (var batch in query.Batches()) {
                    var w = batch.Write<Wide>();
                    var r = batch.Read<Rate>();
                    for (int i = 0; i < w.Length; i++)
                        w[i].X += (float)(w[i].Count * w[i].Size * r[i].Value + w[i].Index);
                    throw new System.Exception("after mutation");
                }
            }
        }"#,
    );
    let mut app = app_with(dir.path(), 1.);
    let world = app.world();
    let sc = world.resource::<ScriptComponents>();
    let entity = find(&app, "Wide", "X", 8.);
    assert!(sc.read_f32(world, entity, "Wide", "Count").is_err());
    assert!(sc.read_f32(&World::new(), entity, "Wide", "X").is_err());
    app.update();
    assert_eq!(values(&app, "Wide", "X"), [33., 34.]);
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("after mutation"));
}
