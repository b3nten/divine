//! Synchronous, typed borrows of contiguous Rust columns for managed systems.
use crate::{CSharpType, Error, Plugin, host, interop, value::ValueType};
use std::fmt::Write;

/// A flat, padding-free numeric struct that C# may read and write in place.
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
pub unsafe trait CSharpPod: CSharpType + Copy {}

#[derive(Clone, Copy)]
pub struct PodLayout {
    pub size: usize,
    pub offsets: &'static [usize],
}

// Private module: downstream types cannot implement this trait. The derive
// checks the actual type, not just the spelling of an identifier like `u32`.
pub trait Numeric {}
impl Numeric for f32 {}
impl Numeric for f64 {}
impl Numeric for i32 {}
impl Numeric for i64 {}
impl Numeric for u32 {}
impl Numeric for u64 {}
pub const fn assert_pod_field<T: Numeric>() {}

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

impl Plugin {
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
        let w = registry.pod_descriptor::<W>()?;
        let r = registry.pod_descriptor::<R>()?;
        let mut payload = Vec::with_capacity(12 + name.len() + w.len() + r.len());
        for text in [name, w, r] {
            interop::write_string(&mut payload, text)?;
        }
        // SAFETY: sizes and lengths checked above, borrows live until return;
        // the caller guarantees the managed system respects these borrows.
        let out =
            unsafe { host::batch(registry, self.instance.id, &payload, dt, writable, readable) }?;
        self.instance.logs = out.logs;
        Ok(())
    }
}
