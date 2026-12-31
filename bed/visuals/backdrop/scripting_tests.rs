use bedtime::scripting::ScriptScene;
use bevy::{
    asset::{AssetApp, AssetPlugin},
    camera::{RenderTarget, visibility::RenderLayers},
    prelude::*,
};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "bed-script-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()));
    app.init_asset::<bevy::shader::Shader>()
        .init_asset_loader::<bevy::shader::ShaderLoader>();
    app.add_plugins((
        bevy::extract::sync_world::SyncWorldPlugin::<bevy::render::RenderApp>::default(),
        bevy::transform::TransformPlugin,
        bevy::world_serialization::WorldSerializationPlugin,
        bevy::image::ImagePlugin::default(),
        bevy::mesh::MeshPlugin,
        bevy::camera::CameraPlugin,
        bevy::light::LightPlugin,
        bevy::gltf::GltfPlugin::default(),
        bevy::pbr::PbrPlugin::default(),
        bedtime::scripting::ScriptingPlugin,
    ));
    app.finish();
    app.cleanup();
    app
}

#[test]
fn rover_loads_on_its_own_layer_and_leaves_no_camera_or_geometry() {
    let mut app = app();
    let fixture = Fixture::new();
    let path = fixture.0.join("Main.cs");
    fs::write(&path, include_str!("Rover.cs")).unwrap();
    fs::write(
        fixture.0.join("rover.glb"),
        include_bytes!("../../../bedtime/rust-cs/bevy/examples/fly/assets/rover.glb"),
    )
    .unwrap();
    ScriptScene::generate_project(&path).unwrap();
    let root = ScriptScene::load(app.world_mut(), &path).unwrap();
    let layers = RenderLayers::layer(7);
    let target = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(bedtime::ui::viewport_image(UVec2::ONE));
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ScriptScene::start(
        app.world_mut(),
        root,
        target.clone(),
        layers.clone(),
        Color::BLACK,
    )
    .unwrap()
    {
        assert!(Instant::now() < deadline);
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    app.update();
    app.update();
    let world = app.world_mut();
    let (camera, camera_target) = world
        .query_filtered::<(Entity, &RenderTarget), With<Camera>>()
        .single(world)
        .unwrap();
    assert!(matches!(camera_target, RenderTarget::Image(image) if image.handle == target));
    let meshes = world
        .query_filtered::<Option<&RenderLayers>, With<Mesh3d>>()
        .iter(world)
        .collect::<Vec<_>>();
    assert!(meshes.len() > 1, "expected imported geometry and ground");
    assert!(meshes.iter().all(|layer| *layer == Some(&layers)));
    let initial = *world.get::<Transform>(camera).unwrap();
    ScriptScene::update(world, root, 0., Color::BLACK).unwrap();
    assert_eq!(*world.get::<Transform>(camera).unwrap(), initial);
    ScriptScene::update(world, root, 0.1, Color::BLACK).unwrap();
    assert_ne!(*world.get::<Transform>(camera).unwrap(), initial);
    world.despawn(root);
    app.update();
    let world = app.world_mut();
    assert_eq!(
        world
            .query_filtered::<Entity, Or<(
                With<Mesh3d>,
                With<Camera>,
                With<DirectionalLight>,
                With<ScriptScene>
            )>>()
            .iter(world)
            .count(),
        0
    );
}

#[test]
fn invalid_setup_and_partial_updates_cannot_mutate_the_host() {
    let mut app = app();
    let dir = Fixture::new();
    let path = dir.0.join("Main.cs");
    let world = app.world_mut();
    fs::write(&path, r#"Bedtime.Scene.Model("../secret.glb");"#).unwrap();
    assert!(
        ScriptScene::load(world, &path)
            .unwrap_err()
            .contains("relative GLB")
    );
    fs::write(
        &path,
        r#"
        using Bedtime;
        using System.Numerics;
        Scene.OnUpdate(dt => {
            Scene.Camera(new Vector3(10, 2, 1), Vector3.Zero);
            throw new System.Exception("broken frame");
        });
    "#,
    )
    .unwrap();
    let root = ScriptScene::load(world, &path).unwrap();
    assert!(
        ScriptScene::start(world, root, default(), RenderLayers::layer(1), Color::BLACK).unwrap()
    );
    let camera = world
        .query_filtered::<Entity, With<Camera>>()
        .single(world)
        .unwrap();
    let before = *world.get::<Transform>(camera).unwrap();
    assert!(
        ScriptScene::update(world, root, 0.1, Color::BLACK)
            .unwrap_err()
            .contains("broken frame")
    );
    assert_eq!(world.get::<Transform>(camera), Some(&before));
    world.despawn(root);
}
