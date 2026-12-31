use bedtime::scripting::{ScenePalette, ScriptScene};
use bevy::{
    asset::{AssetApp, AssetPlugin},
    camera::{RenderTarget, visibility::RenderLayers},
    mesh::VertexAttributeValues,
    pbr::FogFalloff,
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

fn palette() -> ScenePalette {
    ScenePalette {
        background: [0.1, 0.2, 0.3],
        panel: [0.2, 0.2, 0.25],
        text: [0.9, 0.9, 0.85],
        muted: [0.5, 0.55, 0.5],
        accent: [0.8, 0.4, 0.2],
    }
}

fn target(app: &mut App) -> Handle<Image> {
    app.world_mut()
        .resource_mut::<Assets<Image>>()
        .add(bedtime::ui::viewport_image(UVec2::ONE))
}

#[test]
fn the_seeded_flyover_loads_on_its_own_layer_and_leaves_no_camera_or_geometry() {
    let mut app = app();
    let fixture = Fixture::new();
    let path = fixture.0.join("Main.cs");
    fs::write(&path, include_str!("Flyover.cs")).unwrap();
    ScriptScene::generate_project(&path).unwrap();
    let root = ScriptScene::load(app.world_mut(), &path, palette()).unwrap();
    let layers = RenderLayers::layer(7);
    let target = target(&mut app);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ScriptScene::start(
        app.world_mut(),
        root,
        target.clone(),
        layers.clone(),
        palette(),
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
    assert!(meshes.len() > 160, "expected the land, moon and stars");
    assert!(meshes.iter().all(|layer| *layer == Some(&layers)));
    let initial = *world.get::<Transform>(camera).unwrap();
    ScriptScene::update(world, root, 0., palette()).unwrap();
    assert_eq!(*world.get::<Transform>(camera).unwrap(), initial);
    ScriptScene::update(world, root, 0.1, palette()).unwrap();
    assert_ne!(*world.get::<Transform>(camera).unwrap(), initial);
    // A longer step crosses into the next row and restyles for a new theme.
    let mut changed = palette();
    changed.background = [0.3, 0.2, 0.1];
    ScriptScene::update(world, root, 1.0, changed).unwrap();
    assert_eq!(
        world.get::<DistanceFog>(camera).unwrap().color,
        Color::srgb(0.3, 0.2, 0.1)
    );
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
        ScriptScene::load(world, &path, palette())
            .unwrap_err()
            .contains("relative GLB")
    );
    fs::write(
        &path,
        r#"
        using Bedtime;
        using RustCS;
        using RustCS.Ecs;
        Scene.Mesh(new Vec<SceneVertex>());
    "#,
    )
    .unwrap();
    assert!(
        ScriptScene::load(world, &path, palette())
            .unwrap_err()
            .contains("whole triangles")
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
    let root = ScriptScene::load(world, &path, palette()).unwrap();
    assert!(
        ScriptScene::start(
            world,
            root,
            default(),
            RenderLayers::layer(1),
            palette()
        )
        .unwrap()
    );
    let camera = world
        .query_filtered::<Entity, With<Camera>>()
        .single(world)
        .unwrap();
    let before = *world.get::<Transform>(camera).unwrap();
    assert!(
        ScriptScene::update(world, root, 0.1, palette())
            .unwrap_err()
            .contains("broken frame")
    );
    assert_eq!(world.get::<Transform>(camera), Some(&before));
    world.despawn(root);

    fs::write(
        &path,
        r#"
        using Bedtime;
        using RustCS;
        using RustCS.Ecs;
        using System.Numerics;
        var vertices = new Vec<SceneVertex>();
        vertices.AddRange(new[] {
            Scene.Vertex(Vector3.Zero, Vector3.UnitY, Vector3.One),
            Scene.Vertex(Vector3.UnitX, Vector3.UnitY, Vector3.One),
            Scene.Vertex(Vector3.UnitZ, Vector3.UnitY, Vector3.One),
        });
        var box = Scene.Box(Vector3.One, Vector3.One);
        Scene.OnUpdate(dt => box.SetMesh(vertices));
    "#,
    )
    .unwrap();
    let root = ScriptScene::load(world, &path, palette()).unwrap();
    assert!(
        ScriptScene::start(
            world,
            root,
            default(),
            RenderLayers::layer(1),
            palette()
        )
        .unwrap()
    );
    assert!(
        ScriptScene::update(world, root, 0.1, palette())
            .unwrap_err()
            .contains("mesh scene object")
    );
    world.despawn(root);
}

#[test]
fn meshes_spheres_colours_and_theme_reach_the_scene() {
    let mut app = app();
    let dir = Fixture::new();
    let path = dir.0.join("Main.cs");
    fs::write(
        &path,
        r#"
        using Bedtime;
        using RustCS;
        using RustCS.Ecs;
        using System.Numerics;
        var vertices = new Vec<SceneVertex>();
        vertices.AddRange(new[] {
            Scene.Vertex(Vector3.Zero, Vector3.UnitY, new Vector3(1, 0, 0)),
            Scene.Vertex(Vector3.UnitX, Vector3.UnitY, new Vector3(0, 1, 0)),
            Scene.Vertex(Vector3.UnitZ, Vector3.UnitY, new Vector3(0, 0, 1)),
        });
        var mesh = Scene.Mesh(vertices);
        var ball = Scene.Sphere(2, new Vector3(1, 1, 1), unlit: true);
        var box = Scene.Box(Vector3.One, new Vector3(0.5f, 0.5f, 0.5f));
        Scene.Fog(1, 10);
        Scene.Ambient(120);
        Scene.FieldOfView(60);
        Scene.OnUpdate(dt => {
            ball.SetColor(new Vector3(1, 0, 0));
            box.SetColor(Scene.Palette().Background);
            vertices.Clear();
            vertices.AddRange(new[] {
                Scene.Vertex(Vector3.Zero, Vector3.UnitY, new Vector3(1, 0, 0)),
                Scene.Vertex(Vector3.UnitX, Vector3.UnitY, new Vector3(0, 1, 0)),
                Scene.Vertex(Vector3.UnitZ, Vector3.UnitY, new Vector3(0, 0, 1)),
                Scene.Vertex(Vector3.Zero, Vector3.UnitY, new Vector3(1, 0, 0)),
                Scene.Vertex(Vector3.UnitX, Vector3.UnitY, new Vector3(0, 1, 0)),
                Scene.Vertex(Vector3.UnitZ, Vector3.UnitY, new Vector3(0, 0, 1)),
            });
            mesh.SetMesh(vertices);
            Scene.Camera(new Vector3(Scene.Palette().Text.X, 2, 3), Vector3.Zero);
        });
    "#,
    )
    .unwrap();
    let root = ScriptScene::load(app.world_mut(), &path, palette()).unwrap();
    assert!(
        ScriptScene::start(
            app.world_mut(),
            root,
            default(),
            RenderLayers::layer(1),
            palette()
        )
        .unwrap()
    );
    let world = app.world_mut();
    let camera = world
        .query_filtered::<Entity, With<Camera>>()
        .single(world)
        .unwrap();
    assert!(matches!(
        world.get::<DistanceFog>(camera).unwrap().falloff,
        FogFalloff::Linear { start, end } if start == 1. && end == 10.
    ));
    assert_eq!(
        world.get::<DistanceFog>(camera).unwrap().color,
        Color::srgb(0.1, 0.2, 0.3)
    );
    assert_eq!(world.get::<AmbientLight>(camera).unwrap().brightness, 120.);
    let Some(Projection::Perspective(projection)) = world.get::<Projection>(camera) else {
        panic!("expected a perspective camera");
    };
    assert_eq!(projection.fov, 60f32.to_radians());

    let objects: Vec<(Handle<Mesh>, Handle<StandardMaterial>)> = {
        let mut query = world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>)>();
        query
            .iter(world)
            .map(|(mesh, material)| (mesh.0.clone(), material.0.clone()))
            .collect()
    };
    assert_eq!(objects.len(), 3);
    let (sphere, mesh, box_object) = {
        let meshes = world.resource::<Assets<Mesh>>();
        let materials = world.resource::<Assets<StandardMaterial>>();
        let material_of = |handle: &Handle<StandardMaterial>| materials.get(handle).unwrap();
        let mesh_of = |handle: &Handle<Mesh>| meshes.get(handle).unwrap();
        let sphere = objects
            .iter()
            .find(|(_, handle)| material_of(handle).unlit)
            .cloned()
            .expect("the unlit sphere");
        assert!(!material_of(&sphere.1).fog_enabled);
        assert!(mesh_of(&sphere.0).count_vertices() > 3);
        let mesh = objects
            .iter()
            .find(|(handle, material)| {
                !material_of(material).unlit && mesh_of(handle).count_vertices() == 3
            })
            .cloned()
            .expect("the mesh");
        let box_object = objects
            .iter()
            .find(|(_, handle)| {
                !material_of(handle).unlit && material_of(handle).perceptual_roughness != 1.0
            })
            .cloned()
            .expect("the box");
        (sphere, mesh, box_object)
    };
    {
        let meshes = world.resource::<Assets<Mesh>>();
        let Some(VertexAttributeValues::Float32x4(colors)) =
            meshes.get(&mesh.0).unwrap().attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("expected vertex colours");
        };
        assert_eq!(colors[0], [1., 0., 0., 1.]);
    }

    ScriptScene::update(world, root, 0.1, palette()).unwrap();
    {
        let meshes = world.resource::<Assets<Mesh>>();
        let materials = world.resource::<Assets<StandardMaterial>>();
        assert_eq!(meshes.get(&mesh.0).unwrap().count_vertices(), 6);
        assert_eq!(
            materials.get(&sphere.1).unwrap().base_color,
            Color::srgb(1., 0., 0.)
        );
        assert_eq!(
            materials.get(&box_object.1).unwrap().base_color,
            Color::srgb(0.1, 0.2, 0.3)
        );
    }
    let camera = world
        .query_filtered::<Entity, With<Camera>>()
        .single(world)
        .unwrap();
    assert_eq!(world.get::<Transform>(camera).unwrap().translation.x, 0.9);
}

