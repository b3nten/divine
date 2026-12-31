//! Trusted C# scenes with one host-owned target, camera and render layer.
//! The caller drives loading and updates, and despawns the root to unload.
mod bindings;

use bevy::{
    asset::{
        AssetPath, LoadState, RecursiveDependencyLoadState, RenderAssetUsages,
        io::embedded::{EMBEDDED, EmbeddedAssetRegistry},
    },
    camera::{RenderTarget, visibility::RenderLayers},
    core_pipeline::tonemapping::{DebandDither, Tonemapping},
    ecs::{lifecycle::HookContext, world::DeferredWorld},
    gltf::{Gltf, GltfLoaderSettings},
    pbr::{DistanceFog, FogFalloff},
    prelude::*,
    render::render_resource::PrimitiveTopology,
    world_serialization::{WorldInstanceReady, WorldInstanceSpawner},
};
use bindings::{Command, Object, Queue, SceneColors, SceneVertex};
use rust_cs::{CollectionId, SharedValues};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

/// The theme's colours, sRGB in the range 0..1, as `Scene.Palette()` reports
/// them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScenePalette {
    /// The window's background colour.
    pub background: [f32; 3],
    /// Panel bodies and tab bars.
    pub panel: [f32; 3],
    pub text: [f32; 3],
    pub muted: [f32; 3],
    pub accent: [f32; 3],
}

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
    objects: Vec<BuiltObject>,
    commands: Vec<Action>,
    models: HashMap<String, Handle<Gltf>>,
}

#[derive(Component)]
struct Running {
    objects: Vec<(Entity, Kind)>,
    camera: Entity,
    sun: Entity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Model,
    Box,
    Sphere,
    Mesh,
}

/// A setup object after its shared collections have been read.
enum BuiltObject {
    Model(String),
    Box { size: Vec3, color: Vec3 },
    Sphere { radius: f32, color: Vec3, unlit: bool },
    Mesh { vertices: Vec<SceneVertex> },
}

impl BuiltObject {
    fn kind(&self) -> Kind {
        match self {
            Self::Model(_) => Kind::Model,
            Self::Box { .. } => Kind::Box,
            Self::Sphere { .. } => Kind::Sphere,
            Self::Mesh { .. } => Kind::Mesh,
        }
    }
}

/// One update or setup command after its shared collections have been read.
enum Action {
    Move(u32, Transform),
    Camera(Vec3, Vec3),
    Sun(Vec3, f32),
    Color(u32, Vec3),
    Mesh(u32, Vec<SceneVertex>),
    Fog(f32, f32),
    Ambient(f32),
    FieldOfView(f32),
}

