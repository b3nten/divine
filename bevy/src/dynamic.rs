//! Script-defined Bevy table columns. Only fully initialized, padding-free
//! numeric records are admitted; the manifest parser enforces this on Rust's side.
use crate::{
    CSharpUpdate, ScriptDelta, ScriptReport, install_resources,
    manifest::{Manifest, Schema, Spawn},
};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::{
    component::{ComponentCloneBehavior, ComponentDescriptor, ComponentId, StorageType},
    prelude::*,
    ptr::OwningPtr,
    query::QueryBuilder,
    world::WorldId,
};
use rust_cs::{CSharp, DynamicBatch, Error};
use std::{
    collections::BTreeMap, mem::MaybeUninit, path::Path, ptr::NonNull, sync::Mutex, time::Duration,
};

/// The IDs and schemas of the script components registered in this world.
#[derive(Resource)]
pub struct ScriptComponents {
    world: WorldId,
    columns: BTreeMap<String, (ComponentId, Schema)>,
}

impl ScriptComponents {
    fn register(world: &mut World, schemas: BTreeMap<String, Schema>) -> Self {
        let mut columns = BTreeMap::new();
        for (name, schema) in schemas {
            // SAFETY: these are opaque numeric records with no padding, references,
            // destructors, hooks or relationships. All bit patterns are valid and
            // Send + Sync. Access uses only this world's ID and this exact layout.
            let descriptor = unsafe {
                ComponentDescriptor::new_with_layout(
                    format!("RustCS.{name}"),
                    StorageType::Table,
                    schema.layout,
                    None,
                    true,
                    false,
                    ComponentCloneBehavior::Ignore,
                    None,
                )
            };
            let id = world.register_component_with_descriptor(descriptor);
            columns.insert(name, (id, schema));
        }
        Self {
            world: world.id(),
            columns,
        }
    }

    /// Look up a Bevy component ID by its simple C# name.
    pub fn id(&self, name: &str) -> Option<ComponentId> {
        self.columns.get(name).map(|(id, _)| *id)
    }

    /// Inspect an individual `float` field without a Rust copy of its type.
    pub fn read_f32(
        &self,
        world: &World,
        entity: Entity,
        name: &str,
        field: &str,
    ) -> Result<f32, Error> {
        if self.world != world.id() {
            return Err(Error::new("component registry belongs to another world"));
        }
        let (id, schema) = self
            .columns
            .get(name)
            .ok_or_else(|| Error::new(format!("unknown component {name}")))?;
        let member = schema
            .fields
            .get(field)
            .filter(|f| f.tag == b'f')
            .ok_or_else(|| Error::new(format!("{name}.{field} is not a registered float field")))?;
        let data = world
            .get_by_id(entity, *id)
            .ok_or_else(|| Error::new(format!("entity lacks {name}")))?;
        // SAFETY: ID and layout originate from the same world, and the parser
        // checked the field's type, alignment and extent inside this component.
        Ok(unsafe { data.as_ptr().add(member.offset).cast::<f32>().read() })
    }

    fn spawn(&self, world: &mut World, spawn: Spawn) {
        let mut entity = world.spawn_empty();
        for (name, bytes) in spawn {
            let (id, schema) = &self.columns[&name];
            // A Vec<u8> is not guaranteed to be sufficiently aligned. Provide
            // storage aligned for the widest supported field (64 bits).
            let mut storage = vec![MaybeUninit::<u64>::uninit(); bytes.len().div_ceil(8)];
            // Keep provenance for the entire buffer, not only its first word.
            let ptr = NonNull::new(storage.as_mut_ptr()).unwrap().cast::<u8>();
            assert_eq!(bytes.len(), schema.layout.size());
            assert!(schema.layout.align() <= align_of::<u64>());
            // SAFETY: the spawn decoder checked every byte length and ID name.
            // Bevy moves the initialized record into its own column. The staging
            // allocation lives through insertion and has no values to drop.
            unsafe {
                ptr.as_ptr()
                    .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
                entity.insert_by_id(*id, OwningPtr::new(ptr));
            }
        }
    }
}

struct Loaded {
    script: rust_cs::Plugin,
    manifest: Manifest,
    batches: Vec<DynamicBatch>,
    spawns: Vec<Spawn>,
    watch: bool,
}

/// Discovers `[Component]` and `[System]` declarations. Install once per App.
/// No Rust component declarations or C# project files are required.
pub struct DynamicPlugin(Mutex<Option<Loaded>>);

impl DynamicPlugin {
    /// Compile, validate and collect startup requests before modifying any world.
    ///
    /// # Safety
    /// Trust every script and future edit to respect synchronous span borrows:
    /// no escaping references, writes to read-only columns, out-of-bounds access,
    /// or competing aliases (including via host callbacks).
    pub unsafe fn load(mut host: CSharp, path: impl AsRef<Path>) -> Result<Self, Error> {
        host.enable_ecs();
        let mut script = host.load(path)?;
        let manifest = Manifest::parse(
            script
                .ecs_manifest()
                .ok_or_else(|| Error::new("missing ECS manifest"))?,
        )?;
        let mut batches = Vec::new();
        for system in &manifest.systems {
            batches.push(script.dynamic_batch(
                &system.name,
                &manifest.components[&system.write].descriptor,
                &manifest.components[&system.read].descriptor,
            )?);
        }
        let spawns = manifest.spawns(&script.ecs_startup()?)?;
        Ok(Self(Mutex::new(Some(Loaded {
            script,
            manifest,
            batches,
            spawns,
            watch: false,
        }))))
    }

