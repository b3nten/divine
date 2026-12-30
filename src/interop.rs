//! Typed host functions: wire codec, traits and registry.
//!
//! `managed/interop.md` defines the format. A request carries the function
//! name, the expected return tag, the argument count and tagged arguments. A
//! response carries a return tag and its value. Numbers are little endian and
//! strings are UTF-8 prefixed by a signed 32-bit byte length.

#![forbid(unsafe_code)]

use crate::{
    CSharpObject, CSharpType, Error, Handle, ObjectStore,
    value::{Field, Structs, ValueType},
};
pub use sealed::Cursor;
pub(crate) use sealed::{Arg, Wire};
use sealed::{Args, Ret};
use std::{
    any::Any,
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

/// Codec machinery shared by built-in values and derived Rust structs.
mod sealed {
    use super::{Error, Field, ValueType, finish, mismatch};

    /// A bounds-checked read position in a wire payload.
    pub struct Cursor<'a> {
        bytes: &'a [u8],
    }

    impl<'a> Cursor<'a> {
        pub fn new(bytes: &'a [u8]) -> Self {
            Self { bytes }
        }

        pub fn is_empty(&self) -> bool {
            self.bytes.is_empty()
        }

        pub fn rest(&self) -> &'a [u8] {
            self.bytes
        }

        pub fn byte(&mut self) -> Option<u8> {
            let (&first, rest) = self.bytes.split_first()?;
            self.bytes = rest;
            Some(first)
        }

        pub fn take(&mut self, len: usize) -> Option<&'a [u8]> {
            if len > self.bytes.len() {
                return None;
            }
            let (head, rest) = self.bytes.split_at(len);
            self.bytes = rest;
            Some(head)
        }
    }

    /// A value with a wire tag and a C# keyword.
    pub trait Wire: Sized + 'static {
        const FIELDS: &'static [Field] = &[];
        const OBJECT: bool = false;
        const POD: Option<crate::batch::PodLayout> = None;
        const TAG: u8;
        const CSHARP: &'static str;
        fn write(&self, out: &mut Vec<u8>) -> Result<(), Error>;
        fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error>;
    }

    /// Wire types accepted as arguments. `()` is excluded because C# has no
    /// `void` parameter.
    pub trait Arg: Wire {}

    /// Wire types accepted as return values (scalar types plus `()`).
    pub trait Ret: Wire {
        fn encode_response(self, out: &mut Vec<u8>) -> Result<(), Error> {
            ValueType::of::<Self>().write_tag(out)?;
            self.write(out)
        }

        fn decode_response(bytes: &[u8]) -> Result<Self, Error> {
            let mut cursor = Cursor::new(bytes);
            let tag = cursor
                .byte()
                .ok_or_else(|| Error("empty response".into()))?;
            if tag != Self::TAG {
                return Err(Error(format!(
                    "response type mismatch: {}",
                    mismatch(Self::TAG, Self::CSHARP, tag)
                )));
            }
            ValueType::of::<Self>().check_schema(&mut cursor)?;
            let value = Self::read(&mut cursor)?;
            finish(&cursor, "response")?;
            Ok(value)
        }
    }

    /// Codec for argument tuples: `()` and 1 to 4 element tuples of `Arg`.
    pub trait Args: Sized {
        const TYPES: &'static [ValueType];
        fn encode(&self, out: &mut Vec<u8>) -> Result<(), Error>;
        fn decode(bytes: &[u8]) -> Result<Self, Error>;
    }
}

/// Argument tuples accepted by host functions: `()` and 1 to 4 element tuples
/// of scalars, owned strings or structs deriving [`CSharpType`].
pub trait Arguments: Args {}

impl<T: Args> Arguments for T {}

/// Return types: `()`, `bool`, `i32`, `u32`, `i64`, `u64`, `f32`, `f64` or
/// `String`, `PodBool`, `EntityId` and structs deriving [`CSharpType`].
pub trait ReturnValue: Ret {}

impl<T: Ret> ReturnValue for T {}

/// A typed host function, inferred for `Fn` closures and function pointers
/// with 0 to 4 typed arguments that are `Send + Sync + 'static`.
pub trait HostFunction<A, R>: Send + Sync + 'static {
    /// Calls the function directly with decoded arguments.
    fn call(&self, args: A) -> R;
}

/// A registered host function: maps tagged argument bytes to response bytes.
type Handler = Arc<dyn Fn(&[u8]) -> Result<Vec<u8>, Error> + Send + Sync>;

/// Metadata for one generated C# method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Signature {
    /// Original Rust name.
    pub name: String,
    /// PascalCase C# method name.
    pub method: String,
    /// C# keywords of the parameters, in order.
    pub args: Vec<&'static str>,
    /// C# keyword of the return type.
    pub result: &'static str,
}

#[derive(Clone)]
struct Entry {
    signature: Signature,
    result_type: ValueType,
    handler: Handler,
}

/// A set of uniquely named host functions, snapshotted for each script load.
#[derive(Clone, Default)]
pub(crate) struct Registry {
    pub(crate) ecs: bool,
    pub(crate) binding_source: String,
    pub(crate) shared: crate::SharedValues,
    pub(crate) native_resources: std::collections::BTreeSet<&'static str>,
    pub(crate) native_pods: std::collections::BTreeSet<&'static str>,
    // Keyed by original name so signatures are always in a stable order.
    entries: BTreeMap<String, Entry>,
    structs: Structs,
    stores: BTreeMap<&'static str, Arc<dyn Any + Send + Sync>>,
}

