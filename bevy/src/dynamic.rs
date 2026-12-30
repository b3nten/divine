//! Script-defined Bevy table columns. Only fully initialized, padding-free
//! numeric records are admitted; the manifest parser enforces this on Rust's side.
use crate::{
    CSharpUpdate, DynamicBuilder, ScriptDelta, ScriptReport,
    events::{EventDispatch, ScriptEvents},
    input::InputSampler,
    install_resources,
    manifest::{self, Command, Manifest, Mode, Phase, Schema, Spawn, Startup},
    messages::{MessageBindings, ScriptMessage, ScriptMessages},
    native::{Native, Transform},
};
use bevy_app::{App, FixedUpdate, Plugin, PostUpdate, PreUpdate, Update};
use bevy_ecs::{
    component::{ComponentCloneBehavior, ComponentDescriptor, ComponentId, StorageType},
    prelude::*,
    ptr::OwningPtr,
    query::QueryBuilder,
    resource::IsResource,
    world::{EntityWorldMut, WorldId, unsafe_world_cell::UnsafeWorldCell},
};
use bevy_time::{Fixed, Time};
use bevy_transform::components::Transform as BevyTransform;
use rust_cs::{CSharp, DynamicBatch, Error};
use std::{
    any::TypeId,
    collections::BTreeMap,
    mem::MaybeUninit,
    path::Path,
    ptr::NonNull,
    sync::{Arc, Mutex},
    time::Duration,
};

/// The IDs and schemas of the script components registered in this world.
#[derive(Resource, Clone)]
pub struct ScriptComponents {
    pub(crate) world: WorldId,
    pub(crate) schemas: BTreeMap<String, Schema>,
    ids: BTreeMap<String, ComponentId>,
    transform: Option<ComponentId>,
}

impl ScriptComponents {
    fn register(
        world: &mut World,
        schemas: BTreeMap<String, Schema>,
        native: BTreeMap<String, Native>,
    ) -> Self {
        let mut ids = BTreeMap::new();
        let mut transform = None;
        for (name, schema) in &schemas {
            if let Some(binding) = native.get(name) {
                let id = (binding.register)(world);
                if binding.transform {
                    transform = Some(id);
                }
                ids.insert(name.clone(), id);
                continue;
            }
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
            ids.insert(name.clone(), id);
        }
        Self {
            world: world.id(),
            ids,
            schemas,
            transform,
        }
    }

    /// Look up a Bevy component ID by its simple C# name.
    pub fn id(&self, name: &str) -> Option<ComponentId> {
        self.ids.get(name).copied()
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
        let schema = self
            .schemas
            .get(name)
            .ok_or_else(|| Error::new(format!("unknown component {name}")))?;
        let member = schema
            .fields
            .get(field)
            .filter(|f| f.tag == b'f')
            .ok_or_else(|| Error::new(format!("{name}.{field} is not a registered float field")))?;
        let id = self.ids[name];
        if Some(id) == self.transform {
            let value = world
                .get::<BevyTransform>(entity)
                .ok_or_else(|| Error::new("entity lacks Transform"))?;
            return Ok(value.translation.to_array()[member.offset / size_of::<f32>()]);
        }
        let data = world
            .get_by_id(entity, id)
            .ok_or_else(|| Error::new(format!("entity lacks {name}")))?;
        // SAFETY: ID and layout originate from the same world, and the parser
        // checked the field's type, alignment and extent inside this component.
        Ok(unsafe { data.as_ptr().add(member.offset).cast::<f32>().read() })
    }

    fn spawn(&self, world: &mut World, spawn: Spawn) {
        self.insert(&mut world.spawn_empty(), spawn);
    }

