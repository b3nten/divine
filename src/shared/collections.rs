//! One plugin owns all backing buffers. Only checked, fixed-width values
//! cross the callback boundary. No pointers escape the store's lock.
use super::{SharedValues, allocate};
use crate::{
    AssetId, CSharpPod, EntityId, Error, StringId,
    interop::{Cursor, Wire},
    value::ValueType,
};
use std::{collections::HashMap, hash::Hash};

/// An opaque shared vector or map. Copies alias the same storage.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CollectionId(pub(crate) u64);
impl crate::batch::PodField for CollectionId {}

// Keep the codec sealed. In particular, arbitrary CSharpType codecs may
// contain variable-length fields and cannot be indexed by a fixed stride.
mod sealed {
    use super::*;
    use std::sync::Arc;

    pub trait Codec: Sized {
        type Storage: Wire + Copy;
        fn pack(self, values: &SharedValues) -> Result<Self::Storage, Error>;
        fn unpack(
            value: Self::Storage,
            strings: &HashMap<StringId, Arc<str>>,
        ) -> Result<Self, Error>;
    }

    pub trait Key {}
    pub trait Fixed: Wire + Copy {}
    impl<T: CSharpPod> Fixed for T {}
    impl<T: Fixed> Codec for T {
        type Storage = Self;
        fn pack(self, _: &SharedValues) -> Result<T, Error> {
            Ok(self)
        }
        fn unpack(value: T, _: &HashMap<StringId, Arc<str>>) -> Result<T, Error> {
            Ok(value)
        }
    }

    impl Codec for String {
        type Storage = StringId;
        fn pack(self, values: &SharedValues) -> Result<StringId, Error> {
            values.intern(&self)
        }
        fn unpack(value: StringId, strings: &HashMap<StringId, Arc<str>>) -> Result<Self, Error> {
            if value == StringId::default() {
                return Ok(String::new());
            }
            strings
                .get(&value)
                .map(ToString::to_string)
                .ok_or_else(|| Error::new("unknown or foreign shared string"))
        }
    }
}

/// A collection element. Rust strings are interned as SharedString keys.
pub trait CollectionValue: sealed::Codec {}
impl<T: sealed::Codec> CollectionValue for T {}

/// Keys have a canonical byte representation for equality and hashing.
pub trait CollectionKey: sealed::Key + CollectionValue + Eq + Hash {}

macro_rules! keys {
    ($($ty:ty),*) => {$(
        impl sealed::Fixed for $ty {}
        impl sealed::Key for $ty {}
        impl CollectionKey for $ty {}
    )*};
}
keys!(i32, u32, i64, u64, bool, StringId, EntityId, AssetId);
impl sealed::Key for String {}
impl CollectionKey for String {}
impl sealed::Fixed for f32 {}
impl sealed::Fixed for f64 {}

fn element<T: CollectionValue>() -> String {
    format!(
        "{}:{}",
        size_of::<T::Storage>(),
        ValueType::of::<T::Storage>().schema()
    )
}

fn encode<T: CollectionValue>(values: &SharedValues, value: T) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::with_capacity(size_of::<T::Storage>());
    value.pack(values)?.write(&mut bytes)?;
    if bytes.len() != size_of::<T::Storage>() {
        return Err(Error::new("invalid shared element size"));
    }
    Ok(bytes)
}

fn decode<T: CollectionValue>(store: &super::Store, bytes: &[u8]) -> Result<T, Error> {
    let mut input = Cursor::new(bytes);
    let value = T::Storage::read(&mut input)?;
    if !input.is_empty() {
        return Err(invalid());
    }
    T::unpack(value, &store.strings)
}

fn vec_shape<T: CollectionValue>() -> String {
    format!("V{}", element::<T>())
}
fn map_shape<K: CollectionKey, V: CollectionValue>() -> String {
    format!("M{}|{}", element::<K>(), element::<V>())
}

enum Data {
    Vector(Vec<u8>),
    Map(HashMap<Vec<u8>, Vec<u8>>),
}

pub(super) struct Collection {
    shape: String,
    key: usize,
    width: usize,
    // Validated byte offsets in one element. True denotes a collection edge.
    references: Vec<(usize, bool)>,
    data: Data,
}

fn invalid() -> Error {
    Error::new("invalid shared collection operation or payload")
}

fn missing() -> Error {
    Error::new("uninitialized, released or foreign collection")
}

fn width(part: &str) -> Result<usize, Error> {
    let (size, schema) = part.split_once(':').ok_or_else(invalid)?;
    let width = size.parse::<usize>().map_err(|_| invalid())?;
    if schema.is_empty() || !(1..=i32::MAX as usize).contains(&width) {
        return Err(invalid());
    }
    Ok(width)
}

fn references<T: CollectionValue>() -> Vec<(usize, bool)> {
    fn walk(ty: ValueType, start: usize, refs: &mut Vec<(usize, bool)>) {
        if matches!(ty.tag, b't' | b'k') {
            refs.push((start, ty.tag == b'k'));
        } else if let Some(pod) = ty.pod {
            for (field, offset) in ty.fields.iter().zip(pod.offsets) {
                walk(field.ty, start + offset, refs);
            }
        }
    }
    let mut refs = Vec::new();
    walk(ValueType::of::<T::Storage>(), 0, &mut refs);
    refs
}

