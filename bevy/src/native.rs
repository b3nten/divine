//! Explicit opt-in mappings from script column names to native Bevy IDs.
use crate::{DynamicPlugin, manifest::Manifest};
use bevy_ecs::{
    component::{ComponentId, Mutable, StorageType},
    prelude::*,
};
use bevy_transform::components::Transform as BevyTransform;
use rust_cs::{CSharp, CSharpPod, Error};
use std::{alloc::Layout, collections::BTreeMap, path::Path};

/// Translation only. Never cast Bevy's Transform or its math types to this type.
#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
pub(crate) struct Transform {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl From<&BevyTransform> for Transform {
    fn from(value: &BevyTransform) -> Self {
        let [x, y, z] = value.translation.to_array();
        Self { x, y, z }
    }
}

impl Transform {
    pub(crate) fn apply(self, value: &mut BevyTransform) {
        value.translation = [self.x, self.y, self.z].into();
    }
}

pub(crate) struct Native {
    descriptor: String,
    layout: Layout,
    pub register: fn(&mut World) -> ComponentId,
    pub transform: bool,
}

/// Configure the native types that a particular dynamic script may query.
pub struct DynamicBuilder {
    pub(crate) host: CSharp,
    pub(crate) native: BTreeMap<String, Native>,
}

impl DynamicPlugin {
    /// Begin a dynamic plugin with optional native bindings. No script runs yet.
    pub fn builder(mut host: CSharp) -> DynamicBuilder {
        host.enable_ecs();
        DynamicBuilder {
            host,
            native: BTreeMap::new(),
        }
    }
}

impl DynamicBuilder {
    /// Bind a mutable, dense, padding-free component to its real table column.
    pub fn register_native<T: Component<Mutability = Mutable> + CSharpPod>(
        &mut self,
    ) -> Result<(), Error> {
        if T::STORAGE_TYPE != StorageType::Table {
            return Err(Error::new("native ECS components require table storage"));
        }
        self.bind::<T>(World::register_component::<T>, false)
    }

    /// Expose `RustCS.Transform` with X/Y/Z corresponding to local translation.
    /// Rotation and scale are retained on writes to existing transforms.
    pub fn register_transform(&mut self) -> Result<(), Error> {
        self.bind::<Transform>(World::register_component::<BevyTransform>, true)
    }

    fn bind<T: CSharpPod>(
        &mut self,
        register: fn(&mut World) -> ComponentId,
        transform: bool,
    ) -> Result<(), Error> {
        if self.native.contains_key(T::NAME) {
            return Err(Error::new(format!(
                "duplicate native component {}",
                T::NAME
            )));
        }
        let descriptor = self.host.register_ecs_pod::<T>()?;
        self.native.insert(
            T::NAME.to_owned(),
            Native {
                descriptor,
                layout: Layout::new::<T>(),
                register,
                transform,
            },
        );
        Ok(())
    }

    pub(crate) fn validate(&self, manifest: &Manifest) -> Result<(), Error> {
        for (name, schema) in &manifest.components {
            match (schema.native, self.native.get(name)) {
                (false, None) => (),
                (true, Some(binding))
                    if binding.descriptor == schema.descriptor
                        && binding.layout == schema.layout => {}
                _ => {
                    return Err(Error::new(format!(
                        "unregistered or mismatched native component {name}"
                    )));
                }
            }
        }
        for name in self.native.keys() {
            if !manifest.components.contains_key(name) {
                return Err(Error::new(format!("missing native component {name}")));
            }
        }
        Ok(())
    }

    /// Write editor bindings for this same set of native types.
    pub fn generate_project(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        self.host.generate_project(path)
    }
}
