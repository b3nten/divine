//! Plugin-local backing storage for values referenced by fixed-size records.
mod collections;
pub use collections::{CollectionId, CollectionKey, CollectionValue};

use crate::Error;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// Interned UTF-8 string token. Zero is the empty string. Resolve nonzero
/// tokens through the originating plugin's SharedValues.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StringId(pub(crate) u64);
impl crate::batch::PodField for StringId {}

/// Opaque key into a host-owned asset registry. Zero is the empty handle.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AssetId(pub(crate) u64);
impl crate::batch::PodField for AssetId {}

impl AssetId {
    /// Allocate a new nonzero key. The host owns the associated asset.
    pub fn allocate() -> Result<Self, Error> {
        allocate().map(Self)
    }
}

/// A plugin's shared data. Clones share ownership across compatible reloads.
/// No pointers or collectible CLR objects are stored in this registry.
#[derive(Clone, Default)]
pub struct SharedValues(Arc<Mutex<Store>>);

#[derive(Default)]
struct Store {
    collections: HashMap<CollectionId, collections::Collection>,
    strings: HashMap<StringId, Arc<str>>,
    ids: HashMap<Arc<str>, StringId>,
}

// Never recycle IDs, even between unrelated plugin instances.
fn allocate() -> Result<u64, Error> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| Error::new("shared value IDs exhausted"))
}

impl SharedValues {
    /// Intern one string for the lifetime of this store.
    pub fn intern(&self, text: &str) -> Result<StringId, Error> {
        if text.is_empty() {
            return Ok(StringId::default());
        }
        let mut store = self.0.lock().unwrap();
        if let Some(id) = store.ids.get(text) {
            return Ok(*id);
        }
        let id = StringId(allocate()?);
        let text = Arc::<str>::from(text);
        store.strings.insert(id, text.clone());
        store.ids.insert(text, id);
        Ok(id)
    }

    /// Resolve an interned string. Foreign IDs are rejected.
    pub fn resolve(&self, id: StringId) -> Result<Arc<str>, Error> {
        if id.0 == 0 {
            return Ok(Arc::from(""));
        }
        self.0
            .lock()
            .unwrap()
            .strings
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::new("unknown or foreign shared string"))
    }

    pub(crate) fn request(&self, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        match bytes.split_first() {
            Some((1, data)) => {
                let text =
                    std::str::from_utf8(data).map_err(|_| Error::new("invalid UTF-8 string"))?;
                Ok(self.intern(text)?.0.to_le_bytes().to_vec())
            }
            Some((2, data)) => {
                let id = StringId(u64::from_le_bytes(
                    data.try_into()
                        .map_err(|_| Error::new("invalid string ID"))?,
                ));
                let text = self.resolve(id)?;
                // Successful replies must have positive length, including empty text.
                let mut out = Vec::new();
                crate::interop::write_string(&mut out, &text)?;
                Ok(out)
            }
            Some((&op @ 10..=21, data)) => self.collection_request(op, data),
            _ => Err(Error::new("unknown shared value operation")),
        }
    }
}
