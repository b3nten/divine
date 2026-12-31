//! Typed generational handles for Rust values exposed to C# scripts.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};

use crate::Error;

/// A Rust value that scripts can hold through typed [`Handle`]s.
pub trait CSharpObject: Send + Sized + 'static {
    const NAME: &'static str;
}

/// Opaque generational token; stale and foreign handles never resolve.
pub struct Handle<T: CSharpObject>(u64, PhantomData<fn() -> T>);

impl<T: CSharpObject> Handle<T> {
    pub(crate) fn from_key(key: u64) -> Self {
        Self(key, PhantomData)
    }
    pub(crate) fn key(self) -> u64 {
        self.0
    }
}

impl<T: CSharpObject> Copy for Handle<T> {}
impl<T: CSharpObject> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: CSharpObject> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T: CSharpObject> Eq for Handle<T> {}
impl<T: CSharpObject> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}
impl<T: CSharpObject> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handle<{}>({:#018x})", T::NAME, self.0)
    }
}

/// Shared owner of `T` values; clones share objects and the last drop releases them.
pub struct ObjectStore<T: CSharpObject>(Arc<RwLock<Table<T>>>);

struct Table<T> {
    slots: Vec<Option<Slot<T>>>,
    free: Vec<usize>,
}

/// Generation key and object; objects are guarded individually, not per store.
type Slot<T> = (u64, Arc<Mutex<T>>);

impl<T: CSharpObject> Clone for ObjectStore<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// High 32 bits of each key: global, monotonic and never reused.
static NEXT_GENERATION: AtomicU32 = AtomicU32::new(1);

fn stale() -> Error {
    Error("object handle is stale or belongs to another store".into())
}

fn lock_error<T>(error: TryLockError<T>) -> Error {
    match error {
        TryLockError::WouldBlock => Error("object is already borrowed".into()),
        TryLockError::Poisoned(_) => Error("object is unavailable after a panic".into()),
    }
}

impl<T: CSharpObject> ObjectStore<T> {
    pub(crate) fn new() -> Self {
        Self(Arc::new(RwLock::new(Table {
            slots: Vec::new(),
            free: Vec::new(),
        })))
    }

    /// Store `value` under a fresh generation, reusing a free slot if available.
    pub fn insert(&self, value: T) -> Result<Handle<T>, Error> {
        let next = NEXT_GENERATION.try_update(Relaxed, Relaxed, |g| g.checked_add(1));
        let generation = next.map_err(|_| Error("object handle generations exhausted".into()))?;
        let mut table = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let index = match table.free.pop() {
            Some(index) => index,
            None => {
                let index = table.slots.len();
                u32::try_from(index).map_err(|_| Error("object store is full".into()))?;
                table.slots.push(None);
                index
            }
        };
        let key = (u64::from(generation) << 32) | index as u64;
        table.slots[index] = Some((key, Arc::new(Mutex::new(value))));
        Ok(Handle::from_key(key))
    }

    /// Borrow the object for the call only; fails if already borrowed, even reentrantly.
    pub fn with<R>(&self, handle: Handle<T>, f: impl FnOnce(&T) -> R) -> Result<R, Error> {
        let entry = self.lookup(handle)?;
        let guard = entry.try_lock().map_err(lock_error)?;
        Ok(f(&guard))
    }

    /// Mutably borrow the object for the call only; same rules as [`with`](Self::with).
    pub fn with_mut<R>(&self, handle: Handle<T>, f: impl FnOnce(&mut T) -> R) -> Result<R, Error> {
        let entry = self.lookup(handle)?;
        let mut guard = entry.try_lock().map_err(lock_error)?;
        Ok(f(&mut guard))
    }

    /// Remove the object and free its slot, returning it; fails if stale or borrowed.
    pub fn remove(&self, handle: Handle<T>) -> Result<T, Error> {
        let key = handle.key();
        let mut table = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let index = usize::try_from(key as u32).map_err(|_| stale())?;
        let found = table.slots.get(index).and_then(Option::as_ref);
        if !found.is_some_and(|s| s.0 == key) {
            return Err(stale());
        }
        // The write lock makes take-and-restore atomic; borrowers keep the Arc alive.
        let slot = table.slots[index].take().ok_or_else(stale)?;
        match Arc::try_unwrap(slot.1) {
            Ok(mutex) => {
                table.free.push(index);
                Ok(mutex.into_inner().unwrap_or_else(PoisonError::into_inner))
            }
            Err(arc) => {
                table.slots[index] = Some((key, arc));
                Err(Error("object is currently borrowed".into()))
            }
        }
    }

