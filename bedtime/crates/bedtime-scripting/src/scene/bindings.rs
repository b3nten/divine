use bevy::prelude::*;
use rust_cs::{CSharp, CSharpPod, CSharpType, CollectionId, Error};
use std::sync::{Arc, Mutex};

#[derive(CSharpType, Clone, Copy, Default)]
pub(super) struct SceneVector {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl SceneVector {
    fn vector(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

#[derive(CSharpType)]
struct ScenePose {
    pub position: SceneVector,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
    pub scale: f32,
}

/// The theme's colours, as `Scene.Palette()` reports them.
#[derive(CSharpType, Clone, Copy, Default)]
pub(super) struct SceneColors {
    pub background: SceneVector,
    pub panel: SceneVector,
    pub text: SceneVector,
    pub muted: SceneVector,
    pub accent: SceneVector,
}

impl SceneColors {
    pub(super) fn new(palette: super::ScenePalette) -> Self {
        let vector = |[x, y, z]: [f32; 3]| SceneVector { x, y, z };
        Self {
            background: vector(palette.background),
            panel: vector(palette.panel),
            text: vector(palette.text),
            muted: vector(palette.muted),
            accent: vector(palette.accent),
        }
    }
}

/// One triangle vertex: position, normal and sRGB colour.
#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
pub(super) struct SceneVertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub nx: f32,
    pub ny: f32,
    pub nz: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

pub(super) enum Object {
    Model(String),
    Box(Vec3, Vec3),
    Sphere { radius: f32, color: Vec3, unlit: bool },
    Mesh(CollectionId),
}

pub(super) enum Command {
    Move(u32, Transform),
    Camera(Vec3, Vec3),
    Sun(Vec3, f32),
    Color(u32, Vec3),
    Mesh(u32, CollectionId),
    Fog(f32, f32),
    Ambient(f32),
    FieldOfView(f32),
}

#[derive(Default)]
pub(super) struct Requests {
    pub objects: Vec<Object>,
    pub commands: Vec<Command>,
    pub palette: SceneColors,
}

impl Requests {
    pub fn add(&mut self, object: Object) -> u32 {
        self.objects.push(object);
        self.objects.len() as u32
    }

    /// Take this call's objects and commands, keeping the palette.
    pub fn take(&mut self) -> (Vec<Object>, Vec<Command>) {
        (
            std::mem::take(&mut self.objects),
            std::mem::take(&mut self.commands),
        )
    }
}

pub(super) type Queue = Arc<Mutex<Requests>>;

// The runtime never borrows the World. Only owned requests cross the callback.
pub(super) fn bindings() -> Result<(CSharp, Queue), Error> {
    let mut host = CSharp::new();
    host.register_pod::<SceneVertex>()?;
    let queue = Queue::default();
    let q = queue.clone();
    host.register_function("scene_model", move |path: String| {
        q.lock().unwrap().add(Object::Model(path))
    })?;
    let q = queue.clone();
    host.register_function("scene_box", move |size: SceneVector, color: SceneVector| {
        q.lock()
            .unwrap()
            .add(Object::Box(size.vector(), color.vector()))
    })?;
    let q = queue.clone();
    host.register_function(
        "scene_sphere",
        move |radius: f32, color: SceneVector, unlit: bool| {
            q.lock().unwrap().add(Object::Sphere {
                radius,
                color: color.vector(),
                unlit,
            })
        },
    )?;
    let q = queue.clone();
    host.register_function("scene_mesh", move |vertices: CollectionId| {
        q.lock().unwrap().add(Object::Mesh(vertices))
    })?;
    let q = queue.clone();
    host.register_function(
        "scene_camera",
        move |eye: SceneVector, target: SceneVector| {
            q.lock()
                .unwrap()
                .commands
                .push(Command::Camera(eye.vector(), target.vector()))
        },
    )?;
    let q = queue.clone();
    host.register_function("scene_sun", move |from: SceneVector, lux: f32| {
        q.lock()
            .unwrap()
            .commands
            .push(Command::Sun(from.vector(), lux))
    })?;
    let q = queue.clone();
    host.register_function("scene_transform", move |id: u32, pose: ScenePose| {
        let transform = Transform {
            translation: pose.position.vector(),
            rotation: Quat::from_xyzw(pose.x, pose.y, pose.z, pose.w),
            scale: Vec3::splat(pose.scale),
        };
        q.lock()
            .unwrap()
            .commands
            .push(Command::Move(id, transform));
    })?;
    let q = queue.clone();
    host.register_function("scene_color", move |id: u32, color: SceneVector| {
        q.lock()
            .unwrap()
            .commands
            .push(Command::Color(id, color.vector()))
    })?;
    let q = queue.clone();
    host.register_function("scene_set_mesh", move |id: u32, vertices: CollectionId| {
        q.lock().unwrap().commands.push(Command::Mesh(id, vertices))
    })?;
    let q = queue.clone();
    host.register_function("scene_fog", move |start: f32, end: f32| {
        q.lock().unwrap().commands.push(Command::Fog(start, end))
    })?;
    let q = queue.clone();
    host.register_function("scene_ambient", move |brightness: f32| {
        q.lock()
            .unwrap()
            .commands
            .push(Command::Ambient(brightness))
    })?;
    let q = queue.clone();
    host.register_function("scene_field_of_view", move |degrees: f32| {
        q.lock()
            .unwrap()
            .commands
            .push(Command::FieldOfView(degrees))
    })?;
    let q = queue.clone();
    host.register_function("scene_palette", move || q.lock().unwrap().palette)?;
    host.add_binding_source(include_str!("../Scene.cs"));
    Ok((host, queue))
}