    fn insert(
        &self,
        entity: &mut EntityWorldMut<'_>,
        spawn: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) {
        for (name, bytes) in spawn {
            let id = self.ids[&name];
            let schema = &self.schemas[&name];
            if Some(id) == self.transform {
                // The wire value is the three-float projection, not the Bevy component.
                let [x, y, z] =
                    std::array::from_fn(|i| f32::from_ne_bytes(bytes.as_chunks::<4>().0[i]));
                if let Some(mut value) = entity.get_mut::<BevyTransform>() {
                    Transform { x, y, z }.apply(&mut value);
                } else {
                    entity.insert(BevyTransform::from_xyz(x, y, z));
                }
                continue;
            }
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
                entity.insert_by_id(id, OwningPtr::new(ptr));
            }
        }
    }
    pub(crate) fn apply(&self, world: &mut World, command: Command) -> Result<(), Error> {
        match command {
            Command::Trigger(..) => unreachable!("handled in event dispatch"),
            Command::WriteMessage(..) | Command::ReadMessages(_) => {
                unreachable!("handled after each system")
            }
            Command::Spawn(spawn) => self.spawn(world, spawn),
            Command::Despawn(bits) => target(world, bits)?.despawn(),
            Command::Insert(bits, values) => self.insert(&mut target(world, bits)?, values),
            Command::Remove(bits, name) => {
                target(world, bits)?.remove_by_id(self.ids[&name]);
            }
        }
        Ok(())
    }
}

fn target(world: &mut World, bits: u64) -> Result<EntityWorldMut<'_>, Error> {
    let id = Entity::try_from_bits(bits).ok_or_else(|| Error::new("invalid entity handle"))?;
    world
        .get_entity_mut(id)
        .map_err(|_| Error::new(format!("stale entity handle {id:?}")))
}

/// Metadata for script-defined resources. Values live in the Bevy world.
#[derive(Resource, Clone)]
pub struct ScriptResources(ScriptComponents);

impl ScriptResources {
    fn install(world: &mut World, schemas: BTreeMap<String, Schema>, values: Spawn) -> Self {
        let registry = ScriptComponents::register(world, schemas, BTreeMap::new());
        for (name, bytes) in values {
            let id = registry.ids[&name];
            let mut entity = world.spawn_empty();
            registry.insert(&mut entity, [(name, bytes)]);
            // Dynamic descriptors have no derive-generated required components.
            // Bevy's marker hooks add this singleton to the world resource index.
            entity.insert(IsResource::new(id));
        }
        Self(registry)
    }

    /// Look up a world-local resource ID for Bevy's untyped resource APIs.
    pub fn id(&self, name: &str) -> Option<ComponentId> {
        self.0.id(name)
    }

    fn field<T: 'static>(
        &self,
        world: &World,
        name: &str,
        field: &str,
    ) -> Result<(ComponentId, usize), Error> {
        if self.0.world != world.id() {
            return Err(Error::new("resource registry belongs to another world"));
        }
        let id = self
            .id(name)
            .ok_or_else(|| Error::new(format!("unknown resource {name}")))?;
        let types = [
            (b'i', TypeId::of::<i32>()),
            (b'u', TypeId::of::<u32>()),
            (b'l', TypeId::of::<i64>()),
            (b'L', TypeId::of::<u64>()),
            (b'f', TypeId::of::<f32>()),
            (b'd', TypeId::of::<f64>()),
        ];
        let member = self.0.schemas[name]
            .fields
            .get(field)
            .filter(|f| types.contains(&(f.tag, TypeId::of::<T>())))
            .ok_or_else(|| {
                Error::new(format!(
                    "no {} resource field {name}.{field}",
                    std::any::type_name::<T>()
                ))
            })?;
        Ok((id, member.offset))
    }

    /// Read a numeric field using its exact Rust type (e.g. i32 for C# int).
    pub fn read<T: Copy + 'static>(
        &self,
        world: &World,
        name: &str,
        field: &str,
    ) -> Result<T, Error> {
        let (id, offset) = self.field::<T>(world, name, field)?;
        let data = world
            .get_resource_by_id(id)
            .ok_or_else(|| Error::new(format!("missing resource {name}")))?;
        // SAFETY: field checked world identity and exact primitive type. The
        // schema parser checked alignment and bounds before registration.
        Ok(unsafe { data.as_ptr().add(offset).cast::<T>().read() })
    }

    /// Write a numeric field and mark the resource changed. Clone the registry
    /// before borrowing the world mutably.
    pub fn write<T: Copy + 'static>(
        &self,
        world: &mut World,
        name: &str,
        field: &str,
        value: T,
    ) -> Result<(), Error> {
        let (id, offset) = self.field::<T>(world, name, field)?;
        let data = world
            .get_resource_mut_by_id(id)
            .ok_or_else(|| Error::new(format!("missing resource {name}")))?;
        // SAFETY: same checks as read, with exclusive access via MutUntyped.
        unsafe {
            data.into_inner()
                .as_ptr()
                .add(offset)
                .cast::<T>()
                .write(value)
        };
        Ok(())
    }
}

