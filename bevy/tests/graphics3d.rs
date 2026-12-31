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

#[test]
fn instantiate_labeled_gltf_once_and_create_bevy_meshes_materials_and_lights() {
    use bevy::{
        gltf::GltfPlugin,
        mesh::MeshPlugin,
        world_serialization::{WorldInstance, WorldSerializationPlugin},
    };
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("pair.gltf"),
        r#"{
        "asset":{"version":"2.0"},"scene":0,
        "scenes":[{"nodes":[0]},{"nodes":[1]}],
        "nodes":[{"name":"Skipped"},{"name":"Picked","translation":[1,0,0]}]
    }"#,
    )
    .unwrap();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: dir.path().to_str().unwrap().to_owned(),
            ..default()
        },
        ImagePlugin::default(),
        TransformPlugin,
        WorldSerializationPlugin,
        MeshPlugin,
        GltfPlugin::default(),
    ))
    .init_asset::<StandardMaterial>();
    install(
        &mut app,
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Start() {
        var model = Model.Load("pair.gltf", 1);
        if (model != Host.Model("pair.gltf#Scene1")) throw new System.Exception("model lookup");
        Commands.Spawn(new ModelInstance(model), Transform.FromXYZ(4, 0, 0));
        try { new ModelInstance(default); throw new System.Exception(); } catch (System.ArgumentException) {}
        try { Mesh3d.Sphere(-1); throw new System.Exception(); } catch (System.ArgumentException) {}
        var blue = new Material3d(new Color { B = 1, A = 1 }, roughness: 0.6f, metallic: 0.3f);
        var cube = Mesh3d.Cuboid(2, 3, 4);
        if (cube.Source != Mesh3d.Cuboid(2, 3, 4).Source) throw new System.Exception("cache");
        Commands.Spawn(cube, blue);
        Commands.Spawn(Mesh3d.Sphere(1), blue);
        Commands.Spawn(Mesh3d.Plane(4, 5), blue);
        Commands.Spawn(new DirectionalLight { Illuminance = 3500, ShadowsEnabled = true });
        Commands.Spawn(new PointLight { Intensity = 200, Radius = 0.4f, Range = 30 });
        Commands.Spawn(new SpotLight { InnerAngle = 0.1f, OuterAngle = 0.6f, ShadowsEnabled = true });
    }
    [System(Schedule.Update)] static void Move(Query<Read<ModelInstance>, Write<Transform>> q) {
        foreach (var b in q.Batches()) {
            var handle = b.Read<ModelInstance>()[0].Source;
            if (Assets.Status(handle) == AssetStatus.Failed) throw new System.Exception(Assets.Error(handle));
            if (Assets.Status(handle) == AssetStatus.Ready) {
                b.Write<Transform>()[0].Z = 2;
                Host.Log("loaded");
            }
        }
    }
    [System(Schedule.Update)] static void Dim(Query<Write<DirectionalLight>> q) {
        foreach (var b in q.Batches()) b.Write<DirectionalLight>()[0].Illuminance = 1250;
    }
}"#,
    );
    app.finish();
    app.cleanup();
    let start = Instant::now();
    loop {
        update(&mut app);
        let world = app.world_mut();
        if world.resource::<ScriptReport>().logs == ["loaded"]
            && world.query::<&WorldInstance>().iter(world).count() == 1
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "glTF scene did not spawn"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let picked = |world: &mut World| {
        world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find(|(_, name)| name.as_str() == "Picked")
            .unwrap()
            .0
    };
    let id = picked(app.world_mut());
    update(&mut app);
    let world = app.world_mut();
    assert_eq!(picked(world), id);
    assert_eq!(
        world.get::<GlobalTransform>(id).unwrap().translation(),
        Vec3::new(5., 0., 2.)
    );
    assert!(
        !world
            .query::<&Name>()
            .iter(world)
            .any(|name| name.as_str() == "Skipped")
    );
    let sun = world.query::<&DirectionalLight>().single(world).unwrap();
    assert!(sun.shadow_maps_enabled);
    assert_eq!(sun.illuminance, 1250.);
    let point = world.query::<&PointLight>().single(world).unwrap();
    assert_eq!(
        (point.intensity, point.radius, point.range),
        (200., 0.4, 30.)
    );
    let spot = world.query::<&SpotLight>().single(world).unwrap();
    assert!(spot.shadow_maps_enabled);
    assert_eq!((spot.inner_angle, spot.outer_angle), (0.1, 0.6));
    let mut query = world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>)>();
    assert_eq!(query.iter(world).count(), 3);
    for (mesh, material) in query.iter(world) {
        assert!(
            world
                .resource::<Assets<Mesh>>()
                .get(&mesh.0)
                .unwrap()
                .count_vertices()
                >= 4
        );
        let m = world
            .resource::<Assets<StandardMaterial>>()
            .get(&material.0)
            .unwrap();
        assert_eq!(
            (
                m.base_color.to_srgba().blue,
                m.metallic,
                m.perceptual_roughness
            ),
            (1., 0.3, 0.6)
        );
    }
}
