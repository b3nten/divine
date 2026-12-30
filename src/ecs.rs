//! Bridge support for runtime-defined component schemas. The Bevy adapter
//! owns schema validation and storage, not the core scripting library.
use crate::{
    CSharp, Error, Plugin, batch,
    host::{self, Op},
};

/// A preflighted pair of dynamic column descriptors, without any data pointers.
pub struct DynamicBatch {
    payload: Vec<u8>,
}

impl CSharp {
    /// Expose a POD as a native column to ECS discovery. The owning backend
    /// must check this exact descriptor before binding a real component ID.
    pub fn register_ecs_pod<T: crate::CSharpPod>(&mut self) -> Result<String, Error> {
        self.register_pod::<T>()?;
        let descriptor = self.registry.pod_descriptor::<T>()?.to_owned();
        self.registry.native_pods.insert(T::NAME);
        self.enable_ecs();
        Ok(descriptor)
    }

    /// Generate the script entry point for `[Component]` and `[System]` discovery.
    /// In this mode scripts contain declarations, not top-level statements.
    pub fn enable_ecs(&mut self) {
        self.registry.ecs = true;
    }
}

impl Plugin {
    /// Stable component layouts and ordered systems for this script instance.
    pub fn ecs_manifest(&self) -> Option<&str> {
        self.manifest.as_deref()
    }

    pub(crate) fn read_manifest(&self, id: i64) -> Result<String, Error> {
        let data = host::call(&self.host.registry, Op::EcsManifest, id, &[], 0.)?.result;
        if data.is_empty() {
            return Err(Error::new(
                "ECS scripts must declare components and use the generated entry point",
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
                        "ECS schema changed: expected `{}`, got `{}`; restart to change components or system signatures",
                        a.unwrap_or("<none>"),
                        b.unwrap_or("<none>")
                    )));
                }
            }
        }
        Ok(())
    }

    /// Execute the initial startup methods and collect owned spawn requests.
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
        let payload = batch::request_payload(name, write, read)?;
        host::validate_batch(&self.host.registry, self.instance.id, &payload)?;
        Ok(DynamicBatch { payload })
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
                (write, read),
                count,
                entities.as_ptr(),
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
        let count = i32::try_from(rows).map_err(|_| Error::new("too many rows for ECS batch"))?;
        // SAFETY: caller supplies the exact live columns matching the payload.
        let out = unsafe {
            host::dynamic_batch(
                &self.host.registry,
                self.instance.id,
                &batch.payload,
                dt,
                (write, read),
                count,
                std::ptr::null(),
            )
        }?;
        self.instance.logs = out.logs;
        Ok(())
    }
}