impl Collection {
    pub(super) fn trace(&self, collections_only: bool, mut visit: impl FnMut(u64)) {
        let string_keys = !collections_only && self.shape.starts_with("M8:t|");
        if !string_keys
            && !self
                .references
                .iter()
                .any(|(_, edge)| !collections_only || *edge)
        {
            return;
        }
        let mut scan = |key: &[u8], value: &[u8]| {
            if string_keys && key.len() == 8 {
                visit(u64::from_le_bytes(key.try_into().unwrap()));
            }
            for &(offset, edge) in &self.references {
                if !collections_only || edge {
                    let raw = u64::from_le_bytes(value[offset..offset + 8].try_into().unwrap());
                    if raw != 0 {
                        visit(raw);
                    }
                }
            }
        };
        match &self.data {
            Data::Vector(bytes) => {
                for value in bytes.chunks_exact(self.width) {
                    scan(&[], value);
                }
            }
            Data::Map(map) => {
                for (key, value) in map {
                    scan(key, value);
                }
            }
        }
    }

    fn new(shape: String, cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        let (key, width, data) = if let Some(value) = shape.strip_prefix('V') {
            (0, width(value)?, Data::Vector(Vec::new()))
        } else if let Some(pair) = shape.strip_prefix('M') {
            let (k, v) = pair.split_once('|').ok_or_else(invalid)?;
            (width(k)?, width(v)?, Data::Map(HashMap::new()))
        } else {
            return Err(invalid());
        };
        let mut references = Vec::new();
        let mut end = 0;
        while !cursor.is_empty() {
            let offset = u32::read(cursor)? as usize;
            let edge = bool::read(cursor)?;
            if offset < end || !offset.is_multiple_of(8) || offset + 8 > width {
                return Err(invalid());
            }
            end = offset + 8;
            references.push((offset, edge));
        }
        Ok(Self {
            references,
            shape,
            key,
            width,
            data,
        })
    }

    fn check(&self, shape: &str) -> Result<(), Error> {
        if self.shape == shape {
            Ok(())
        } else {
            Err(Error::new("shared collection type mismatch"))
        }
    }

    fn vector<T: CollectionValue>(shared: &SharedValues, values: Vec<T>) -> Result<Self, Error> {
        let mut bytes = Vec::with_capacity(values.len() * size_of::<T::Storage>());
        for value in values {
            value.pack(shared)?.write(&mut bytes)?;
        }
        Ok(Self {
            references: references::<T>(),
            shape: vec_shape::<T>(),
            key: 0,
            width: size_of::<T::Storage>(),
            data: Data::Vector(bytes),
        })
    }

    fn map<K: CollectionKey, V: CollectionValue>(
        shared: &SharedValues,
        values: HashMap<K, V>,
    ) -> Result<Self, Error> {
        let mut map = HashMap::with_capacity(values.len());
        for (k, v) in values {
            map.insert(encode(shared, k)?, encode(shared, v)?);
        }
        Ok(Self {
            references: references::<V>(),
            shape: map_shape::<K, V>(),
            key: size_of::<K::Storage>(),
            width: size_of::<V::Storage>(),
            data: Data::Map(map),
        })
    }

    fn dispatch(&mut self, op: u8, payload: &[u8]) -> Result<Vec<u8>, Error> {
        let width = self.width;
        match (&mut self.data, op) {
            (data, 11) if payload.is_empty() => {
                let count = match data {
                    Data::Vector(v) => v.len() / width,
                    Data::Map(m) => m.len(),
                };
                let count = i32::try_from(count).map_err(|_| invalid())?;
                return Ok(count.to_le_bytes().to_vec());
            }
            (Data::Vector(v), 12) if payload.len().is_multiple_of(width) => {
                v.extend_from_slice(payload)
            }
            (Data::Vector(v), 13..=15) if payload.len() == 4 + if op == 14 { width } else { 0 } => {
                let index = u32::from_le_bytes(payload[..4].try_into().unwrap()) as usize;
                if index >= v.len() / width {
                    return Err(Error::new("shared vector index out of bounds"));
                }
                let range = index * width..(index + 1) * width;
                match op {
                    13 => return Ok(v[range].to_vec()),
                    14 => v[range].copy_from_slice(&payload[4..]),
                    _ => {
                        v.drain(range);
                    }
                }
            }
            (Data::Map(m), 16 | 22)
                if payload.len() == self.key + width
                    || (op == 22 && payload.len().is_multiple_of(self.key + width)) =>
            {
                for pair in payload.chunks_exact(self.key + width) {
                    let (key, value) = pair.split_at(self.key);
                    m.insert(key.to_vec(), value.to_vec());
                }
            }
            (Data::Map(m), 23) if payload.is_empty() => {
                let mut out = vec![1];
                for (key, value) in m {
                    out.extend_from_slice(key);
                    out.extend_from_slice(value);
                }
                return Ok(out);
            }
            (Data::Map(m), 17) if payload.len() == self.key => {
                let Some(value) = m.get(payload) else {
                    return Ok(vec![0]);
                };
                let mut out = vec![1];
                out.extend_from_slice(value);
                return Ok(out);
            }
            (Data::Map(m), 18) if payload.len() == self.key => {
                return Ok(vec![m.remove(payload).is_some() as u8]);
            }
            (Data::Vector(v), 19) if payload.is_empty() => v.clear(),
            (Data::Map(m), 19) if payload.is_empty() => m.clear(),
            (data, 21) if payload.is_empty() => {
                let mut out = vec![1]; // even an empty snapshot needs a nonempty reply
                match data {
                    Data::Vector(v) => out.extend_from_slice(v),
                    Data::Map(m) => {
                        for key in m.keys() {
                            out.extend_from_slice(key);
                        }
                    }
                }
                return Ok(out);
            }
            _ => return Err(invalid()),
        }
        Ok(vec![1])
    }
}