impl Registry {
    pub(crate) fn pod_descriptor<T: crate::CSharpPod>(&self) -> Result<&str, Error> {
        self.structs.pod_descriptor::<T>()
    }

    pub(crate) fn register_type<T: CSharpType>(&mut self) -> Result<(), Error> {
        self.structs.register([ValueType::of::<T>()])
    }

    pub(crate) fn register_object_type<T: ObjectMethods>(
        &mut self,
    ) -> Result<ObjectStore<T>, Error> {
        if let Some(store) = self.stores.get(T::NAME) {
            return store
                .downcast_ref::<ObjectStore<T>>()
                .cloned()
                .ok_or_else(|| Error(format!("conflicting Rust types map to RustCS.{}", T::NAME)));
        }
        // Register on a snapshot so a name collision in the last method
        // doesn't leave half an object type in the host's generated source.
        let mut staged = self.clone();
        let store = ObjectStore::<T>::new();
        staged
            .structs
            .register_object(ValueType::of::<Handle<T>>())?;
        staged.stores.insert(T::NAME, Arc::new(store.clone()));
        T::bind(&mut Methods {
            registry: &mut staged,
            store: &store,
        })?;
        *self = staged;
        Ok(store)
    }

    pub(crate) fn methods(&self, name: &str) -> impl Iterator<Item = &Signature> {
        let prefix = format!("@{name}.");
        self.entries
            .range(prefix.clone()..)
            .take_while(move |(key, _)| key.starts_with(&prefix))
            .map(|(_, entry)| &entry.signature)
    }

    pub(crate) fn structs(&self) -> impl Iterator<Item = &ValueType> {
        self.structs.iter()
    }

    pub(crate) fn check_call<R: ReturnValue, A: Arguments>(&self, _args: &A) -> Result<(), Error> {
        for ty in A::TYPES.iter().copied().chain([ValueType::of::<R>()]) {
            self.structs.require(ty)?;
        }
        Ok(())
    }

    /// Registers a typed host function under a unique lower_snake_case name.
    pub(crate) fn register<A: Arguments, R: ReturnValue>(
        &mut self,
        name: &str,
        f: impl HostFunction<A, R>,
    ) -> Result<(), Error> {
        let method = method_name(name)?;
        if let Some(existing) = self.entries.values().find(|entry| {
            !entry.signature.name.starts_with('@') && entry.signature.method == method
        }) {
            return Err(Error(format!(
                "host function `{name}` collides with `{}` (method `{method}`)",
                existing.signature.name
            )));
        }
        let result_type = ValueType::of::<R>();
        self.structs
            .register(A::TYPES.iter().copied().chain([result_type]))?;
        let signature = Signature {
            name: name.to_owned(),
            method,
            args: A::TYPES.iter().map(|ty| ty.name).collect(),
            result: R::CSHARP,
        };
        let handler: Handler = Arc::new(move |bytes| encode_response(f.call(A::decode(bytes)?)));
        self.entries.insert(
            name.to_owned(),
            Entry {
                signature,
                result_type,
                handler,
            },
        );
        Ok(())
    }

    /// Invokes a registered function with a complete wire request.
    ///
    /// Return type, argument count and argument tags are checked before the
    /// callback runs. A panic in the callback is reported as an error.
    pub(crate) fn invoke(&self, request: &[u8]) -> Result<Vec<u8>, Error> {
        if let Some(data) = request.strip_prefix(&[255; 4]) {
            return self.shared.request(data);
        }
        let mut cursor = Cursor::new(request);
        let name = read_string(&mut cursor).map_err(|e| Error(format!("invalid request: {e}")))?;
        let return_tag = cursor
            .byte()
            .ok_or_else(|| Error("invalid request: missing return tag".into()))?;
        if !is_return_tag(return_tag) {
            return Err(Error(format!(
                "invalid request: unknown return tag {}",
                describe_tag(return_tag)
            )));
        }
        let entry = self
            .entries
            .get(&name)
            .ok_or_else(|| Error(format!("unknown host function `{name}`")))?;
        if return_tag != entry.result_type.tag {
            return Err(Error(format!(
                "host function `{name}` returns {}, but the request expects {}",
                describe_tag(entry.result_type.tag),
                describe_tag(return_tag)
            )));
        }
        entry.result_type.check_schema(&mut cursor)?;
        let arg_count = cursor
            .byte()
            .ok_or_else(|| Error("invalid request: missing argument count".into()))?;
        let expected = entry.signature.args.len();
        let provided = usize::from(arg_count);
        if provided != expected {
            let plural = if expected == 1 { "" } else { "s" };
            return Err(Error(format!(
                "host function `{name}` takes {expected} argument{plural}, but {provided} {} provided",
                if provided == 1 { "was" } else { "were" }
            )));
        }

        let args = cursor.rest();
        match catch_unwind(AssertUnwindSafe(|| (entry.handler.as_ref())(args))) {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(error)) => Err(Error(format!("host function `{name}`: {error}"))),
            Err(payload) => {
                let detail = panic_message(payload.as_ref());
                if !payload.is::<String>() && !payload.is::<&str>() {
                    // Dropping an arbitrary panic payload can run user code.
                    std::mem::forget(payload);
                }
                Err(Error(format!("host function `{name}` panicked: {detail}")))
            }
        }
    }

    /// Registered signatures in ascending order of original Rust name.
    pub(crate) fn signatures(&self) -> impl Iterator<Item = &Signature> {
        self.entries
            .values()
            .filter(|entry| !entry.signature.name.starts_with('@'))
            .map(|entry| &entry.signature)
    }
}

