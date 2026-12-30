//! Plugin-local backing storage for values referenced by fixed-size records.
mod collections;
pub use collections::{CollectionId, CollectionKey, CollectionValue};

use crate::Error;
use std::{
    collections::{HashMap, HashSet},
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
    dirty: Option<HashSet<u64>>,
    pins: HashMap<u64, usize>,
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
    /// Intern a string until the store is dropped or it becomes unreachable in a sweep.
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

    /// Keep a collection and its contents alive outside the traced world.
    /// Explicit release still invalidates the collection.
    pub fn pin_collection(&self, id: CollectionId) -> Result<SharedPin, Error> {
        self.pin(id.0)
    }

    /// Keep an interned string alive outside the traced world.
    pub fn pin_string(&self, id: StringId) -> Result<SharedPin, Error> {
        self.pin(id.0)
    }

    fn pin(&self, id: u64) -> Result<SharedPin, Error> {
        let mut store = self.0.lock().unwrap();
        if id != 0
            && !store.strings.contains_key(&StringId(id))
            && !store.collections.contains_key(&CollectionId(id))
        {
            return Err(Error::new("unknown or foreign shared value"));
        }
        *store.pins.entry(id).or_default() += 1;
        Ok(SharedPin {
            values: self.clone(),
            id,
        })
    }

    /// Number of live nonempty strings and collections.
    pub fn counts(&self) -> (usize, usize) {
        let store = self.0.lock().unwrap();
        (store.strings.len(), store.collections.len())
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
            Some((&op @ 10..=23, data)) => self.collection_request(op, data),
            _ => Err(Error::new("unknown shared value operation")),
        }
    }
}

/// A root for opt-in automatic collection. Drop the guard to unpin it.
#[must_use]
pub struct SharedPin {
    values: SharedValues,
    id: u64,
}

impl Drop for SharedPin {
    fn drop(&mut self) {
        let mut store = self.values.0.lock().unwrap();
        let count = store.pins.get_mut(&self.id).unwrap();
        *count -= 1;
        if *count == 0 {
            store.pins.remove(&self.id);
        }
    }
}

impl Store {
    fn changed(&mut self, id: CollectionId) {
        if let Some(dirty) = &mut self.dirty {
            dirty.insert(id.0);
        }
    }
}

impl SharedValues {
    /// Used by the Bevy adapter to track mutations between phase boundaries.
    #[doc(hidden)]
    pub fn track_changes(&self) {
        self.0.lock().unwrap().dirty.get_or_insert_default();
    }

    /// Include every collection that transitively references a modified one.
    #[doc(hidden)]
    pub fn take_changes(&self) -> HashSet<u64> {
        let mut store = self.0.lock().unwrap();
        let Some(dirty) = &mut store.dirty else {
            return HashSet::new();
        };
        let mut changed = std::mem::take(dirty);
        if changed.is_empty() {
            return changed;
        }
        let mut parents = HashMap::<u64, HashSet<u64>>::new();
        for (id, collection) in &store.collections {
            collection.trace(true, |child| {
                parents.entry(child).or_default().insert(id.0);
            });
        }
        let mut queue: Vec<_> = changed.iter().copied().collect();
        while let Some(child) = queue.pop() {
            if let Some(ids) = parents.remove(&child) {
                queue.extend(ids.into_iter().filter(|id| changed.insert(*id)));
            }
        }
        changed
    }

    /// Trace the supplied ECS roots and explicit pins, then discard unreachable data.
    #[doc(hidden)]
    pub fn sweep(&self, mut roots: HashSet<u64>) {
        let mut store = self.0.lock().unwrap();
        roots.extend(store.pins.keys().copied());
        let mut queue: Vec<_> = roots.iter().copied().collect();
        while let Some(raw) = queue.pop() {
            if let Some(collection) = store.collections.get(&CollectionId(raw)) {
                collection.trace(false, |child| {
                    if roots.insert(child) {
                        queue.push(child);
                    }
                });
            }
        }
        store.collections.retain(|id, _| roots.contains(&id.0));
        store.strings.retain(|id, _| roots.contains(&id.0));
        store.ids.retain(|_, id| roots.contains(&id.0));
    }
}
