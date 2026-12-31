//! Script-defined Bevy table columns. The manifest parser checks shared field
//! layouts and native mappings before lending any views to scripts.
mod shared;
use crate::{
    CSharpUpdate, DynamicBuilder, ScriptDelta, ScriptReport,
    events::{EventDispatch, ScriptEvents},
    input::InputSampler,
    install_resources,
    manifest::{self, Command, Manifest, Mode, Phase, Schema, Spawn, Startup, Tree},
    messages::{MessageBindings, ScriptMessage, ScriptMessages},
    native::{Adapter, Native, Projection},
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
    adapters: BTreeMap<String, Adapter>,
}

fn field_offset<T: 'static>(
    schema: &Schema,
    kind: &str,
    name: &str,
    field: &str,
) -> Result<usize, Error> {
    let types = [
        (b'b', TypeId::of::<bool>()),
        (b'e', TypeId::of::<rust_cs::EntityId>()),
        (b'k', TypeId::of::<rust_cs::CollectionId>()),
        (b'a', TypeId::of::<rust_cs::AssetId>()),
        (b't', TypeId::of::<rust_cs::StringId>()),
        (b'C', TypeId::of::<u8>()),
        (b'c', TypeId::of::<i8>()),
        (b'H', TypeId::of::<u16>()),
        (b'h', TypeId::of::<i16>()),
        (b'i', TypeId::of::<i32>()),
        (b'u', TypeId::of::<u32>()),
        (b'l', TypeId::of::<i64>()),
        (b'L', TypeId::of::<u64>()),
        (b'f', TypeId::of::<f32>()),
        (b'd', TypeId::of::<f64>()),
    ];
    let member = schema
        .fields
        .get(field)
        .filter(|f| types.contains(&(f.tag, TypeId::of::<T>())))
        .ok_or_else(|| {
            Error::new(format!(
                "no {} {kind} field {name}.{field}",
                std::any::type_name::<T>()
            ))
        })?;
    Ok(member.offset)
}

// SAFETY: field_offset checked the exact Rust type, alignment and bounds.
unsafe fn read_field<T: Copy + 'static>(ptr: *const u8) -> Result<T, Error> {
    // A raw writer might have supplied a noncanonical byte. Never construct
    // a Rust bool before checking its validity.
    if TypeId::of::<T>() == TypeId::of::<bool>() && unsafe { ptr.read() } > 1 {
        return Err(Error::new("invalid boolean byte"));
    }
    Ok(unsafe { ptr.cast::<T>().read() })
}

