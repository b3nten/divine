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
        AnimationPlugin,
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

#[test]
fn independent_skinned_instances_pause_blend_seek_and_survive_script_reload() {
    use bevy::{
        animation::{AnimatedBy, graph::AnimationGraphHandle},
        gltf::GltfPlugin,
        image::{CompressedImageFormats, ImageLoader},
        mesh::{MeshPlugin, skinning::SkinnedMesh},
        time::TimeUpdateStrategy,
        world_serialization::WorldSerializationPlugin,
    };
    use std::time::{Duration, Instant};
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: concat!(env!("CARGO_MANIFEST_DIR"), "/examples/fly/assets").into(),
            ..default()
        },
        ImagePlugin::default(),
        TransformPlugin,
        WorldSerializationPlugin,
        MeshPlugin,
        GltfPlugin::default(),
        AnimationPlugin,
    ))
    .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE))
    .init_asset::<StandardMaterial>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        100,
    )));
    let source = r#"using RustCS; using RustCS.Ecs;
[Component] public struct Controlled { public int Id; }
static class Game {
    [System(Schedule.Startup)] static void Start() {
        var model = new ModelInstance(Assets.Load<Model>("rover.glb"));
        Commands.Spawn(model, new Animator("Scan"), new Controlled());
        Commands.Spawn(model, new Animator(1) { Paused = true }, Transform.FromXYZ(5,0,0));
    }
    [System(Schedule.Update)] static void Control(Query<Write<Animator>, Read<Controlled>> q, Input keys) {
        foreach (var b in q.Batches()) {
            ref var a = ref b.Write<Animator>()[0];
            if (!a.Ready) continue;
            if (a.ClipCount != 2) throw new System.Exception("clip count");
            Host.Log($"state {a.CurrentIndex} {a.Playing} {a.Finished} {a.Blending}");
            if (keys.Pressed(KeyCode.KeyN)) a.CrossFade("Nod", 0.5f, loop: false);
            if (keys.Pressed(KeyCode.KeyP)) a.Pause();
            if (keys.Pressed(KeyCode.KeyR)) { a.Speed = 2; a.Resume(); }
            if (keys.Pressed(KeyCode.KeyS)) { a.Seek(0.3f); a.Pause(); }
            if (keys.Pressed(KeyCode.KeyI)) a.Play(0);
            if (keys.Pressed(KeyCode.KeyX)) a.Stop();
            if (keys.Pressed(KeyCode.KeyB)) a.Play("Bogus", loop: false);
            if (keys.Pressed(KeyCode.KeyO)) a.Play(100);
            if (keys.Pressed(KeyCode.KeyA)) a.Restart();
        }
    }
}"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Game.cs");
    fs::write(&path, source).unwrap();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder
        .register_graphics3d(app.world().resource::<AssetServer>())
        .unwrap();
    // SAFETY: neither revision retains references across system calls.
    let plugin = unsafe { builder.load(dir.path()) }.unwrap();
    app.add_plugins(
        plugin
            .watch(Duration::ZERO, Duration::ZERO)
            .collect_shared_values(),
    );
    app.finish();
    app.cleanup();
    let start = Instant::now();
    loop {
        update(&mut app);
        if !app.world().resource::<ScriptReport>().logs.is_empty() {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "waiting for animator"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let world = app.world_mut();
    let mut players = world.query::<(Entity, &AnimationPlayer, &AnimationGraphHandle)>();
    let (id, _, graph) = players
        .iter(world)
        .find(|(_, p, _)| !p.all_paused())
        .unwrap();
    let (other, _, other_graph) = players
        .iter(world)
        .find(|(_, p, _)| p.all_paused())
        .unwrap();
    assert_eq!(graph.0, other_graph.0);
    let joint = world
        .query::<&SkinnedMesh>()
        .iter(world)
        .map(|skin| skin.joints[1])
        .find(|bone| world.get::<AnimatedBy>(*bone).unwrap().0 == id)
        .unwrap();
    let pose = |app: &App| app.world().get::<Transform>(joint).unwrap().rotation;
    assert!(pose(&app).y.abs() > 0.01);
    let step = |app: &mut App, key| {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(key);
    };
    let weights = |app: &App| {
        let player = app.world().get::<AnimationPlayer>(id).unwrap();
        let mut samples: Vec<_> = player
            .playing_animations()
            .map(|(n, a)| (n.index(), a.seek_time(), a.weight()))
            .collect();
        samples.sort_by_key(|s| s.0);
        samples
    };
    step(&mut app, KeyCode::KeyN);
    let blend = weights(&app);
    assert_eq!(blend.len(), 2);
    assert!((blend[1].2 - 0.2).abs() < 1e-5);
    step(&mut app, KeyCode::KeyP);
    let frozen = pose(&app);
    fs::write(&path, source.replace("state ", "after ")).unwrap();
    update(&mut app);
    let report = app.world().resource::<ScriptReport>();
    assert!(
        report.reloaded && report.logs == ["after 1 False False True"],
        "{report:?}"
    );
    assert_eq!(weights(&app), blend);
    assert_eq!(pose(&app), frozen);
    step(&mut app, KeyCode::KeyR);
    assert!((weights(&app)[1].1 - 0.3).abs() < 1e-5);
    for _ in 0..8 {
        update(&mut app);
    }
    assert_eq!(weights(&app).len(), 1);
    assert_eq!(
        app.world().resource::<ScriptReport>().logs,
        ["after 1 False True False"]
    );
    step(&mut app, KeyCode::KeyS);
    assert_eq!(weights(&app)[0].1, 0.3);
    assert!(pose(&app).x.abs() > 0.1);
    step(&mut app, KeyCode::KeyA);
    assert!((weights(&app)[0].1 - 0.2).abs() < 1e-5);
    step(&mut app, KeyCode::KeyI);
    assert_eq!(weights(&app)[0].0, blend[0].0);
    step(&mut app, KeyCode::KeyB);
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("Bogus"));
    update(&mut app);
    assert_eq!(weights(&app)[0].0, blend[0].0);
    for _ in 0..25 {
        update(&mut app);
    }
    assert!(
        app.world()
            .get::<AnimationPlayer>(id)
            .unwrap()
            .playing_animations()
            .next()
            .unwrap()
            .1
            .completions()
            >= 1
    );
    assert_eq!(
        app.world().resource::<ScriptReport>().logs,
        ["after 0 True False False"]
    );
    step(&mut app, KeyCode::KeyP);
    let saved = weights(&app);
    step(&mut app, KeyCode::KeyO);
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("out of range"));
    update(&mut app);
    assert_eq!(weights(&app), saved);
    step(&mut app, KeyCode::KeyX);
    assert!(weights(&app).is_empty());
    update(&mut app);
    assert_eq!(
        app.world().resource::<ScriptReport>().logs,
        ["after -1 False False False"]
    );
    let paused = app.world().get::<AnimationPlayer>(other).unwrap();
    assert!(paused.all_paused() && paused.playing_animations().next().unwrap().1.seek_time() == 0.);
}