/// Generated by `#[csharp]` on an inherent implementation.
pub trait ObjectMethods: CSharpObject {
    fn bind(methods: &mut Methods<'_, Self>) -> Result<(), Error>;
}

pub struct Methods<'a, T: CSharpObject> {
    registry: &'a mut Registry,
    store: &'a ObjectStore<T>,
}

impl<T: CSharpObject> Methods<'_, T> {
    pub fn add<A: Arguments, R: ReturnValue>(
        &mut self,
        name: &str,
        f: impl Fn(&mut T, A) -> R + Send + Sync + 'static,
    ) -> Result<(), Error> {
        let method = pascal_case(name);
        if !is_lower_snake_case(name)
            || method == T::NAME
            || matches!(
                method.as_str(),
                "Equals"
                    | "Finalize"
                    | "GetHashCode"
                    | "GetType"
                    | "MemberwiseClone"
                    | "ReferenceEquals"
                    | "ToString"
            )
        {
            return Err(Error(format!("invalid object method {}.{name}", T::NAME)));
        }
        if A::TYPES.len() > 3 {
            return Err(Error("expected at most three method arguments".into()));
        }
        let key = format!("@{}.{name}", T::NAME);
        let result_type = ValueType::of::<R>();
        self.registry
            .structs
            .register(A::TYPES.iter().copied().chain([result_type]))?;
        let signature = Signature {
            name: key.clone(),
            method,
            args: std::iter::once(T::NAME)
                .chain(A::TYPES.iter().map(|ty| ty.name))
                .collect(),
            result: R::CSHARP,
        };
        let store = self.store.clone();
        let handler: Handler = Arc::new(move |bytes| {
            let mut cursor = Cursor::new(bytes);
            let handle = read_tagged::<Handle<T>>(&mut cursor, 0)?;
            let args = A::decode(cursor.rest())?;
            let result = store.with_mut(handle, |object| f(object, args))?;
            encode_response(result)
        });
        self.registry.entries.insert(
            key,
            Entry {
                signature,
                result_type,
                handler,
            },
        );
        Ok(())
    }
}

/// Encodes a wire request: name, expected return tag, argument count and args.
pub(crate) fn request<R: ReturnValue>(name: &str, args: impl Arguments) -> Result<Vec<u8>, Error> {
    fn encode<R: ReturnValue, A: Arguments>(name: &str, args: A) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        write_string(&mut out, name)?;
        ValueType::of::<R>().write_tag(&mut out)?;
        let count = u8::try_from(A::TYPES.len())
            .map_err(|_| Error("too many arguments for the wire format".into()))?;
        out.push(count);
        args.encode(&mut out)?;
        Ok(out)
    }
    encode::<R, _>(name, args)
}

/// Decodes a complete wire response as `R`.
pub(crate) fn response<R: ReturnValue>(bytes: &[u8]) -> Result<R, Error> {
    R::decode_response(bytes)
}

fn encode_response<R: Ret>(value: R) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    value.encode_response(&mut out)?;
    Ok(out)
}

macro_rules! host_function {
    ($(($T:ident, $arg:ident)),* $(,)?) => {
        impl<F, $($T: Arg,)* R: Ret> HostFunction<($($T,)*), R> for F
        where
            F: Fn($($T),*) -> R + Send + Sync + 'static,
        {
            fn call(&self, ($($arg,)*): ($($T,)*)) -> R {
                self($($arg),*)
            }
        }
    };
}

host_function!();
host_function!((A, a));
host_function!((A, a), (B, b));
host_function!((A, a), (B, b), (C, c));
host_function!((A, a), (B, b), (C, c), (D, d));

impl Args for () {
    const TYPES: &'static [ValueType] = &[];

    fn encode(&self, _out: &mut Vec<u8>) -> Result<(), Error> {
        Ok(())
    }

    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        finish(&Cursor::new(bytes), "arguments")
    }
}

macro_rules! impl_args {
    ($(($T:ident, $index:tt)),+ $(,)?) => {
        impl<$($T: Arg),+> Args for ($($T,)+) {
            const TYPES: &'static [ValueType] = &[$(ValueType::of::<$T>()),+];

            fn encode(&self, out: &mut Vec<u8>) -> Result<(), Error> {
                $(write_tagged(&self.$index, out)?;)+
                Ok(())
            }

            fn decode(bytes: &[u8]) -> Result<Self, Error> {
                let mut cursor = Cursor::new(bytes);
                // Tuple expressions evaluate left to right, so each argument
                // reads its tag and value from the shared cursor in order.
                let values = ($(read_tagged::<$T>(&mut cursor, $index)?,)+);
                finish(&cursor, "arguments")?;
                Ok(values)
            }
        }
    };
}

impl_args!((A, 0));
impl_args!((A, 0), (B, 1));
impl_args!((A, 0), (B, 1), (C, 2));
impl_args!((A, 0), (B, 1), (C, 2), (D, 3));