impl ScriptComponents {
    fn register(
        world: &mut World,
        schemas: BTreeMap<String, Schema>,
        native: BTreeMap<String, Native>,
    ) -> Self {
        let mut ids = BTreeMap::new();
        let mut adapters = BTreeMap::new();
        for (name, schema) in &schemas {
            if let Some(binding) = native.get(name) {
                let id = (binding.register)(world);
                if let Some(adapter) = &binding.adapter {
                    adapters.insert(name.clone(), adapter.clone());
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
            adapters,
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
        self.read(world, entity, name, field)
    }

    /// Inspect a scalar field by exact Rust type, including nested dotted paths.
    pub fn read<T: Copy + 'static>(
        &self,
        world: &World,
        entity: Entity,
        name: &str,
        field: &str,
    ) -> Result<T, Error> {
        if self.world != world.id() {
            return Err(Error::new("component registry belongs to another world"));
        }
        let schema = self
            .schemas
            .get(name)
            .ok_or_else(|| Error::new(format!("unknown component {name}")))?;
        let offset = field_offset::<T>(schema, "component", name, field)?;
        let id = self.ids[name];
        let data = world
            .get_by_id(entity, id)
            .ok_or_else(|| Error::new(format!("entity lacks {name}")))?;
        let mut buffer = self.adapters.get(name).map(Adapter::buffer);
        let ptr = if let Some(view) = &mut buffer {
            // SAFETY: native ID and projection are paired during registration.
            unsafe { view.stage(data.as_ptr(), 1).cast_const() }
        } else {
            data.as_ptr()
        };
        // SAFETY: ID and layout originate from the same world, and the parser
        // checked the field's type, alignment and extent inside this component.
        unsafe { read_field(ptr.add(offset)) }
    }

    fn spawn(&self, world: &mut World, tree: Tree, parent: Option<Entity>) {
        let mut entity = world.spawn_empty();
        self.insert(&mut entity, tree.components);
        if let Some(parent) = parent {
            entity.insert(ChildOf(parent));
        }
        let id = entity.id();
        for child in tree.children {
            self.spawn(world, child, Some(id));
        }
    }

    fn insert(
        &self,
        entity: &mut EntityWorldMut<'_>,
        spawn: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) {
        for (name, bytes) in spawn {
            let id = self.ids[&name];
            let schema = &self.schemas[&name];
            if let Some(adapter) = self.adapters.get(&name) {
                adapter.insert.as_ref().expect("validated constructor")(entity, &bytes);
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
        let check = |name: &str| {
            if self.adapters.get(name).is_some_and(|a| a.insert.is_none()) {
                return Err(Error::new(format!(
                    "structural edits require a constructor for component {name}"
                )));
            }
            Ok(())
        };
        // Check the whole record before spawning or inserting any component.
        match &command {
            Command::Spawn(tree) | Command::SpawnChild(_, tree) => tree.validate(&check)?,
            Command::Insert(_, values) => {
                for (name, _) in values {
                    check(name)?;
                }
            }
            Command::Remove(_, name) => check(name)?,
            _ => {}
        }
        match command {
            Command::SetState(..) | Command::Trigger(..) => {
                unreachable!("handled in event dispatch")
            }
            Command::WriteMessage(..) | Command::ReadMessages(_) => {
                unreachable!("handled after each system")
            }
            Command::Spawn(tree) => self.spawn(world, tree, None),
            Command::SpawnChild(bits, tree) => {
                let parent = target(world, bits)?.id();
                self.spawn(world, tree, Some(parent));
            }
            Command::Parent(bits, parent) => {
                let child = target(world, bits)?.id();
                if let Some(parent) = parent {
                    let parent = target(world, parent)?.id();
                    let mut cursor = parent;
                    let mut seen = std::collections::HashSet::new();
                    loop {
                        if cursor == child || !seen.insert(cursor) {
                            return Err(Error::new("SetParent would create a hierarchy cycle"));
                        }
                        let Some(next) = world.get::<ChildOf>(cursor) else {
                            break;
                        };
                        cursor = next.parent();
                    }
                    world.entity_mut(child).insert(ChildOf(parent));
                } else {
                    world.entity_mut(child).remove::<ChildOf>();
                }
            }
            Command::Despawn(bits) => target(world, bits)?.despawn(),
            Command::Insert(bits, values) => self.insert(&mut target(world, bits)?, values),
            Command::Remove(bits, name) => {
                target(world, bits)?.remove_by_id(self.ids[&name]);
            }
        }
        Ok(())
    }
}

/// Resolve a script token in its originating world. Empty, invalid and
/// despawned generations return None. Tokens do not encode a world ID.
pub fn resolve_entity(world: &World, token: rust_cs::EntityId) -> Option<Entity> {
    let entity = Entity::try_from_bits(token.to_bits())?;
    world.get_entity(entity).ok().map(|_| entity)
}

fn target(world: &mut World, bits: u64) -> Result<EntityWorldMut<'_>, Error> {
    let id = Entity::try_from_bits(bits).ok_or_else(|| Error::new("invalid entity handle"))?;
    world
        .get_entity_mut(id)
        .map_err(|_| Error::new(format!("stale entity handle {id:?}")))
}

/// Metadata for script-defined and registered native resources. Values live in the Bevy world.
#[derive(Resource, Clone)]
pub struct ScriptResources(ScriptComponents);

impl ScriptResources {
    fn install(
        world: &mut World,
        schemas: BTreeMap<String, Schema>,
        values: Spawn,
        native: BTreeMap<String, Native>,
    ) -> Self {
        let registry = ScriptComponents::register(world, schemas, native);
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
        let member = field_offset::<T>(&self.0.schemas[name], "resource", name, field)?;
        Ok((id, member))
    }

    /// Read a scalar field using its exact Rust type (e.g. i32 for C# int).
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
        let mut projection = self.0.adapters.get(name).map(Adapter::buffer);
        let ptr = if let Some(view) = &mut projection {
            // SAFETY: the registry maps this resource's ID to its real Rust type.
            unsafe { view.stage(data.as_ptr(), 1).cast_const() }
        } else {
            data.as_ptr()
        };
        // SAFETY: the checked field belongs to the view or directly shared POD.
        unsafe { read_field(ptr.add(offset)) }
    }

    /// Queue-free native transition to a named member of a game-state enum.
    pub fn set_state(&self, world: &mut World, name: &str, member: &str) -> Result<(), Error> {
        if world.id() != self.0.world {
            return Err(Error::new("state registry belongs to another world"));
        }
        let value = self
            .0
            .schemas
            .get(name)
            .and_then(|schema| schema.states.get(member))
            .ok_or_else(|| Error::new(format!("unknown game state {name}.{member}")))?;
        let id = self.0.ids[name];
        if state_matches(world, id, value)? {
            return Ok(());
        }
        let target = world
            .get_resource_mut_by_id(id)
            .ok_or(Error::new("missing game state"))?;
        // SAFETY: only G records have a state table. Values are exactly the
        // registered enum width, and this resource is exclusively borrowed.
        unsafe {
            target
                .into_inner()
                .as_ptr()
                .copy_from_nonoverlapping(value.as_ptr(), value.len())
        };
        Ok(())
    }

    /// Write a scalar field and mark the resource changed. Clone the registry
    /// before borrowing the world mutably.
    pub fn write<T: Copy + 'static>(
        &self,
        world: &mut World,
        name: &str,
        field: &str,
        value: T,
    ) -> Result<(), Error> {
        let (id, offset) = self.field::<T>(world, name, field)?;
        if !self.0.schemas[name].states.is_empty() {
            return Err(Error::new("use ScriptResources::set_state for game states"));
        }
        let adapter = self.0.adapters.get(name);
        if adapter.is_some_and(|a| !a.writable) {
            return Err(Error::new(format!("read-only resource {name}")));
        }
        let data = world
            .get_resource_mut_by_id(id)
            .ok_or_else(|| Error::new(format!("missing resource {name}")))?;
        let native = data.into_inner().as_ptr();
        // SAFETY: same checks as read, with exclusive access via MutUntyped.
        // Never use offsets from the view to index an adapted Rust value.
        unsafe {
            if let Some(adapter) = adapter {
                let mut view = adapter.buffer();
                view.stage(native, 1).add(offset).cast::<T>().write(value);
                view.commit(native);
            } else {
                native.add(offset).cast::<T>().write(value);
            }
        }
        Ok(())
    }
}

// Callers resolve IDs and comparison bytes together from a validated state schema.
fn state_matches(world: &World, id: ComponentId, expected: &[u8]) -> Result<bool, Error> {
    let data = world
        .get_resource_by_id(id)
        .ok_or(Error::new("missing game state"))?;
    // SAFETY: state resources have one initialized integer of the checked width.
    Ok(unsafe { std::slice::from_raw_parts(data.as_ptr(), expected.len()) } == expected)
}

struct Loaded {
    installers: Vec<crate::native::Install>,
    native_resources: BTreeMap<String, Native>,
    native: BTreeMap<String, Native>,
    script: rust_cs::Plugin,
    manifest: Manifest,
    batches: Vec<DynamicBatch>,
    startup: Startup,
    watch: bool,
    collect: bool,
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
        self.validate_startup(&startup.spawns)?;
        Ok(DynamicPlugin(Mutex::new(Some(Loaded {
            installers: self.installers,
            native: self.native,
            native_resources: self.resources,
            script,
            manifest,
            batches,
            startup,
            watch: false,
            collect: false,
        }))))
    }
}

