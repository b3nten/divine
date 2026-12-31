use bevy_app::prelude::*;
use bevy_ecs::{component::ComponentId, prelude::*};
use bevy_math::{Quat, Vec3};
use bevy_transform::components::{GlobalTransform, Transform, TransformTreeChanged};
use rust_cs::{CSharp, CSharpPod};
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptDelta, ScriptReport};
use std::{fs, path::Path, time::Duration};
use tempfile::tempdir;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Position {
    pub x: f32,
    pub y: f32,
}

mod other {
    use bevy_ecs::prelude::Component;
    use rust_cs::CSharpPod;
    #[repr(C)]
    #[derive(Component, Clone, Copy, CSharpPod)]
    pub struct Position {
        pub z: f64,
    }
}

const MIXED: &str = r#"using RustCS; using RustCS.Ecs;
[Component] public struct Velocity { public float X; public float Y; }
public static class Gameplay {
    [System(Schedule.Startup)] public static void Setup() { Commands.Spawn(new Transform { X = 1, Y = 2, Z = 3 }, new Velocity { X = 2, Y = -4 }, new Position { X = 10, Y = 20 }); Commands.Spawn(new Velocity { X = 1, Y = 2 }, new Transform { X = -1, Y = 0.5f, Z = 7 }); Commands.Spawn(new Position { X = 100, Y = 200 }); }
    [System(Schedule.Update)] public static void Drift(Query<Write<Position>, Read<Velocity>> q, Time t) { foreach (var b in q.Batches()) { var p = b.Write<Position>(); var v = b.Read<Velocity>(); for (int i = 0; i < p.Length; i++) { p[i].X += v[i].X * t.DeltaSeconds; p[i].Y += v[i].Y * t.DeltaSeconds; } } }
    [System(Schedule.Update)] public static void Move(Query<Write<Transform>, Read<Velocity>> q, Time t) { foreach (var b in q.Batches()) { var x = b.Write<Transform>(); var v = b.Read<Velocity>(); for (int i = 0; i < x.Length; i++) { x[i].X += v[i].X * t.DeltaSeconds; x[i].Y += v[i].Y * t.DeltaSeconds; } } }
    [System(Schedule.Update)] public static void Track(Query<Write<Velocity>, Read<Position>> q, Time t) { foreach (var b in q.Batches()) { var v = b.Write<Velocity>(); var p = b.Read<Position>(); for (int i = 0; i < v.Length; i++) { v[i].X = p[i].X; v[i].Y = p[i].Y; } } }
}"#;

fn write(dir: &Path, source: &str) {
    fs::write(dir.join("Game.cs"), source).unwrap();
}

fn all(app: &App) -> Vec<Entity> {
    let mut v: Vec<Entity> = app
        .world()
        .archetypes()
        .iter()
        .flat_map(|a| a.entities())
        .map(|e| e.id())
        .collect();
    v.sort();
    v
}

type Ticks = [Option<(u32, u32)>; 3];

fn ticks(app: &App, e: Entity, ids: [ComponentId; 3]) -> Ticks {
    ids.map(|id| {
        app.world()
            .entity(e)
            .get_change_ticks_by_id(id)
            .map(|t| (t.added.get(), t.changed.get()))
    })
}

fn check_ticks(before: &[Ticks; 4], after: &[Ticks; 4], written: [[bool; 3]; 4]) {
    for i in 0..4 {
        for j in 0..3 {
            let ok = match (before[i][j], after[i][j]) {
                (Some((a0, c0)), Some((a1, c1))) => a0 == a1 && (c1 != c0) == written[i][j],
                (None, None) => !written[i][j],
                _ => false,
            };
            assert!(ok, "{i}/{j}: {:?} -> {:?}", before[i][j], after[i][j]);
        }
    }
}

