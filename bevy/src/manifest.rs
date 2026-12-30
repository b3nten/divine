//! Strict parser for the ECS manifest (op 9) and startup spawns (op 10).
use crate::Error;
use std::alloc::Layout;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Spawn = Vec<(String, Vec<u8>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub components: BTreeMap<String, Schema>,
    pub systems: Vec<System>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Schema {
    pub descriptor: String,
    pub layout: Layout,
    pub fields: BTreeMap<String, Field>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Field {
    pub tag: u8,
    pub offset: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct System {
    pub name: String,
    pub write: String,
    pub read: String,
}
macro_rules! bail {
    ($($arg:tt)*) => { return Err(Error::new(format!($($arg)*))) };
}
macro_rules! ensure {
    ($cond:expr => $($arg:tt)*) => { if !$cond { bail!($($arg)*) } };
}
impl Manifest {
    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        ensure!(!text.starts_with('\u{feff}') => "manifest: UTF-8 BOM");
        ensure!(!text.contains('\r') => "manifest: LF line endings only");
        ensure!(text.ends_with('\n') => "manifest: missing final LF");
        let body = &text[..text.len() - 1];
        let (mut components, mut systems) = (BTreeMap::new(), Vec::new());
        let (mut names, mut last) = (BTreeSet::new(), String::new());
        let mut systems_started = false;
        for line in body.split('\n') {
            ensure!(!line.is_empty() => "manifest: empty line");
            if let Some(descriptor) = line.strip_prefix("C\t") {
                ensure!(!systems_started => "manifest: component after system");
                let (name, schema) = parse_schema(descriptor)?;
                ensure!(!components.contains_key(&name) => "duplicate component {name:?}");
                ensure!(name >= last => "component {name:?} not sorted by name");
                last = name.clone();
                components.insert(name, schema);
            } else if let Some(rest) = line.strip_prefix("U\t") {
                systems_started = true;
                let f: Vec<&str> = rest.split('\t').collect();
                ensure!(f.len() == 3 => "manifest: expected U\\tname\\twrite\\tread");
                let (name, write, read) = (f[0], f[1], f[2]);
                ensure!(is_system_name(name) => "invalid system name {name:?}");
                ensure!(components.contains_key(write) => "unknown writable component {write:?}");
                ensure!(components.contains_key(read) => "unknown readable component {read:?}");
                ensure!(write != read => "system aliases {write:?} as write and read");
                ensure!(names.insert(name.to_owned()) => "duplicate system {name:?}");
                let (name, write, read) = (name.to_owned(), write.to_owned(), read.to_owned());
                systems.push(System { name, write, read });
            } else {
                bail!("manifest: expected a C or U line");
            }
        }
        ensure!(!components.is_empty() => "manifest: at least one component");
        Ok(Self {
            components,
            systems,
        })
    }
    pub(crate) fn spawns(&self, bytes: &[u8]) -> Result<Vec<Spawn>, Error> {
        let mut r = bytes;
        let entities = length(&mut r, "entity count")?;
        // Each entity needs at least its 4-byte component count; nothing is
        // allocated from a count until the bytes for it have been decoded.
        ensure!(entities <= r.len() / 4 => "entity count {entities} exceeds payload");
        let mut spawns = Vec::new();
        for _ in 0..entities {
            let count = length(&mut r, "component count")?;
            let declared = self.components.len();
            ensure!(count > 0 => "entity has no components");
            ensure!(count <= declared => "component count {count} exceeds the {declared} declared");
            ensure!(count <= r.len() / 4 => "component count {count} exceeds payload");
            let (mut entity, mut seen) = (Spawn::new(), BTreeSet::new());
            for _ in 0..count {
                let name = string(&mut r, "component name length", "component name")?;
                let Some((key, schema)) = self.components.get_key_value(name) else {
                    bail!("unknown component {name:?}");
                };
                ensure!(seen.insert(name) => "duplicate component {name:?} on one entity");
                let len = length(&mut r, "component byte length")?;
                let size = schema.layout.size();
                ensure!(len == size => "component {name:?} has {len} bytes, expected {size}");
                entity.push((key.clone(), take(&mut r, len, "component bytes")?.to_vec()));
            }
            spawns.push(entity);
        }
        ensure!(r.is_empty() => "trailing bytes in spawn payload");
        Ok(spawns)
    }
}
fn parse_schema(descriptor: &str) -> Result<(String, Schema), Error> {
    let (name, rest) = descriptor.split_once('{').ok_or(Error::new("no '{'"))?;
    ensure!(is_canonical_name(name) => "component name {name:?} is not [A-Z][A-Za-z0-9]*");
    let (list, rest) = rest.split_once('}').ok_or(Error::new("no '}'"))?;
    ensure!(!list.is_empty() => "component {name}: at least one field is required");
    let (mut ordered, mut seen) = (Vec::new(), BTreeSet::new());
    for text in list.split(',') {
        let (field, ty) = text.split_once(':').ok_or(Error::new("no ':'"))?;
        ensure!(is_canonical_name(field) => "bad field name {field:?}");
        ensure!(field != name => "field name conflicts with component name");
        ensure!(seen.insert(field) => "component {name}: duplicate field {field:?}");
        let (tag, width) = match ty.as_bytes() {
            [t @ (b'i' | b'u' | b'f')] => (*t, 4),
            [t @ (b'l' | b'L' | b'd')] => (*t, 8),
            _ => bail!("component {name}: field {field:?} has unsupported type {ty:?}"),
        };
        ordered.push((field, tag, width));
    }
    let tail = rest.strip_prefix('/').ok_or(Error::new("expected /"))?;
    let (sz, offs) = tail.split_once('/').ok_or(Error::new("expected /"))?;
    let size = parse_decimal(sz)?;
    let (mut offsets, mut fields) = (offs.split(','), BTreeMap::new());
    let (mut running, mut align) = (0usize, 1usize);
    for &(field, tag, width) in &ordered {
        let offset = parse_decimal(offsets.next().ok_or(Error::new("too few offsets"))?)?;
        ensure!(offset == running => "offset {offset} is not contiguous (want {running})");
        ensure!(running % width == 0 => "offset {running} not aligned to {width}");
        running = running.saturating_add(width);
        align = align.max(width);
        fields.insert(field.to_owned(), Field { tag, offset });
    }
    ensure!(offsets.next().is_none() => "component {name}: too many offsets");
    ensure!(size == running => "component {name}: size {size} != {running} (padding)");
    ensure!(running % align == 0 => "component {name}: trailing padding for alignment {align}");
    let layout = Layout::from_size_align(running, align).map_err(|_| Error::new("bad layout"))?;
    let descriptor = descriptor.to_owned();
    let schema = Schema {
        descriptor,
        layout,
        fields,
    };
    Ok((name.to_owned(), schema))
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
        assert_eq!(h.descriptor, "Health{Current:f,Maximum:f}/8/0,4");
        assert_eq!(h.layout, Layout::from_size_align(8, 4).unwrap());
        assert_eq!((h.fields["Current"].tag, h.fields["Current"].offset), (b'f', 0));
        assert_eq!(h.fields["Maximum"].offset, 4);
        let s = &m.systems[0];
        assert_eq!((s.name.as_str(), s.write.as_str(), s.read.as_str()), ("Gameplay.Regenerate", "Health", "Regeneration"));
        let m = Manifest::parse("C\tPair{B:f,A:f}/8/0,4\n").unwrap();
        assert!(m.systems.is_empty());
        assert_eq!((m.components["Pair"].fields["A"].offset, m.components["Pair"].fields["B"].offset), (4, 0));
        let m = Manifest::parse(ALL).unwrap();
        let all = &m.components["All"];
        assert_eq!(all.layout, Layout::from_size_align(40, 8).unwrap());
        assert_eq!(["A", "B", "C", "D", "E", "F", "G"].map(|f| all.fields[f].tag), *b"iulLdff");
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}U\tMy.Game+In.Tick\tHealth\tRegeneration\n")).unwrap();
        assert_eq!(m.systems[0].name, "My.Game+In.Tick");
    }
    #[test]
    fn rejects_invalid_manifests() {
        for (text, needle) in [
            ("", "LF"), ("\u{feff}C\tA{X:f}/4/0\n", "BOM"), ("C\tA{X:f}/4/0", "LF"), ("C\tA{X:f}/4/0\r\n", "LF"),
            ("C\tA{X:f}/4/0\n\n", "empty line"), ("U\tG.R\tA\tB\n", "component"), ("X\tA{X:f}/4/0\n", "C or U"),
            ("C\tA{X:f}/4/0\nC\tA{Y:f}/4/0\n", "duplicate component"), ("C\tB{X:f}/4/0\nC\tA{X:f}/4/0\n", "sorted"),
            ("C\tA{X:f}/4/0\nC\tB{X:f}/4/0\nU\tG.R\tA\tB\nC\tC{X:f}/4/0\n", "after system"),
            ("C\thealth{X:f}/4/0\n", "component name"), ("C\tA{X_1:f}/4/0\n", "field name"),
            ("C\tA{A:f}/4/0\n", "conflicts"), ("C\tA{X:f,X:u}/8/0,4\n", "duplicate field"),
            ("C\tA{X:u8}/4/0\n", "unsupported type"), ("C\tA{}/0/\n", "at least one field"),
            ("C\tA{X:f}/0/0\n", "size"), ("C\tA{X:f}/4/4\n", "contiguous"), ("C\tA{X:f,Y:f}/8/0,0\n", "contiguous"),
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
    fn decodes_spawns() {
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}")).unwrap();
        let health: Vec<u8> = [1.5f32, 2.5].iter().flat_map(|v| v.to_le_bytes()).collect();
        let regen = 3.0f32.to_le_bytes();
        let e0 = &[("Health", &health[..]), ("Regeneration", &regen[..])];
        let e1 = &[("Regeneration", &regen[..])];
        let spawns = m.spawns(&payload(&[e0, e1])).unwrap();
        assert_eq!(spawns.len(), 2);
        assert_eq!(spawns[0][0], ("Health".to_owned(), health));
        assert_eq!(spawns[0][1], ("Regeneration".to_owned(), regen.to_vec()));
        assert_eq!(spawns[1].len(), 1);
        assert_eq!(spawns[1][0], ("Regeneration".to_owned(), regen.to_vec()));
        assert!(m.spawns(&0i32.to_le_bytes()).unwrap().is_empty());
        let data = [0xde, 0xad, 0xbe, 0xef, 0, 1, 2, 3];
        let bytes = payload(&[&[("Health", &data)]]);
        let one = Manifest::parse(HEALTH).unwrap().spawns(&bytes).unwrap();
        assert_eq!(one[0][0], ("Health".to_owned(), data.to_vec()));
    }
    #[test]
    fn rejects_malformed_spawns() {
        let m = Manifest::parse(&format!("{HEALTH}{REGEN}")).unwrap();
        let h = [0u8; 8];
        let good = payload(&[&[("Health", &h)]]);
        for len in 0..good.len() { assert!(m.spawns(&good[..len]).is_err(), "prefix {len}"); }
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
            let message = err(m.spawns(bytes));
            assert!(message.contains(needle), "{needle}: {message}");
        }
    }
}