impl DynamicPlugin {
    /// Reclaim strings and collections at Last. Register all persistent handles
    /// in shared ECS data or pin them on the Rust side before the sweep.
    /// Unregistered copies (including C# static fields) are weak references.
    pub fn collect_shared_values(mut self) -> Self {
        self.0.get_mut().unwrap().as_mut().unwrap().collect = true;
        self
    }

    pub(crate) fn watch_default(mut self) -> Self {
        self.0.get_mut().unwrap().as_mut().unwrap().watch = true;
        self
    }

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
            installers,
            native,
            native_resources,
            script,
            manifest,
            batches,
            startup,
            watch,
            collect,
        } = self
            .0
            .lock()
            .unwrap()
            .take()
            .expect("script already installed");
        install_resources(app);
        app.insert_resource(crate::ScriptValues(script.shared_values().clone()));
        let messages = ScriptMessages(Arc::new(manifest.messages));
        if !messages.0.is_empty() {
            app.add_message::<ScriptMessage>()
                .insert_resource(messages.clone());
        }
        for install in installers {
            install(app, script.shared_values());
        }
        let world = app.world_mut();
        let components = ScriptComponents::register(world, manifest.components, native);
        let resources = ScriptResources::install(
            world,
            manifest.resources,
            startup.resources,
            native_resources,
        );
        for spawn in startup.spawns {
            components.spawn(world, spawn, None);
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
                        !terms.iter().any(|other: &Column| other.id == id),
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
                    terms.push(Column {
                        id,
                        mode: term.mode,
                        projection: components.adapters.get(&term.name).map(Adapter::buffer),
                    });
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
                        projection: resources.0.adapters.get(&access.name).map(Adapter::buffer),
                        id,
                        name: access.name,
                        mutable: access.mutable,
                    }
                })
                .collect();
            systems.push(DynamicSystem {
                phase: system.phase,
                conditions: system
                    .conditions
                    .into_iter()
                    .map(|(name, value)| (resources.0.ids[&name], value))
                    .collect(),
                messages: MessageBindings::new(system.messages, messages.clone()),
                name: system.name,
                columns,
                batch,
                bindings,
                entities: Vec::new(),
            });
        }
        let tracker = Arc::new(shared::Tracker::new(
            script.shared_values().clone(),
            &components,
            &resources.0,
            messages.clone(),
        ));
        world.insert_resource(resources.clone());
        // Retain the original validated schema-to-ID mapping privately. User
        // resources may be removed or replaced, even from another world.
        world.insert_resource(components.clone());
        // Share one managed instance across the exclusive phase runners.
        let has = |phase| systems.iter().any(|s| s.phase == phase);
        let fixed = has(Phase::FixedUpdate);
        let update = has(Phase::Update);
        let post = has(Phase::PostUpdate);
        let dispatch = EventDispatch {
            resources: Arc::new(resources),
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
            let tracker = tracker.clone();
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
                tracker.sync(world, false);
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
        if collect {
            app.add_systems(bevy_app::Last, move |world: &mut World| {
                tracker.sync(world, true)
            });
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
            match system.enabled(world) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(err) => {
                    frame.errors.push(format!("{}: {err}", system.name));
                    pending.clear();
                    *failed = true;
                    break;
                }
            }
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
    terms: Vec<Column>,
}

