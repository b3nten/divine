//! Trusted C# scenes with one host-owned target, camera and render layer.
//! The caller drives loading and updates, and despawns the root to unload.
mod bindings;

use bevy::{
    asset::{
        AssetPath, LoadState, RecursiveDependencyLoadState,
        io::embedded::{EMBEDDED, EmbeddedAssetRegistry},
    },
    camera::{RenderTarget, visibility::RenderLayers},
    core_pipeline::tonemapping::{DebandDither, Tonemapping},
    ecs::{lifecycle::HookContext, world::DeferredWorld},
    gltf::{Gltf, GltfLoaderSettings},
    prelude::*,
    world_serialization::{WorldInstanceReady, WorldInstanceSpawner},
};
use bindings::{Command, Object, Queue, Requests};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

/// A scene root. Despawning it releases the program, its files and every child.
#[derive(Component)]
#[component(on_discard = release_files)]
pub struct ScriptScene {
    plugin: rust_cs::Plugin,
    queue: Queue,
    files: Vec<PathBuf>,
}

fn release_files(world: DeferredWorld, context: HookContext) {
    let registry = world.resource::<EmbeddedAssetRegistry>();
    for file in &world.get::<ScriptScene>(context.entity).unwrap().files {
        registry.remove_asset(file);
    }
}

#[derive(Component)]
struct Loading {
    setup: Requests,
    models: HashMap<String, Handle<Gltf>>,
}

#[derive(Component)]
struct Running {
    objects: Vec<Entity>,
    camera: Entity,
    sun: Entity,
}

fn model_bytes(directory: &Path, name: &str) -> Result<Vec<u8>, String> {
    let path = Path::new(name);
    if path
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("glb"))
        || !path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(format!("Expected a relative GLB path, got {name}"));
    }
    let file = directory
        .join(path)
        .canonicalize()
        .map_err(|e| format!("{name}: {e}"))?;
    if !file.starts_with(directory) {
        return Err(format!("{name} is outside the scene directory"));
    }
    fs::read(file).map_err(|e| format!("{name}: {e}"))
}

impl ScriptScene {
    /// Generate optional editor bindings without executing the program.
    pub fn generate_project(path: &Path) -> Result<(), rust_cs::Error> {
        bindings::bindings()?.0.generate_project(path)
    }

    /// Run trusted setup and begin loading self-contained GLB files beside the source.
    /// Requires Bevy's asset, glTF, world serialization and PBR plugins.
    pub fn load(world: &mut World, path: &Path) -> Result<Entity, String> {
        let (host, queue) = bindings::bindings().map_err(|e| e.to_string())?;
        let plugin = host.load(path).map_err(|e| e.to_string())?;
        let setup = std::mem::take(&mut *queue.lock().unwrap());
        setup.validate(setup.objects.len())?;
        let directory = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(Path::new("."))
        };
        let directory = directory.canonicalize().map_err(|e| e.to_string())?;
        let mut sources = HashMap::new();
        for object in &setup.objects {
            match object {
                Object::Model(name) => {
                    if !sources.contains_key(name) {
                        sources.insert(name.clone(), model_bytes(&directory, name)?);
                    }
                }
                Object::Box(size, color)
                    if !size.is_finite()
                        || size.min_element() <= 0.
                        || !color.is_finite()
                        || color.min_element() < 0.
                        || color.max_element() > 1. =>
                {
                    return Err("Invalid box dimensions or sRGB color".into());
                }
                _ => {}
            }
        }

