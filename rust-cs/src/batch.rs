//! Synchronous, typed borrows of contiguous Rust columns for managed systems.
use crate::{CSharpType, Error, Plugin, host, interop, value::ValueType};
use std::fmt::Write;

/// A padding-free struct of numeric fields and nested PODs that C# may read and write in place.
/// Deriving this trait also derives [`CSharpType`].
///
/// ```
/// use rust_cs::CSharpPod;
/// #[repr(C)]
/// #[derive(Clone, Copy, CSharpPod)]
/// struct Position { pub x: f32, pub y: f32 }
/// ```
///
/// # Safety
/// Every bit pattern must be valid, all bytes initialized, with no padding,
/// references or interior mutability. The `CSharpType` metadata and `POD`
/// layout must exactly describe the actual fields, order, offsets and size.
/// Use the derive instead of implementing this trait by hand.
///
/// ```compile_fail
/// #[repr(C)]
/// #[derive(Clone, Copy, rust_cs::CSharpPod)]
/// struct Padded { pub short: u32, pub wide: u64 }
/// ```
/// ```compile_fail
/// #[repr(C)]
/// #[derive(Clone, Copy, rust_cs::CSharpPod)]
/// struct InvalidBits { pub active: bool }
/// ```
/// ```compile_fail
/// #[derive(Clone, Copy, rust_cs::CSharpPod)]
/// struct Unspecified { pub value: i32 }
/// ```
///
/// ```compile_fail
/// #[derive(Clone, Copy, rust_cs::CSharpType)]
/// struct Ordinary { pub x: f32 }
/// #[repr(C)]
/// #[derive(Clone, Copy, rust_cs::CSharpPod)]
/// struct InvalidNested { pub position: Ordinary }
/// ```
pub unsafe trait CSharpPod: CSharpType + Copy {}

/// One-byte boolean storage for shared structs. C# sees a normal bool.
/// Unlike Rust bool, every bit pattern is valid in this transparent wrapper.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PodBool(u8);

impl PodBool {
    pub const fn new(value: bool) -> Self {
        Self(value as u8)
    }
    pub const fn get(self) -> bool {
        self.0 != 0
    }
}

impl From<bool> for PodBool {
    fn from(value: bool) -> Self {
        Self::new(value)
    }
}

impl From<PodBool> for bool {
    fn from(value: PodBool) -> Self {
        value.get()
    }
}

#[derive(Clone, Copy)]
pub struct PodLayout {
    pub size: usize,
    pub offsets: &'static [usize],
}

// Private module: only the supported primitives and types carrying the
// unsafe CSharpPod guarantee can participate, including through aliases.
pub trait PodField {}
impl<T: CSharpPod> PodField for T {}
impl PodField for PodBool {}
impl PodField for f32 {}
impl PodField for f64 {}
impl PodField for i32 {}
impl PodField for i64 {}
impl PodField for u32 {}
impl PodField for u64 {}
pub const fn assert_pod_field<T: PodField>() {}

impl PodLayout {
    pub(crate) fn descriptor(self, ty: ValueType) -> String {
        let mut text = ty.schema();
        write!(text, "/{}/", self.size).unwrap();
        for (index, offset) in self.offsets.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            write!(text, "{offset}").unwrap();
        }
        text
    }
}

// Keep the validated descriptor bytes so repeated Bevy table calls can reuse them.
pub(crate) struct BatchContract {
    name: String,
    types: std::any::TypeId,
    payload: Vec<u8>,
}

pub(crate) fn request_payload(
    name: &str,
    writable: &str,
    readable: &str,
) -> Result<Vec<u8>, Error> {
    let mut payload = Vec::with_capacity(12 + name.len() + writable.len() + readable.len());
    for text in [name, writable, readable] {
        interop::write_string(&mut payload, text)?;
    }
    Ok(payload)
}

impl Plugin {
    /// Validate that the loaded instance exports `name` as a batch with these
    /// exact column types, without invoking its handler. The contract is
    /// remembered and checked again before any manual or watched reload
    /// replaces this instance. Validation runs even when there are no rows.
    pub fn require_batch<W: CSharpPod, R: CSharpPod>(&mut self, name: &str) -> Result<(), Error> {
        let registry = &self.host.registry;
        let payload = request_payload(
            name,
            registry.pod_descriptor::<W>()?,
            registry.pod_descriptor::<R>()?,
        )?;
        host::validate_batch(registry, self.instance.id, &payload)?;
        if !self.batches.iter().any(|entry| entry.name == name) {
            self.batches.push(BatchContract {
                name: name.to_owned(),
                types: std::any::TypeId::of::<(W, R)>(),
                payload,
            });
        }
        Ok(())
    }

    pub(crate) fn validate_batches(&self, id: i64) -> Result<(), Error> {
        for contract in &self.batches {
            host::validate_batch(&self.host.registry, id, &contract.payload)?;
        }
        Ok(())
    }

    /// Call a synchronous `Host.ExportBatch` system on two equal-length columns.
    /// The data stays in Rust memory. An exception does **not** undo writes.
    ///
    /// # Safety
    /// The trusted handler and everything it calls must obey Rust's borrowing
    /// rules. Do not retain either pointer past the call, write through the
    /// read-only span, or access the writable storage through any other alias.
    /// This applies to host callbacks and any work scheduled on other threads.
    pub unsafe fn call_batch<W: CSharpPod, R: CSharpPod>(
        &mut self,
        name: &str,
        writable: &mut [W],
        readable: &[R],
        dt: f32,
    ) -> Result<(), Error> {
        if writable.len() != readable.len() {
            return Err(Error(format!(
                "batch {name}: unequal column lengths ({} and {})",
                writable.len(),
                readable.len()
            )));
        }
        if std::mem::size_of_val(writable).max(std::mem::size_of_val(readable)) > i32::MAX as usize
        {
            return Err(Error("batch column exceeds i32::MAX bytes".into()));
        }
        let registry = &self.host.registry;
        let request;
        let payload = if let Some(contract) = self.batches.iter().find(|entry| entry.name == name) {
            // Never use a cached schema for different Rust slices, even if both
            // pairs have the same size and alignment.
            if contract.types != std::any::TypeId::of::<(W, R)>() {
                return Err(Error(format!("batch {name}: wrong column types")));
            }
            &contract.payload
        } else {
            request = request_payload(
                name,
                registry.pod_descriptor::<W>()?,
                registry.pod_descriptor::<R>()?,
            )?;
            &request
        };
        // SAFETY: sizes and lengths checked above, borrows live until return;
        // the caller guarantees the managed system respects these borrows.
        let out =
            unsafe { host::batch(registry, self.instance.id, payload, dt, writable, readable) }?;
        self.instance.logs = out.logs;
        Ok(())
    }
}
