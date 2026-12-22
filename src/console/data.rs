//! DataCommands for players and host stdin. Parse the original line so a
//! quoted key or SNBT value keeps its exact spaces.
#[path = "data/path.rs"]
mod path;
#[path = "data/selector.rs"]
mod selector;
use super::fill::BlockPosition;
use crate::nbt::{Compound, Tag, snbt};
use crate::play::LocalServer;
use path::Path;
pub(crate) use selector::{Candidate, CandidateSink, Selector};
use std::io;

pub const USAGE: &str = "data get <entity|block|storage> <target> [path] [scale] | data merge <entity|block|storage> <target> <compound> | data remove <entity|block|storage> <target> <path> | data modify <entity|block|storage> <target> <path> <set|merge|append|prepend|insert index> <value tag|from source [path]|string source [path] [start] [end]>";
const UNCHANGED: &str = "Nothing changed. The specified properties already have these values";

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn merge(target: &mut Compound, patch: &Compound) -> bool {
    let mut changed = false;
    for (key, new) in patch.iter() {
        match (target.get_mut_utf16(key.as_utf16()), new) {
            (Some(Tag::Compound(old)), Tag::Compound(add)) => changed |= merge(old, add),
            (Some(old), value) if old == value => {}
            _ => {
                target.insert(key.clone(), new.clone());
                changed = true;
            }
        }
    }
    changed
}

/// Entity merges keep arbitrary custom fields, but an entity keeps its
/// identity: its `id` never appears in the editable record and its `UUID`
/// can only be restated, not replaced.
fn reject_identity_change(target: &Compound, patch: &Compound) -> io::Result<()> {
    if patch.get("id").is_some() {
        return Err(invalid("Cannot change the id of an entity"));
    }
    if let Some(uuid) = patch.get("UUID")
        && target.get("UUID") != Some(uuid)
    {
        return Err(invalid("Cannot change the UUID of an entity"));
    }
    Ok(())
}

fn scale(raw: &str) -> Option<f64> {
    if !raw
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.'))
    {
        return None;
    }
    raw.parse::<f64>().ok().filter(|v| v.is_finite())
}

// StorageDataAccessor formats the scale with Locale.ROOT and "%.2f".
// Java rounds the decimal half up, including the otherwise even 0.125.
fn scale_text(scale: f64) -> String {
    let decimal = scale.abs().to_string();
    let sign = if scale.is_sign_negative() { "-" } else { "" };
    let Some((whole, fraction)) = decimal.split_once('.') else {
        return format!("{sign}{decimal}.00");
    };
    if fraction.len() <= 2 {
        return format!("{sign}{whole}.{fraction:0<2}");
    }
    let cents = fraction[..2].parse::<u8>().unwrap() + u8::from(fraction.as_bytes()[2] >= b'5');
    if cents == 100 {
        // A double with a fractional part is always smaller than 2^52.
        format!("{sign}{}.00", whole.parse::<u64>().unwrap() + 1)
    } else {
        format!("{sign}{whole}.{cents:02}")
    }
}

fn scaled(value: &Tag, path: &str, scale: f64) -> io::Result<i32> {
    let number = match value {
        Tag::Byte(v) => f64::from(*v),
        Tag::Short(v) => f64::from(*v),
        Tag::Int(v) => f64::from(*v),
        Tag::Long(v) => *v as f64,
        Tag::Float(v) => f64::from(f32::from_bits(*v)),
        Tag::Double(v) => f64::from_bits(*v),
        _ => {
            return Err(invalid(format!(
                "Can't get {path}; only numeric tags are allowed"
            )));
        }
    };
    Ok((number * scale).floor() as i32)
}

pub(crate) enum Feedback {
    Modified,
    Pretty(String, i32),
    Scaled {
        path: String,
        factor: String,
        result: i32,
    },
}

