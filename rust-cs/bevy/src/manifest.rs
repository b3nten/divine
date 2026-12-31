//! Strict parser for the ECS manifest (op 9), startup spawns (op 10) and
//! queued runtime commands (op 7).
use crate::Error;
use std::alloc::Layout;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Spawn = Vec<(String, Vec<u8>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub components: BTreeMap<String, Schema>,
    pub resources: BTreeMap<String, Schema>,
    pub messages: BTreeMap<String, Schema>,
    pub events: BTreeMap<String, Schema>,
    pub observers: Vec<Observer>,
    pub systems: Vec<System>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Schema {
    pub descriptor: String,
    pub layout: Layout,
    pub fields: BTreeMap<String, Field>,
    pub native: bool,
    pub states: BTreeMap<String, Vec<u8>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Field {
    pub tag: u8,
    pub offset: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Phase {
    PreUpdate,
    FixedUpdate,
    Update,
    PostUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Observer {
    pub name: String,
    pub event: String,
    pub writers: BTreeMap<String, bool>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct System {
    pub phase: Phase,
    pub conditions: BTreeMap<String, Vec<u8>>,
    pub input: bool,
    pub messages: BTreeMap<String, bool>, // true for writers
    pub name: String,
    pub columns: Vec<Term>,
    pub resources: Vec<ResourceAccess>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResourceAccess {
    pub name: String,
    pub mutable: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Term {
    pub name: String,
    pub mode: Mode,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Write,
    Read,
    OptionalWrite,
    OptionalRead,
    With,
    Without,
}

impl Mode {
    pub fn tag(self) -> char {
        match self {
            Self::Write => 'W',
            Self::Read => 'R',
            Self::OptionalWrite => 'w',
            Self::OptionalRead => 'r',
            Self::With => '+',
            Self::Without => '-',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    Spawn(Tree),
    SpawnChild(u64, Tree),
    Parent(u64, Option<u64>),
    SetState(String, String),
    Despawn(u64),
    Insert(u64, Spawn),
    Remove(u64, String),
    WriteMessage(String, Vec<u8>),
    ReadMessages(String),
    Trigger(String, Vec<u8>),
}
macro_rules! bail {
    ($($arg:tt)*) => { return Err(Error::new(format!($($arg)*))) };
}
macro_rules! ensure {
    ($cond:expr => $($arg:tt)*) => { if !$cond { bail!($($arg)*) } };
}
fn parse_terms(
    first: &str,
    second: &str,
    schemas: &BTreeMap<String, Schema>,
) -> Result<Vec<Term>, Error> {
    if first.is_empty() && second.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(spec) = first.strip_prefix('@') {
        ensure!(second.is_empty() => "unexpected second query field");
        let mut terms = Vec::new();
        let mut seen = BTreeSet::new();
        for part in spec.split('|') {
            ensure!(terms.len() < 8 => "too many query terms");
            let mode = match part.as_bytes().first() {
                Some(b'W') => Mode::Write,
                Some(b'R') => Mode::Read,
                Some(b'w') => Mode::OptionalWrite,
                Some(b'r') => Mode::OptionalRead,
                Some(b'+') => Mode::With,
                Some(b'-') => Mode::Without,
                _ => bail!("invalid query term {part:?}"),
            };
            let name = &part[1..];
            ensure!(schemas.contains_key(name) => "unknown query component {name:?}");
            ensure!(seen.insert(name) => "query aliases {name:?}");
            terms.push(Term {
                name: name.to_owned(),
                mode,
            });
        }
        ensure!(terms.iter().any(|term| matches!(term.mode, Mode::Write | Mode::Read | Mode::With)) => "query needs a required component");
        return Ok(terms);
    }
    ensure!(schemas.contains_key(first) => "unknown writable component {first:?}");
    ensure!(schemas.contains_key(second) => "unknown readable component {second:?}");
    ensure!(first != second => "system aliases {first:?} as write and read");
    Ok(vec![
        Term {
            name: first.to_owned(),
            mode: Mode::Write,
        },
        Term {
            name: second.to_owned(),
            mode: Mode::Read,
        },
    ])
}

impl System {
    pub fn descriptors(&self, schemas: &BTreeMap<String, Schema>) -> (String, String) {
        match self.columns.as_slice() {
            [] => (String::new(), String::new()),
            [w, r] if w.mode == Mode::Write && r.mode == Mode::Read => (
                schemas[&w.name].descriptor.clone(),
                schemas[&r.name].descriptor.clone(),
            ),
            terms => {
                let spec = terms
                    .iter()
                    .map(|term| format!("{}{}", term.mode.tag(), schemas[&term.name].descriptor))
                    .collect::<Vec<_>>()
                    .join("|");
                (format!("@{spec}"), String::new())
            }
        }
    }
}

impl Manifest {
    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        ensure!(!text.starts_with('\u{feff}') => "manifest: UTF-8 BOM");
        ensure!(!text.contains('\r') => "manifest: LF line endings only");
        ensure!(text.ends_with('\n') => "manifest: missing final LF");
        let body = &text[..text.len() - 1];
        let (mut components, mut systems) = (BTreeMap::new(), Vec::new());
        let (mut names, mut last) = (BTreeSet::new(), String::new());
        let mut resources = BTreeMap::new();
        let mut messages = BTreeMap::new();
        let mut events = BTreeMap::new();
        let mut observers: Vec<Observer> = Vec::new();
        let mut systems_started = false;
        for line in body.split('\n') {
            ensure!(!line.is_empty() => "manifest: empty line");
            if let Some((kind @ ("C" | "N" | "R" | "S" | "M" | "E" | "G"), descriptor)) =
                line.split_once('\t')
            {
                ensure!(!systems_started => "manifest: component or resource after system");
                let (name, mut schema) = parse_schema(descriptor, matches!(kind, "N" | "S"))?;
                if kind == "G" {
                    schema.states = state_members(&name, &schema)?;
                }
                ensure!(!components.contains_key(&name) && !resources.contains_key(&name) && !messages.contains_key(&name) && !events.contains_key(&name) => "duplicate component, resource, message or event {name:?}");
                ensure!(name >= last => "component {name:?} not sorted by name");
                last = name.clone();
                let map = if kind == "E" {
                    &mut events
                } else if kind == "M" {
                    &mut messages
                } else if matches!(kind, "R" | "S" | "G") {
                    &mut resources
                } else {
                    &mut components
                };
                map.insert(name, schema);
            } else if let Some(rest) = line.strip_prefix("O\t") {
                systems_started = true;
                ensure!(systems.is_empty() => "observer after system");
                let mut fields = rest.split('\t');
                let name = fields.next().unwrap();
                let event = fields.next().unwrap_or_default();
                ensure!(is_system_name(name) && names.insert(name.to_owned()) => "invalid or duplicate observer {name:?}");
                ensure!(observers.last().is_none_or(|prev| prev.name.as_str() < name) => "unsorted observer {name:?}");
                ensure!(events.contains_key(event) => "unknown event {event:?}");
                let mut writers = BTreeMap::new();
                for arg in fields {
                    let Some(writer) = arg.strip_prefix('>') else {
                        bail!("invalid observer writer {arg:?}")
                    };
                    ensure!(messages.contains_key(writer) && writers.insert(writer.to_owned(), true).is_none() => "unknown or duplicate observer writer {writer:?}");
                }
                observers.push(Observer {
                    name: name.to_owned(),
                    event: event.to_owned(),
                    writers,
                });
            } else if let Some((tag @ ("P" | "F" | "U" | "L"), rest)) = line.split_once('\t') {
                let phase = match tag {
                    "P" => Phase::PreUpdate,
                    "F" => Phase::FixedUpdate,
                    "U" => Phase::Update,
                    _ => Phase::PostUpdate,
                };
                systems_started = true;
                let f: Vec<&str> = rest.split('\t').collect();
                ensure!(f.len() >= 3 => "manifest: expected U, name and two column fields");
                let (name, write, read) = (f[0], f[1], f[2]);
                ensure!(is_system_name(name) => "invalid system name {name:?}");
                let columns = parse_terms(write, read, &components)?;
                let mut accesses = Vec::new();
                let mut seen = BTreeSet::new();
                let mut message_access = BTreeMap::new();
                let mut conditions = BTreeMap::new();
                let end = f
                    .iter()
                    .skip(3)
                    .position(|arg| arg.starts_with('?'))
                    .map_or(f.len(), |i| i + 3);
                for arg in &f[end..] {
                    let Some((state, member)) =
                        arg.strip_prefix('?').and_then(|part| part.split_once('='))
                    else {
                        bail!("invalid state condition {arg:?}");
                    };
                    let Some(value) = resources
                        .get(state)
                        .and_then(|schema| schema.states.get(member))
                    else {
                        bail!("unknown state condition {arg:?}");
                    };
                    ensure!(conditions.insert(state.to_owned(), value.clone()).is_none() => "duplicate state condition {state}");
                }
                let f = &f[..end];
                let end = 3 + f[3..]
                    .iter()
                    .take_while(|arg| !arg.starts_with(['<', '>']))
                    .count();
                for arg in &f[end..] {
                    let Some(message) = arg.strip_prefix(['<', '>']) else {
                        bail!("invalid message access {arg:?}");
                    };
                    ensure!(messages.contains_key(message) => "unknown message {message:?}");
                    ensure!(message_access.insert(message.to_owned(), arg.starts_with('>')).is_none() => "duplicate message {message:?}");
                }
                let f = &f[..end];
                let input = f.last() == Some(&"I") && f.len() > 3;
                let args = &f[3..f.len() - usize::from(input)];
                let args = args.strip_suffix(&["T"]).unwrap_or(args);
                let standalone = columns.is_empty() && args == ["V"];
                for arg in if standalone { &[][..] } else { args } {
                    let Some(resource) = arg.strip_prefix(['+', '-']) else {
                        bail!("manifest: expected U resource access, got {arg:?}");
                    };
                    ensure!(resources.contains_key(resource) => "unknown resource {resource:?}");
                    ensure!(resources[resource].states.is_empty() || arg.starts_with('-') => "game state {resource} is read-only");
                    ensure!(seen.insert(resource) => "duplicate resource {resource:?}");
                    accesses.push(ResourceAccess {
                        name: resource.to_owned(),
                        mutable: arg.starts_with('+'),
                    });
                }
                ensure!(standalone || !accesses.is_empty() || (!columns.is_empty() && (write.starts_with('@') || f.len() == 3 + usize::from(input))) => "missing resource access");
                ensure!(names.insert(name.to_owned()) => "duplicate system {name:?}");
                systems.push(System {
                    phase,
                    conditions,
                    input,
                    name: name.to_owned(),
                    columns,
                    resources: accesses,
                    messages: message_access,
                });
            } else {
                bail!("manifest: expected a C, N, R, S, M, E, O or U/P/F/L line");
            }
        }
        ensure!(!components.is_empty() || !resources.is_empty() || !messages.is_empty() || !events.is_empty() || !systems.is_empty() => "manifest: expected at least one schema or system");
        Ok(Self {
            components,
            resources,
            messages,
            events,
            observers,
            systems,
        })
    }
    pub(crate) fn startup(&self, bytes: &[u8]) -> Result<Startup, Error> {
        let mut r = bytes;
        let entities = length(&mut r, "entity count")?;
        // Each entity needs at least its 4-byte component count; nothing is
        // allocated from a count until the bytes for it have been decoded.
        ensure!(entities <= r.len() / 4 => "entity count {entities} exceeds payload");
        let mut spawns = Vec::new();
        for _ in 0..entities {
            spawns.push(tree(&mut r, &self.components, 1)?);
        }
        let required = self
            .resources
            .values()
            .filter(|schema| !schema.native)
            .count();
        let resources = if required == 0 {
            Vec::new()
        } else {
            let values = entity(&mut r, &self.resources)?;
            ensure!(values.iter().all(|(name, _)| !self.resources[name].native) => "native resource in startup");
            ensure!(values.len() == required => "missing startup resource");
            values
        };
        ensure!(r.is_empty() => "trailing bytes in spawn payload");
        Ok(Startup { spawns, resources })
    }
}
#[derive(Debug)]
pub(crate) struct Startup {
    pub spawns: Vec<Tree>,
    pub resources: Spawn,
}

pub(crate) fn commands(
    bytes: &[u8],
    schemas: &BTreeMap<String, Schema>,
) -> Result<Vec<Command>, Error> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut r = bytes;
    let count = length(&mut r, "command count")?;
    // Each command needs at least its 1-byte tag; nothing is allocated from a
    // count until the bytes for it have been decoded.
    ensure!(count <= r.len() => "command count {count} exceeds payload");
    let mut commands = Vec::new();
    for _ in 0..count {
        let tag = take(&mut r, 1, "command tag")?[0];
        let command = match tag {
            1 => Command::Spawn(tree(&mut r, schemas, 1)?),
            2 => Command::Despawn(entity_id(&mut r)?),
            3 => Command::Insert(entity_id(&mut r)?, entity(&mut r, schemas)?),
            4 => Command::Remove(entity_id(&mut r)?, component_name(&mut r, schemas)?),
            5 => {
                let name = string(&mut r, "message name length", "message name")?;
                let len = length(&mut r, "message length")?;
                Command::WriteMessage(name.to_owned(), take(&mut r, len, "message")?.to_vec())
            }
            6 => Command::ReadMessages(
                string(&mut r, "message name length", "message name")?.to_owned(),
            ),
            7 => {
                let name = string(&mut r, "event name length", "event name")?;
                let len = length(&mut r, "event length")?;
                Command::Trigger(name.to_owned(), take(&mut r, len, "event")?.to_vec())
            }
            8 => Command::SpawnChild(entity_id(&mut r)?, tree(&mut r, schemas, 1)?),
            9 => Command::Parent(entity_id(&mut r)?, Some(entity_id(&mut r)?)),
            10 => Command::Parent(entity_id(&mut r)?, None),
            11 => Command::SetState(
                string(&mut r, "state name length", "state name")?.to_owned(),
                string(&mut r, "member name length", "member name")?.to_owned(),
            ),
            _ => bail!("unknown command tag {tag}"),
        };
        commands.push(command);
    }
    ensure!(r.is_empty() => "trailing bytes in command payload");
    Ok(commands)
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tree {
    pub components: Spawn,
    pub children: Vec<Tree>,
}

impl Tree {
    pub fn validate(&self, check: &impl Fn(&str) -> Result<(), Error>) -> Result<(), Error> {
        for (name, _) in &self.components {
            check(name)?;
        }
        for child in &self.children {
            child.validate(check)?;
        }
        Ok(())
    }
}

fn tree(r: &mut &[u8], schemas: &BTreeMap<String, Schema>, depth: usize) -> Result<Tree, Error> {
    ensure!(depth <= 64 => "prefab exceeds 64 levels");
    let count = if let Some(rest) = r.strip_prefix(&[255; 4]) {
        *r = rest;
        let count = length(r, "child count")?;
        ensure!(count > 0 && count <= r.len() / 4 => "invalid prefab child count");
        count
    } else {
        0
    };
    let components = entity(r, schemas)?;
    let mut children = Vec::new();
    for _ in 0..count {
        children.push(tree(r, schemas, depth + 1)?);
    }
    Ok(Tree {
        components,
        children,
    })
}

fn entity(r: &mut &[u8], schemas: &BTreeMap<String, Schema>) -> Result<Spawn, Error> {
    let count = length(r, "component count")?;
    // Each component needs at least its 4-byte name length; nothing is
    // allocated from a count until the bytes for it have been decoded.
    ensure!(count > 0 => "entity has no components");
    ensure!(count <= schemas.len() => "component count {count} exceeds the {} declared", schemas.len());
    ensure!(count <= r.len() / 4 => "component count {count} exceeds payload");
    let (mut entity, mut seen) = (Spawn::new(), BTreeSet::new());
    for _ in 0..count {
        let name = string(r, "component name length", "component name")?;
        let Some((key, schema)) = schemas.get_key_value(name) else {
            bail!("unknown component {name:?}");
        };
        ensure!(seen.insert(name) => "duplicate component {name:?} on one entity");
        let len = length(r, "component byte length")?;
        let size = schema.layout.size();
        ensure!(len == size => "component {name:?} has {len} bytes, expected {size}");
        let data = take(r, len, "component bytes")?;
        schema.validate_flags(data)?;
        entity.push((key.clone(), data.to_vec()));
    }
    Ok(entity)
}
fn entity_id(r: &mut &[u8]) -> Result<u64, Error> {
    let b = take(r, 8, "entity id")?;
    Ok(u64::from_le_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}
fn component_name(r: &mut &[u8], schemas: &BTreeMap<String, Schema>) -> Result<String, Error> {
    let name = string(r, "component name length", "component name")?;
    ensure!(is_canonical_name(name) => "component name {name:?} is not [A-Z][A-Za-z0-9]*");
    ensure!(schemas.contains_key(name) => "unknown component {name:?}");
    Ok(name.to_owned())
}
// Nested records carry their canonical schema inline. Their offsets and
// stride follow from the field layouts, with natural alignment for flags and entity references.
struct Record {
    name: String,
    layout: Layout,
    offsets: Vec<usize>,
    fields: BTreeMap<String, Field>,
    flexible: bool,
}

enum FieldKind {
    Record(BTreeMap<String, Field>),
    Scalar(u8),
}

fn enum_type(text: &str) -> Result<(u8, usize), Error> {
    let (code, body) = text
        .split_once(':')
        .ok_or(Error::new("invalid enum schema"))?;
    ensure!(code.len() == 2 => "invalid enum representation");
    let tag = code.as_bytes()[1];
    let width = match tag {
        b'C' | b'c' => 1,
        b'H' | b'h' => 2,
        b'i' | b'u' => 4,
        b'l' | b'L' => 8,
        _ => bail!("invalid enum representation"),
    };
    let mut parts = body.split(';');
    ensure!(is_canonical_name(parts.next().unwrap()) => "invalid enum name");
    let mut prev = "";
    for member in parts {
        let (name, number) = member
            .split_once('=')
            .ok_or(Error::new("invalid enum member"))?;
        ensure!(is_canonical_name(name) && name > prev => "invalid or unsorted enum member");
        let value = number
            .parse::<i128>()
            .map_err(|_| Error::new("invalid enum value"))?;
        let range = 1i128 << (width * 8);
        let low = if matches!(tag, b'c' | b'h' | b'i' | b'l') {
            -range / 2
        } else {
            0
        };
        ensure!(number == value.to_string() && (low..low+range).contains(&value) => "enum value out of range");
        prev = name;
    }
    Ok((tag, width))
}

fn parse_record(input: &mut &str, depth: usize, native: bool) -> Result<Record, Error> {
    ensure!(depth < 32 => "record nesting exceeds 32 levels");
    let (name, rest) = input.split_once('{').ok_or(Error::new("no '{'"))?;
    ensure!(is_canonical_name(name) => "component name {name:?} is not [A-Z][A-Za-z0-9]*");
    ensure!(!rest.starts_with('}') => "component {name}: at least one field is required");
    *input = rest;
    let (mut fields, mut seen) = (BTreeMap::new(), BTreeSet::new());
    let mut offsets = Vec::new();
    let mut internal_padding = false;
    let mut flexible = false;
    let (mut running, mut align) = (0usize, 1usize);
    loop {
        let (field, rest) = input.split_once(':').ok_or(Error::new("no ':'"))?;
        ensure!(is_canonical_name(field) => "bad field name {field:?}");
        ensure!(field != name => "field name conflicts with component name");
        ensure!(seen.insert(field) => "component {name}: duplicate field {field:?}");
        *input = rest;
        let end = rest.find(['{', '}', ',']).ok_or(Error::new("no '}'"))?;
        let (width, alignment, children) = if rest.as_bytes()[end] == b'{' {
            let child = parse_record(input, depth + 1, native)?;
            flexible |= child.flexible;
            (
                child.layout.size(),
                child.layout.align(),
                FieldKind::Record(child.fields),
            )
        } else {
            let ty = &rest[..end];
            let (tag, width) = match ty.as_bytes() {
                [t @ b'b'] => (*t, 1),
                [t @ (b'i' | b'u' | b'f')] => (*t, 4),
                [t @ (b'l' | b'L' | b'd' | b'e' | b't' | b'a' | b'k')] => (*t, 8),
                // The collection signature is part of the reload contract.
                // Only its opaque token is ever stored in a table.
                [b'!', hex @ ..]
                    if !native
                        && hex.len() >= 8
                        && hex.len().is_multiple_of(2)
                        && hex.iter().all(u8::is_ascii_hexdigit) =>
                {
                    (b'k', 8)
                }
                [b'~' | b'^', ..] if !native => {
                    flexible = true;
                    enum_type(ty)?
                }
                _ => bail!("component {name}: field {field:?} has unsupported type {ty:?}"),
            };
            flexible |= matches!(tag, b'b' | b'e' | b't' | b'a' | b'k');
            *input = &rest[end..];
            (width, width, FieldKind::Scalar(tag))
        };
        internal_padding |= !running.is_multiple_of(alignment);
        running = running
            .checked_next_multiple_of(alignment)
            .ok_or(Error::new("offset overflow"))?;
        offsets.push(running);
        match children {
            FieldKind::Record(children) => {
                for (path, mut leaf) in children {
                    leaf.offset = leaf
                        .offset
                        .checked_add(running)
                        .ok_or(Error::new("offset overflow"))?;
                    fields.insert(format!("{field}.{path}"), leaf);
                }
            }
            FieldKind::Scalar(tag) => {
                fields.insert(
                    field.to_owned(),
                    Field {
                        tag,
                        offset: running,
                    },
                );
            }
        }
        running = running
            .checked_add(width)
            .ok_or(Error::new("size overflow"))?;
        align = align.max(alignment);
        if let Some(rest) = input.strip_prefix('}') {
            *input = rest;
            break;
        }
        *input = input
            .strip_prefix(',')
            .ok_or(Error::new("expected ',' or '}'"))?;
    }
    if !native && flexible {
        running = running
            .checked_next_multiple_of(align)
            .ok_or(Error::new("size overflow"))?;
    } else {
        ensure!(!internal_padding => "contiguous fields not aligned in {name}");
        ensure!(running.is_multiple_of(align) => "component {name}: trailing padding for alignment {align}");
    }
    let layout = Layout::from_size_align(running, align).map_err(|_| Error::new("bad layout"))?;
    Ok(Record {
        name: name.to_owned(),
        flexible,
        layout,
        offsets,
        fields,
    })
}

fn parse_schema(descriptor: &str, native: bool) -> Result<(String, Schema), Error> {
    let mut tail = descriptor;
    let Record {
        name,
        layout,
        offsets,
        fields,
        ..
    } = parse_record(&mut tail, 0, native)?;
    let tail = tail.strip_prefix('/').ok_or(Error::new("expected /"))?;
    let (sz, offs) = tail.split_once('/').ok_or(Error::new("expected /"))?;
    let size = parse_decimal(sz)?;
    let mut actual = offs.split(',');
    for expected in offsets {
        let offset = parse_decimal(actual.next().ok_or(Error::new("too few offsets"))?)?;
        ensure!(offset == expected => "offset {offset} is not contiguous (want {expected})");
    }
    ensure!(actual.next().is_none() => "component {name}: too many offsets");
    ensure!(size == layout.size() => "component {name}: size {size} != {} (padding)", layout.size());
    Ok((
        name,
        Schema {
            descriptor: descriptor.to_owned(),
            layout,
            fields,
            native,
            states: BTreeMap::new(),
        },
    ))
}

// State resources are exactly one validated enum at offset zero. Reuse the
// checked discriminants for both schedule conditions and deferred commands.
fn state_members(name: &str, schema: &Schema) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    let field = schema
        .fields
        .get("Value")
        .ok_or(Error::new("missing state field"))?;
    ensure!(schema.fields.len() == 1 && field.offset == 0 && schema.layout.size() <= 8 => "bad state layout");
    let prefix = format!("{name}{{Value:~{}:{name};", field.tag as char);
    let members = schema
        .descriptor
        .strip_prefix(&prefix)
        .and_then(|tail| tail.split_once('}'))
        .ok_or(Error::new("invalid state enum"))?
        .0;
    let mut states = BTreeMap::new();
    for item in members.split(';') {
        let (member, value) = item
            .split_once('=')
            .ok_or(Error::new("invalid state member"))?;
        let value = value
            .parse::<i128>()
            .map_err(|_| Error::new("invalid state value"))?;
        states.insert(
            member.to_owned(),
            value.to_le_bytes()[..schema.layout.size()].to_vec(),
        );
    }
    Ok(states)
}

impl Schema {
    pub fn validate_flags(&self, bytes: &[u8]) -> Result<(), Error> {
        ensure!(self.states.is_empty() || self.states.values().any(|s| s == bytes) => "unknown game state value");
        for (name, field) in &self.fields {
            if field.tag == b'b' {
                ensure!(matches!(bytes.get(field.offset), Some(0 | 1)) => "invalid boolean byte for {name}");
            }
        }
        Ok(())
    }
}

fn parse_decimal(text: &str) -> Result<usize, Error> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    ensure!(digits && (text.len() == 1 || !text.starts_with('0')) => "invalid decimal {text:?}");
    text.parse()
        .map_err(|_| Error::new(format!("decimal {text:?} too large")))
}
fn is_canonical_name(name: &str) -> bool {
    let mut b = name.bytes();
    matches!(b.next(), Some(b'A'..=b'Z')) && b.all(|c| c.is_ascii_alphanumeric())
}
fn is_identifier(text: &str) -> bool {
    let mut b = text.bytes();
    let first = matches!(b.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'));
    first && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn is_system_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(d, m)| {
        is_identifier(m) && d.split('.').all(|p| p.split('+').all(is_identifier))
    })
}
fn take<'a>(r: &mut &'a [u8], len: usize, what: &str) -> Result<&'a [u8], Error> {
    ensure!(len <= r.len() => "truncated {what}");
    let (head, tail) = r.split_at(len);
    *r = tail;
    Ok(head)
}
fn length(r: &mut &[u8], what: &str) -> Result<usize, Error> {
    let b = take(r, 4, what)?;
    let n = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    usize::try_from(n).map_err(|_| Error::new(format!("negative {what} {n}")))
}
fn string<'a>(r: &mut &'a [u8], len_what: &str, what: &str) -> Result<&'a str, Error> {
    let len = length(r, len_what)?;
    let b = take(r, len, what)?;
    std::str::from_utf8(b).map_err(|_| Error::new(format!("{what} is not UTF-8")))
}
#[cfg(test)]
#[rustfmt::skip]
mod tests {
    use super::*;
    const HEALTH: &str = "C\tHealth{Current:f,Maximum:f}/8/0,4\n";
    const REGEN: &str = "C\tRegeneration{Rate:f}/4/0\n";
    const RUN: &str = "U\tGameplay.Regenerate\tHealth\tRegeneration\n";
    const ALL: &str = "C\tAll{A:i,B:u,C:l,D:L,E:d,F:f,G:f}/40/0,4,8,16,24,32,36\n";
    const HEAD: &str = "C\tA{X:f}/4/0\nC\tB{X:f}/4/0\n";
    fn err<T: std::fmt::Debug>(r: Result<T, Error>) -> String { r.unwrap_err().to_string() }
    fn ints(v: &[i32]) -> Vec<u8> { v.iter().flat_map(|v| v.to_le_bytes()).collect() }
    fn cat(parts: &[&[u8]]) -> Vec<u8> { parts.concat() }
    fn payload(entities: &[&[(&str, &[u8])]]) -> Vec<u8> {
        let mut out = ints(&[entities.len() as i32]);
        for parts in entities {
            out.extend_from_slice(&ints(&[parts.len() as i32]));
            for (name, data) in *parts {
                out.extend_from_slice(&cat(&[&ints(&[name.len() as i32]), name.as_bytes(), &ints(&[data.len() as i32]), data]));
            }
        }
        out
    }
    #[test]
    fn parses_valid_manifests() {
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}{RUN}")).unwrap();
        let h = &m.components["Health"];
        assert!(!h.native);
        assert_eq!(h.descriptor, "Health{Current:f,Maximum:f}/8/0,4");
        assert_eq!(h.layout, Layout::from_size_align(8, 4).unwrap());
        assert_eq!((h.fields["Current"].tag, h.fields["Current"].offset), (b'f', 0));
        assert_eq!(h.fields["Maximum"].offset, 4);
        let s = &m.systems[0];
        assert_eq!((s.name.as_str(), s.columns[0].name.as_str(), s.columns[1].name.as_str()), ("Gameplay.Regenerate", "Health", "Regeneration"));
        let m = Manifest::parse("C\tPair{B:f,A:f}/8/0,4\n").unwrap();
        assert!(m.systems.is_empty());
        assert_eq!((m.components["Pair"].fields["A"].offset, m.components["Pair"].fields["B"].offset), (4, 0));
        let m = Manifest::parse(ALL).unwrap();
        let all = &m.components["All"];
        assert_eq!(all.layout, Layout::from_size_align(40, 8).unwrap());
        assert_eq!(["A", "B", "C", "D", "E", "F", "G"].map(|f| all.fields[f].tag), *b"iulLdff");
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}U\tMy.Game+In.Tick\tHealth\tRegeneration\n")).unwrap();
        assert_eq!(m.systems[0].name, "My.Game+In.Tick");
        let m = Manifest::parse(&format!("{HEALTH}N\tPosition{{X:f,Y:f}}/8/0,4\n{REGEN}{RUN}")).unwrap();
        assert!(!m.components["Health"].native && m.components["Position"].native && !m.components["Regeneration"].native);
        assert_eq!(m.components["Position"].descriptor, "Position{X:f,Y:f}/8/0,4");
        assert_eq!(m.systems[0].columns[1].name, "Regeneration");
        let m = Manifest::parse("N\tA{X:f}/4/0\nC\tB{X:f}/4/0\n").unwrap();
        assert!(m.components["A"].native && !m.components["B"].native);
        let m = Manifest::parse("N\tPosition{X:f,Y:f}/8/0,4\n").unwrap();
        assert!(m.components["Position"].native && m.systems.is_empty());
    }
    #[test]
    fn nested_layout_offsets_and_flags_are_independently_checked() {
        let record = "State{Active:b,Owner:Ref{Id:e,Team:i},Age:f}/32/0,8,24";
        let (_, schema) = parse_schema(record, false).unwrap();
        assert_eq!(schema.layout, Layout::from_size_align(32, 8).unwrap());
        assert_eq!(schema.fields["Owner.Team"].offset, 16);
        assert_eq!(schema.fields["Owner.Id"].tag, b'e');
        assert!(schema.validate_flags(&[2; 32]).is_err());
        assert!(parse_schema(record, true).is_err());
        for malformed in [
            record.replace("0,8,24", "0,4,20"),
            record.replace("/32/", "/28/"),
            record.replace("Team:i", "Id:i"),
            record.replace("Id:e", "Id:z"),
            record.replace("Team:i}", "Team:i"),
        ] {
            assert!(parse_schema(&malformed, false).is_err(), "{malformed}");
        }
        let deep = format!("{}X:i{}/4/0", "Nest{Value:".repeat(33), "}".repeat(33));
        assert!(err(parse_schema(&deep, false)).contains("nesting"));
    }

    #[test]
    fn validates_observers_message_access_and_command_lengths() {
        let schema = "E\tHit{Damage:i}/4/0\nM\tPoints{Amount:i}/4/0\n";
        let observer = "O\tGame.Award\tHit\t>Points\n";
        let reader = "U\tGame.Score\t\t\tV\tI\t<Points\n";
        let manifest = Manifest::parse(&format!("{schema}{observer}{reader}")).unwrap();
        assert_eq!(manifest.observers[0].event, "Hit");
        assert!(manifest.observers[0].writers["Points"]);
        assert!(manifest.systems[0].input && !manifest.systems[0].messages["Points"]);
        for bad in [
            format!("{reader}{observer}"), format!("{observer}{observer}"),
            observer.replace("Hit", "Points"), observer.replace(">Points", "<Points"),
            observer.replace(">Points", ">Missing"), observer.replace(">Points", ">Points\t>Points"),
            reader.replace("<Points", "<Hit"), reader.replace("<Points", "<Points\t>Points"),
            reader.replace("<Points", "<Points\tI"),
        ] {
            assert!(Manifest::parse(&format!("{schema}{bad}")).is_err(), "{bad:?}");
        }
        for tag in [5, 6, 7] {
            let mut record = cat(&[&ints(&[1]), &[tag], &ints(&[3]), b"Hit"]);
            if tag != 6 { record.extend(ints(&[4, 123])); }
            for end in 1..record.len() {
                assert!(commands(&record[..end], &manifest.components).is_err());
            }
            assert!(commands(&record, &manifest.components).is_ok());
        }
    }
    #[test]
    fn rejects_invalid_manifests() {
        for (text, needle) in [
            ("", "LF"), ("\u{feff}C\tA{X:f}/4/0\n", "BOM"), ("C\tA{X:f}/4/0", "LF"), ("C\tA{X:f}/4/0\r\n", "LF"),
            ("C\tA{X:f}/4/0\n\n", "empty line"), ("U\tG.R\tA\tB\n", "component"), ("X\tA{X:f}/4/0\n", "C, N, R, S, M, E, O or U"),
            ("C\tA{X:f}/4/0\nC\tA{Y:f}/4/0\n", "duplicate component"), ("C\tB{X:f}/4/0\nC\tA{X:f}/4/0\n", "sorted"),
            ("N\tA{X:f}/4/0\nN\tA{X:f}/4/0\n", "duplicate component"), ("N\tA{X:f}/4/0\nC\tA{Y:f}/4/0\n", "duplicate component"),
            ("C\tB{X:f}/4/0\nN\tA{X:f}/4/0\n", "sorted"),
            ("C\tA{X:f}/4/0\nC\tB{X:f}/4/0\nU\tG.R\tA\tB\nC\tC{X:f}/4/0\n", "after system"),
            ("C\tA{X:f}/4/0\nC\tB{X:f}/4/0\nU\tG.R\tA\tB\nN\tC{X:f}/4/0\n", "after system"),
            ("C\thealth{X:f}/4/0\n", "component name"), ("N\thealth{X:f}/4/0\n", "component name"), ("C\tA{X_1:f}/4/0\n", "field name"),
            ("C\tA{A:f}/4/0\n", "conflicts"), ("C\tA{X:f,X:u}/8/0,4\n", "duplicate field"),
            ("C\tA{X:u8}/4/0\n", "unsupported type"), ("N\tA{X:u8}/4/0\n", "unsupported type"), ("C\tA{}/0/\n", "at least one field"),
            ("C\tA{X:f}/0/0\n", "size"), ("N\tA{X:f}/0/0\n", "size"), ("C\tA{X:f}/4/4\n", "contiguous"), ("C\tA{X:f,Y:f}/8/0,0\n", "contiguous"),
            ("C\tA{X:f,Y:f}/8/0\n", "offsets"), ("C\tA{X:f,Y:f}/8/0,4,8\n", "offsets"),
            ("C\tA{X:f,Y:d}/16/0,8\n", "contiguous"), ("C\tA{X:f,Y:d}/16/0,4\n", "aligned"),
            ("C\tA{X:d,Y:f}/12/0,8\n", "alignment"), ("C\tA{X:f}/04/0\n", "decimal"),
            ("C\tA{X:f}/99999999999999999999999999/0\n", "too large"), ("C\tA{X:f}/4\n", "expected /"),
            ("C\tA{X:f/4/0\n", "no '}'"), ("C\tAX:f}/4/0\n", "no '{'"),
        ] {
            let message = err(Manifest::parse(text));
            assert!(message.contains(needle), "{text:?}: {message}");
        }
        for (line, needle) in [
            ("U\tG.R\tA\tMissing\n", "unknown readable"), ("U\tG.R\tMissing\tA\n", "unknown writable"),
            ("U\tG.R\tA\tA\n", "aliases"), ("U\tR\tA\tB\n", "system name"), ("U\tG..R\tA\tB\n", "system name"),
            ("U\tG R\tA\tB\n", "system name"), ("U\tG.R\tA\n", "expected U"), ("U\tG.R\tA\tB\textra\n", "expected U"),
        ] {
            let message = err(Manifest::parse(&format!("{HEAD}{line}")));
            assert!(message.contains(needle), "{line:?}: {message}");
        }
        let duplicate = format!("{HEALTH}{REGEN}{RUN}{RUN}");
        assert!(err(Manifest::parse(&duplicate)).contains("duplicate system"));
    }
    #[test]
    fn resource_manifest_and_startup_are_checked_separately_from_components() {
        let schema = "C\tA{X:f}/4/0\nR\tB{X:f}/4/0\nR\tC{X:f}/4/0\n";
        for line in [
            "R\tA{X:f}/4/0", "C\tC{X:f}/4/0", "U\tG.R\tA\tB", "U\tG.R\t\t\t+A",
            "U\tG.R\t\t\t+B\t-B", "U\tG.R\t\t", "U\tG.R\t\t\tT", "U\tG.R\t\t\t+C\tT\tT",
        ] {
            assert!(Manifest::parse(&format!("{schema}{line}\n")).is_err(), "{line}");
        }
        let m = Manifest::parse(&format!("{schema}U\tG.R\t\t\t+B\t-C\tT\n")).unwrap();
        let value = &[0; 4][..];
        let startup = |fields: &[(&str, &[u8])]| {
            let mut data = payload(&[fields]);
            data[..4].copy_from_slice(&0i32.to_le_bytes());
            data
        };
        let good = startup(&[("B", value), ("C", value)]);
        assert_eq!(m.startup(&good).unwrap().resources.len(), 2);
        for len in 0..good.len() { assert!(m.startup(&good[..len]).is_err()); }
        assert!(m.startup(&startup(&[("B", value)])).is_err());
        assert!(m.startup(&startup(&[("B", value), ("B", value)])).is_err());
        assert!(m.startup(&startup(&[("A", value), ("C", value)])).is_err());
        assert!(m.startup(&payload(&[&[("B", value)]])).is_err());
    }
    #[test]
    fn checks_all_query_terms_and_encodes_their_layouts() {
        let text = format!("{HEAD}U\tGame.Run\t@WA|rB\t\tT\n");
        let m = Manifest::parse(&text).unwrap();
        assert_eq!(m.systems[0].descriptors(&m.components), ("@WA{X:f}/4/0|rB{X:f}/4/0".into(), String::new()));
        for spec in ["", "WA|RB|+A", "RA|wA", "RB|-C", "xA", "wA|-B", "+A|", "WA|+B|-B", "é"] {
            assert!(Manifest::parse(&format!("{HEAD}F\tGame.Run\t@{spec}\t\n")).is_err(), "{spec}");
        }
    }
    #[test]
    fn decodes_spawns() {
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}")).unwrap();
        let health: Vec<u8> = [1.5f32, 2.5].iter().flat_map(|v| v.to_le_bytes()).collect();
        let regen = 3.0f32.to_le_bytes();
        let e0 = &[("Health", &health[..]), ("Regeneration", &regen[..])];
        let e1 = &[("Regeneration", &regen[..])];
        let spawns = m.startup(&payload(&[e0, e1])).unwrap().spawns;
        assert_eq!(spawns.len(), 2);
        assert_eq!(spawns[0].components[0], ("Health".to_owned(), health));
        assert_eq!(spawns[0].components[1], ("Regeneration".to_owned(), regen.to_vec()));
        assert_eq!(spawns[1].components.len(), 1);
        assert_eq!(spawns[1].components[0], ("Regeneration".to_owned(), regen.to_vec()));
        assert!(m.startup(&0i32.to_le_bytes()).unwrap().spawns.is_empty());
        let data = [0xde, 0xad, 0xbe, 0xef, 0, 1, 2, 3];
        let bytes = payload(&[&[("Health", &data)]]);
        let one = Manifest::parse(HEALTH).unwrap().startup(&bytes).unwrap().spawns;
        assert_eq!(one[0].components[0], ("Health".to_owned(), data.to_vec()));
    }
    #[test]
    fn rejects_malformed_spawns() {
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}")).unwrap();
        let h = [0u8; 8];
        let good = payload(&[&[("Health", &h)]]);
        for len in 0..good.len() { assert!(m.startup(&good[..len]).is_err(), "prefix {len}"); }
        let mut trailing = good.clone(); trailing.push(0);
        let bad_utf8 = cat(&[&ints(&[1, 1, 2]), &[0xff, 0xfe]]);
        let short_data = cat(&[&ints(&[1, 1, 6]), b"Health", &ints(&[8]), &[0, 0, 0]]);
        let negative_data = cat(&[&ints(&[1, 1, 6]), b"Health", &ints(&[-1])]);
        let wrong = payload(&[&[("Health", &[0u8; 4])]]);
        let duplicate = payload(&[&[("Health", &h), ("Health", &h)]]);
        let unknown = payload(&[&[("Unknown", &h)]]);
        let too_many = payload(&[&[("Health", &h), ("Regeneration", &[0u8; 4]), ("Health", &h)]]);
        for (bytes, needle) in [
            (&[][..], "truncated"), (&ints(&[-1]), "negative entity count"), (&ints(&[i32::MAX]), "exceeds payload"),
            (&ints(&[1, 0]), "no components"), (&ints(&[1, -2]), "negative component count"),
            (&ints(&[1, i32::MAX]), "exceeds"), (&ints(&[1000]), "exceeds payload"),
            (&ints(&[1, 1, -1]), "negative component name length"), (&ints(&[1, 1, i32::MAX]), "truncated component name"),
            (&bad_utf8, "UTF-8"), (&negative_data, "negative component byte length"),
            (&short_data, "truncated component bytes"), (&trailing, "trailing bytes"), (&ints(&[0, 0]), "trailing bytes"),
            (&wrong, "expected 8"), (&duplicate, "duplicate component"), (&unknown, "unknown component"),
            (&too_many, "exceeds the 2 declared"),
        ] {
            let message = err(m.startup(bytes));
            assert!(message.contains(needle), "{needle}: {message}");
        }
    }
    #[test]
    fn decodes_commands() {
        let m = Manifest::parse(&format!("{HEALTH}N\tPosition{{X:f,Y:f}}/8/0,4\n")).unwrap();
        let health: Vec<u8> = [1.5f32, 2.5].iter().flat_map(|v| v.to_le_bytes()).collect();
        let position: Vec<u8> = [3.0f32, 4.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let record = payload(&[&[("Health", &health), ("Position", &position)]]);
        let id = 0xfedc_ba98_7654_3210u64;
        let id2 = 0x8000_0000_0000_0001u64;
        let good = cat(&[
            &ints(&[5]), &[1], &record[4..], &[2], &id.to_le_bytes(),
            &[3], &id.to_le_bytes(), &record[4..], &[4], &id.to_le_bytes(), &ints(&[6]), b"Health",
            &[4], &id2.to_le_bytes(), &ints(&[8]), b"Position",
        ]);
        let entity = vec![("Health".to_owned(), health), ("Position".to_owned(), position)];
        assert_eq!(commands(&good, &m.components).unwrap(), vec![
            Command::Spawn(Tree { components: entity.clone(), children: vec![] }), Command::Despawn(id), Command::Insert(id, entity.clone()),
            Command::Remove(id, "Health".to_owned()), Command::Remove(id2, "Position".to_owned()),
        ]);
        assert!(commands(&[], &m.components).unwrap().is_empty());
        assert!(commands(&ints(&[0]), &m.components).unwrap().is_empty());
    }
    #[test]
    fn rejects_malformed_commands() {
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}")).unwrap();
        let h = [0u8; 8];
        let r = payload(&[&[("Health", &h)]]);
        let record = &r[4..];
        let id = 7u64.to_le_bytes();
        let good = cat(&[&ints(&[1]), &[1], record]);
        for len in 1..good.len() { assert!(commands(&good[..len], &m.components).is_err(), "prefix {len}"); }
        let mut trailing = good.clone(); trailing.push(0);
        let unknown_record = payload(&[&[("Unknown", &h)]]);
        let duplicate_record = payload(&[&[("Health", &h), ("Health", &h)]]);
        let wrong_record = payload(&[&[("Health", &[0u8; 4])]]);
        let two_cmds_short = cat(&[&ints(&[2]), &[2], &id]);
        let short_id = cat(&[&ints(&[1]), &[2], &id[..7]]);
        let insert_short_id = cat(&[&ints(&[1]), &[3], &[0; 4]]);
        let insert_no_record = cat(&[&ints(&[1]), &[3], &id]);
        let spawn_empty = cat(&[&ints(&[1]), &[1], &ints(&[0])]);
        let spawn_negative_count = cat(&[&ints(&[1]), &[1], &ints(&[-2])]);
        let spawn_too_many = cat(&[&ints(&[1]), &[1], &ints(&[3])]);
        let spawn_negative_name = cat(&[&ints(&[1]), &[1], &ints(&[1, -1])]);
        let spawn_short_data = cat(&[&ints(&[1]), &[1], &ints(&[1, 6]), b"Health", &ints(&[8]), &[0, 0, 0]]);
        let spawn_negative_data = cat(&[&ints(&[1]), &[1], &ints(&[1, 6]), b"Health", &ints(&[-1])]);
        let spawn_wrong = cat(&[&ints(&[1]), &[1], &wrong_record[4..]]);
        let spawn_duplicate = cat(&[&ints(&[1]), &[1], &duplicate_record[4..]]);
        let spawn_unknown = cat(&[&ints(&[1]), &[1], &unknown_record[4..]]);
        let insert_unknown = cat(&[&ints(&[1]), &[3], &id, &unknown_record[4..]]);
        let insert_empty = cat(&[&ints(&[1]), &[3], &id, &ints(&[0])]);
        let remove_short_id = cat(&[&ints(&[1]), &[4], &[0; 4]]);
        let remove_negative_name = cat(&[&ints(&[1]), &[4], &id, &ints(&[-1])]);
        let remove_empty_name = cat(&[&ints(&[1]), &[4], &id, &ints(&[0])]);
        let remove_dotted = cat(&[&ints(&[1]), &[4], &id, &ints(&[15]), b"Gameplay.Health"]);
        let remove_unknown = cat(&[&ints(&[1]), &[4], &id, &ints(&[7]), b"Missing"]);
        let remove_short_name = cat(&[&ints(&[1]), &[4], &id, &ints(&[6]), &b"Health"[..3]]);
        let remove_bad_utf8 = cat(&[&ints(&[1]), &[4], &id, &ints(&[2]), &[0xff, 0xfe]]);
        for (bytes, needle) in [
            (&[0][..], "truncated command count"), (&ints(&[-1]), "negative command count"),
            (&ints(&[i32::MAX]), "exceeds payload"), (&ints(&[1]), "exceeds payload"),
            (&ints(&[1, 99]), "unknown command tag 99"), (&two_cmds_short, "truncated command tag"),
            (&short_id, "truncated entity id"), (&insert_short_id, "truncated entity id"),
            (&insert_no_record, "truncated component count"), (&spawn_empty, "no components"),
            (&spawn_negative_count, "negative component count"), (&spawn_too_many, "exceeds the 2 declared"),
            (&spawn_negative_name, "negative component name length"), (&spawn_short_data, "truncated component bytes"),
            (&spawn_negative_data, "negative component byte length"), (&spawn_wrong, "expected 8"),
            (&spawn_duplicate, "duplicate component"), (&spawn_unknown, "unknown component"),
            (&insert_unknown, "unknown component"), (&insert_empty, "no components"),
            (&remove_short_id, "truncated entity id"), (&remove_negative_name, "negative component name length"),
            (&remove_empty_name, "component name"), (&remove_dotted, "component name"),
            (&remove_unknown, "unknown component"), (&remove_short_name, "truncated component name"),
            (&remove_bad_utf8, "UTF-8"), (&trailing, "trailing bytes"), (&ints(&[0, 0]), "trailing bytes"),
        ] {
            let message = err(commands(bytes, &m.components));
            assert!(message.contains(needle), "{needle}: {message}");
        }
    }
}