    /// Reload code only; a different component layout or update signature
    /// requires a new world. Startup commands are never replayed on reload.
    pub fn watch(mut self, interval: Duration, debounce: Duration) -> Self {
        let loaded = self.0.get_mut().unwrap().as_mut().unwrap();
        loaded.script.set_reload_timing(interval, debounce);
        loaded.watch = true;
        self
    }
}

impl Plugin for DynamicPlugin {
    fn build(&self, app: &mut App) {
        let Loaded {
            mut script,
            manifest,
            batches,
            spawns,
            watch,
        } = self
            .0
            .lock()
            .unwrap()
            .take()
            .expect("script already installed");
        install_resources(app);
        let world = app.world_mut();
        let components = ScriptComponents::register(world, manifest.components);
        for spawn in spawns {
            components.spawn(world, spawn);
        }
        let mut systems = Vec::new();
        for (system, batch) in manifest.systems.into_iter().zip(batches) {
            let write = components.columns[&system.write].0;
            let read = components.columns[&system.read].0;
            let query = QueryBuilder::<Entity>::new(world)
                .mut_id(write)
                .ref_id(read)
                .build();
            systems.push(DynamicSystem {
                name: system.name,
                query,
                batch,
                write,
                read,
            });
        }
        world.insert_resource(components);
        let mut first = true;
        // One exclusive system for now: runtime IDs cannot be represented by
        // the typed adapter's static Query parameter. Run methods in manifest order.
        let run = move |world: &mut World| {
            let dt = world.resource::<ScriptDelta>().0;
            let mut report = world.resource_mut::<ScriptReport>();
            if first {
                report.logs.extend_from_slice(script.logs());
                first = false;
            }
            if watch {
                match script.poll_reload() {
                    Ok(true) => {
                        report.reloaded = true;
                        report.logs.extend_from_slice(script.logs());
                    }
                    Ok(false) => {}
                    Err(error) => report.errors.push(format!("ECS reload: {error}")),
                }
            }
            let mut frame = ScriptReport::default();
            for system in &mut systems {
                if let Err(err) = system.run(world, &mut script, dt, &mut frame) {
                    frame.errors.push(format!("{}: {err}", system.name));
                    break;
                }
            }
            let mut report = world.resource_mut::<ScriptReport>();
            report.batches += frame.batches;
            report.rows += frame.rows;
            report.logs.extend(frame.logs);
            report.errors.extend(frame.errors);
        };
        app.add_systems(Update, run.in_set(CSharpUpdate));
    }
}

struct DynamicSystem {
    name: String,
    query: QueryState<Entity>,
    batch: DynamicBatch,
    write: ComponentId,
    read: ComponentId,
}

impl DynamicSystem {
    fn run(
        &mut self,
        world: &mut World,
        script: &mut rust_cs::Plugin,
        dt: f32,
        report: &mut ScriptReport,
    ) -> Result<(), Error> {
        let tick = world.change_tick();
        // QueryState enforces world identity, updates for new archetypes, applies
        // default filters, and rejects a non-dense query before exposing tables.
        let rows = self
            .query
            .contiguous_iter(world)
            .map_err(|e| Error::new(e.to_string()))?;
        for entities in rows {
            let Some(&first) = entities.first() else {
                continue;
            };
            let location = world.entities().get_spawned(first).unwrap();
            let table = &world.storages().tables[location.table_id];
            // Fail closed if a future Bevy iterator returns only a subrange.
            if location.table_row.index() != 0 || table.entities().len() != entities.len() {
                return Err(Error::new("expected a complete dense Bevy table"));
            }
            // SAFETY: exclusive &mut World and distinct, registered table IDs.
            // The only outstanding query borrow is of entity IDs. Bevy columns
            // store contiguous, equally many initialized records, with stride
            // exactly the validated Layout size. No structural changes, aliases
            // or retained pointers are allowed during the synchronous call.
            unsafe {
                let writable = table
                    .get_component(self.write, location.table_row)
                    .unwrap()
                    .assert_unique();
                let readable = table.get_component(self.read, location.table_row).unwrap();
                // Like ContiguousMut, mark the entire writable column before
                // calling foreign code. These descriptors disable summary ticks.
                for changed in table.get_changed_ticks_slice_for(self.write).unwrap() {
                    *changed.get() = tick;
                }
                if let Some(Some(locations)) =
                    table.get_changed_by_slice_for(self.write).into_option()
                {
                    for caller in locations {
                        *caller.get() = std::panic::Location::caller();
                    }
                }
                report.rows += entities.len();
                report.batches += 1;
                script.call_dynamic_batch(
                    &self.batch,
                    writable.as_ptr(),
                    readable.as_ptr(),
                    entities.len(),
                    dt,
                )?;
            }
            report.logs.extend_from_slice(script.logs());
        }
        Ok(())
    }
}