impl<T: CSharpObject> Wire for Handle<T> {
    const TAG: u8 = b'S';
    const OBJECT: bool = true;
    const CSHARP: &'static str = T::NAME;

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        self.key().write(out)
    }

    fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        Ok(Handle::from_key(u64::read(cursor)?))
    }
}
impl<T: CSharpObject> Arg for Handle<T> {}
impl<T: CSharpObject> Ret for Handle<T> {}

impl<T: CSharpType> Wire for T {
    const TAG: u8 = b'S';
    const CSHARP: &'static str = T::NAME;
    const FIELDS: &'static [Field] = <T as CSharpType>::FIELDS;
    const POD: Option<crate::batch::PodLayout> = <T as CSharpType>::POD;

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        self.write_fields(out)
    }

    fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        T::read_fields(cursor)
    }
}

impl<T: CSharpType> Arg for T {}
impl<T: CSharpType> Ret for T {}

impl ValueType {
    fn write_tag(self, out: &mut Vec<u8>) -> Result<(), Error> {
        out.push(self.tag);
        if self.tag == b'S' {
            write_string(out, &self.schema())?;
        }
        Ok(())
    }

    fn check_schema(self, cursor: &mut Cursor<'_>) -> Result<(), Error> {
        if self.tag == b'S' {
            let received = read_string(cursor)?;
            let expected = self.schema();
            if received != expected {
                return Err(Error(format!(
                    "struct mismatch: expected {expected}, got {received}"
                )));
            }
        }
        Ok(())
    }
}

impl Wire for () {
    const TAG: u8 = b'v';
    const CSHARP: &'static str = "void";

    fn write(&self, _out: &mut Vec<u8>) -> Result<(), Error> {
        Ok(())
    }

    fn read(_cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        Ok(())
    }
}

// `()` is a return value only; it deliberately does not implement `Arg`.
impl Ret for () {}

macro_rules! shared_token {
    ($ty:path, $tag:literal, $name:literal) => {
        impl Wire for $ty {
            const TAG: u8 = $tag;
            const CSHARP: &'static str = $name;

            fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
                self.0.write(out)
            }

            fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
                u64::read(cursor).map(Self)
            }
        }
        impl Arg for $ty {}
        impl Ret for $ty {}
    };
}

shared_token!(crate::StringId, b't', "Ecs.SharedString");
shared_token!(crate::CollectionId, b'k', "Ecs.CollectionId");
shared_token!(crate::AssetId, b'a', "Ecs.AssetHandle");

impl Wire for crate::EntityId {
    const TAG: u8 = b'e';
    const CSHARP: &'static str = "Ecs.Entity";

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        self.to_bits().write(out)
    }

    fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        u64::read(cursor).map(Self::from_bits)
    }
}
impl Arg for crate::EntityId {}
impl Ret for crate::EntityId {}

impl Wire for crate::PodBool {
    const TAG: u8 = b'b';
    const CSHARP: &'static str = "bool";

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        self.get().write(out)
    }

    fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        bool::read(cursor).map(Self::new)
    }
}
impl Arg for crate::PodBool {}
impl Ret for crate::PodBool {}

impl Wire for bool {
    const TAG: u8 = b'b';
    const CSHARP: &'static str = "bool";

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        out.push(u8::from(*self));
        Ok(())
    }

    fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        match cursor.byte() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            Some(byte) => Err(Error(format!("invalid bool byte 0x{byte:02x}"))),
            None => Err(Error("truncated bool".into())),
        }
    }
}

impl Wire for String {
    const TAG: u8 = b's';
    const CSHARP: &'static str = "string";

    fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        write_string(out, self)
    }

    fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
        read_string(cursor)
    }
}

impl Arg for bool {}
impl Ret for bool {}
impl Arg for String {}
impl Ret for String {}

macro_rules! impl_wire_number {
    ($($ty:ty => ($tag:expr, $csharp:expr, $len:expr)),+ $(,)?) => {
        $(
            impl Wire for $ty {
                const TAG: u8 = $tag;
                const CSHARP: &'static str = $csharp;

                fn write(&self, out: &mut Vec<u8>) -> Result<(), Error> {
                    out.extend_from_slice(&self.to_le_bytes());
                    Ok(())
                }

                fn read(cursor: &mut Cursor<'_>) -> Result<Self, Error> {
                    let bytes: [u8; $len] = read_le(cursor)
                        .ok_or_else(|| Error(format!("truncated {}", $csharp)))?;
                    Ok(<$ty>::from_le_bytes(bytes))
                }
            }

            impl Arg for $ty {}
            impl Ret for $ty {}
        )+
    };
}

impl_wire_number! {
    i32 => (b'i', "int", 4),
    u32 => (b'u', "uint", 4),
    i64 => (b'l', "long", 8),
    u64 => (b'L', "ulong", 8),
    f32 => (b'f', "float", 4),
    f64 => (b'd', "double", 8),
}

fn write_tagged<T: Wire>(value: &T, out: &mut Vec<u8>) -> Result<(), Error> {
    ValueType::of::<T>().write_tag(out)?;
    value.write(out)
}