struct Loaded {
    native: BTreeMap<String, Native>,
    script: rust_cs::Plugin,
    manifest: Manifest,
    batches: Vec<DynamicBatch>,
    startup: Startup,
    watch: bool,
}

/// Discovers `[Component]`, `[Resource]` and `[System]` declarations. Install once per App.
/// No Rust component declarations or C# project files are required.
pub struct DynamicPlugin(Mutex<Option<Loaded>>);

impl DynamicPlugin {
    /// Compile, validate and collect startup requests before modifying any world.
    ///
    /// # Safety
    /// Trust every script and future edit to respect synchronous span borrows:
    /// no escaping references, writes to read-only columns or resources, out-of-bounds access,
    /// or competing aliases (including via host callbacks).
    pub unsafe fn load(host: CSharp, path: impl AsRef<Path>) -> Result<Self, Error> {
        // SAFETY: same script contract as the builder.
        unsafe { Self::builder(host).load(path) }
    }
}

impl DynamicBuilder {
    /// Validate native bindings and collect startup values before modifying any world.
    ///
    /// # Safety
    /// All scripts, including future hot reloads, must honor the span borrow
    /// contract documented on [`DynamicPlugin::load`].
    pub unsafe fn load(self, path: impl AsRef<Path>) -> Result<DynamicPlugin, Error> {
        let mut script = self.host.load(path)?;
        let manifest = Manifest::parse(
            script
                .ecs_manifest()
                .ok_or_else(|| Error::new("missing ECS manifest"))?,
        )?;
        self.validate(&manifest)?;
        let mut batches = Vec::new();
        for system in &manifest.systems {
            let (write, read) = system.descriptors(&manifest.components);
            let resources: Vec<_> = system
                .resources
                .iter()
                .map(|r| (r.mutable, manifest.resources[&r.name].descriptor.as_str()))
                .collect();
            batches.push(script.dynamic_batch_with_resources(
                &system.name,
                &write,
                &read,
                &resources,
            )?);
        }
        let startup = manifest.startup(&script.ecs_startup()?)?;
        Ok(DynamicPlugin(Mutex::new(Some(Loaded {
            native: self.native,
            script,
            manifest,
            batches,
            startup,
            watch: false,
        }))))
    }
}

