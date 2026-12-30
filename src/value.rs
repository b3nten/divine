//! Derive support and the schema shared by Rust codecs and generated C# code.
use crate::Error;
use crate::interop::{Arg, Cursor, Wire};
use std::{any::TypeId, collections::BTreeMap};

/// A named value passed field-by-field to C#. Use `#[derive(CSharpType)]`.
pub trait CSharpType: Sized + 'static {
    #[doc(hidden)]
    const NAME: &'static str;
    #[doc(hidden)]
    const FIELDS: &'static [Field];
    #[doc(hidden)]
    fn write_fields(&self, out: &mut Vec<u8>) -> Result<(), Error>;
    #[doc(hidden)]
    fn read_fields(cursor: &mut Cursor<'_>) -> Result<Self, Error>;
}

#[derive(Clone, Copy)]
pub struct Field {
    pub name: &'static str,
    pub ty: ValueType,
}

#[derive(Clone, Copy)]
pub struct ValueType {
    pub name: &'static str,
    pub tag: u8,
    pub fields: &'static [Field],
    pub(crate) object: bool,
    pub rust_id: fn() -> TypeId,
}

impl ValueType {
    pub(crate) const fn of<T: Wire>() -> Self {
        Self {
            name: T::CSHARP,
            tag: T::TAG,
            fields: T::FIELDS,
            object: T::OBJECT,
            rust_id: TypeId::of::<T>,
        }
    }

    pub(crate) fn schema(&self) -> String {
        let mut out = String::new();
        self.append_schema(&mut out);
        out
    }

    fn append_schema(&self, out: &mut String) {
        if self.object {
            out.push('@');
            out.push_str(self.name);
            return;
        }
        if self.tag != b'S' {
            out.push(char::from(self.tag));
            return;
        }
        out.push_str(self.name);
        out.push('{');
        for (index, field) in self.fields.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str(field.name);
            out.push(':');
            field.ty.append_schema(out);
        }
        out.push('}');
    }
}

#[derive(Clone, Default)]
pub(crate) struct Structs(BTreeMap<&'static str, ValueType>);

impl Structs {
    pub fn iter(&self) -> impl Iterator<Item = &ValueType> {
        self.0.values()
    }

    pub fn register_object(&mut self, ty: ValueType) -> Result<(), Error> {
        if self.0.contains_key(ty.name) {
            return Err(Error(format!(
                "conflicting Rust types map to RustCS.{}",
                ty.name
            )));
        }
        self.0.insert(ty.name, ty);
        Ok(())
    }

    pub fn register(&mut self, types: impl IntoIterator<Item = ValueType>) -> Result<(), Error> {
        // Stage new names separately: a failed nested registration must not
        // change either generated source or the plugin compilation cache key.
        let mut pending = BTreeMap::new();
        let mut stack: Vec<_> = types.into_iter().filter(|t| t.tag == b'S').collect();
        while let Some(ty) = stack.pop() {
            if let Some(existing) = self.0.get(ty.name).or_else(|| pending.get(ty.name)) {
                if (ty.rust_id)() != (existing.rust_id)() {
                    return Err(Error(format!(
                        "conflicting Rust types map to RustCS.{}",
                        ty.name
                    )));
                }
                continue;
            }
            if ty.object {
                return Err(Error(format!(
                    "register_object_type::<{}>() before binding handles",
                    ty.name
                )));
            }
            pending.insert(ty.name, ty);
            stack.extend(ty.fields.iter().map(|f| f.ty).filter(|t| t.tag == b'S'));
        }
        self.0.append(&mut pending);
        Ok(())
    }

    pub fn require(&self, ty: ValueType) -> Result<(), Error> {
        if ty.tag == b'S'
            && !self
                .0
                .get(ty.name)
                .is_some_and(|t| (t.rust_id)() == (ty.rust_id)())
        {
            return Err(Error(format!(
                "{} is not registered for this plugin; register_type before load",
                ty.name
            )));
        }
        Ok(())
    }
}

pub const fn field<T: Arg>(name: &'static str) -> Field {
    assert!(
        !T::OBJECT,
        "handles cannot be embedded in CSharpType fields"
    );
    Field {
        name,
        ty: ValueType::of::<T>(),
    }
}

pub fn write_field<T: Arg>(value: &T, out: &mut Vec<u8>) -> Result<(), Error> {
    value.write(out)
}

pub fn read_field<T: Arg>(cursor: &mut Cursor<'_>) -> Result<T, Error> {
    T::read(cursor)
}