#[test]
fn mixed_native_transform_and_pod_columns_share_one_dynamic_update() {
    let dir = tempdir().unwrap();
    write(dir.path(), MIXED);
    let mut app = App::new();
    let (rotation, scale) = (Quat::from_rotation_z(0.7), Vec3::new(2., 3., 4.));
    let moved = |x: f32, y: f32, z: f32| {
        Transform::from_xyz(x, y, z)
            .with_rotation(rotation)
            .with_scale(scale)
    };
    let r1 = app.world_mut().spawn(moved(50., 60., 70.)).id();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_native::<Position>().unwrap();
    builder.register_transform().unwrap();
    builder.generate_project(dir.path()).unwrap();
    let editor = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(dir.path().join("RustCS.Generated.csproj").is_file());
    assert!(
        editor.contains("public partial struct Position")
            && editor.contains("public partial struct Transform")
            && editor.contains("FieldOffset(8)")
            && editor.contains("public float Z;")
            && editor.contains("Query<W, R>")
    );
    // SAFETY: fixtures only borrow the queried columns synchronously.
    let plugin = unsafe { builder.load(dir.path()) }
        .unwrap()
        .watch(Duration::ZERO, Duration::ZERO);
    app.insert_resource(ScriptDelta(1.)).add_plugins(plugin);

    let (position_id, transform_id, velocity_id) = {
        let (world, sc) = (app.world(), app.world().resource::<ScriptComponents>());
        let (p, t, v) = (
            world.component_id::<Position>().expect("Position"),
            world.component_id::<Transform>().expect("Transform"),
            sc.id("Velocity").expect("Velocity"),
        );
        assert!(
            sc.id("Position") == Some(p)
                && sc.id("Transform") == Some(t)
                && v != p
                && v != t
                && sc.id("Missing").is_none()
        );
        (p, t, v)
    };
    let at = |x: f32, z: f32| {
        all(&app)
            .into_iter()
            .find(|&e| {
                app.world()
                    .get::<Transform>(e)
                    .is_some_and(|t| t.translation.x == x && t.translation.z == z)
            })
            .expect("Transform entity")
    };
    let pos = |x: f32| {
        all(&app)
            .into_iter()
            .find(|&e| app.world().get::<Position>(e).is_some_and(|p| p.x == x))
            .expect("Position entity")
    };
    let (e1, e2, e3) = (at(1., 3.), at(-1., 7.), pos(100.));
    assert_eq!(e1, pos(10.));
    let world = app.world();
    for e in [e1, e2] {
        assert!(
            world.get::<GlobalTransform>(e).is_some()
                && world.get::<TransformTreeChanged>(e).is_some()
        );
    }
    assert!(world.get::<Transform>(e3).is_none() && world.get::<Position>(e2).is_none());
    {
        let mut t = app.world_mut().get_mut::<Transform>(e1).unwrap();
        t.rotation = rotation;
        t.scale = scale;
    }
    let ids = [transform_id, position_id, velocity_id];
    let tracked = [e1, e2, e3, r1];
    let entities0 = all(&app);
    let written = [
        [true, true, true],
        [true, false, false],
        [false; 3],
        [false; 3],
    ];
    let ticks0 = tracked.map(|e| ticks(&app, e, ids));
    let clean = |app: &App| {
        let r = app.world().resource::<ScriptReport>();
        assert!((r.rows, r.batches) == (4, 4) && r.errors.is_empty() && !r.reloaded);
    };

    app.update();
    clean(&app);
    let (world, sc) = (app.world(), app.world().resource::<ScriptComponents>());
    assert_eq!(*world.get::<Transform>(e1).unwrap(), moved(3., -2., 3.));
    assert_eq!(
        *world.get::<Transform>(e2).unwrap(),
        Transform::from_xyz(0., 2.5, 7.)
    );
    assert_eq!(
        *world.get::<Position>(e1).unwrap(),
        Position { x: 12., y: 16. }
    );
    assert_eq!(
        *world.get::<Position>(e3).unwrap(),
        Position { x: 100., y: 200. }
    );
    assert_eq!(*world.get::<Transform>(r1).unwrap(), moved(50., 60., 70.));
    let velocity = |e: Entity| {
        (
            sc.read_f32(world, e, "Velocity", "X").unwrap(),
            sc.read_f32(world, e, "Velocity", "Y").unwrap(),
        )
    };
    assert_eq!(velocity(e1), (12., 16.));
    assert_eq!(velocity(e2), (1., 2.));
    let ticks1 = tracked.map(|e| ticks(&app, e, ids));
    check_ticks(&ticks0, &ticks1, written);

    app.update();
    clean(&app);
    assert_eq!(
        *app.world().get::<Transform>(e1).unwrap(),
        moved(15., 14., 3.)
    );
    assert_eq!(
        *app.world().get::<Transform>(e2).unwrap(),
        Transform::from_xyz(1., 4.5, 7.)
    );
    assert_eq!(
        *app.world().get::<Position>(e1).unwrap(),
        Position { x: 24., y: 32. }
    );
    check_ticks(&ticks1, &tracked.map(|e| ticks(&app, e, ids)), written);

    // Code-only reload keeps entities and continues from the current columns.
    let edited = MIXED.replace(
        "v[i].X = p[i].X; v[i].Y = p[i].Y;",
        "v[i].X = p[i].X + 1; v[i].Y = p[i].Y - 1;",
    );
    write(dir.path(), &edited);
    app.update();
    let r = app.world().resource::<ScriptReport>();
    assert!(r.reloaded && r.errors.is_empty() && (r.rows, r.batches) == (4, 4));
    assert_eq!(
        *app.world().get::<Transform>(e1).unwrap(),
        moved(39., 46., 3.)
    );
    let sc = app.world().resource::<ScriptComponents>();
    assert_eq!(
        (
            sc.read_f32(app.world(), e1, "Velocity", "X").unwrap(),
            sc.read_f32(app.world(), e1, "Velocity", "Y").unwrap()
        ),
        (49., 63.)
    );
    assert_eq!(all(&app), entities0);

    // Schema drift is rejected; the old instance keeps running and startup is not replayed.
    let drifted = edited.replace(
        "public float X; public float Y; }",
        "public float X; public float Y; public float Z; }",
    );
    write(dir.path(), &drifted);
    app.update();
    let r = app.world().resource::<ScriptReport>();
    assert!(!r.reloaded && r.errors.len() == 1 && (r.rows, r.batches) == (4, 4));
    assert!(
        r.errors[0].to_lowercase().contains("schema"),
        "{:?}",
        r.errors
    );
    assert_eq!(
        *app.world().get::<Transform>(e1).unwrap(),
        moved(88., 109., 3.)
    );
    assert_eq!(all(&app), entities0);

    app.update();
    clean(&app);
    assert_eq!(
        *app.world().get::<Transform>(e1).unwrap(),
        moved(186., 235., 3.)
    );
}