impl DynamicPlugin {
    /// Reload code only; a changed component, resource or system signature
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
            native,
            script,
            manifest,
            batches,
            startup,
            watch,
        } = self
            .0
            .lock()
            .unwrap()
            .take()
            .expect("script already installed");
        install_resources(app);
        let messages = ScriptMessages(Arc::new(manifest.messages));
        if !messages.0.is_empty() {
            app.add_message::<ScriptMessage>()
                .insert_resource(messages.clone());
        }
        let world = app.world_mut();
        let components = ScriptComponents::register(world, manifest.components, native);
        let resources = ScriptResources::install(world, manifest.resources, startup.resources);
        for spawn in startup.spawns {
            components.spawn(world, spawn);
        }
        let input = manifest
            .systems
            .iter()
            .any(|s| s.input)
            .then(|| InputSampler::new(world));
        let mut systems = Vec::new();
        for (system, batch) in manifest.systems.into_iter().zip(batches) {
            let columns = (!system.columns.is_empty()).then(|| {
                let mut builder = QueryBuilder::<Entity>::new(world);
                let mut terms = Vec::new();
                for term in system.columns {
                    let id = components.ids[&term.name];
                    assert!(
                        !terms.iter().any(|&(other, _)| other == id),
                        "aliased query binding"
                    );
                    match term.mode {
                        Mode::Write => builder.mut_id(id),
                        Mode::Read => builder.ref_id(id),
                        Mode::OptionalWrite => builder.optional(|b| {
                            b.mut_id(id);
                        }),
                        Mode::OptionalRead => builder.optional(|b| {
                            b.ref_id(id);
                        }),
                        Mode::With => builder.with_id(id),
                        Mode::Without => builder.without_id(id),
                    };
                    terms.push((id, term.mode));
                }
                TableQuery {
                    query: builder.build(),
                    terms,
                }
            });
            let bindings = system
                .resources
                .into_iter()
                .map(|access| {
                    let id = resources.0.ids[&access.name];
                    ResourceBinding {
                        id,
                        name: access.name,
                        mutable: access.mutable,
                    }
                })
                .collect();
            systems.push(DynamicSystem {
                phase: system.phase,
                messages: MessageBindings::new(system.messages, messages.clone()),
                name: system.name,
                columns,
                batch,
                bindings,
                transform: components.transform,
                projected: Vec::new(),
                entities: Vec::new(),
            });
        }
        world.insert_resource(resources);
        // Retain the original validated schema-to-ID mapping privately. User
        // resources may be removed or replaced, even from another world.
        world.insert_resource(components.clone());
        // Share one managed instance across the exclusive phase runners.
        let has = |phase| systems.iter().any(|s| s.phase == phase);
        let fixed = has(Phase::FixedUpdate);
        let update = has(Phase::Update);
        let post = has(Phase::PostUpdate);
        let dispatch = EventDispatch {
            components: Arc::new(components),
            events: ScriptEvents(Arc::new(manifest.events)),
        };
        let runtime = Arc::new(Mutex::new(Runtime {
            input,
            systems,
            script,
            watch,
            first: true,
            failed: false,
        }));
        if !dispatch.events.0.is_empty() {
            app.insert_resource(dispatch.events.clone());
            dispatch.register(app, manifest.observers, messages, runtime.clone());
        }
        let run = |phase: Phase| {
            let runtime = runtime.clone();
            let dispatch = dispatch.clone();
            move |world: &mut World| {
                // Release the instance lock and every table borrow before a
                // Bevy trigger can synchronously call back into this script.
                let pending = runtime
                    .lock()
                    .unwrap()
                    .run(world, &phase, &dispatch.components);
                dispatch.apply(world, pending, 0);
                world.flush();
            }
        };
        app.add_systems(
            PreUpdate,
            run(Phase::PreUpdate)
                .after(bevy_input::InputSystems)
                .in_set(CSharpUpdate),
        );
        if fixed {
            app.add_systems(FixedUpdate, run(Phase::FixedUpdate).in_set(CSharpUpdate));
        }
        if update {
            app.add_systems(Update, run(Phase::Update).in_set(CSharpUpdate));
        }
        if post {
            app.add_systems(PostUpdate, run(Phase::PostUpdate).in_set(CSharpUpdate));
        }
    }
}

pub(crate) struct Runtime {
    input: Option<InputSampler>,
    systems: Vec<DynamicSystem>,
    pub(crate) script: rust_cs::Plugin,
    watch: bool,
    first: bool,
    failed: bool,
}