        let root = world
            .spawn((Transform::IDENTITY, Visibility::Inherited))
            .id();
        let mut files = Vec::new();
        let mut models = HashMap::new();
        for (index, (name, bytes)) in sources.into_iter().enumerate() {
            // A fresh path per revision prevents a pending reload from changing a live scene.
            let file = PathBuf::from(format!("bedtime_scripting/{}/{index}.glb", root.to_bits()));
            world
                .resource::<EmbeddedAssetRegistry>()
                .insert_asset(file.clone(), &file, bytes);
            let handle = world
                .resource::<AssetServer>()
                .load_builder()
                .with_settings(|settings: &mut GltfLoaderSettings| {
                    settings.load_cameras = false;
                    settings.load_lights = false;
                    settings.load_animations = false;
                })
                .load(AssetPath::from(file.clone()).with_source(EMBEDDED));
            files.push(file);
            models.insert(name, handle);
        }
        world.entity_mut(root).insert((
            Self {
                plugin,
                queue,
                files,
            },
            Loading { setup, models },
        ));
        Ok(root)
    }

    /// Try to present a pending scene. False means its assets are still loading.
    /// On failure despawn this root and keep the previous scene.
    pub fn start(
        world: &mut World,
        root: Entity,
        target: Handle<Image>,
        layers: RenderLayers,
        clear: Color,
    ) -> Result<bool, String> {
        let loading = world
            .get::<Loading>(root)
            .ok_or("Expected a pending scene")?;
        let server = world.resource::<AssetServer>();
        let mut scenes = HashMap::new();
        for (name, handle) in &loading.models {
            match server.get_load_states(handle.id()) {
                Some((LoadState::Failed(e), _, _))
                | Some((_, _, RecursiveDependencyLoadState::Failed(e))) => {
                    return Err(format!("{name}: {e}"));
                }
                _ if !server.is_loaded_with_dependencies(handle.id()) => return Ok(false),
                _ => {}
            }
            let model = world
                .resource::<Assets<Gltf>>()
                .get(handle)
                .ok_or("Missing GLB")?;
            let scene = model
                .default_scene
                .as_ref()
                .or_else(|| model.scenes.first())
                .ok_or_else(|| format!("{name} has no scene"))?;
            scenes.insert(name.clone(), scene.clone());
        }

        let setup = world.entity_mut(root).take::<Loading>().unwrap().setup;
        world.entity_mut(root).insert(layers.clone());
        let camera = world
            .spawn((
                ChildOf(root),
                layers.clone(),
                Camera3d::default(),
                Camera {
                    order: -1,
                    clear_color: ClearColorConfig::Custom(clear),
                    ..default()
                },
                RenderTarget::Image(target.into()),
                Tonemapping::None,
                DebandDither::Disabled,
                AmbientLight {
                    brightness: 180.,
                    ..default()
                },
                Transform::from_xyz(4., 3., 6.).looking_at(Vec3::ZERO, Vec3::Y),
            ))
            .id();
        let sun = world
            .spawn((
                ChildOf(root),
                layers.clone(),
                DirectionalLight {
                    illuminance: 10000.,
                    ..default()
                },
                Transform::from_xyz(5., 8., 4.).looking_at(Vec3::ZERO, Vec3::Y),
            ))
            .id();
        let mut objects = Vec::new();
        for object in setup.objects {
            let entity = world
                .spawn((
                    ChildOf(root),
                    layers.clone(),
                    Transform::IDENTITY,
                    Visibility::Inherited,
                ))
                .id();
            match object {
                Object::Model(name) => {
                    world
                        .entity_mut(entity)
                        .insert(WorldAssetRoot(scenes[&name].clone()))
                        .observe(scope_model);
                }
                Object::Box(size, rgb) => {
                    let mesh = world
                        .resource_mut::<Assets<Mesh>>()
                        .add(Cuboid::from_size(size));
                    let material = world
                        .resource_mut::<Assets<StandardMaterial>>()
                        .add(Color::srgb(rgb.x, rgb.y, rgb.z));
                    world
                        .entity_mut(entity)
                        .insert((Mesh3d(mesh), MeshMaterial3d(material)));
                }
            }
            objects.push(entity);
        }
        world.entity_mut(root).insert(Running {
            objects,
            camera,
            sun,
        });
        apply(world, root, setup.commands);
        Ok(true)
    }

    /// Advance the scene synchronously. A failed callback discards its queued edits.
    pub fn update(world: &mut World, root: Entity, delta: f32, clear: Color) -> Result<(), String> {
        let running = world
            .get::<Running>(root)
            .ok_or("Expected a running scene")?;
        let count = running.objects.len();
        let camera = running.camera;
        world.get_mut::<Camera>(camera).unwrap().clear_color = ClearColorConfig::Custom(clear);
        if delta <= 0. {
            return Ok(());
        }
        let mut scene = world.get_mut::<Self>(root).unwrap();
        let result = scene.plugin.update(delta);
        let requests = std::mem::take(&mut *scene.queue.lock().unwrap());
        result.map_err(|e| e.to_string())?;
        if !requests.objects.is_empty() {
            return Err("Create scene objects during setup".into());
        }
        requests.validate(count)?;
        apply(world, root, requests.commands);
        Ok(())
    }
}

fn apply(world: &mut World, root: Entity, commands: Vec<Command>) {
    for command in commands {
        let running = world.get::<Running>(root).unwrap();
        let (entity, pose) = match command {
            Command::Move(id, transform) => (running.objects[id as usize - 1], transform),
            Command::Camera(eye, target) => (
                running.camera,
                Transform::from_translation(eye).looking_at(target, Vec3::Y),
            ),
            Command::Sun(from, lux) => {
                let sun = running.sun;
                world.get_mut::<DirectionalLight>(sun).unwrap().illuminance = lux;
                (
                    sun,
                    Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y),
                )
            }
        };
        *world.get_mut::<Transform>(entity).unwrap() = pose;
    }
}

// RenderLayers are not inherited. Set them as soon as the instance spawns,
// before the renderer considers any imported mesh for another camera.
fn scope_model(
    event: On<WorldInstanceReady>,
    roots: Query<&RenderLayers>,
    spawner: Res<WorldInstanceSpawner>,
    mut commands: Commands,
) {
    if let Ok(layers) = roots.get(event.event_target()) {
        for entity in spawner.iter_instance_entities(event.instance_id) {
            commands.entity(entity).insert(layers.clone());
        }
    }
}