fn load_error(dir: &Path) -> String {
    let mut b = DynamicPlugin::builder(CSharp::new());
    b.register_native::<Position>().unwrap();
    b.register_transform().unwrap();
    // SAFETY: fixtures never retain pointers or alias columns.
    unsafe { b.load(dir) }
        .err()
        .expect("expected load rejection")
        .to_string()
}

#[test]
fn validates_registrations_and_rejects_duplicate_or_same_type_queries() {
    let mut cs = CSharp::new();
    assert_eq!(
        cs.register_ecs_pod::<Position>().unwrap(),
        "Position{X:f,Y:f}/8/0,4"
    );
    assert_eq!(
        cs.register_ecs_pod::<Position>().unwrap(),
        "Position{X:f,Y:f}/8/0,4"
    );
    let error = cs
        .register_ecs_pod::<other::Position>()
        .unwrap_err()
        .to_string();
    assert!(error.contains("Position"), "{error}");
    let source = cs.bindings();
    assert!(source.contains("[global::RustCS.Ecs.NativeComponent]"));
    assert!(source.contains("[global::RustCS.RustPodAttribute(\"Position{X:f,Y:f}\")]"));
    assert!(source.contains("LayoutKind.Explicit, Size = 8"));

    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_native::<Position>().unwrap();
    let error = builder
        .register_native::<Position>()
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Position") && error.to_lowercase().contains("duplicate"),
        "{error}"
    );
    assert!(
        builder
            .register_native::<other::Position>()
            .unwrap_err()
            .to_string()
            .contains("Position")
    );

    let dir = tempdir().unwrap();
    for (name, source) in [
        (
            "duplicate",
            "using RustCS; using RustCS.Ecs;\n[Component] public struct Position { public float X; public float Y; }",
        ),
        (
            "same_pod",
            "using RustCS; using RustCS.Ecs;\npublic static class G { [System(Schedule.Update)] public static void T(Query<Write<Position>, Read<Position>> q, Time t) { } }",
        ),
        (
            "same_dynamic",
            "using RustCS; using RustCS.Ecs;\n[Component] public struct Velocity { public float X; }\npublic static class G { [System(Schedule.Update)] public static void T(Query<Write<Velocity>, Read<Velocity>> q, Time t) { } }",
        ),
    ] {
        let path = dir.path().join(name);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("Game.cs"), source).unwrap();
        let error = load_error(&path).to_lowercase();
        let ok = if name == "duplicate" {
            error.contains("position")
                && (error.contains("duplicate")
                    || error.contains("conflict")
                    || error.contains("mismatch")
                    || error.contains("native"))
        } else {
            error.contains("distinct") || error.contains("alias")
        };
        assert!(ok, "{name}: {error}");
    }
}