impl Runtime {
    fn run(
        &mut self,
        world: &mut World,
        phase: &Phase,
        components: &ScriptComponents,
    ) -> Vec<Command> {
        let Self {
            input,
            script,
            systems,
            watch,
            first,
            failed,
        } = self;
        assert_eq!(
            world.id(),
            components.world,
            "script bound to a different world"
        );
        if *phase == Phase::PreUpdate {
            *failed = false;
            let mut report = world.resource_mut::<ScriptReport>();
            if *first {
                report.logs.extend_from_slice(script.logs());
                *first = false;
            }
            if *watch {
                match script.poll_reload() {
                    Ok(true) => {
                        report.reloaded = true;
                        report.logs.extend_from_slice(script.logs());
                    }
                    Ok(false) => {}
                    Err(error) => report.errors.push(format!("ECS reload: {error}")),
                }
            }
            // Capture after reload so the newly installed instance also gets
            // this frame's edges. All fixed ticks and table batches share it.
            if let Some(sampler) = input
                && let Err(err) = script.set_ecs_input(sampler.capture(world))
            {
                world
                    .resource_mut::<ScriptReport>()
                    .errors
                    .push(format!("ECS input: {err}"));
                *failed = true;
            }
        }
        if *failed {
            return Vec::new();
        }
        let dt = if *phase == Phase::FixedUpdate
            && let Some(clock) = world.get_resource::<Time<Fixed>>()
        {
            clock.timestep().as_secs_f32()
        } else {
            world.resource::<ScriptDelta>().0
        };
        let mut frame = ScriptReport::default();
        let mut pending = Vec::new();
        for system in systems.iter_mut().filter(|s| s.phase == *phase) {
            let mut commands = Vec::new();
            let result = system
                .messages
                .prepare(world, script, &system.name)
                .and_then(|()| system.run(world, script, dt, &mut frame, &mut commands, components))
                .and_then(|()| system.messages.finish(world, commands, &mut pending));
            if let Err(err) = result {
                frame.errors.push(format!("{}: {err}", system.name));
                pending.clear();
                *failed = true;
                break;
            }
        }
        let mut report = world.resource_mut::<ScriptReport>();
        report.batches += frame.batches;
        report.rows += frame.rows;
        report.logs.extend(frame.logs);
        report.errors.extend(frame.errors);
        pending
    }
}

struct TableQuery {
    query: QueryState<Entity>,
    terms: Vec<(ComponentId, Mode)>,
}

struct ResourceBinding {
    id: ComponentId,
    name: String,
    mutable: bool,
}

// SAFETY: only called under exclusive world access, once per dispatch group.
// IDs are unique, world-local, and disjoint from the query's component IDs.
// No resource access or structural change may overlap these borrows.
unsafe fn borrow_resources(
    world: UnsafeWorldCell<'_>,
    bindings: &[ResourceBinding],
) -> Result<Vec<*mut u8>, Error> {
    for binding in bindings {
        // Validate the full list before marking any resource changed.
        if unsafe { world.get_resource_by_id(binding.id) }.is_none() {
            return Err(Error::new(format!("missing resource {}", binding.name)));
        }
    }
    Ok(bindings
        .iter()
        .map(|binding| {
            if binding.mutable {
                // SAFETY: exclusive access to this ID. Mark changed even on throw.
                unsafe { world.get_resource_mut_by_id(binding.id) }
                    .unwrap()
                    .into_inner()
                    .as_ptr()
            } else {
                // SAFETY: only passed to a preflighted read-only Res<T>.
                unsafe { world.get_resource_by_id(binding.id) }
                    .unwrap()
                    .as_ptr()
                    .cast_mut()
            }
        })
        .collect())
}

struct DynamicSystem {
    messages: MessageBindings,
    phase: Phase,
    name: String,
    columns: Option<TableQuery>,
    batch: DynamicBatch,
    bindings: Vec<ResourceBinding>,
    transform: Option<ComponentId>,
    projected: Vec<Transform>,
    entities: Vec<u64>,
}