fn read_tagged<T: Wire>(cursor: &mut Cursor<'_>, index: usize) -> Result<T, Error> {
    let tag = cursor
        .byte()
        .ok_or_else(|| Error(format!("argument {}: missing type tag", index + 1)))?;
    if tag != T::TAG {
        return Err(Error(format!(
            "argument {}: {}",
            index + 1,
            mismatch(T::TAG, T::CSHARP, tag)
        )));
    }
    ValueType::of::<T>().check_schema(cursor)?;
    T::read(cursor).map_err(|e| Error(format!("argument {}: {e}", index + 1)))
}

pub(crate) fn write_string(out: &mut Vec<u8>, text: &str) -> Result<(), Error> {
    let len = i32::try_from(text.len())
        .map_err(|_| Error("string too long for the wire format".into()))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

fn read_string(cursor: &mut Cursor<'_>) -> Result<String, Error> {
    let len = read_le::<4>(cursor)
        .map(i32::from_le_bytes)
        .ok_or_else(|| Error("truncated string length".into()))?;
    let len = usize::try_from(len).map_err(|_| Error("negative string length".into()))?;
    let bytes = cursor
        .take(len)
        .ok_or_else(|| Error("truncated string".into()))?;
    let text = std::str::from_utf8(bytes).map_err(|_| Error("string is not valid UTF-8".into()))?;
    Ok(text.to_owned())
}

fn finish(cursor: &Cursor<'_>, what: &str) -> Result<(), Error> {
    if cursor.is_empty() {
        Ok(())
    } else {
        Err(Error(format!("trailing bytes in {what}")))
    }
}

fn mismatch(expected_tag: u8, expected: &str, actual_tag: u8) -> String {
    format!(
        "expected {expected} ('{}'), got {}",
        char::from(expected_tag),
        describe_tag(actual_tag)
    )
}

fn describe_tag(tag: u8) -> String {
    match tag {
        b'v' => "void ('v')".into(),
        b'k' => "CollectionId ('k')".into(),
        b'a' => "AssetHandle ('a')".into(),
        b't' => "SharedString ('t')".into(),
        b'e' => "Entity ('e')".into(),
        b'b' => "bool ('b')".into(),
        b'i' => "int ('i')".into(),
        b'u' => "uint ('u')".into(),
        b'l' => "long ('l')".into(),
        b'L' => "ulong ('L')".into(),
        b'f' => "float ('f')".into(),
        b'd' => "double ('d')".into(),
        b'S' => "struct ('S')".into(),
        b's' => "string ('s')".into(),
        other if other.is_ascii_graphic() => {
            format!("unknown '{}' (0x{other:02x})", char::from(other))
        }
        other => format!("unknown tag 0x{other:02x}"),
    }
}

const RETURN_TAGS: &[u8] = b"vbiulLfdsetakS";

fn is_return_tag(tag: u8) -> bool {
    RETURN_TAGS.contains(&tag)
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

/// Validates the Rust name and returns the generated C# method name.
fn method_name(name: &str) -> Result<String, Error> {
    if !is_lower_snake_case(name) {
        return Err(Error(format!(
            "invalid host function name {name:?}: expected ASCII lower_snake_case"
        )));
    }
    let method = pascal_case(name);
    if is_reserved(&method) {
        return Err(Error(format!(
            "host function name {name:?} maps to reserved method `{method}`"
        )));
    }
    Ok(method)
}

/// `[a-z][a-z0-9]*` parts joined by single underscores.
fn is_lower_snake_case(name: &str) -> bool {
    !name.is_empty()
        && name.split('_').all(|part| {
            let mut bytes = part.bytes();
            matches!(bytes.next(), Some(b'a'..=b'z'))
                && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn pascal_case(name: &str) -> String {
    let mut method = String::with_capacity(name.len());
    for part in name.split('_') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            method.push(first.to_ascii_uppercase());
            method.extend(chars);
        }
    }
    method
}

const RESERVED: &[&str] = &[
    // Built-ins and the generated class name.
    "Log",
    "OnUpdate",
    "Export",
    "ExportBatch",
    "Host",
    // Methods inherited from object by every generated static class.
    "Equals",
    "Finalize",
    "GetHashCode",
    "GetType",
    "MemberwiseClone",
    "ReferenceEquals",
    "ToString",
];

fn is_reserved(method: &str) -> bool {
    RESERVED.contains(&method)
}

fn read_le<const N: usize>(cursor: &mut Cursor<'_>) -> Option<[u8; N]> {
    cursor.take(N)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn raw(name: &str, return_tag: u8, arg_count: u8, args: &[u8]) -> Vec<u8> {
        let mut bytes = (name.len() as i32).to_le_bytes().to_vec();
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(&[return_tag, arg_count]);
        bytes.extend_from_slice(args);
        bytes
    }

    fn error<T>(result: Result<T, Error>) -> String {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(error) => error.to_string(),
        }
    }

    fn call<R: ReturnValue>(
        registry: &Registry,
        name: &str,
        args: impl Arguments,
    ) -> Result<R, Error> {
        let reply = registry.invoke(&request::<R>(name, args)?)?;
        response::<R>(&reply)
    }

    fn i32_args(values: &[i32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| std::iter::once(b'i').chain(value.to_le_bytes()))
            .collect()
    }

    fn string_arg(bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![b's'];
        out.extend_from_slice(&(bytes.len() as i32).to_le_bytes());
        out.extend_from_slice(bytes);
        out
    }

    #[test]
    fn request_bytes_are_exact() {
        let tagged = |tag: u8, value: &[u8]| [&[tag][..], value].concat();

        assert_eq!(
            request::<i32>("add", (1i32, -2i32)).unwrap(),
            raw(
                "add",
                b'i',
                2,
                &[
                    tagged(b'i', &1i32.to_le_bytes()),
                    tagged(b'i', &(-2i32).to_le_bytes())
                ]
                .concat()
            )
        );
        assert_eq!(
            request::<()>("ping", ()).unwrap(),
            raw("ping", b'v', 0, &[])
        );
        assert_eq!(
            request::<bool>("b", (true,)).unwrap(),
            raw("b", b'b', 1, &[b'b', 1])
        );
        assert_eq!(
            request::<u64>("u", (u64::MAX,)).unwrap(),
            raw("u", b'L', 1, &tagged(b'L', &u64::MAX.to_le_bytes()))
        );
        assert_eq!(
            request::<f64>("d", (-2.5f64,)).unwrap(),
            raw("d", b'd', 1, &tagged(b'd', &(-2.5f64).to_le_bytes()))
        );
        // Names and strings are length-prefixed in UTF-8 bytes, not chars.
        assert_eq!(
            request::<String>("Grüße", (String::from("hé"),)).unwrap(),
            raw("Grüße", b's', 1, &string_arg("hé".as_bytes()))
        );
    }

    #[test]
    fn scalars_and_tuples_round_trip() {
        let mut registry = Registry::default();
        registry.register("bool", || true).unwrap();
        registry.register("int", || i32::MIN).unwrap();
        registry.register("uint", || u32::MAX).unwrap();
        registry.register("long", || i64::MIN).unwrap();
        registry.register("ulong", || u64::MAX).unwrap();
        registry.register("float", || -1.25f32).unwrap();
        registry.register("double", || f64::NEG_INFINITY).unwrap();
        registry
            .register("nan", || f32::from_bits(0x7fc0_1234))
            .unwrap();
        registry
            .register("string", || String::from("héllo"))
            .unwrap();
        registry.register("empty", String::new).unwrap();
        registry.register("void", || ()).unwrap();
        registry.register("zero", || 7i32).unwrap();
        registry
            .register("one", |text: String| text.len() as u32)
            .unwrap();
        registry
            .register("two", |a: i32, b: bool| if b { a } else { -a })
            .unwrap();
        registry
            .register("three", |a: u32, b: i64, c: f32| format!("{a}/{b}/{c}"))
            .unwrap();
        registry
            .register("four", |a: bool, b: u64, c: f64, d: String| {
                format!("{a}/{b}/{c}/{d}")
            })
            .unwrap();

        assert!(call::<bool>(&registry, "bool", ()).unwrap());
        assert_eq!(call::<i32>(&registry, "int", ()).unwrap(), i32::MIN);
        assert_eq!(call::<u32>(&registry, "uint", ()).unwrap(), u32::MAX);
        assert_eq!(call::<i64>(&registry, "long", ()).unwrap(), i64::MIN);
        assert_eq!(call::<u64>(&registry, "ulong", ()).unwrap(), u64::MAX);
        assert_eq!(call::<f32>(&registry, "float", ()).unwrap(), -1.25);
        assert_eq!(
            call::<f64>(&registry, "double", ()).unwrap(),
            f64::NEG_INFINITY
        );
        assert_eq!(
            call::<f32>(&registry, "nan", ()).unwrap().to_bits(),
            0x7fc0_1234
        );
        assert_eq!(call::<String>(&registry, "string", ()).unwrap(), "héllo");
        assert_eq!(call::<String>(&registry, "empty", ()).unwrap(), "");
        call::<()>(&registry, "void", ()).unwrap();

        assert_eq!(call::<i32>(&registry, "zero", ()).unwrap(), 7);
        assert_eq!(
            call::<u32>(&registry, "one", (String::from("hé"),)).unwrap(),
            3
        );
        assert_eq!(call::<i32>(&registry, "two", (-4i32, true)).unwrap(), -4);
        assert_eq!(call::<i32>(&registry, "two", (-4i32, false)).unwrap(), 4);
        assert_eq!(
            call::<String>(&registry, "three", (5u32, -6i64, 1.5f32)).unwrap(),
            "5/-6/1.5"
        );
        assert_eq!(
            call::<String>(&registry, "four", (true, 9u64, 0.5f64, String::from("x"))).unwrap(),
            "true/9/0.5/x"
        );

        // Response bytes are exactly a tag followed by the value.
        assert_eq!(
            registry
                .invoke(&request::<()>("void", ()).unwrap())
                .unwrap(),
            b"v"
        );
        let reply = registry
            .invoke(&request::<String>("string", ()).unwrap())
            .unwrap();
        let mut expected = vec![b's'];
        expected.extend_from_slice(&6i32.to_le_bytes());
        expected.extend_from_slice("héllo".as_bytes());
        assert_eq!(reply, expected);
    }

    #[test]
    fn signatures_are_sorted_and_typed() {
        let mut registry = Registry::default();
        registry
            .register("set_position", |_x: i32, _y: i32| {})
            .unwrap();
        registry.register("get_x", || 0i32).unwrap();
        registry.register("label", |value: String| value).unwrap();
        registry
            .register("all", |_a: bool, _b: u32, _c: i64, _d: f64| 0u64)
            .unwrap();
        registry.register("ping", || ()).unwrap();

        let expected = vec![
            Signature {
                name: "all".into(),
                method: "All".into(),
                args: vec!["bool", "uint", "long", "double"],
                result: "ulong",
            },
            Signature {
                name: "get_x".into(),
                method: "GetX".into(),
                args: vec![],
                result: "int",
            },
            Signature {
                name: "label".into(),
                method: "Label".into(),
                args: vec!["string"],
                result: "string",
            },
            Signature {
                name: "ping".into(),
                method: "Ping".into(),
                args: vec![],
                result: "void",
            },
            Signature {
                name: "set_position".into(),
                method: "SetPosition".into(),
                args: vec!["int", "int"],
                result: "void",
            },
        ];
        let actual: Vec<_> = registry.signatures().cloned().collect();
        assert_eq!(actual, expected);
        let again: Vec<_> = registry.signatures().cloned().collect();
        assert_eq!(again, expected);
    }

    #[test]
    fn names_are_validated() {
        for (name, method) in [
            ("a", "A"),
            ("get_x", "GetX"),
            ("move_player_to", "MovePlayerTo"),
            ("a1_b2c", "A1B2c"),
        ] {
            let mut registry = Registry::default();
            registry.register(name, || ()).unwrap();
            assert_eq!(registry.signatures().next().unwrap().method, method);
        }

        for name in [
            "", "GetX", "_x", "x_", "x__y", "1x", "x_1", "x-y", "café", "x_Y",
        ] {
            let mut registry = Registry::default();
            let message = error(registry.register(name, || ()));
            assert!(message.contains("lower_snake_case"), "{name:?}: {message}");
        }

        for name in [
            "log",
            "on_update",
            "export",
            "host",
            "equals",
            "finalize",
            "get_hash_code",
            "get_type",
            "memberwise_clone",
            "reference_equals",
            "to_string",
        ] {
            let mut registry = Registry::default();
            let message = error(registry.register(name, || ()));
            assert!(message.contains("reserved"), "{name}: {message}");
        }

        let mut registry = Registry::default();
        for name in ["logger", "get_types", "host_name"] {
            registry.register(name, || ()).unwrap();
        }
        registry.register("get_x", || 1i32).unwrap();
        let message = error(registry.register("get_x", || 2i32));
        assert!(message.contains("collides"), "{message}");
        assert_eq!(call::<i32>(&registry, "get_x", ()).unwrap(), 1);
    }

    #[test]
    fn invalid_calls_never_run_callbacks() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut registry = Registry::default();
        let counter = Arc::clone(&calls);
        registry
            .register("add", move |a: i32, b: i32| {
                counter.fetch_add(1, Ordering::SeqCst);
                a + b
            })
            .unwrap();
        let counter = Arc::clone(&calls);
        registry
            .register("flag", move |value: bool| {
                counter.fetch_add(1, Ordering::SeqCst);
                value
            })
            .unwrap();
        let counter = Arc::clone(&calls);
        registry
            .register("text", move |value: String| {
                counter.fetch_add(1, Ordering::SeqCst);
                value
            })
            .unwrap();
        let counter = Arc::clone(&calls);
        registry
            .register("ping", move || {
                counter.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();

        let reject = |request: Vec<u8>| {
            assert!(registry.invoke(&request).is_err(), "accepted {request:?}");
            assert_eq!(calls.load(Ordering::SeqCst), 0);
        };

        // Wrong return type, argument count or argument type.
        reject(request::<String>("add", (1i32, 2i32)).unwrap());
        reject(request::<()>("add", (1i32, 2i32)).unwrap());
        reject(request::<i32>("add", (1i32,)).unwrap());
        reject(request::<i32>("add", (1i32, 2i32, 3i32)).unwrap());
        reject(request::<i32>("add", (String::from("x"), 2i32)).unwrap());
        reject(request::<i32>("missing", ()).unwrap());

        // Truncated, trailing, unknown or mismatched tags.
        let args = i32_args(&[1, 2]);
        reject(raw("add", b'i', 2, &[b'i', 1, 0, b'i', 2, 0, 0, 0]));
        reject(raw("add", b'i', 2, &[b'i', 1, 0, 0, 0, b'i', 2, 0, 0]));
        reject(raw("add", b'i', 2, &[&args[..], &[0]].concat()));
        reject(raw("add", b'x', 2, &args));
        reject(raw("add", b's', 2, &args));

        // Invalid values.
        reject(raw("flag", b'b', 1, &[b'b', 2]));
        reject(raw("flag", b'b', 1, b"b"));
        reject(raw("flag", b'b', 1, &[0xff, 1]));
        reject(raw("flag", b'b', 1, &[b'b', 1, 0]));
        reject(raw("text", b's', 1, &[b's', 0xff, 0xff, 0xff, 0xff]));
        reject(raw("text", b's', 1, &string_arg(&[0xff, 0xfe])));
        reject(raw("text", b's', 1, &[b's', 4, 0, 0, 0, b'a']));
        reject(raw("ping", b'v', 0, &[0]));

        // Malformed headers.
        reject(Vec::new());
        reject(vec![1, 0, 0, 0, b'a']);
        reject(vec![0xff, 0xff, 0xff, 0xff]);
        reject(vec![1, 0, 0, 0, 0xff]);
        reject(vec![0, 0, 0, 0, b'v']);
        reject(raw("ping", 0xff, 0, &[]));
        reject(raw("ping", b'v', 1, &[]));

        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(call::<i32>(&registry, "add", (1i32, 2i32)).unwrap(), 3);
        assert!(call::<bool>(&registry, "flag", (true,)).unwrap());
        assert_eq!(
            call::<String>(&registry, "text", (String::from("ok"),)).unwrap(),
            "ok"
        );
        call::<()>(&registry, "ping", ()).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn response_validation() {
        assert_eq!(response::<()>(b"v").unwrap(), ());
        assert!(!response::<bool>(&[b'b', 0]).unwrap());
        assert!(response::<bool>(&[b'b', 1]).unwrap());
        assert_eq!(response::<i32>(&[b'i', 0, 0, 0, 0x80]).unwrap(), i32::MIN);
        assert_eq!(
            response::<u32>(&[b'u', 0xff, 0xff, 0xff, 0xff]).unwrap(),
            u32::MAX
        );
        assert_eq!(
            response::<i64>(&[b'l', 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]).unwrap(),
            i64::MAX
        );
        assert_eq!(
            response::<u64>(&[b'L', 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]).unwrap(),
            u64::MAX
        );
        assert_eq!(response::<f32>(&[b'f', 0, 0, 0xc0, 0x3f]).unwrap(), 1.5);
        assert_eq!(
            response::<f64>(&[b'd', 0, 0, 0, 0, 0, 0, 0x04, 0xc0]).unwrap(),
            -2.5
        );
        assert_eq!(response::<String>(&string_arg(b"hi")).unwrap(), "hi");

        assert!(error(response::<i32>(&[])).contains("empty"));
        assert!(error(response::<i32>(b"s")).contains("expected int"));
        assert!(error(response::<i32>(b"x")).contains("expected int"));
        assert!(error(response::<i32>(&[b'i', 1, 0, 0])).contains("truncated"));
        assert!(error(response::<i32>(&[b'i', 1, 0, 0, 0, 0])).contains("trailing"));
        assert!(error(response::<bool>(&[b'b', 2])).contains("bool"));
        assert!(error(response::<()>(b"v\0")).contains("trailing"));
        assert!(error(response::<()>(b"i")).contains("expected void"));
        assert!(error(response::<String>(&[b's', 0xff, 0xff, 0xff, 0xff])).contains("negative"));
        assert!(error(response::<String>(&string_arg(&[0xff, 0xfe]))).contains("UTF-8"));
        assert!(error(response::<String>(&[b's', 5, 0, 0, 0, b'a'])).contains("truncated"));
    }

    #[test]
    fn panics_become_errors() {
        let mut registry = Registry::default();
        registry
            .register("str", || -> i32 { panic!("kaboom") })
            .unwrap();
        registry
            .register("string", || -> () { panic!("owned {}", 7) })
            .unwrap();
        registry
            .register("opaque", || -> () { std::panic::panic_any(7u32) })
            .unwrap();
        registry.register("ok", || 5i32).unwrap();

        let message = error(call::<i32>(&registry, "str", ()));
        assert!(message.contains("panicked") && message.contains("kaboom"));
        let message = error(call::<()>(&registry, "string", ()));
        assert!(message.contains("panicked") && message.contains("owned 7"));
        let message = error(call::<()>(&registry, "opaque", ()));
        assert!(message.contains("panicked") && message.contains("non-string panic payload"));
        assert_eq!(call::<i32>(&registry, "ok", ()).unwrap(), 5);
    }

    #[test]
    fn registry_clone_and_function_kinds() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Registry>();

        fn double(value: i32) -> i32 {
            value * 2
        }
        let mut registry = Registry::default();
        registry.register("double", double).unwrap();
        let offset = 5i32;
        registry
            .register("offset", move |value: i32| value + offset)
            .unwrap();
        let boxed: Box<dyn Fn(i32) -> i32 + Send + Sync> = Box::new(|value| value * 3);
        registry.register("triple", boxed).unwrap();

        let mut clone = registry.clone();
        clone.register("get_x", || 1i32).unwrap();
        assert_eq!(registry.signatures().count(), 3);
        assert_eq!(clone.signatures().count(), 4);
        assert_eq!(call::<i32>(&registry, "double", (4i32,)).unwrap(), 8);
        assert_eq!(call::<i32>(&registry, "offset", (4i32,)).unwrap(), 9);
        assert_eq!(call::<i32>(&clone, "triple", (4i32,)).unwrap(), 12);
        assert_eq!(call::<i32>(&clone, "get_x", ()).unwrap(), 1);
        assert!(error(call::<i32>(&registry, "get_x", ())).contains("unknown"));

        let zero = || 4i32;
        let one = |value: i32| value + 1;
        let add = |a: i32, b: i32| a + b;
        let four = |a: i32, b: i32, c: i32, d: i32| a + b + c + d;
        assert_eq!(HostFunction::<(), i32>::call(&zero, ()), 4);
        assert_eq!(HostFunction::<(i32,), i32>::call(&one, (1,)), 2);
        assert_eq!(HostFunction::<(i32, i32), i32>::call(&add, (2, 3)), 5);
        assert_eq!(
            HostFunction::<(i32, i32, i32, i32), i32>::call(&four, (1, 2, 3, 4)),
            10
        );
    }
}