#[test]
fn downstream_transform_observer_sees_projected_writes_even_on_error() {
    #[derive(Resource, Default)]
    struct ChangedRows(Vec<Entity>);
    fn observe(query: Query<Entity, Changed<Transform>>, mut rows: ResMut<ChangedRows>) {
        rows.0 = query.iter().collect();
    }
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        r#"
        using RustCS; using RustCS.Ecs;
        [Component] public struct Velocity { public float X; }
        public static class Game {
            [System(Schedule.Startup)] public static void Setup() {
                Commands.Spawn(new Transform { X = 1 }, new Velocity { X = 0 });
                Commands.Spawn(new Transform { X = 9 });
            }
            [System(Schedule.Update)] public static void A_Read(Time time, Query<Write<Velocity>, Read<Transform>> query) {
                foreach (var b in query.Batches()) b.Write<Velocity>()[0].X = b.Read<Transform>()[0].X;
            }
            [System(Schedule.Update)] public static void B_Move(Query<Write<Transform>, Read<Velocity>> query, Time time) {
                foreach (var b in query.Batches()) {
                    b.Write<Transform>()[0].X += b.Read<Velocity>()[0].X;
                    Commands.Despawn(b.Entity(0));
                    throw new System.Exception("after move");
                }
            }
        }"#,
    );
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_transform().unwrap();
    // SAFETY: neither handler retains any span or accesses another alias.
    let plugin = unsafe { builder.load(dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<ChangedRows>()
        .add_systems(Update, observe.after(rust_cs_bevy::CSharpUpdate));
    app.update();
    app.update();
    let world = app.world();
    let rows = &world.resource::<ChangedRows>().0;
    assert_eq!(rows.len(), 1);
    let sc = world.resource::<ScriptComponents>();
    assert_eq!(sc.read_f32(world, rows[0], "Transform", "X").unwrap(), 4.0);
    assert_eq!(world.get::<Transform>(rows[0]).unwrap().translation.x, 4.0);
    assert!(world.resource::<ScriptReport>().errors[0].contains("after move"));
}