impl SharedValues {
    fn insert(&self, collection: Collection) -> Result<CollectionId, Error> {
        let id = CollectionId(allocate()?);
        self.0.lock().unwrap().collections.insert(id, collection);
        Ok(id)
    }

    fn replace(&self, id: CollectionId, collection: Collection) -> Result<(), Error> {
        let mut store = self.0.lock().unwrap();
        let old = store.collections.get_mut(&id).ok_or_else(missing)?;
        old.check(&collection.shape)?;
        *old = collection;
        store.changed(id);
        Ok(())
    }

    /// Create a shared vector from Rust values.
    pub fn insert_vec<T: CollectionValue>(&self, values: Vec<T>) -> Result<CollectionId, Error> {
        self.insert(Collection::vector(self, values)?)
    }

    /// Replace the contents of a matching vector, keeping its key.
    pub fn replace_vec<T: CollectionValue>(
        &self,
        id: CollectionId,
        values: Vec<T>,
    ) -> Result<(), Error> {
        self.replace(id, Collection::vector(self, values)?)
    }

    /// Copy a typed snapshot of a shared vector.
    pub fn vec<T: CollectionValue>(&self, id: CollectionId) -> Result<Vec<T>, Error> {
        let store = self.0.lock().unwrap();
        let collection = store.collections.get(&id).ok_or_else(missing)?;
        collection.check(&vec_shape::<T>())?;
        let Data::Vector(bytes) = &collection.data else {
            return Err(invalid());
        };
        bytes
            .chunks_exact(collection.width)
            .map(|chunk| decode(&store, chunk))
            .collect()
    }

    /// Create a shared map from Rust values.
    pub fn insert_map<K: CollectionKey, V: CollectionValue>(
        &self,
        values: HashMap<K, V>,
    ) -> Result<CollectionId, Error> {
        self.insert(Collection::map(self, values)?)
    }

    /// Replace the contents of a matching map, keeping its key.
    pub fn replace_map<K: CollectionKey, V: CollectionValue>(
        &self,
        id: CollectionId,
        values: HashMap<K, V>,
    ) -> Result<(), Error> {
        self.replace(id, Collection::map(self, values)?)
    }

    /// Copy a typed snapshot of a shared map.
    pub fn map<K: CollectionKey, V: CollectionValue>(
        &self,
        id: CollectionId,
    ) -> Result<HashMap<K, V>, Error> {
        let store = self.0.lock().unwrap();
        let collection = store.collections.get(&id).ok_or_else(missing)?;
        collection.check(&map_shape::<K, V>())?;
        let Data::Map(map) = &collection.data else {
            return Err(invalid());
        };
        map.iter()
            .map(|(k, v)| Ok((decode(&store, k)?, decode(&store, v)?)))
            .collect()
    }

    /// Invalidate every copy of this collection key.
    pub fn release(&self, id: CollectionId) -> Result<(), Error> {
        let mut store = self.0.lock().unwrap();
        store.collections.remove(&id).ok_or_else(missing)?;
        store.changed(id);
        Ok(())
    }

    pub(super) fn collection_request(&self, op: u8, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        let mut cursor = Cursor::new(bytes);
        let id = CollectionId(u64::read(&mut cursor)?);
        let shape = String::read(&mut cursor)?;
        if op == 10 && id.0 == 0 {
            let id = self.insert(Collection::new(shape, &mut cursor)?)?;
            return Ok(id.0.to_le_bytes().to_vec());
        }
        let mut store = self.0.lock().unwrap();
        let collection = store.collections.get_mut(&id).ok_or_else(missing)?;
        collection.check(&shape)?;
        if op == 20 && cursor.is_empty() {
            store.collections.remove(&id);
            store.changed(id);
            return Ok(vec![1]);
        }
        let result = collection.dispatch(op, cursor.rest())?;
        if matches!(op, 14..=16 | 19)
            || (op == 18 && result[0] == 1)
            || (matches!(op, 12 | 22) && !cursor.is_empty())
        {
            store.changed(id);
        }
        Ok(result)
    }
}
