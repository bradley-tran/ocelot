//! Changes the objects of a PDF, and writes the new ones after the end of the file. That is how the format wants it: the
//! file stays as it was, and whoever reads it looks at the end first.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;

use aws_lc_rs::cipher::{
    AES_128, AES_256, DecryptionContext, PaddedBlockEncryptingKey, UnboundCipherKey,
};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use hayro::hayro_syntax::object::{Dict as Read, MaybeRef, Object, ObjectIdentifier as Id};
use hayro::hayro_syntax::xref::{ObjectPlace, XRef};
use hayro::hayro_syntax::{EncryptionKey, rc4};

/// How deep objects can be in each other. More is from a mistake, or there to do harm.
const DEEPEST: usize = 40;

/// Something in a PDF. Unlike that of the library, one can change it.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Text(Vec<u8>),
    Name(Vec<u8>),
    List(Vec<Self>),
    Dict(Dict),
    /// Another object, by its number.
    Ref(Id),
    /// Data with what there is to know about it. That of the file itself is not here, because nobody changes it.
    Stream(Dict, Vec<u8>),
}

impl Value {
    pub fn name(name: impl AsRef<[u8]>) -> Self {
        Self::Name(name.as_ref().to_vec())
    }

    pub fn numbers(numbers: impl IntoIterator<Item = f64>) -> Self {
        Self::List(numbers.into_iter().map(Self::Number).collect())
    }

    /// Writes a text that people can read, in letters that every program knows if that is enough.
    pub fn text(text: &str) -> Self {
        if text.is_ascii() {
            return Self::Text(text.as_bytes().to_vec());
        }
        let units = text.encode_utf16().flat_map(u16::to_be_bytes);
        Self::Text([0xFE, 0xFF].into_iter().chain(units).collect())
    }

    /// Takes over an object of the library.
    fn read(object: &Object<'_>, depth: usize) -> Self {
        if depth > DEEPEST {
            return Self::Null;
        }
        match object {
            Object::Null(_) => Self::Null,
            Object::Boolean(it) => Self::Bool(*it),
            Object::Number(it) => Self::Number(it.as_f64()),
            Object::String(it) => Self::Text(it.as_bytes().to_vec()),
            Object::Name(it) => Self::Name(it.as_ref().to_vec()),
            Object::Array(it) => {
                let items = it.raw_iter();
                Self::List(items.map(|it| Self::read_raw(&it, depth)).collect())
            }
            Object::Dict(it) => Self::Dict(Dict::read(it, depth)),
            Object::Stream(it) => Self::Stream(Dict::read(it.dict(), depth), Vec::new()),
        }
    }

    fn read_raw(raw: &MaybeRef<Object<'_>>, depth: usize) -> Self {
        match raw {
            MaybeRef::Ref(other) => Self::Ref((*other).into()),
            MaybeRef::NotRef(object) => Self::read(object, depth + 1),
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn as_name(&self) -> Option<&[u8]> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    /// The text of a string, a name or a stream is not the same, but this only reads strings.
    pub fn as_text(&self) -> Option<String> {
        match self {
            Self::Text(bytes) => Some(super::read_text(bytes)),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) | Self::Stream(dict, _) => Some(dict),
            _ => None,
        }
    }

    fn step(&mut self, step: &Step) -> Option<&mut Self> {
        match (self, step) {
            (Self::Dict(dict), Step::Key(key)) => dict.0.get_mut(key),
            (Self::List(list), Step::Index(index)) => list.get_mut(*index),
            _ => None,
        }
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Dict(BTreeMap<Vec<u8>, Value>);

impl Dict {
    fn read(dict: &Read<'_>, depth: usize) -> Self {
        let entries = dict.entries();
        let entries = entries.map(|(key, its)| (key.to_vec(), Value::read_raw(&its, depth)));
        Self(entries.collect())
    }

    /// The same with something more.
    pub fn with(mut self, key: &str, value: Value) -> Self {
        self.set(key, value);
        self
    }

    pub fn raw(&self, key: impl AsRef<[u8]>) -> Option<&Value> {
        self.0.get(key.as_ref())
    }

    pub fn set(&mut self, key: impl AsRef<[u8]>, value: Value) {
        self.0.insert(key.as_ref().to_vec(), value);
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.0.remove(key.as_bytes())
    }

    pub fn keys(&self) -> impl Iterator<Item = &[u8]> {
        self.0.keys().map(Vec::as_slice)
    }
}

/// How to get from an object to something in it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Step {
    Key(Vec<u8>),
    Index(usize),
}

/// Where something is in a file. Not everything in there has a number of its own.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Place {
    id: Id,
    steps: Vec<Step>,
}

impl From<Id> for Place {
    fn from(id: Id) -> Self {
        Self {
            id,
            steps: Vec::new(),
        }
    }
}

/// The objects of a file with what has changed about them.
pub struct Book {
    file: XRef,
    changed: BTreeMap<(u32, i32), Value>,
    /// The first number that no object has.
    free: u32,
    first_free: u32,
}

impl Book {
    pub fn new(file: &XRef) -> Self {
        let numbers = file.places().into_iter().map(|(id, _)| id.obj_number);
        let size = file
            .trailer()
            .and_then(|trailer| trailer.get::<u32>("Size"));
        let free = numbers.max().map_or(1, |last| last + 1);
        let free = free.max(size.filter(|size| *size < 1 << 23).unwrap_or(0));
        Self {
            file: file.clone(),
            changed: BTreeMap::new(),
            free,
            first_free: free,
        }
    }

