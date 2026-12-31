use bevy::prelude::*;
use rust_cs::{CSharp, CSharpType, Error};
use std::sync::{Arc, Mutex};

#[derive(CSharpType)]
struct SceneVector {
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

pub(super) enum Object {
    Model(String),
    Box(Vec3, Vec3),
}

pub(super) enum Command {
    Move(u32, Transform),
    Camera(Vec3, Vec3),
    Sun(Vec3, f32),
}

#[derive(Default)]
pub(super) struct Requests {
    pub objects: Vec<Object>,
    pub commands: Vec<Command>,
}

pub(super) type Queue = Arc<Mutex<Requests>>;

impl Requests {
    fn add(&mut self, object: Object) -> u32 {
        self.objects.push(object);
        self.objects.len() as u32
    }

    // Validate the entire frame before applying any part of it.
    pub fn validate(&self, count: usize) -> Result<(), String> {
        for cmd in &self.commands {
            match cmd {
                Command::Move(id, pose)
                    if *id == 0
                        || *id as usize > count
                        || !pose.translation.is_finite()
                        || !pose.rotation.is_normalized()
                        || !pose.scale.is_finite()
                        || pose.scale.x <= 0. =>
                {
                    return Err("Invalid scene object or transform".into());
                }
                Command::Camera(eye, target)
                    if !eye.is_finite()
                        || !target.is_finite()
                        || (*eye - *target).try_normalize().is_none() =>
                {
                    return Err("Invalid camera position or target".into());
                }
                Command::Sun(from, lux)
                    if from.try_normalize().is_none() || !lux.is_finite() || *lux < 0. =>
                {
                    return Err("Invalid sun direction or intensity".into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// The runtime never borrows the World. Only owned requests cross the callback.
pub(super) fn bindings() -> Result<(CSharp, Queue), Error> {
    let mut host = CSharp::new();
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
    host.add_binding_source(include_str!("../Scene.cs"));
    Ok((host, queue))
}
