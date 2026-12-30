//! Explicit opt-in mappings from script column names to native Bevy IDs.
use crate::{
    DynamicPlugin,
    manifest::{Manifest, Mode, Schema, Spawn},
};
use bevy_ecs::{
    component::{ComponentId, Mutable, StorageType},
    prelude::*,
    world::EntityWorldMut,
};
use bevy_transform::components::Transform as BevyTransform;
use rust_cs::{CSharp, CSharpPod, Error};
use std::{alloc::Layout, any::TypeId, collections::BTreeMap, path::Path, sync::Arc};

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Transform {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

// One reusable, typed buffer per projected query term. The vtable dispatch
// happens per column and the compiler sees the concrete types inside the loop.
pub(crate) trait Projection: Send + Sync {
    /// SAFETY: src is a live contiguous column of count registered native values.
    /// The returned POD buffer is valid until the next borrow of this projection.
    unsafe fn stage(&mut self, src: *const u8, count: usize) -> *mut u8;

    /// SAFETY: dst is the same exclusively borrowed column as the last stage.
    /// Managed access to the POD buffer has ended and the binding is writable.
    unsafe fn commit(&self, dst: *mut u8);
}

struct Buffer<C, P> {
    values: Vec<P>,
    read: fn(&C) -> P,
    write: Option<fn(&mut C, P)>,
}

impl<C: Component, P: CSharpPod + Send + Sync> Projection for Buffer<C, P> {
    unsafe fn stage(&mut self, src: *const u8, count: usize) -> *mut u8 {
        // SAFETY: registration couples C's component ID to this buffer factory.
        let source = unsafe { std::slice::from_raw_parts(src.cast::<C>(), count) };
        self.values.clear();
        self.values.extend(source.iter().map(self.read));
        self.values.as_mut_ptr().cast()
    }

    unsafe fn commit(&self, dst: *mut u8) {
        let write = self.write.expect("validated writable projection");
        // SAFETY: same contiguous column, exclusively borrowed through dispatch.
        let native = unsafe { std::slice::from_raw_parts_mut(dst.cast::<C>(), self.values.len()) };
        for (value, view) in native.iter_mut().zip(&self.values) {
            write(value, *view);
        }
    }
}

type Insert = dyn Fn(&mut EntityWorldMut<'_>, &[u8]) + Send + Sync;

#[derive(Clone)]
pub(crate) struct Adapter {
    buffer: Arc<dyn Fn() -> Box<dyn Projection> + Send + Sync>,
    pub writable: bool,
    pub insert: Option<Arc<Insert>>,
}

impl Adapter {
    fn new<C: Component, P: CSharpPod + Send + Sync>(
        read: fn(&C) -> P,
        write: Option<fn(&mut C, P)>,
    ) -> Self {
        Self {
            buffer: Arc::new(move || {
                Box::new(Buffer {
                    values: Vec::new(),
                    read,
                    write,
                })
            }),
            writable: write.is_some(),
            insert: None,
        }
    }

    pub fn buffer(&self) -> Box<dyn Projection> {
        (self.buffer)()
    }
}

pub(crate) struct Native {
    descriptor: String,
    layout: Layout,
    source: TypeId,
    pub register: fn(&mut World) -> ComponentId,
    pub adapter: Option<Adapter>,
}

/// Configure the native types that a particular dynamic script may query.
pub struct DynamicBuilder {
    pub(crate) host: CSharp,
    pub(crate) native: BTreeMap<String, Native>,
    pub(crate) resources: BTreeMap<String, Native>,
}

impl DynamicPlugin {
    /// Begin a dynamic plugin with optional native bindings. No script runs yet.
    pub fn builder(mut host: CSharp) -> DynamicBuilder {
        host.enable_ecs();
        DynamicBuilder {
            host,
            native: BTreeMap::new(),
            resources: BTreeMap::new(),
        }
    }
}

impl DynamicBuilder {
    /// Bind a mutable, dense, padding-free component to its real table column.
    pub fn register_native<T: Component<Mutability = Mutable> + CSharpPod>(
        &mut self,
    ) -> Result<(), Error> {
        self.bind::<T, T>(None)
    }

    /// Project an existing table component C into a generated numeric view P.
    /// The setter runs for every writable row, including on a script exception.
    /// Structural commands require a binding with a constructor.
    pub fn register_component_adapter<C, P>(
        &mut self,
        read: fn(&C) -> P,
        write: fn(&mut C, P),
    ) -> Result<(), Error>
    where
        C: Component<Mutability = Mutable>,
        P: CSharpPod + Send + Sync,
    {
        self.bind::<C, P>(Some(Adapter::new(read, Some(write))))
    }

    /// Bind a query-only projection. Write terms and structural edits are rejected.
    pub fn register_readonly_component_adapter<C, P>(
        &mut self,
        read: fn(&C) -> P,
    ) -> Result<(), Error>
    where
        C: Component,
        P: CSharpPod + Send + Sync,
    {
        self.bind::<C, P>(Some(Adapter::new(read, None)))
    }

    /// Also allow Spawn, Insert and Remove. Insert patches an existing C
    /// through the setter and calls create only when the component is absent.
    pub fn register_component_adapter_with_constructor<C, P>(
        &mut self,
        read: fn(&C) -> P,
        write: fn(&mut C, P),
        create: fn(P) -> C,
    ) -> Result<(), Error>
    where
        C: Component<Mutability = Mutable>,
        P: CSharpPod + Send + Sync,
    {
        let mut adapter = Adapter::new(read, Some(write));
        adapter.insert = Some(Arc::new(move |entity, bytes| {
            assert_eq!(bytes.len(), size_of::<P>());
            // SAFETY: P admits every bit pattern, with the validated byte length.
            let view = unsafe { bytes.as_ptr().cast::<P>().read_unaligned() };
            if let Some(mut value) = entity.get_mut::<C>() {
                write(&mut value, view);
            } else {
                entity.insert(create(view));
            }
        }));
        self.bind::<C, P>(Some(adapter))
    }

    /// Expose local translation, preserving rotation and scale on updates.
    pub fn register_transform(&mut self) -> Result<(), Error> {
        self.register_component_adapter_with_constructor::<BevyTransform, Transform>(
            |value| {
                let [x, y, z] = value.translation.to_array();
                Transform { x, y, z }
            },
            |value, view| value.translation = [view.x, view.y, view.z].into(),
            |view| BevyTransform::from_xyz(view.x, view.y, view.z),
        )
    }

    /// Share an existing Rust-owned, flat numeric resource in place.
    pub fn register_resource<R: Resource<Mutability = Mutable> + CSharpPod>(
        &mut self,
    ) -> Result<(), Error> {
        self.bind_native::<R, R>(None, true)
    }

    /// Expose a projected resource. The getter and setter run once per system
    /// invocation, even if a matching query spans several tables.
    pub fn register_resource_adapter<R, P>(
        &mut self,
        read: fn(&R) -> P,
        write: fn(&mut R, P),
    ) -> Result<(), Error>
    where
        R: Resource<Mutability = Mutable>,
        P: CSharpPod + Send + Sync,
    {
        self.bind_native::<R, P>(Some(Adapter::new(read, Some(write))), true)
    }

    /// Expose a read-only resource view. ResMut access fails during preflight.
    pub fn register_readonly_resource_adapter<R, P>(
        &mut self,
        read: fn(&R) -> P,
    ) -> Result<(), Error>
    where
        R: Resource,
        P: CSharpPod + Send + Sync,
    {
        self.bind_native::<R, P>(Some(Adapter::new(read, None)), true)
    }

    fn bind<C: Component, P: CSharpPod>(&mut self, adapter: Option<Adapter>) -> Result<(), Error> {
        self.bind_native::<C, P>(adapter, false)
    }

    fn bind_native<C: Component, P: CSharpPod>(
        &mut self,
        adapter: Option<Adapter>,
        resource: bool,
    ) -> Result<(), Error> {
        if !resource && C::STORAGE_TYPE != StorageType::Table {
            return Err(Error::new("native ECS components require table storage"));
        }
        let kind = if resource { "resource" } else { "component" };
        if self.native.contains_key(P::NAME) || self.resources.contains_key(P::NAME) {
            return Err(Error::new(format!("duplicate native {kind} {}", P::NAME)));
        }
        // Bevy resources are components too. Never bind the same Rust type as
        // both a table column and a resource, even under distinct view names.
        let source = TypeId::of::<C>();
        if let Some((name, _)) = self
            .native
            .iter()
            .chain(&self.resources)
            .find(|(_, item)| item.source == source)
        {
            return Err(Error::new(format!(
                "native binding {} aliases {name}",
                P::NAME
            )));
        }
        let (descriptor, bindings) = if resource {
            (self.host.register_ecs_resource::<P>()?, &mut self.resources)
        } else {
            (self.host.register_ecs_pod::<P>()?, &mut self.native)
        };
        bindings.insert(
            P::NAME.to_owned(),
            Native {
                descriptor,
                layout: Layout::new::<P>(),
                source,
                register: World::register_component::<C>,
                adapter,
            },
        );
        Ok(())
    }

    pub(crate) fn validate(&self, manifest: &Manifest) -> Result<(), Error> {
        validate_schemas(&manifest.components, &self.native, "component")?;
        validate_schemas(&manifest.resources, &self.resources, "resource")?;
        for system in &manifest.systems {
            for access in &system.resources {
                if access.mutable
                    && self
                        .resources
                        .get(&access.name)
                        .and_then(|n| n.adapter.as_ref())
                        .is_some_and(|a| !a.writable)
                {
                    return Err(Error::new(format!(
                        "{} writes read-only resource {}",
                        system.name, access.name
                    )));
                }
            }
            for term in &system.columns {
                if matches!(term.mode, Mode::Write | Mode::OptionalWrite)
                    && self
                        .native
                        .get(&term.name)
                        .and_then(|n| n.adapter.as_ref())
                        .is_some_and(|a| !a.writable)
                {
                    return Err(Error::new(format!(
                        "{} writes read-only component {}",
                        system.name, term.name
                    )));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn validate_startup(&self, spawns: &[Spawn]) -> Result<(), Error> {
        for (name, _) in spawns.iter().flatten() {
            if let Some(adapter) = self.native.get(name).and_then(|n| n.adapter.as_ref())
                && adapter.insert.is_none()
            {
                return Err(Error::new(format!(
                    "component {name} requires a constructor for Spawn"
                )));
            }
        }
        Ok(())
    }

    /// Write editor bindings for this same set of native types.
    pub fn generate_project(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        self.host.generate_project(path)
    }
}

fn validate_schemas(
    schemas: &BTreeMap<String, Schema>,
    native: &BTreeMap<String, Native>,
    kind: &str,
) -> Result<(), Error> {
    for (name, schema) in schemas {
        match (schema.native, native.get(name)) {
            (false, None) => (),
            (true, Some(binding))
                if binding.descriptor == schema.descriptor && binding.layout == schema.layout => {}
            _ => {
                return Err(Error::new(format!(
                    "unregistered or mismatched native {kind} {name}"
                )));
            }
        }
    }
    for name in native.keys() {
        if !schemas.contains_key(name) {
            return Err(Error::new(format!("missing native {kind} {name}")));
        }
    }
    Ok(())
}