struct Column {
    id: ComponentId,
    mode: Mode,
    projection: Option<Box<dyn Projection>>,
}

struct ResourceBinding {
    projection: Option<Box<dyn Projection>>,
    id: ComponentId,
    name: String,
    mutable: bool,
}

// Keep native addresses local to the invocation. A projected resource is
// shared across all table calls and written back on success or exception.
struct BorrowedResources<'a> {
    pointers: Vec<*mut u8>,
    write_back: Vec<(&'a dyn Projection, *mut u8)>,
}

impl Drop for BorrowedResources<'_> {
    fn drop(&mut self) {
        for &(view, native) in &self.write_back {
            // SAFETY: the exclusive resource borrows outlive this guard, and
            // the synchronous managed calls have finished using the views.
            unsafe { view.commit(native) };
        }
    }
}

// SAFETY: exclusive access to each resource until the guard drops. IDs are
// world-local, unique and disjoint from all query columns.
unsafe fn borrow_resources<'a>(
    world: UnsafeWorldCell<'a>,
    bindings: &'a mut [ResourceBinding],
) -> Result<BorrowedResources<'a>, Error> {
    for binding in bindings.iter() {
        if unsafe { world.get_resource_by_id(binding.id) }.is_none() {
            return Err(Error::new(format!("missing resource {}", binding.name)));
        }
    }
    let mut pointers = Vec::with_capacity(bindings.len());
    let mut write_back = Vec::new();
    for binding in bindings {
        let native = if binding.mutable {
            // SAFETY: unique, preflighted writable resource. Mark changed on borrow.
            unsafe { world.get_resource_mut_by_id(binding.id) }
                .unwrap()
                .into_inner()
                .as_ptr()
        } else {
            // SAFETY: only passed to the getter or read-only Res<T>.
            unsafe { world.get_resource_by_id(binding.id) }
                .unwrap()
                .as_ptr()
                .cast_mut()
        };
        pointers.push(if let Some(view) = binding.projection.as_deref_mut() {
            // SAFETY: the ID and projection come from one typed registration.
            let ptr = unsafe { view.stage(native, 1) };
            if binding.mutable {
                write_back.push((&*view, native));
            }
            ptr
        } else {
            native
        });
    }
    Ok(BorrowedResources {
        pointers,
        write_back,
    })
}