#[test]
fn selection_reloads_preserves_good_revisions_and_returns_to_shaders() {
    use super::{Backdrops, RESCAN, read, scene::SceneImage, scripted, show};
    use bedtime::ui::{SurfaceBackdrop, Theme, layouts::LayoutSurface};
    use bedtime::workbench::Notifications;
    let mut app = app();
    let folder = Fixture::new();
    scripted::seed(&folder.0).unwrap();
    let main = folder.0.join("Flyover/Main.cs");
    let source = "using Bedtime; using System.Numerics; Scene.Box(Vector3.One, Vector3.One);";
    fs::write(&main, source).unwrap();
    scripted::seed(&folder.0).unwrap();
    assert_eq!(fs::read_to_string(&main).unwrap(), source);
    assert_eq!(
        scripted::installed(&folder.0),
        vec![("Flyover".to_string(), main.clone())]
    );
    app.insert_resource(Backdrops {
        folder: Some(folder.0.clone()),
        ..default()
    });
    app.add_systems(Update, (read, scripted::update, show).chain());
    let surface = app
        .world_mut()
        .spawn((LayoutSurface::default(), Theme::default()))
        .id();
    app.update();
    assert!(!app.world().contains_resource::<SceneImage>());
    app.world_mut().resource_mut::<Backdrops>().chosen = "script:Flyover".into();
    app.update();
    let image = app.world().resource::<SceneImage>().0.clone();
    assert_eq!(
        app.world().get::<SurfaceBackdrop>(surface),
        Some(&SurfaceBackdrop::Target(image.clone()))
    );
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<ScriptScene>>()
        .single(app.world())
        .unwrap();

    for broken in ["not valid C#", "Bedtime.Scene.Model(\"missing.glb\");"] {
        fs::write(&main, broken).unwrap();
        std::thread::sleep(RESCAN);
        app.update();
        assert!(app.world().get::<ScriptScene>(root).is_some());
        assert_eq!(app.world().resource::<SceneImage>().0, image);
    }
    assert_eq!(app.world().resource::<Notifications>().iter().count(), 2);
    fs::write(&main, format!("{source} // fixed")).unwrap();
    std::thread::sleep(RESCAN);
    app.update();
    assert!(app.world().get_entity(root).is_err());
    assert_eq!(app.world().resource::<SceneImage>().0, image);
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Camera>>()
            .iter(app.world())
            .count(),
        1
    );

    fs::write(folder.0.join("sample.wgsl"), "// sample").unwrap();
    app.world_mut().resource_mut::<Backdrops>().chosen = "sample".into();
    app.update();
    assert!(!app.world().contains_resource::<SceneImage>());
    assert!(
        matches!(app.world().get::<SurfaceBackdrop>(surface), Some(SurfaceBackdrop::Shader { source, .. }) if source == "// sample")
    );
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<ScriptScene>>()
            .iter(app.world())
            .count(),
        0
    );
}

#[cfg(unix)]
#[test]
fn discovery_ignores_links_and_folders_without_main() {
    use std::os::unix::fs::symlink;
    let dir = Fixture::new();
    fs::create_dir(dir.0.join("Empty")).unwrap();
    fs::create_dir(dir.0.join("Link")).unwrap();
    fs::write(dir.0.join("other.cs"), "").unwrap();
    symlink("../other.cs", dir.0.join("Link/Main.cs")).unwrap();
    symlink("Link", dir.0.join("Alias")).unwrap();
    assert!(super::scripted::installed(&dir.0).is_empty());
}
