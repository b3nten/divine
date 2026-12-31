//! Run the C# fly camera in a window, or verify the scene and controls without a GPU.
use bevy::{
    gltf::{GltfMaterial, GltfPlugin},
    image::{CompressedImageFormats, ImageLoader},
    input::mouse::AccumulatedMouseMotion,
    mesh::{MeshPlugin, skinning::SkinnedMesh},
    prelude::*,
    time::TimeUpdateStrategy,
    world_serialization::WorldSerializationPlugin,
};
use rust_cs::{CSharp, Error};
use rust_cs_bevy::{CSharpUpdate, DynamicPlugin, ScriptReport, sync_script_delta};
use std::time::{Duration, Instant};

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/fly");

fn main() -> Result<(), Error> {
    let mut app = App::new();
    let flag = |name| std::env::args().any(|arg| arg == name);
    let assets = AssetPlugin {
        file_path: format!("{SCRIPTS}/assets"),
        ..default()
    };
    if flag("--headless") || flag("--generate") {
        app.add_plugins((
            MinimalPlugins,
            assets,
            TransformPlugin,
            ImagePlugin::default(),
            WorldSerializationPlugin,
            MeshPlugin,
            GltfPlugin::default(),
            AnimationPlugin,
        ))
        .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE))
        .init_asset::<StandardMaterial>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1. / 60.,
        )));
    } else {
        app.add_plugins(DefaultPlugins.set(assets).set(WindowPlugin {
            primary_window: Some(Window {
                title:
                    "Kestrel   /   WASD fly    Right drag to look    R reset    1 scan    2 nod    Space pause    −/+ speed".into(),
                ..default()
            }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::srgb_u8(24, 35, 53)))
        .add_systems(PreUpdate, sync_script_delta.before(CSharpUpdate))
        .add_systems(Last, |report: Res<ScriptReport>| {
            for message in &report.logs {
                println!("{message}");
            }
            for error in &report.errors {
                eprintln!("{error}");
            }
        });
    }
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_graphics3d(app.world().resource::<AssetServer>())?;
    if flag("--generate") {
        return builder.generate_project(SCRIPTS);
    }
    // SAFETY: trusted scripts keep every span local to the system call, including reloads.
    let mut game = unsafe { builder.load(SCRIPTS)? };
    if flag("--watch") {
        game = game.watch(Duration::from_millis(200), Duration::from_millis(150));
    }
    app.add_plugins(game);
    if flag("--headless") {
        verify_scene(&mut app);
    } else {
        app.run();
    }
    Ok(())
}

fn update(app: &mut App) {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
}

fn verify_scene(app: &mut App) {
    app.finish();
    app.cleanup();
    // Retain the glTF metadata to inspect the embedded texture without a render plugin.
    let file = app
        .world()
        .resource::<AssetServer>()
        .load::<Gltf>("rover.glb");
    let start = Instant::now();
    let mut ready = false;
    loop {
        update(app);
        let world = app.world_mut();
        ready |= world
            .resource::<ScriptReport>()
            .logs
            .iter()
            .any(|s| s == "Rover ready");
        if ready
            && world
                .resource::<AssetServer>()
                .is_loaded_with_dependencies(file.id())
            && world
                .query_filtered::<&Mesh3d, With<ChildOf>>()
                .iter(world)
                .count()
                == 4
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "rover did not load"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let world = app.world_mut();
    let gltf = world.resource::<Assets<Gltf>>().get(&file).unwrap();
    let material = world
        .resource::<Assets<GltfMaterial>>()
        .get(&gltf.materials[0])
        .unwrap();
    let texture = material.base_color_texture.as_ref().unwrap();
    assert_eq!(
        world
            .resource::<Assets<Image>>()
            .get(texture)
            .unwrap()
            .size(),
        UVec2::new(128, 64)
    );
    assert_eq!(world.query::<&WorldAssetRoot>().iter(world).count(), 1);
    let camera = world
        .query_filtered::<Entity, With<Camera3d>>()
        .single(world)
        .unwrap();
    let before = *world.get::<Transform>(camera).unwrap();
    world
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyW);
    update(app);
    let world = app.world_mut();
    let moved = *world.get::<Transform>(camera).unwrap();
    assert!(
        (moved.translation - before.translation).abs_diff_eq(*before.forward() * (4. / 60.), 1e-5)
    );
    world
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::KeyW);
    world
        .resource_mut::<ButtonInput<MouseButton>>()
        .press(MouseButton::Right);
    world.resource_mut::<AccumulatedMouseMotion>().delta = Vec2::new(110., -40.);
    update(app);
    let world = app.world_mut();
    let turned = *world.get::<Transform>(camera).unwrap();
    assert!(turned.forward().dot(*moved.right()) > 0.2);
    assert!(turned.forward().y > moved.forward().y);
    world
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyR);
    update(app);
    assert_eq!(app.world().get::<Transform>(camera).unwrap(), &before);
    verify_mast(app);
    println!(
        "Verified rover.glb, flight, mouse look, reset, skeletal playback, pause and crossfade."
    );
}

fn verify_mast(app: &mut App) {
    let world = app.world_mut();
    world.resource_mut::<ButtonInput<MouseButton>>().reset_all();
    world.resource_mut::<AccumulatedMouseMotion>().delta = Vec2::ZERO;
    let bone = world.query::<&SkinnedMesh>().single(world).unwrap().joints[1];
    let pose = |app: &App| app.world().get::<Transform>(bone).unwrap().rotation;
    let tap = |app: &mut App, key| {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
        keys.press(key);
        update(app);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
    };
    // Allow the glTF metadata and animation graph to finish loading.
    let start = Instant::now();
    while pose(app).y.abs() < 0.02 {
        update(app);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Scan did not animate the mast"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    tap(app, KeyCode::Space);
    let paused = pose(app);
    update(app);
    assert_eq!(pose(app), paused);
    tap(app, KeyCode::Digit2);
    let world = app.world_mut();
    assert_eq!(
        world
            .query::<&AnimationPlayer>()
            .single(world)
            .unwrap()
            .playing_animations()
            .count(),
        2
    );
    for _ in 0..18 {
        update(app);
    }
    assert!(pose(app).x.abs() > 0.1 && pose(app).y.abs() < 0.001);
}