    fn lookup(&self, handle: Handle<T>) -> Result<Arc<Mutex<T>>, Error> {
        let key = handle.key();
        let table = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let index = usize::try_from(key as u32).map_err(|_| stale())?;
        let found = table.slots.get(index).and_then(Option::as_ref);
        let (_, object) = found.filter(|s| s.0 == key).ok_or_else(stale)?;
        Ok(Arc::clone(object))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Player(f32);
    impl CSharpObject for Player {
        const NAME: &'static str = "Player";
    }
    struct Bare;
    impl CSharpObject for Bare {
        const NAME: &'static str = "Bare";
    }
    impl CSharpObject for Arc<()> {
        const NAME: &'static str = "Tracked";
    }

    #[test]
    fn basic_use_and_trait_bounds() {
        fn assert_traits<T: Copy + Clone + fmt::Debug + Eq + Hash>() {}
        assert_traits::<Handle<Bare>>();
        let s = ObjectStore::new();
        let h = s.insert(Player(100.)).unwrap();
        s.with_mut(h, |p| p.0 -= 25.).unwrap();
        assert_eq!(s.with(h, |p| p.0).unwrap(), 75.);
        let copy = h;
        assert_eq!(copy, h);
        assert_eq!(Handle::<Player>::from_key(h.key()).key(), h.key());
        assert_eq!(s.clone().with(h, |_| 7).unwrap(), 7);
        assert_eq!(s.remove(h).unwrap().0, 75.);
        assert!(s.with(h, |_| ()).is_err() && s.with_mut(h, |_| ()).is_err());
        assert!(s.remove(h).is_err());
    }

    #[test]
    fn stale_and_foreign_handles_fail_without_touching_slots() {
        let (a, b) = (ObjectStore::new(), ObjectStore::new());
        let first = a.insert(Player(1.)).unwrap();
        let foreign = b.insert(Player(2.)).unwrap();
        assert!(a.with(foreign, |_| ()).is_err() && a.with_mut(foreign, |_| ()).is_err());
        assert!(a.remove(foreign).is_err() && b.with(first, |_| ()).is_err());
        assert_eq!(b.remove(foreign).unwrap().0, 2.);
        assert_eq!(a.remove(first).unwrap().0, 1.);
        let reused = a.insert(Player(3.)).unwrap();
        assert_eq!(reused.key() as u32, first.key() as u32);
        assert_ne!(reused.key(), first.key());
        assert!(a.with(first, |_| ()).is_err() && a.with_mut(first, |_| ()).is_err());
        assert!(a.remove(first).is_err());
        assert_eq!(a.with(reused, |p| p.0).unwrap(), 3.);
        assert_eq!(a.remove(reused).unwrap().0, 3.);
    }

    #[test]
    fn removal_and_last_store_drop_release_values() {
        let token = Arc::new(());
        let s = ObjectStore::new();
        let clone = s.clone();
        let h1 = s.insert(Arc::clone(&token)).unwrap();
        let _kept = s.insert(Arc::clone(&token)).unwrap();
        let removed = s.remove(h1).unwrap();
        assert_eq!(Arc::strong_count(&token), 3);
        drop(removed);
        assert_eq!(Arc::strong_count(&token), 2);
        drop(s);
        assert_eq!(Arc::strong_count(&token), 2);
        drop(clone);
        assert_eq!(Arc::strong_count(&token), 1);
    }

    #[test]
    fn conflicts_fail_cleanly_and_other_objects_stay_usable() {
        let s = ObjectStore::new();
        let a = s.insert(Player(10.)).unwrap();
        let b = s.insert(Player(20.)).unwrap();
        s.with_mut(a, |p| {
            assert!(s.with(a, |_| ()).is_err() && s.remove(a).is_err());
            s.with_mut(b, |q| q.0 += 1.).unwrap();
            assert_eq!(s.remove(b).unwrap().0, 21.);
            p.0 += 5.;
        })
        .unwrap();
        assert_eq!(s.with(a, |p| p.0).unwrap(), 15.);
        let c = s.insert(Player(30.)).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| s.with(c, |_| (barrier.wait(), barrier.wait())).unwrap());
            barrier.wait();
            assert!(s.with(c, |_| ()).is_err() && s.remove(c).is_err());
            barrier.wait();
        });
        assert_eq!(s.remove(c).unwrap().0, 30.);
    }

    #[test]
    fn panic_poisons_only_that_object_and_remove_recovers_it() {
        let s = ObjectStore::new();
        let bad = s.insert(Player(5.)).unwrap();
        let good = s.insert(Player(6.)).unwrap();
        assert!(catch_unwind(AssertUnwindSafe(|| s.with_mut(bad, |_| panic!()))).is_err());
        assert!(s.with(bad, |_| ()).unwrap_err().0.contains("panic"));
        assert!(s.with_mut(bad, |_| ()).is_err());
        s.with_mut(good, |p| p.0 += 1.).unwrap();
        assert_eq!(s.with(good, |p| p.0).unwrap(), 7.);
        assert_eq!(s.remove(bad).unwrap().0, 5.);
        let fresh = s.insert(Player(8.)).unwrap();
        assert_eq!(s.with(fresh, |p| p.0).unwrap(), 8.);
    }
}