fn query(data: &Compound, tail: &str) -> io::Result<Feedback> {
    if tail.is_empty() {
        return Ok(Feedback::Pretty(snbt::pretty(&Tag::Compound(data.clone()))?, 1));
    }
    let (path, rest) = Path::parse(tail).ok_or_else(|| invalid(USAGE))?;
    let value = path.get(data)?;
    if !rest.is_empty() {
        let factor = scale(rest).ok_or_else(|| invalid(USAGE))?;
        return Ok(Feedback::Scaled {
            path: path.name.to_owned(),
            factor: scale_text(factor),
            result: scaled(&value, path.name, factor)?,
        });
    }
    let result = match &value {
        Tag::String(text) => text.as_utf16().len() as i32,
        Tag::Compound(fields) => fields.iter().count() as i32,
        Tag::List(items) => items.len() as i32,
        Tag::ByteArray(items) => items.len() as i32,
        Tag::IntArray(items) => items.len() as i32,
        Tag::LongArray(items) => items.len() as i32,
        _ => scaled(&value, path.name, 1.)?,
    };
    Ok(Feedback::Pretty(snbt::pretty(&value)?, result))
}

/// Render a storage query without a network connection.
pub fn get(id: &str, data: Compound, tail: &str) -> io::Result<String> {
    Ok(match query(&data, tail)? {
        Feedback::Pretty(text, _) => format!("Storage {id} has the following contents: {text}"),
        Feedback::Scaled {
            path,
            factor,
            result,
        } => format!("{path} in storage {id} after scale factor of {factor} is {result}"),
        Feedback::Modified => unreachable!(),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) target: Accessor,
    action: Action,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Accessor {
    Storage(String),
    Entity(Selector),
    Block(BlockPosition),
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Get(String),
    Merge(Compound),
    Remove(String),
    Modify(String, Operation, Source, Option<TextRange>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Operation {
    Set,
    Merge,
    Insert(i32),
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    Value(Tag),
    From(Accessor, String),
    Snapshot(Compound, String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TextRange {
    start: i32,
    end: Option<i32>,
}

impl TextRange {
    fn parse(mut rest: &str) -> io::Result<Self> {
        let index = |s: &str| {
            if s.starts_with('+') {
                return Err(invalid(USAGE));
            }
            s.parse::<i32>().map_err(|_| invalid(USAGE))
        };
        let start = if rest.is_empty() {
            0
        } else {
            index(word(&mut rest))?
        };
        let end = (!rest.is_empty()).then(|| index(rest)).transpose()?;
        Ok(Self { start, end })
    }

    fn extract(self, value: Tag) -> io::Result<Tag> {
        let string = match value {
            Tag::String(value) => value,
            Tag::Byte(_)
            | Tag::Short(_)
            | Tag::Int(_)
            | Tag::Long(_)
            | Tag::Float(_)
            | Tag::Double(_) => snbt::pretty(&value)?.into(),
            _ => {
                return Err(invalid(format!(
                    "Expected a value: got {}",
                    snbt::pretty(&value)?
                )));
            }
        };
        // String.substring counts Java char units, including isolated surrogates.
        let units = string.as_utf16();
        let length = units.len() as i32;
        let offset = |i: i32| if i < 0 { length + i } else { i };
        let start = offset(self.start);
        let end = self.end.map_or(length, offset);
        let part = units
            .get(start as usize..end as usize)
            .ok_or_else(|| invalid(format!("Invalid substring indices: {start} to {end}")))?;
        Ok(Tag::String(crate::nbt::NbtString::from_utf16(part)))
    }
}

fn word<'a>(input: &mut &'a str) -> &'a str {
    let (token, tail) = input.split_once(' ').unwrap_or((*input, ""));
    *input = tail.trim_start_matches(' ');
    token
}

fn accessor(rest: &mut &str) -> io::Result<Accessor> {
    match word(rest) {
        "entity" => Selector::read(rest).map(Accessor::Entity),
        "block" => {
            let (pos, tail) = BlockPosition::parse(rest).map_err(|_| invalid(USAGE))?;
            *rest = tail.trim_start_matches(' ');
            Ok(Accessor::Block(pos))
        }
        "storage" => LocalServer::command_storage_id(word(rest))
            .map(Accessor::Storage)
            .ok_or_else(|| invalid(USAGE)),
        _ => Err(invalid(USAGE)),
    }
}

fn path(raw: &str) -> io::Result<Path<'_>> {
    let (path, "") = Path::parse(raw).ok_or_else(|| invalid(USAGE))? else {
        return Err(invalid(USAGE));
    };
    Ok(path)
}

pub(crate) fn parse(mut rest: &str) -> io::Result<Request> {
    if rest.chars().any(char::is_control) || rest.encode_utf16().count() > 32767 {
        return Err(invalid(USAGE));
    }
    let action = word(&mut rest);
    let target = accessor(&mut rest)?;
    let action = match action {
        "get" => {
            if !rest.is_empty() {
                let (_, scale_arg) = Path::parse(rest).ok_or_else(|| invalid(USAGE))?;
                if !scale_arg.is_empty() && scale(scale_arg).is_none() {
                    return Err(invalid(USAGE));
                }
            }
            Action::Get(rest.into())
        }
        "merge" => Action::Merge(snbt::compound(rest)?),
        "remove" => Action::Remove(path(rest)?.name.into()),
        "modify" => {
            let (target, mut rest) = Path::parse(rest).ok_or_else(|| invalid(USAGE))?;
            let op = match word(&mut rest) {
                "set" => Operation::Set,
                "merge" => Operation::Merge,
                "append" => Operation::Insert(-1),
                "prepend" => Operation::Insert(0),
                "insert" => {
                    let index = word(&mut rest);
                    if index.starts_with('+') {
                        return Err(invalid(USAGE));
                    }
                    Operation::Insert(index.parse().map_err(|_| invalid(USAGE))?)
                }
                _ => return Err(invalid(USAGE)),
            };
            let mut slice = None;
            let source = match word(&mut rest) {
                "value" => Source::Value(snbt::value(rest)?),
                form @ ("from" | "string") => {
                    let source = accessor(&mut rest)?;
                    if form == "string" {
                        let suffix = if rest.is_empty() {
                            ""
                        } else {
                            let (source_path, tail) =
                                Path::parse(rest).ok_or_else(|| invalid(USAGE))?;
                            rest = source_path.name;
                            tail
                        };
                        slice = Some(TextRange::parse(suffix)?);
                    } else if !rest.is_empty() {
                        path(rest)?;
                    }
                    Source::From(source, rest.into())
                }
                _ => return Err(invalid(USAGE)),
            };
            Action::Modify(target.name.to_owned(), op, source, slice)
        }
        _ => return Err(invalid(USAGE)),
    };
    Ok(Request { target, action })
}

impl Request {
    pub(crate) fn writable(&self) -> bool {
        !matches!(self.action, Action::Get(_))
    }

    pub(crate) fn source_accessor(&self) -> Option<&Accessor> {
        match &self.action {
            Action::Modify(_, _, Source::From(accessor, _), _) => Some(accessor),
            _ => None,
        }
    }

    pub(crate) fn bind_source(&mut self, snapshot: Compound) {
        if let Action::Modify(_, _, source, _) = &mut self.action
            && let Source::From(_, path) = source
        {
            *source = Source::Snapshot(snapshot, std::mem::take(path));
        }
    }

    pub(crate) fn source(&self) -> Option<&str> {
        match self.source_accessor() {
            Some(Accessor::Storage(id)) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn store(target: Accessor, path: String, value: Tag) -> Self {
        Self {
            target,
            action: Action::Modify(path, Operation::Set, Source::Value(value), None),
        }
    }

    pub(crate) fn apply(self, target: &mut Compound, source: Compound) -> io::Result<Feedback> {
        let changed = match self.action {
            Action::Get(tail) => return query(target, &tail),
            Action::Merge(patch) => {
                if matches!(self.target, Accessor::Entity(_)) {
                    reject_identity_change(target, &patch)?;
                }
                merge(target, &patch)
            }
            Action::Remove(raw) => path(&raw)?.remove(target),
            Action::Modify(raw, op, source_type, slice) => {
                let mut values = match source_type {
                    Source::Value(value) => vec![value],
                    Source::From(Accessor::Storage(_), raw) => select(source, &raw)?,
                    Source::From(..) => return Err(invalid("Data source unavailable")),
                    Source::Snapshot(snapshot, raw) => select(snapshot, &raw)?,
                };
                if let Some(range) = slice {
                    values = values
                        .into_iter()
                        .map(|v| range.extract(v))
                        .collect::<io::Result<_>>()?;
                }
                path(&raw)?.modify(target, op, values)?
            }
        };
        if !changed {
            return Err(invalid(UNCHANGED));
        }
        Ok(Feedback::Modified)
    }
}

fn select(data: Compound, raw: &str) -> io::Result<Vec<Tag>> {
    if raw.is_empty() {
        Ok(vec![Tag::Compound(data)])
    } else {
        path(raw)?.select(&data)
    }
}

pub(crate) fn path_tail(input: &str) -> Option<&str> {
    Some(Path::parse(input)?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_preserves_children_and_applies_quoted_paths_and_array_indices() -> io::Result<()> {
        let mut data = snbt::compound(r#"{obj:{"a.b":1b}, rows:[{n:-5},{n:3}], nums:[I;1,2,3]}"#)?;
        let patch = snbt::compound("{obj:{k:2s}}")?;
        assert!(merge(&mut data, &patch));
        assert!(!merge(&mut data, &patch));
        let path = |input| Path::parse(input).unwrap().0;
        assert_eq!(path("obj.'a.b'").get(&data)?, Tag::Byte(1));
        assert_eq!(path("obj.k").get(&data)?, Tag::Short(2));
        assert!(path("rows[].n").get(&data).is_err());
        assert_eq!(path("obj{}.k").get(&data)?, Tag::Short(2));
        assert_eq!(path("rows[{n:3}].n").get(&data)?, Tag::Int(3));
        assert!(path("obj[{n:1}]").get(&data).is_err());
        assert_eq!(
            get("test:x", data.clone(), "rows[-2].n 0.5")?,
            "rows[-2].n in storage test:x after scale factor of 0.50 is -3"
        );
        assert_eq!(scale_text(-0.125), "-0.13");
        assert_eq!(scale_text(1.995), "2.00");
        assert!(path("rows[].n").remove(&mut data));
        assert!(!path("rows[].n").remove(&mut data));
        assert!(path("nums[-2]").remove(&mut data));
        assert_eq!(path("nums").get(&data)?, Tag::IntArray(vec![1, 3]));
        assert!(path("nums[]").remove(&mut data));
        assert_eq!(path("nums").get(&data)?, Tag::IntArray(vec![]));
        for bad in [
            "",
            "obj..k",
            "obj.k.",
            "obj{",
            "obj[{n:1}",
            "nums[+1]",
            "''",
            r#""\n""#,
        ] {
            assert!(Path::parse(bad).is_none(), "{bad}");
        }
        for bad in [
            "obj.k nope",
            "obj.k +3",
            "obj.k 1e2",
            "obj.k 0.2 other",
            "obj 1",
        ] {
            assert!(get("test:x", data.clone(), bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn entity_merge_keeps_custom_fields_and_rejects_identity_changes() -> io::Result<()> {
        let uuid = "[I;1,2,3,4]";
        let entity = || {
            snbt::compound(&format!(
                "{{UUID:{uuid},CustomName:Alice,Rustolia:{{a:1b,b:2b}}}}"
            ))
        };
        let apply = |patch: &str| {
            let mut data = entity()?;
            let request = parse(&format!("merge entity @s {patch}"))?;
            request.apply(&mut data, Compound::new()).map(|_| data)
        };
        let path = |input| Path::parse(input).unwrap().0;
        let data = apply("{Rustolia:{b:3b,c:4b},Extra:{deep:[1,2]}}")?;
        assert_eq!(path("Rustolia.a").get(&data)?, Tag::Byte(1));
        assert_eq!(path("Rustolia.b").get(&data)?, Tag::Byte(3));
        assert_eq!(path("Rustolia.c").get(&data)?, Tag::Byte(4));
        assert_eq!(path("Extra.deep[1]").get(&data)?, Tag::Int(2));
        assert!(data.get("CustomName").is_some());
        // Restating the current UUID is allowed next to a real change.
        assert!(apply(&format!("{{UUID:{uuid},Extra:1b}}")).is_ok());
        // A restated UUID alone changes nothing.
        assert!(apply(&format!("{{UUID:{uuid}}}")).is_err());
        for bad in [
            "{UUID:[I;9,9,9,9]}",
            "{id:\"minecraft:pig\"}",
            "{id:\"minecraft:pig\",Extra:1b}",
        ] {
            let error = apply(bad).unwrap_err().to_string();
            assert!(error.starts_with("Cannot change the"), "{bad}: {error}");
        }
        // Storage targets are not entities and merge any key.
        let mut storage = Compound::new();
        parse("merge storage test:x {id:\"kept\"}")?.apply(&mut storage, Compound::new())?;
        assert!(storage.get("id").is_some());
        Ok(())
    }
}
