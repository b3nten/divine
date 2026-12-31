//! Bridge support for runtime-defined component and resource schemas. The Bevy adapter
//! owns schema validation and storage, not the core scripting library.
use crate::{
    CSharp, Error, Plugin, batch,
    host::{self, Op},
};

/// Opaque, generation-bearing ECS token. Zero means no entity. Resolve the
/// token in the originating world before use. A nonempty token may be stale.
/// Raw storage admits every bit pattern, unlike an engine's native entity type.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EntityId(u64);

impl EntityId {
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
    pub const fn to_bits(self) -> u64 {
        self.0
    }
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl crate::batch::PodField for EntityId {}

/// A preflighted dynamic query and resource contract, without any data pointers.
pub struct DynamicBatch {
    payload: Vec<u8>,
    shape: QueryShape,
}

enum QueryShape {
    Empty,
    Pair,
    Extended,
}

impl DynamicBatch {
    fn check_pair(&self) -> Result<(), Error> {
        if matches!(self.shape, QueryShape::Extended) {
            return Err(Error::new("extended queries require call_ecs_query"));
        }
        Ok(())
    }
}

impl CSharp {
    /// Expose a POD as a native column to ECS discovery. The owning backend
    /// must check this exact descriptor before binding a real component ID.
    pub fn register_ecs_pod<T: crate::CSharpPod>(&mut self) -> Result<String, Error> {
        if self.registry.native_resources.contains(T::NAME) {
            return Err(Error::new(format!(
                "{} already registered as a native resource",
                T::NAME
            )));
        }
        self.register_pod::<T>()?;
        let descriptor = self.registry.pod_descriptor::<T>()?.to_owned();
        self.registry.native_pods.insert(T::NAME);
        self.enable_ecs();
        Ok(descriptor)
    }

    /// Expose a checked POD view of a resource supplied by the ECS backend.
    pub fn register_ecs_resource<T: crate::CSharpPod>(&mut self) -> Result<String, Error> {
        if self.registry.native_pods.contains(T::NAME) {
            return Err(Error::new(format!(
                "{} already registered as a native component",
                T::NAME
            )));
        }
        self.register_pod::<T>()?;
        let descriptor = self.registry.pod_descriptor::<T>()?.to_owned();
        self.registry.native_resources.insert(T::NAME);
        self.enable_ecs();
        Ok(descriptor)
    }

    /// Generate the script entry point for component, resource and system discovery.
    /// In this mode scripts contain declarations, not top-level statements.
    pub fn enable_ecs(&mut self) {
        self.registry.ecs = true;
    }
}

impl Plugin {
    /// Stable component and resource layouts and ordered systems for this script instance.
    pub fn ecs_manifest(&self) -> Option<&str> {
        self.manifest.as_deref()
    }

    pub(crate) fn read_manifest(&self, id: i64) -> Result<String, Error> {
        let data = host::call(&self.host.registry, Op::EcsManifest, id, &[], 0.)?.result;
        if data.is_empty() {
            return Err(Error::new(
                "ECS scripts must declare a schema or system and use the generated entry point",
            ));
        }
        String::from_utf8(data).map_err(|_| Error::new("invalid ECS manifest encoding"))
    }

    pub(crate) fn validate_manifest(&self, candidate: i64) -> Result<(), Error> {
        let Some(current) = self.ecs_manifest() else {
            return Ok(());
        };
        let next = self.read_manifest(candidate)?;
        if current != next {
            let mut old = current.lines();
            let mut new = next.lines();
            // Report the first difference, including removed/added declarations.
            loop {
                let (a, b) = (old.next(), new.next());
                if a != b || a.is_none() {
                    return Err(Error::new(format!(
                        "ECS schema changed: expected `{}`, got `{}`; restart to change schemas, observers or system signatures",
                        a.unwrap_or("<none>"),
                        b.unwrap_or("<none>")
                    )));
                }
            }
        }
        Ok(())
    }

    /// Install a checked frame snapshot for this instance's ECS systems.
    /// See managed/ecs.md for the versioned binary input format.
    pub fn set_ecs_input(&mut self, snapshot: &[u8]) -> Result<(), Error> {
        host::call(
            &self.host.registry,
            Op::EcsInput,
            self.instance.id,
            snapshot,
            0.,
        )?;
        Ok(())
    }

    /// Replace the unread records for a declared system reader. The full
    /// descriptor and packed byte length are checked before any script runs.
    pub fn set_ecs_messages(
        &mut self,
        system: &str,
        descriptor: &str,
        records: &[u8],
    ) -> Result<(), Error> {
        let mut payload = Vec::new();
        crate::interop::write_string(&mut payload, system)?;
        crate::interop::write_string(&mut payload, descriptor)?;
        payload.extend_from_slice(records);
        host::call(
            &self.host.registry,
            Op::EcsMessages,
            self.instance.id,
            &payload,
            0.,
        )?;
        Ok(())
    }

    /// Dispatch one event to a registered observer and collect owned commands.
    pub fn call_ecs_observer(
        &mut self,
        observer: &str,
        descriptor: &str,
        record: &[u8],
    ) -> Result<Vec<u8>, Error> {
        let mut payload = Vec::new();
        crate::interop::write_string(&mut payload, observer)?;
        crate::interop::write_string(&mut payload, descriptor)?;
        payload.extend_from_slice(record);
        let out = host::call(
            &self.host.registry,
            Op::EcsObserver,
            self.instance.id,
            &payload,
            0.,
        )?;
        self.instance.logs = out.logs;
        Ok(out.result)
    }