    pub fn file(&self) -> &XRef {
        &self.file
    }

    /// An object with its changes.
    fn object(&self, id: Id) -> Value {
        if let Some(value) = self.changed.get(&(id.obj_number, id.gen_number)) {
            return value.clone();
        }
        let object = self.file.get::<Object<'_>>(id);
        object.map_or(Value::Null, |object| Value::read(&object, 0))
    }

    /// What a value means, if it only says where that is.
    pub fn resolve(&self, value: &Value) -> Value {
        let mut value = value.clone();
        for _ in 0..DEEPEST {
            match value {
                Value::Ref(id) => value = self.object(id),
                other => return other,
            }
        }
        Value::Null
    }

    pub fn get(&self, dict: &Dict, key: impl AsRef<[u8]>) -> Option<Value> {
        let value = self.resolve(dict.raw(key)?);
        (value != Value::Null).then_some(value)
    }

    pub fn get_dict(&self, dict: &Dict, key: impl AsRef<[u8]>) -> Option<Dict> {
        match self.get(dict, key)? {
            Value::Dict(dict) | Value::Stream(dict, _) => Some(dict),
            _ => None,
        }
    }

    pub fn get_list(&self, dict: &Dict, key: &str) -> Vec<Value> {
        match self.get(dict, key) {
            Some(Value::List(list)) => list,
            _ => Vec::new(),
        }
    }

    pub fn get_number(&self, dict: &Dict, key: &str) -> Option<f64> {
        self.get(dict, key)?.as_number()
    }

    /// A number that is a collection of yes and no.
    pub fn get_flags(&self, dict: &Dict, key: &str) -> u32 {
        // Some files write these as large positive numbers, others as negative ones.
        let flags = self.get_number(dict, key).unwrap_or(0.0);
        flags as i64 as u32
    }

    pub fn get_numbers(&self, dict: &Dict, key: &str) -> Vec<f64> {
        let list = self.get_list(dict, key);
        let numbers = list.iter().map(|it| self.resolve(it).as_number());
        numbers.collect::<Option<_>>().unwrap_or_default()
    }

    pub fn get_text(&self, dict: &Dict, key: &str) -> Option<String> {
        self.get(dict, key)?.as_text()
    }

    /// What everything else belongs to.
    pub fn root(&self) -> Place {
        self.file.root_id().into()
    }

    /// What is at a place.
    pub fn at(&self, place: &Place) -> Value {
        let mut object = self.object(place.id);
        let mut value = &mut object;
        for step in &place.steps {
            match value.step(step) {
                Some(next) => value = next,
                None => return Value::Null,
            }
        }
        std::mem::replace(value, Value::Null)
    }