fn resolve(
    objects: Vec<Object>,
    commands: Vec<Command>,
    values: &SharedValues,
) -> Result<(Vec<BuiltObject>, Vec<Action>), String> {
    let read_vertices =
        |id: CollectionId| values.vec::<SceneVertex>(id).map_err(|e| e.to_string());
    let objects = objects
        .into_iter()
        .map(|object| {
            Ok(match object {
                Object::Model(path) => BuiltObject::Model(path),
                Object::Box(size, color) => BuiltObject::Box { size, color },
                Object::Sphere {
                    radius,
                    color,
                    unlit,
                } => BuiltObject::Sphere {
                    radius,
                    color,
                    unlit,
                },
                Object::Mesh(id) => BuiltObject::Mesh {
                    vertices: read_vertices(id)?,
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let commands = commands
        .into_iter()
        .map(|command| {
            Ok(match command {
                Command::Move(id, pose) => Action::Move(id, pose),
                Command::Camera(eye, target) => Action::Camera(eye, target),
                Command::Sun(from, lux) => Action::Sun(from, lux),
                Command::Color(id, color) => Action::Color(id, color),
                Command::Mesh(id, collection) => Action::Mesh(id, read_vertices(collection)?),
                Command::Fog(start, end) => Action::Fog(start, end),
                Command::Ambient(brightness) => Action::Ambient(brightness),
                Command::FieldOfView(degrees) => Action::FieldOfView(degrees),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((objects, commands))
}

fn valid_color(color: Vec3) -> bool {
    color.is_finite() && color.min_element() >= 0.0 && color.max_element() <= 1.0
}

fn check_vertices(vertices: &[SceneVertex]) -> Result<(), String> {
    if vertices.is_empty() || !vertices.len().is_multiple_of(3) {
        return Err("A mesh needs whole triangles".into());
    }
    for vertex in vertices {
        let position = Vec3::new(vertex.x, vertex.y, vertex.z);
        let normal = Vec3::new(vertex.nx, vertex.ny, vertex.nz);
        let color = Vec3::new(vertex.r, vertex.g, vertex.b);
        if !position.is_finite()
            || !normal.is_finite()
            || normal.length_squared() <= 0.0
            || !valid_color(color)
        {
            return Err("Invalid mesh vertex".into());
        }
    }
    Ok(())
}

fn check_objects(objects: &[BuiltObject]) -> Result<(), String> {
    for object in objects {
        match object {
            BuiltObject::Model(_) => {}
            BuiltObject::Box { size, color } => {
                if !size.is_finite() || size.min_element() <= 0.0 || !valid_color(*color) {
                    return Err("Invalid box dimensions or sRGB color".into());
                }
            }
            BuiltObject::Sphere { radius, color, .. } => {
                if !radius.is_finite() || *radius <= 0.0 || !valid_color(*color) {
                    return Err("Invalid sphere radius or sRGB color".into());
                }
            }
            BuiltObject::Mesh { vertices } => check_vertices(vertices)?,
        }
    }
    Ok(())
}

fn check_commands(commands: &[Action], kinds: &[Kind]) -> Result<(), String> {
    let kind = |id: u32| {
        id.checked_sub(1)
            .and_then(|index| kinds.get(index as usize))
            .copied()
    };
    for command in commands {
        match command {
            Action::Move(id, pose) => {
                if kind(*id).is_none()
                    || !pose.translation.is_finite()
                    || !pose.rotation.is_normalized()
                    || !pose.scale.is_finite()
                    || pose.scale.x <= 0.0
                {
                    return Err("Invalid scene object or transform".into());
                }
            }
            Action::Camera(eye, target) => {
                if !eye.is_finite()
                    || !target.is_finite()
                    || (*eye - *target).try_normalize().is_none()
                {
                    return Err("Invalid camera position or target".into());
                }
            }
            Action::Sun(from, lux) => {
                if from.try_normalize().is_none() || !lux.is_finite() || *lux < 0.0 {
                    return Err("Invalid sun direction or intensity".into());
                }
            }
            Action::Color(id, color) => {
                if !matches!(kind(*id), Some(Kind::Box | Kind::Sphere | Kind::Mesh))
                    || !valid_color(*color)
                {
                    return Err("Invalid scene object or color".into());
                }
            }
            Action::Mesh(id, vertices) => {
                if kind(*id) != Some(Kind::Mesh) {
                    return Err("Expected a mesh scene object".into());
                }
                check_vertices(vertices)?;
            }
            Action::Fog(start, end) => {
                if !start.is_finite() || !end.is_finite() || *start < 0.0 || end <= start {
                    return Err("Invalid fog range".into());
                }
            }
            Action::Ambient(brightness) => {
                if !brightness.is_finite() || *brightness < 0.0 {
                    return Err("Invalid ambient brightness".into());
                }
            }
            Action::FieldOfView(degrees) => {
                if !degrees.is_finite() || *degrees <= 0.0 || *degrees >= 180.0 {
                    return Err("Invalid field of view".into());
                }
            }
        }
    }
    Ok(())
}

fn clear_color(palette: ScenePalette) -> Color {
    let [r, g, b] = palette.background;
    Color::srgb(r, g, b)
}

/// A triangle mesh with a colour on every vertex.
fn build_mesh(vertices: &[SceneVertex]) -> Mesh {
    let mut positions = Vec::with_capacity(vertices.len());
    let mut normals = Vec::with_capacity(vertices.len());
    let mut colors = Vec::with_capacity(vertices.len());
    for vertex in vertices {
        positions.push([vertex.x, vertex.y, vertex.z]);
        let normal = Vec3::new(vertex.nx, vertex.ny, vertex.nz).normalize_or_zero();
        normals.push([normal.x, normal.y, normal.z]);
        colors.push(
            Color::srgb(vertex.r, vertex.g, vertex.b)
                .to_linear()
                .to_f32_array(),
        );
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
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
    pub fn load(world: &mut World, path: &Path, palette: ScenePalette) -> Result<Entity, String> {
        let (host, queue) = bindings::bindings().map_err(|e| e.to_string())?;
        queue.lock().unwrap().palette = SceneColors::new(palette);
        let plugin = host.load(path).map_err(|e| e.to_string())?;
        let values = plugin.shared_values().clone();
        let (objects, commands) = queue.lock().unwrap().take();
        let (objects, commands) = resolve(objects, commands, &values)?;
        check_objects(&objects)?;
        let kinds: Vec<Kind> = objects.iter().map(BuiltObject::kind).collect();
        check_commands(&commands, &kinds)?;
        let directory = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(Path::new("."))
        };
        let directory = directory.canonicalize().map_err(|e| e.to_string())?;
        let mut sources = HashMap::new();
        for object in &objects {
            if let BuiltObject::Model(name) = object
                && !sources.contains_key(name)
            {
                sources.insert(name.clone(), model_bytes(&directory, name)?);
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
            Loading {
                objects,
                commands,
                models,
            },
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
        palette: ScenePalette,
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

        let loading = world.entity_mut(root).take::<Loading>().unwrap();
        let clear = clear_color(palette);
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
        let mut spheres: HashMap<u32, Handle<Mesh>> = HashMap::default();
        let mut objects = Vec::new();
        for object in loading.objects {
            let entity = world
                .spawn((
                    ChildOf(root),
                    layers.clone(),
                    Transform::IDENTITY,
                    Visibility::Inherited,
                ))
                .id();
            let kind = object.kind();
            match object {
                BuiltObject::Model(name) => {
                    world
                        .entity_mut(entity)
                        .insert(WorldAssetRoot(scenes[&name].clone()))
                        .observe(scope_model);
                }
                BuiltObject::Box { size, color } => {
                    let mesh = world
                        .resource_mut::<Assets<Mesh>>()
                        .add(Cuboid::from_size(size));
                    let material = world
                        .resource_mut::<Assets<StandardMaterial>>()
                        .add(Color::srgb(color.x, color.y, color.z));
                    world
                        .entity_mut(entity)
                        .insert((Mesh3d(mesh), MeshMaterial3d(material)));
                }
                BuiltObject::Sphere {
                    radius,
                    color,
                    unlit,
                } => {
                    let mesh = match spheres.get(&radius.to_bits()) {
                        Some(mesh) => mesh.clone(),
                        None => {
                            let subdivisions = if radius >= 1.0 { 3 } else { 2 };
                            let mesh = Sphere::new(radius)
                                .mesh()
                                .ico(subdivisions)
                                .map_err(|e| e.to_string())?;
                            let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
                            spheres.insert(radius.to_bits(), handle.clone());
                            handle
                        }
                    };
                    let material = world
                        .resource_mut::<Assets<StandardMaterial>>()
                        .add(StandardMaterial {
                            base_color: Color::srgb(color.x, color.y, color.z),
                            unlit,
                            fog_enabled: !unlit,
                            ..default()
                        });
                    world
                        .entity_mut(entity)
                        .insert((Mesh3d(mesh), MeshMaterial3d(material)));
                }
                BuiltObject::Mesh { vertices } => {
                    let mesh = world
                        .resource_mut::<Assets<Mesh>>()
                        .add(build_mesh(&vertices));
                    let material = world
                        .resource_mut::<Assets<StandardMaterial>>()
                        .add(StandardMaterial {
                            perceptual_roughness: 1.0,
                            reflectance: 0.1,
                            ..default()
                        });
                    world
                        .entity_mut(entity)
                        .insert((Mesh3d(mesh), MeshMaterial3d(material)));
                }
            }
            objects.push((entity, kind));
        }
        world.entity_mut(root).insert(Running {
            objects,
            camera,
            sun,
        });
        apply(world, root, loading.commands, clear);
        Ok(true)
    }

    /// Advance the scene synchronously. A failed callback discards its queued edits.
    /// A zero delta runs the callbacks without advancing time, for restyling.
    pub fn update(
        world: &mut World,
        root: Entity,
        delta: f32,
        palette: ScenePalette,
    ) -> Result<(), String> {
        let clear = clear_color(palette);
        let camera = world
            .get::<Running>(root)
            .ok_or("Expected a running scene")?
            .camera;
        world.get_mut::<Camera>(camera).unwrap().clear_color = ClearColorConfig::Custom(clear);
        if let Some(mut fog) = world.get_mut::<DistanceFog>(camera) {
            fog.color = clear;
        }
        let mut scene = world.get_mut::<Self>(root).unwrap();
        scene.queue.lock().unwrap().palette = SceneColors::new(palette);
        let result = scene.plugin.update(delta);
        let values = scene.plugin.shared_values().clone();
        let (objects, commands) = scene.queue.lock().unwrap().take();
        drop(scene);
        result.map_err(|e| e.to_string())?;
        if !objects.is_empty() {
            return Err("Create scene objects during setup".into());
        }
        let (_, commands) = resolve(Vec::new(), commands, &values)?;
        let kinds: Vec<Kind> = world
            .get::<Running>(root)
            .unwrap()
            .objects
            .iter()
            .map(|(_, kind)| *kind)
            .collect();
        check_commands(&commands, &kinds)?;
        apply(world, root, commands, clear);
        Ok(())
    }
}

fn object(world: &World, root: Entity, id: u32) -> Entity {
    world.get::<Running>(root).unwrap().objects[id as usize - 1].0
}

fn apply(world: &mut World, root: Entity, commands: Vec<Action>, clear: Color) {
    for command in commands {
        match command {
            Action::Move(id, transform) => {
                let entity = object(world, root, id);
                *world.get_mut::<Transform>(entity).unwrap() = transform;
            }
            Action::Camera(eye, target) => {
                let camera = world.get::<Running>(root).unwrap().camera;
                *world.get_mut::<Transform>(camera).unwrap() =
                    Transform::from_translation(eye).looking_at(target, Vec3::Y);
            }
            Action::Sun(from, lux) => {
                let sun = world.get::<Running>(root).unwrap().sun;
                world.get_mut::<DirectionalLight>(sun).unwrap().illuminance = lux;
                *world.get_mut::<Transform>(sun).unwrap() =
                    Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y);
            }
            Action::Color(id, color) => {
                let entity = object(world, root, id);
                let handle = world
                    .get::<MeshMaterial3d<StandardMaterial>>(entity)
                    .unwrap()
                    .0
                    .clone();
                if let Some(mut material) = world
                    .resource_mut::<Assets<StandardMaterial>>()
                    .get_mut(&handle)
                {
                    material.base_color = Color::srgb(color.x, color.y, color.z);
                }
            }
            Action::Mesh(id, vertices) => {
                let entity = object(world, root, id);
                let handle = world.get::<Mesh3d>(entity).unwrap().0.clone();
                let _ = world
                    .resource_mut::<Assets<Mesh>>()
                    .insert(handle.id(), build_mesh(&vertices));
            }
            Action::Fog(start, end) => {
                let camera = world.get::<Running>(root).unwrap().camera;
                world.entity_mut(camera).insert(DistanceFog {
                    falloff: FogFalloff::Linear { start, end },
                    color: clear,
                    ..default()
                });
            }
            Action::Ambient(brightness) => {
                let camera = world.get::<Running>(root).unwrap().camera;
                world.get_mut::<AmbientLight>(camera).unwrap().brightness = brightness;
            }
            Action::FieldOfView(degrees) => {
                let camera = world.get::<Running>(root).unwrap().camera;
                world
                    .entity_mut(camera)
                    .insert(Projection::Perspective(PerspectiveProjection {
                        fov: degrees.to_radians(),
                        ..default()
                    }));
            }
        }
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