impl DynamicSystem {
    fn run(
        &mut self,
        world: &mut World,
        script: &mut rust_cs::Plugin,
        dt: f32,
        report: &mut ScriptReport,
        pending: &mut Vec<Command>,
        components: &ScriptComponents,
    ) -> Result<(), Error> {
        let tick = world.change_tick();
        let world = world.as_unsafe_world_cell();
        let Some(columns) = &mut self.columns else {
            // SAFETY: no entity borrows. Each checked resource is unique and
            // remains live through this synchronous schedule invocation.
            let result = unsafe {
                let resources = borrow_resources(world, &self.bindings)?;
                script.call_ecs_system(
                    &self.batch,
                    (std::ptr::null_mut(), std::ptr::null()),
                    &[],
                    &resources,
                    dt,
                )?
            };
            pending.extend(manifest::commands(&result, &components.schemas)?);
            report.logs.extend_from_slice(script.logs());
            return Ok(());
        };
        // SAFETY: this exclusive system owns all column access. QueryState
        // applies default filters, and only lends entity IDs to the iterator.
        let rows = unsafe { columns.query.query_unchecked(world) }
            .contiguous_iter_inner()
            .map_err(|e| Error::new(e.to_string()))?;
        let mut resources = None;
        for entities in rows {
            let Some(&first) = entities.first() else {
                continue;
            };
            let location = world.entities().get_spawned(first).unwrap();
            // SAFETY: unique bindings disjoint from table columns. Delay mutable
            // access until a table matches, and end it before commands flush.
            if resources.is_none() {
                resources = Some(unsafe { borrow_resources(world, &self.bindings)? });
            }
            // SAFETY: exclusive world, only disjoint columns accessed below.
            let table = &unsafe { world.storages() }.tables[location.table_id];
            // Fail closed if a future Bevy iterator returns only a subrange.
            if location.table_row.index() != 0 || table.entities().len() != entities.len() {
                return Err(Error::new("expected a complete dense Bevy table"));
            }
            self.entities.clear();
            self.entities.extend(entities.iter().map(|e| e.to_bits()));
            // SAFETY: exclusive world, distinct IDs from this world's validated
            // bindings, and only the entity IDs are borrowed by QueryState.
            // Direct columns have exactly the preflighted POD layout. The
            // Transform ID was registered via register_component::<Transform>;
            // the native column is accessed only as its true Rust type. Scripts
            // may not retain aliases; structural changes are deferred.
            let result = unsafe {
                // Local to this call. Never retain Bevy pointers in system state.
                let mut pointers = [std::ptr::null_mut(); 8];
                let mut write_projection = None;
                for (slot, &(id, mode)) in pointers.iter_mut().zip(&columns.terms) {
                    if matches!(mode, Mode::With | Mode::Without) {
                        continue;
                    }
                    if !table.has_column(id) {
                        if matches!(mode, Mode::OptionalRead | Mode::OptionalWrite) {
                            continue;
                        }
                        return Err(Error::new(
                            "required query column absent from matched table",
                        ));
                    }
                    let writable = matches!(mode, Mode::Write | Mode::OptionalWrite);
                    *slot = if Some(id) == self.transform {
                        let values = table.get_data_slice_for::<BevyTransform>(id).unwrap();
                        self.projected.clear();
                        self.projected
                            .extend(values.iter().map(|cell| Transform::from(&*cell.get())));
                        if writable {
                            write_projection = Some(values);
                        }
                        self.projected.as_mut_ptr().cast()
                    } else {
                        let ptr = table.get_component(id, location.table_row).unwrap();
                        if writable {
                            ptr.assert_unique().as_ptr()
                        } else {
                            ptr.as_ptr().cast_mut()
                        }
                    };
                    if writable {
                        for changed in table.get_changed_ticks_slice_for(id).unwrap() {
                            *changed.get() = tick;
                        }
                        if let Some(summary) = table.get_summary_tick(id) {
                            summary.set(tick);
                        }
                        if let Some(Some(locations)) =
                            table.get_changed_by_slice_for(id).into_option()
                        {
                            for caller in locations {
                                *caller.get() = std::panic::Location::caller();
                            }
                        }
                    }
                }
                report.rows += entities.len();
                report.batches += 1;
                let result = script.call_ecs_query(
                    &self.batch,
                    &pointers[..columns.terms.len()],
                    &self.entities,
                    resources.as_deref().unwrap(),
                    dt,
                );
                // Match direct-column exception semantics: writes before a throw
                // are observable, even though structural commands are discarded.
                if let Some(transforms) = write_projection {
                    for (cell, value) in transforms.iter().zip(&self.projected) {
                        value.apply(&mut *cell.get());
                    }
                }
                result
            };
            pending.extend(manifest::commands(&result?, &components.schemas)?);
            report.logs.extend_from_slice(script.logs());
        }
        Ok(())
    }
}