    pub fn dict_at(&self, place: &Place) -> Option<Dict> {
        match self.at(place) {
            Value::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    fn inside(&self, place: &Place, step: Step) -> Option<Place> {
        let mut inner = place.clone();
        inner.steps.push(step);
        match self.at(&inner) {
            Value::Null => None,
            // It is somewhere else, possibly not directly.
            Value::Ref(mut id) => {
                for _ in 0..DEEPEST {
                    match self.object(id) {
                        Value::Ref(next) => id = next,
                        Value::Null => return None,
                        _ => return Some(id.into()),
                    }
                }
                None
            }
            _ => Some(inner),
        }
    }

    /// The place of what a dictionary has under a name.
    pub fn below(&self, place: &Place, key: &str) -> Option<Place> {
        self.inside(place, Step::Key(key.as_bytes().to_vec()))
    }

    /// The places of everything in a list.
    pub fn all_in(&self, place: &Place) -> Vec<Place> {
        let count = match self.at(place) {
            Value::List(list) => list.len(),
            _ => 0,
        };
        let places = (0..count).map(|index| self.inside(place, Step::Index(index)));
        places.flatten().collect()
    }

    /// Changes the dictionary at a place.
    pub fn change(&mut self, place: &Place, change: impl FnOnce(&mut Dict)) {
        let mut object = self.object(place.id);
        let mut value = &mut object;
        for step in &place.steps {
            match value.step(step) {
                Some(next) => value = next,
                None => return,
            }
        }
        if let Value::Dict(dict) = value {
            let before = dict.clone();
            change(dict);
            if *dict != before {
                let key = (place.id.obj_number, place.id.gen_number);
                self.changed.insert(key, object);
            }
        }
    }

    /// Adds an object, and gives what stands for it.
    pub fn add(&mut self, value: Value) -> Value {
        let id = Id::new(self.free, 0);
        self.free += 1;
        self.changed.insert((id.obj_number, 0), value);
        Value::Ref(id)
    }

    /// Takes an object away that [`Self::add`] has made, because something else has taken its place.
    pub fn drop_added(&mut self, value: &Value) {
        if let Value::Ref(id) = value
            && id.obj_number >= self.first_free
        {
            self.changed.remove(&(id.obj_number, id.gen_number));
        }
    }

    /// Everything that has changed, to keep it in case the next change goes wrong.
    pub fn copy(&self) -> (BTreeMap<(u32, i32), Value>, u32) {
        (self.changed.clone(), self.free)
    }

    pub fn go_back(&mut self, (changed, free): (BTreeMap<(u32, i32), Value>, u32)) {
        (self.changed, self.free) = (changed, free);
    }

    /// Writes what comes after the end of the file to change it.
    pub fn write(&self, file: &[u8]) -> Result<Vec<u8>, String> {
        let broken = || "Ocelot cannot add anything to this file".to_owned();
        if self.changed.is_empty() {
            return Ok(Vec::new());
        }
        let encryption = self.file.encryption();
        let mut out = b"\n".to_vec();
        let mut places = BTreeMap::new();
        for ((number, generation), value) in &self.changed {
            let id = Id::new(*number, *generation);
            places.insert(
                *number,
                (ObjectPlace::Offset(file.len() + out.len()), *generation),
            );
            let (texts, streams) = match encryption {
                Some(it) => (it.string_key(id), it.stream_key(id)),
                None => (EncryptionKey::None, EncryptionKey::None),
            };
            let _ = writeln!(out, "{number} {generation} obj");
            let keys = Keys { texts, streams };
            write_value(&mut out, value, &keys).ok_or_else(broken)?;
            out.extend(b"\nendobj\n");
        }
        let trailer = self.file.trailer();
        let old = trailer.map_or_else(Dict::default, |trailer| Dict::read(&trailer, 0));
        let mut trailer = Dict::default();
        for key in ["Root", "Info", "Encrypt", "ID"] {
            if let Some(value) = old.raw(key) {
                trailer.set(key, value.clone());
            }
        }
        if let Some(Value::List(ids)) = trailer.0.get_mut(&b"ID"[..])
            && let [_, now] = &mut ids[..]
        {
            // The second one is for telling different editions of the same file from each other.
            let mut id = [0; 16];
            getrandom::fill(&mut id).map_err(|_| broken())?;
            *now = Value::Text(id.to_vec());
        }
        trailer.set("Root", Value::Ref(self.file.root_id()));

        let last = last_table(file).filter(|_| !self.file.is_repaired());
        let start = file.len() + out.len();
        match last {
            Some(last) => trailer.set("Prev", Value::Number(last as f64)),
            None => {
                // The old list is useless, so the new one has everything.
                for (id, place) in self.file.places() {
                    places
                        .entry(id.obj_number)
                        .or_insert((place, id.gen_number));
                }
            }
        }
        let is_plain = last.is_some_and(|last| file[last..].starts_with(b"xref"));
        if is_plain {
            trailer.set("Size", Value::Number(self.free.into()));
            write_table(&mut out, &places);
            out.extend(b"trailer\n");
            write_value(&mut out, &Value::Dict(trailer), &Keys::NONE).ok_or_else(broken)?;
        } else {
            places.insert(self.free, (ObjectPlace::Offset(start), 0));
            trailer.set("Size", Value::Number(f64::from(self.free) + 1.0));
            let _ = writeln!(out, "{} 0 obj", self.free);
            let table = pack_table(trailer, &places);
            write_value(&mut out, &table, &Keys::NONE).ok_or_else(broken)?;
            out.extend(b"\nendobj");
        }
        let _ = write!(out, "\nstartxref\n{start}\n%%EOF\n");
        Ok(out)
    }

    /// Goes through the tree of all fields, with their full names. Only the last ones of each branch have a value.
    pub fn fields(&self, form: &Place) -> Vec<(String, Place)> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let first = self.below(form, "Fields");
        let first = first.map_or(Vec::new(), |list| self.all_in(&list));
        let mut waiting: Vec<_> = first
            .into_iter()
            .rev()
            .map(|it| (String::new(), it))
            .collect();
        while let Some((around, place)) = waiting.pop() {
            if !seen.insert(place.clone()) {
                continue;
            }
            let Some(dict) = self.dict_at(&place) else {
                continue;
            };
            let name = match self.get_text(&dict, "T") {
                Some(own) if around.is_empty() => own,
                Some(own) => format!("{around}.{own}"),
                None => around,
            };
            let below = self.below(&place, "Kids");
            let below = below.map_or(Vec::new(), |list| self.all_in(&list));
            let is_field = |it: &Place| self.dict_at(it).is_some_and(|it| it.raw("T").is_some());
            let below: Vec<_> = below.into_iter().filter(is_field).collect();
            if below.is_empty() {
                found.push((name, place));
            } else {
                waiting.extend(below.into_iter().rev().map(|it| (name.clone(), it)));
            }
        }
        found
    }
}

/// Packs data as most files do.
pub fn pack(data: &[u8]) -> Value {
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    // This only writes to memory.
    let packed = packer.write_all(data).and_then(|()| packer.finish());
    match packed {
        Ok(packed) => {
            let dict = Dict::default().with("Filter", Value::name("FlateDecode"));
            Value::Stream(dict, packed)
        }
        Err(_) => Value::Stream(Dict::default(), data.to_vec()),
    }
}

/// Where the last list of all objects starts.
fn last_table(file: &[u8]) -> Option<usize> {
    const WORD: &[u8] = b"startxref";
    let start = file.windows(WORD.len()).rposition(|it| it == WORD)?;
    let rest = file[start + WORD.len()..].trim_ascii_start();
    let end = rest.iter().position(|byte| !byte.is_ascii_digit())?;
    let place = std::str::from_utf8(&rest[..end]).ok()?.parse().ok()?;
    (place < file.len()).then_some(place)
}

/// What to encrypt an object with.
struct Keys {
    texts: EncryptionKey,
    streams: EncryptionKey,
}

impl Keys {
    const NONE: Self = Self {
        texts: EncryptionKey::None,
        streams: EncryptionKey::None,
    };
}

fn encrypt(key: &EncryptionKey, data: &[u8]) -> Option<Vec<u8>> {
    match key {
        EncryptionKey::None => Some(data.to_vec()),
        EncryptionKey::Rc4(key) => Some(rc4(key, data)),
        EncryptionKey::Aes(key) => {
            let kind = if key.len() == 16 { &AES_128 } else { &AES_256 };
            let key = UnboundCipherKey::new(kind, key).ok()?;
            let key = PaddedBlockEncryptingKey::cbc_pkcs7(key).ok()?;
            let mut data = data.to_vec();
            let DecryptionContext::Iv128(start) = key.encrypt(&mut data).ok()? else {
                return None;
            };
            Some([&start.as_ref()[..], &data].concat())
        }
    }
}

/// Writes a value. This fails if it cannot be encrypted.
fn write_value(out: &mut Vec<u8>, value: &Value, keys: &Keys) -> Option<()> {
    match value {
        Value::Null => out.extend(b"null"),
        Value::Bool(it) => out.extend(it.to_string().bytes()),
        Value::Number(it) => out.extend(number(*it).bytes()),
        Value::Text(bytes) => {
            out.push(b'<');
            for byte in encrypt(&keys.texts, bytes)? {
                let _ = write!(out, "{byte:02X}");
            }
            out.push(b'>');
        }
        Value::Name(name) => write_name(out, name),
        Value::List(list) => {
            out.push(b'[');
            for (index, item) in list.iter().enumerate() {
                if index > 0 {
                    out.push(b' ');
                }
                write_value(out, item, keys)?;
            }
            out.push(b']');
        }
        Value::Dict(dict) => {
            out.extend(b"<<");
            for (key, value) in &dict.0 {
                write_name(out, key);
                out.push(b' ');
                write_value(out, value, keys)?;
            }
            out.extend(b">>");
        }
        Value::Ref(id) => {
            let _ = write!(out, "{} {} R", id.obj_number, id.gen_number);
        }
        Value::Stream(dict, data) => {
            let data = encrypt(&keys.streams, data)?;
            let dict = dict
                .clone()
                .with("Length", Value::Number(data.len() as f64));
            write_value(out, &Value::Dict(dict), keys)?;
            out.extend(b"\nstream\n");
            out.extend(data);
            out.extend(b"\nendstream");
        }
    }
    Some(())
}

fn write_name(out: &mut Vec<u8>, name: &[u8]) {
    out.push(b'/');
    for byte in name {
        match byte {
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%' | b'#' => {
                let _ = write!(out, "#{byte:02X}");
            }
            b'!'..=b'~' => out.push(*byte),
            _ => {
                let _ = write!(out, "#{byte:02X}");
            }
        }
    }
}

/// Writes a number without more digits than it needs.
pub fn number(number: f64) -> String {
    if !number.is_finite() {
        return "0".into();
    }
    if number.fract() == 0.0 {
        return format!("{number:.0}");
    }
    // The library reads most of them with this precision, which has more digits otherwise.
    format!("{}", number as f32)
}

type Places = BTreeMap<u32, (ObjectPlace, i32)>;

/// Writes the list of objects as old files have it.
fn write_table(out: &mut Vec<u8>, places: &Places) {
    out.extend(b"xref\n");
    for range in ranges(places) {
        let _ = writeln!(out, "{} {}", range.start, range.len());
        for number in range {
            if let Some((ObjectPlace::Offset(offset), generation)) = places.get(&number) {
                let _ = writeln!(out, "{offset:010} {generation:05} n ");
            }
        }
    }
}

/// The same as newer files have it.
fn pack_table(trailer: Dict, places: &Places) -> Value {
    let mut rows = Vec::new();
    for (place, generation) in places.values() {
        let (kind, first, second) = match place {
            ObjectPlace::Offset(offset) => (1, *offset as u32, *generation as u32),
            ObjectPlace::InStream(stream, index) => (2, *stream, *index),
        };
        rows.push(kind);
        rows.extend(first.to_be_bytes());
        rows.extend(&second.to_be_bytes()[1..]);
    }
    let index = ranges(places).into_iter();
    let index = index.flat_map(|range| [f64::from(range.start), range.len() as f64]);
    let (dict, data) = match pack(&rows) {
        Value::Stream(dict, data) => (dict, data),
        _ => unreachable!("packing always gives a stream"),
    };
    let all = trailer.0.into_iter().chain(dict.0);
    let dict = Dict(all.collect())
        .with("Type", Value::name("XRef"))
        .with("W", Value::numbers([1.0, 4.0, 3.0]))
        .with("Index", Value::numbers(index));
    Value::Stream(dict, data)
}

/// The numbers of objects that follow each other.
fn ranges(places: &Places) -> Vec<std::ops::Range<u32>> {
    let mut ranges: Vec<std::ops::Range<u32>> = Vec::new();
    for number in places.keys() {
        match ranges.last_mut() {
            Some(last) if last.end == *number => last.end += 1,
            _ => ranges.push(*number..*number + 1),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_written_as_files_have_them() {
        let write = |value: Value| {
            let mut out = Vec::new();
            write_value(&mut out, &value, &Keys::NONE).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert_eq!(
            write(Value::numbers([1.0, -0.5, 1e9])),
            "[1 -0.5 1000000000]"
        );
        assert_eq!(write(Value::name("A b/c")), "/A#20b#2Fc");
        assert_eq!(write(Value::text("Hi")), "<4869>");
        assert_eq!(write(Value::text("ễ")), "<FEFF1EC5>");
        let dict = Dict::default().with("N", Value::Ref(Id::new(7, 1)));
        assert_eq!(write(Value::Dict(dict)), "<</N 7 1 R>>");
    }

    #[test]
    fn numbers_keep_their_precision() {
        assert_eq!(number(f64::from(0.1_f32)), "0.1");
        assert_eq!(number(-3.0), "-3");
        assert_eq!(number(f64::NAN), "0");
    }

    #[test]
    fn objects_in_a_row_share_a_range() {
        let place = (ObjectPlace::Offset(0), 0);
        let places = [1, 2, 3, 7, 9, 10].map(|number| (number, place)).into();
        assert_eq!(ranges(&places), [1..4, 7..8, 9..11]);
    }
}
