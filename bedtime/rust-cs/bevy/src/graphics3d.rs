//! 3D bindings. Register these instead of the translation-only 2D bindings.
use crate::{DynamicBuilder, ScriptAssets};
mod animation;
mod lights;
mod models;
use bevy::prelude::{
    AssetServer, Camera3d as NativeCamera3d, Image, Projection, Quat, Transform as NativeTransform,
    Vec3, Vec4,
};
use bevy::prelude::{Mesh, StandardMaterial, WorldAsset};
use rust_cs::{CSharpPod, Error, PodBool};

/// The registries used by a 3D script, shared with native code.
pub struct Graphics3dAssets {
    pub images: ScriptAssets<Image>,
    pub models: ScriptAssets<WorldAsset>,
    pub meshes: ScriptAssets<Mesh>,
    pub materials: ScriptAssets<StandardMaterial>,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Transform {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation_x: f32,
    pub rotation_y: f32,
    pub rotation_z: f32,
    pub rotation_w: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub scale_z: f32,
}

impl Transform {
    fn read(t: &NativeTransform) -> Self {
        Self {
            x: t.translation.x,
            y: t.translation.y,
            z: t.translation.z,
            rotation_x: t.rotation.x,
            rotation_y: t.rotation.y,
            rotation_z: t.rotation.z,
            rotation_w: t.rotation.w,
            scale_x: t.scale.x,
            scale_y: t.scale.y,
            scale_z: t.scale.z,
        }
    }

    fn native(self) -> NativeTransform {
        let rotation = Quat::from_xyzw(
            self.rotation_x,
            self.rotation_y,
            self.rotation_z,
            self.rotation_w,
        );
        let mut scale = Vec3::new(self.scale_x, self.scale_y, self.scale_z);
        // default(Transform) bypasses C# constructors. A zero quaternion
        // distinguishes that case from an intentional scale of zero.
        if rotation.length_squared() == 0. && scale == Vec3::ZERO {
            scale = Vec3::ONE;
        }
        let rotation = if rotation.is_normalized() {
            rotation
        } else if rotation.length_squared().is_normal() {
            rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        NativeTransform {
            translation: Vec3::new(self.x, self.y, self.z),
            rotation,
            scale,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Camera3d {
    pub present: PodBool,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Perspective {
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

impl Perspective {
    fn read(projection: &Projection) -> Self {
        match projection {
            Projection::Perspective(p) => Self {
                fov: p.fov,
                near: p.near,
                far: p.far,
            },
            _ => Self {
                fov: 0.,
                near: 0.,
                far: 0.,
            },
        }
    }

    fn apply(self, projection: &mut Projection) {
        let Projection::Perspective(p) = projection else {
            return;
        };
        if self.fov > 0. && self.fov < std::f32::consts::PI {
            p.fov = self.fov;
        }
        let near = if self.near > 0. { self.near } else { p.near };
        let far = if self.far > 0. { self.far } else { p.far };
        if near < far && far.is_finite() {
            if p.near_clip_plane == Vec4::new(0., 0., -1., -p.near) {
                p.near_clip_plane.w = -near;
            }
            p.near = near;
            p.far = far;
        }
    }
}

impl DynamicBuilder {
    /// Include the 2D bindings with full local transforms, 3D cameras and perspective.
    /// Call once in place of register_graphics or register_transform.
    pub fn register_graphics3d(&mut self, server: &AssetServer) -> Result<Graphics3dAssets, Error> {
        self.register_component_adapter_with_constructor::<NativeTransform, Transform>(
            Transform::read,
            |native, view| *native = view.native(),
            Transform::native,
        )?;
        let images = self.register_graphics_common(server)?;
        self.register_marker::<NativeCamera3d, Camera3d>(|_| Camera3d {
            present: true.into(),
        })?;
        self.register_component_adapter_with_constructor::<Projection, Perspective>(
            Perspective::read,
            |projection, view| view.apply(projection),
            |view| {
                let mut projection = Projection::default();
                view.apply(&mut projection);
                projection
            },
        )?;
        self.host.add_binding_source(include_str!("Graphics3d.cs"));
        animation::register(self)?;
        lights::register(self)?;
        models::register(self, server, images)
    }
}