struct DynamicSystem {
    conditions: Vec<(ComponentId, Vec<u8>)>,
    messages: MessageBindings,
    phase: Phase,
    name: String,
    columns: Option<TableQuery>,
    batch: DynamicBatch,
    bindings: Vec<ResourceBinding>,
    entities: Vec<u64>,
}

impl DynamicSystem {
    fn enabled(&self, world: &World) -> Result<bool, Error> {
        for (id, expected) in &self.conditions {
            if !state_matches(world, *id, expected)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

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
                let resources = borrow_resources(world, &mut self.bindings)?;
                script.call_ecs_system(
                    &self.batch,
                    (std::ptr::null_mut(), std::ptr::null()),
                    &[],
                    &resources.pointers,
                    dt,
                )?
            };
            pending.extend(manifest::commands(&result, &components.schemas)?);
            report.logs.extend_from_slice(script.logs());
            return Ok(());
        };
        // SAFETY: this exclusive system owns all column access. QueryState
        // applies default filters, and only lends entity IDs to the iterator.
        let mut rows = unsafe { columns.query.query_unchecked(world) }
            .contiguous_iter_inner()
            .map_err(|e| Error::new(e.to_string()))?
            .filter(|rows| !rows.is_empty())
            .peekable();
        if rows.peek().is_none() {
            return Ok(());
        }
        // SAFETY: disjoint resource IDs, borrowed only if a table matches.
        let resources = unsafe { borrow_resources(world, &mut self.bindings)? };
        for entities in rows {
            let location = world.entities().get_spawned(entities[0]).unwrap();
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
            // adapter for each projected ID accesses only its true Rust type. Scripts
            // may not retain aliases; structural changes are deferred.
            let result = unsafe {
                // Local to this call. Never retain Bevy pointers in system state.
                let mut pointers = [std::ptr::null_mut(); 8];
                let mut write_back = [std::ptr::null_mut::<u8>(); 8];
                for (i, column) in columns.terms.iter_mut().enumerate() {
                    let (id, mode) = (column.id, column.mode);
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
                    let ptr = table.get_component(id, location.table_row).unwrap();
                    let native = if writable {
                        ptr.assert_unique().as_ptr()
                    } else {
                        ptr.as_ptr().cast_mut()
                    };
                    pointers[i] = if let Some(view) = &mut column.projection {
                        if writable {
                            write_back[i] = native;
                        }
                        view.stage(native, entities.len())
                    } else {
                        native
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
                    &resources.pointers,
                    dt,
                );
                // Match direct-column exception semantics: writes before a throw
                // are observable, even though structural commands are discarded.
                for (column, dst) in columns.terms.iter().zip(write_back) {
                    if !dst.is_null() {
                        column.projection.as_ref().unwrap().commit(dst);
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