    /// Execute the initial startup methods and collect owned spawn and resource requests.
    /// Managed reloads do not call this automatically.
    pub fn ecs_startup(&mut self) -> Result<Vec<u8>, Error> {
        let out = host::call(
            &self.host.registry,
            Op::EcsStartup,
            self.instance.id,
            &[],
            0.,
        )?;
        self.instance.logs.extend(out.logs);
        Ok(out.result)
    }

    /// Validate the descriptors discovered in the ECS manifest against the
    /// actual batch registrations. Every invocation also checks both layouts.
    pub fn dynamic_batch(
        &self,
        name: &str,
        write: &str,
        read: &str,
    ) -> Result<DynamicBatch, Error> {
        self.dynamic_batch_with_resources(name, write, read, &[])
    }

    /// Check the ordered resource access modes (true for writable) and exact
    /// descriptors. Use two empty column descriptors for a query-free system.
    pub fn dynamic_batch_with_resources(
        &self,
        name: &str,
        write: &str,
        read: &str,
        resources: &[(bool, &str)],
    ) -> Result<DynamicBatch, Error> {
        let mut payload = batch::request_payload(name, write, read)?;
        for &(mutable, descriptor) in resources {
            let mode = if mutable { '+' } else { '-' };
            crate::interop::write_string(&mut payload, &format!("{mode}{descriptor}"))?;
        }
        host::validate_batch(&self.host.registry, self.instance.id, &payload)?;
        Ok(DynamicBatch {
            payload,
            shape: if write.starts_with('@') {
                QueryShape::Extended
            } else if write.is_empty() && read.is_empty() {
                QueryShape::Empty
            } else {
                QueryShape::Pair
            },
        })
    }

    /// Run a dynamic ECS batch with one generation-aware entity token per
    /// row and return owned command bytes. No structural change occurs here.
    ///
    /// # Safety
    /// The same contract as [`Self::call_dynamic_batch`] applies, for exactly
    /// `entities.len()` rows. No pointers, including entity data, may escape.
    pub unsafe fn call_ecs_batch(
        &mut self,
        batch: &DynamicBatch,
        write: *mut u8,
        read: *const u8,
        entities: &[u64],
        dt: f32,
    ) -> Result<Vec<u8>, Error> {
        // SAFETY: caller covers both columns, no resource pointers supplied.
        unsafe { self.call_ecs_system(batch, (write, read), entities, &[], dt) }
    }

    /// Invoke an ECS update with additional borrowed resources in declaration order.
    ///
    /// # Safety
    /// The column contract of [`Self::call_ecs_batch`] applies. For a query-free
    /// system use null columns and no entities. Each resource must point to one
    /// live, initialized, aligned value of its checked layout. Writable resources
    /// require exclusive access. All borrows must be disjoint and synchronous.
    pub unsafe fn call_ecs_system(
        &mut self,
        batch: &DynamicBatch,
        columns: (*mut u8, *const u8),
        entities: &[u64],
        resources: &[*mut u8],
        dt: f32,
    ) -> Result<Vec<u8>, Error> {
        batch.check_pair()?;
        let data = [columns.0, columns.1.cast_mut()];
        // SAFETY: caller provides the checked pair or an empty query.
        unsafe {
            self.call_ecs_query(
                batch,
                if matches!(batch.shape, QueryShape::Empty) {
                    &[]
                } else {
                    &data
                },
                entities,
                resources,
                dt,
            )
        }
    }

    /// Run a preflighted query with one address per term, in signature order.
    ///
    /// # Safety
    /// Each data pointer must cover exactly the checked layout for every row,
    /// aligned and live during dispatch. Pass null for filters and absent optional
    /// columns. Writable columns and resources must be exclusive. All views,
    /// including entity IDs, must obey the synchronous borrows of [`Self::call_ecs_system`].
    pub unsafe fn call_ecs_query(
        &mut self,
        batch: &DynamicBatch,
        columns: &[*mut u8],
        entities: &[u64],
        resources: &[*mut u8],
        dt: f32,
    ) -> Result<Vec<u8>, Error> {
        let count =
            i32::try_from(entities.len()).map_err(|_| Error::new("too many rows for ECS batch"))?;
        // SAFETY: the caller supplies the matching columns; entities lives
        // through dispatch and is only used for synchronous read-only access.
        let out = unsafe {
            host::dynamic_batch(
                &self.host.registry,
                self.instance.id,
                &batch.payload,
                dt,
                columns,
                (count, entities.as_ptr()),
                resources,
            )
        }?;
        self.instance.logs = out.logs;
        Ok(out.result)
    }

    /// Invoke a runtime-defined component system, synchronously.
    ///
    /// # Safety
    /// Both pointers must reference disjoint contiguous columns with `rows`
    /// initialized values of the exact layouts used to create `batch`, valid
    /// and aligned until this call returns. `write` must have exclusive access,
    /// including through callbacks. The trusted script must honor both borrows,
    /// stay in bounds and not let any pointers escape.
    pub unsafe fn call_dynamic_batch(
        &mut self,
        batch: &DynamicBatch,
        write: *mut u8,
        read: *const u8,
        rows: usize,
        dt: f32,
    ) -> Result<(), Error> {
        batch.check_pair()?;
        let count = i32::try_from(rows).map_err(|_| Error::new("too many rows for ECS batch"))?;
        // SAFETY: caller supplies the exact live columns matching the payload.
        let out = unsafe {
            host::dynamic_batch(
                &self.host.registry,
                self.instance.id,
                &batch.payload,
                dt,
                &[write, read.cast_mut()],
                (count, std::ptr::null()),
                &[],
            )
        }?;
        self.instance.logs = out.logs;
        Ok(())
    }
}
