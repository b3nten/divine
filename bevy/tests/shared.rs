use bevy_app::App;
use rust_cs::{CSharp, CSharpPod};
use rust_cs_bevy::{
    DynamicBuilder, DynamicPlugin, ScriptComponents, ScriptReport, ScriptResources,
};
use std::{fs, time::Duration};

fn install(builder: DynamicBuilder, source: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    builder.generate_project(dir.path()).unwrap();
    // SAFETY: the fixtures never retain or alias borrowed views.
    let game = unsafe { builder.load(dir.path()) }
        .unwrap()
        .watch(Duration::ZERO, Duration::ZERO);
    let mut app = App::new();
    app.add_plugins(game);
    (dir, app)
}

const NESTED: &str = r#"using RustCS;
using RustCS.Ecs;
using System.Numerics;
public struct Pose { public Vector3 Translation; public Quaternion Rotation; }
[Component] public struct Player { public Pose Local; public Vector2 Aim; }
[Resource] public struct Camera { public Pose Target; public Vector4 Tint; }
[Message] public struct Motion { public Pose From; }
[Event] public struct Moved { public Pose To; }
static class Game {
    [System(Schedule.Startup)] static void Start() {
        Commands.InsertResource(new Camera { Tint = Vector4.One });
        Commands.Spawn(new Player { Local = new Pose {
            Translation = new Vector3(1, 2, 3), Rotation = Quaternion.Identity
        }, Aim = Vector2.UnitY });
    }
    [System(Schedule.Update)] static void Move(Query<Write<Player>> query) {
        foreach (var batch in query.Batches()) {
            ref var p = ref batch.Write<Player>()[0];
            p.Local.Translation += Vector3.Transform(new Vector3(p.Aim, 5), p.Local.Rotation);
            Commands.Trigger(new Moved { To = p.Local });
        }
    }
    [Observer] static void Send(On<Moved> e, MessageWriter<Motion> outbox) =>
        outbox.Write(new Motion { From = e.Value.To });
    [System(Schedule.PostUpdate)] static void Follow(MessageReader<Motion> inbox, ResMut<Camera> camera) {
        foreach (var motion in inbox.Read()) camera.Value.Target = motion.From;
    }
}"#;

#[test]
fn script_records_and_numerics_round_trip_through_all_ecs_payloads() {
    let (dir, mut app) = install(DynamicPlugin::builder(CSharp::new()), NESTED);
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    let components = world.resource::<ScriptComponents>();
    let id = components.id("Player").unwrap();
    let player = world
        .archetypes()
        .iter()
        .find(|a| a.contains(id))
        .unwrap()
        .entities()[0]
        .id();
    assert_eq!(
        components
            .read_f32(world, player, "Player", "Local.Translation.Z")
            .unwrap(),
        8.
    );
    let camera = world.resource::<ScriptResources>().clone();
    assert_eq!(
        camera
            .read::<f32>(world, "Camera", "Target.Translation.Y")
            .unwrap(),
        3.
    );
    assert_eq!(
        camera
            .read::<f32>(world, "Camera", "Target.Rotation.W")
            .unwrap(),
        1.
    );
    camera
        .write(app.world_mut(), "Camera", "Tint.W", 0.5f32)
        .unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        NESTED.replace("Translation", "Origin"),
    )
    .unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        !report.reloaded && report.errors[0].contains("schema changed"),
        "{report:?}"
    );
    assert_eq!(
        camera.read::<f32>(app.world(), "Camera", "Tint.W").unwrap(),
        0.5
    );
    assert_eq!(
        camera
            .read::<f32>(app.world(), "Camera", "Target.Translation.Z")
            .unwrap(),
        13.
    );
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Coordinates {
    pub x: f32,
    pub y: f32,
}

rust_cs_bevy::bridge_component! {
    bevy_transform::components::Transform as Location {
        origin: crate::Coordinates {
            get: |t| Coordinates { x: t.translation.x, y: t.translation.y },
            set: |t, p| { t.translation.x = p.x; t.translation.y = p.y; }
        }
    }
}

#[test]
fn nested_generated_types_work_in_adapters_and_script_types() {
    let mut builder = DynamicPlugin::builder(CSharp::new());
    Location::register(&mut builder).unwrap();
    let (_dir, mut app) = install(
        builder,
        r#"using RustCS; using RustCS.Ecs;
[Resource] struct Step { public Coordinates Amount; }
static class Game {
    [System(Schedule.Startup)] static void Init() =>
        Commands.InsertResource(new Step { Amount = new Coordinates { X = 2 } });
    [System(Schedule.Update)] static void Move(Query<Write<Location>> q, Res<Step> step) {
        foreach (var batch in q.Batches())
            batch.Write<Location>()[0].Origin.X += step.Value.Amount.X;
    }
}"#,
    );
    let id = app
        .world_mut()
        .spawn(bevy_transform::components::Transform::from_xyz(1., 2., 3.))
        .id();
    app.update();
    let world = app.world();
    let report = world.resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        world
            .resource::<ScriptComponents>()
            .read_f32(world, id, "Location", "Origin.X")
            .unwrap(),
        3.
    );
}

#[test]
fn nested_reference_fields_and_invalid_layouts_fail_before_startup() {
    let dir = tempfile::tempdir().unwrap();
    for inner in [
        "public string Label;",
        "public float X; public double Y;",
        "private int X;",
        "public int X { get; set; }",
    ] {
        let source = format!(
            "using RustCS.Ecs; struct Inner {{ {inner} }} [Component] struct Outer {{ public Inner Data; }}"
        );
        fs::write(dir.path().join("Game.cs"), source).unwrap();
        let err = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(err.to_string().contains("Data"), "{err}");
    }
}
