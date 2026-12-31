#![cfg(feature = "graphics3d")]

use bevy::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptReport};
use std::fs;

fn install(app: &mut App, source: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder
        .register_graphics3d(app.world().resource::<AssetServer>())
        .unwrap();
    // SAFETY: the fixtures borrow only during synchronous calls.
    let game = unsafe { builder.load(dir.path()) }.unwrap();
    app.add_plugins(game);
}

fn update(app: &mut App) {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
}

#[test]
fn spawn_and_move_a_perspective_camera_without_changing_orthographic_cameras() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        ImagePlugin::default(),
        TransformPlugin,
    ));
    install(
        &mut app,
        r#"using RustCS; using RustCS.Ecs; using System.Numerics;
static class Game {
    [System(Schedule.Startup)] static void Setup() {
        Commands.Spawn(new Camera3d(), new Perspective(1.2f, 0.2f, 200),
            Transform.FromXYZ(3, 4, 0).LookingAt(Vector3.Zero));
        Commands.Spawn(new Camera2d(), new Transform { X = 10 });
    }
    [System(Schedule.Update)] static void Move(Query<Read<Camera3d>, Write<Transform>, Write<Perspective>> q) {
        foreach (var b in q.Batches()) {
            ref var t = ref b.Write<Transform>()[0];
            if (Vector3.Distance(t.Forward, new Vector3(-0.6f, -0.8f, 0)) > 1e-5f)
                throw new System.Exception("incorrect forward");
            t.Translation += t.Forward * 2;
            t.RotateY(0.5f);
            t.RotateLocalX(-0.2f);
            t.Scale = new Vector3(1, 2, 3);
            b.Write<Perspective>()[0].Fov = 1;
        }
    }
    [System(Schedule.Update)] static void Check(Query<Read<Camera2d>, Write<Perspective>> q) {
        foreach (var b in q.Batches()) {
            if (b.Write<Perspective>()[0].IsPerspective) throw new System.Exception();
            b.Write<Perspective>()[0] = new Perspective(1);
        }
    }
}"#,
    );
    update(&mut app);
    let world = app.world_mut();
    let (t, p, global) = world
        .query_filtered::<(&Transform, &Projection, &GlobalTransform), With<Camera3d>>()
        .single(world)
        .unwrap();
    assert!(t.translation.abs_diff_eq(Vec3::new(1.8, 2.4, 0.), 1e-5));
    assert_eq!(global.translation(), t.translation);
    assert_eq!(t.scale, Vec3::new(1., 2., 3.));
    let start = Transform::from_xyz(3., 4., 0.).looking_at(Vec3::ZERO, Vec3::Y);
    let expected = Quat::from_rotation_y(0.5) * start.rotation * Quat::from_rotation_x(-0.2);
    assert!(t.rotation.dot(expected).abs() > 0.99999);
    let Projection::Perspective(p) = p else {
        panic!()
    };
    assert_eq!(
        (p.fov, p.near, p.far, p.near_clip_plane.w),
        (1., 0.2, 200., -0.2)
    );
    let (t, p) = world
        .query_filtered::<(&Transform, &Projection), With<Camera2d>>()
        .single(world)
        .unwrap();
    assert_eq!(*t, Transform::from_xyz(10., 0., 0.));
    assert!(matches!(p, Projection::Orthographic(_)));
}
