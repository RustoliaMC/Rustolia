use crate::chat::CodecError;
use crate::nbt::{self, Compound, Tag};

#[derive(Debug)]
pub(super) struct NbtPath(Vec<PathNode>);

#[derive(Debug)]
enum PathNode {
    Child(String, Option<Compound>),
    Index(i32),
    All,
    Element(Compound),
    Root(Compound),
}

pub(in crate::chat) fn validate_nbt_path(text: &str) -> Result<(), CodecError> {
    NbtPath::parse(text).map(|_| ())
}

impl NbtPath {
    pub(super) fn parse(mut text: &str) -> Result<Self, CodecError> {
        let invalid = || CodecError::new("invalid NBT path");
        let mut nodes = Vec::new();
        while !text.is_empty() {
            let (node, rest) = if text.starts_with('{') && nodes.is_empty() {
                let (pattern, rest) = pattern(text).ok_or_else(invalid)?;
                (PathNode::Root(pattern), rest)
            } else if let Some(index) = text.strip_prefix('[') {
                if index.starts_with('{') {
                    let (pattern, rest) = pattern(index).ok_or_else(invalid)?;
                    (
                        PathNode::Element(pattern),
                        rest.strip_prefix(']').ok_or_else(invalid)?,
                    )
                } else {
                    let (index, rest) = index.split_once(']').ok_or_else(invalid)?;
                    let node = if index.is_empty() {
                        PathNode::All
                    } else {
                        if index.starts_with('+') {
                            return Err(invalid());
                        }
                        PathNode::Index(index.parse().map_err(|_| invalid())?)
                    };
                    (node, rest)
                }
            } else {
                let (name, rest) = key(text)
                    .filter(|(name, _)| !name.is_empty())
                    .ok_or_else(invalid)?;
                if rest.starts_with('{') {
                    let (pattern, rest) = pattern(rest).ok_or_else(invalid)?;
                    (PathNode::Child(name, Some(pattern)), rest)
                } else {
                    (PathNode::Child(name, None), rest)
                }
            };
            nodes.push(node);
            text = if rest.is_empty() || rest.starts_with(['[', '{']) {
                rest
            } else {
                rest.strip_prefix('.').ok_or_else(invalid)?
            };
        }
        Ok(Self(nodes))
    }

    pub(super) fn visit(&self, root: Compound, mut visitor: impl FnMut(&Tag)) {
        let root = Tag::Compound(root);
        let mut pending = vec![(0, Hit::Borrowed(&root))];
        while let Some((index, hit)) = pending.pop() {
            let Some(node) = self.0.get(index) else {
                match hit {
                    Hit::Borrowed(tag) => visitor(tag),
                    Hit::Owned(tag) => visitor(&tag),
                }
                continue;
            };
            let Hit::Borrowed(hit) = hit else { continue };
            node.expand(hit, index + 1, &mut pending);
        }
    }
}

enum Hit<'a> {
    Borrowed(&'a Tag),
    Owned(Tag),
}

impl PathNode {
    fn expand<'a>(&self, tag: &'a Tag, next: usize, pending: &mut Vec<(usize, Hit<'a>)>) {
        match (self, tag) {
            (Self::Child(key, filter), Tag::Compound(fields)) => {
                if let Some(value) = fields.get(key).filter(|value| {
                    filter
                        .as_ref()
                        .is_none_or(|filter| matches_compound(filter, value))
                }) {
                    pending.push((next, Hit::Borrowed(value)));
                }
            }
            (Self::Root(filter), Tag::Compound(_)) if matches_compound(filter, tag) => {
                pending.push((next, Hit::Borrowed(tag)));
            }
            (Self::Element(filter), Tag::List(elements)) => {
                pending.extend(
                    elements
                        .iter()
                        .rev()
                        .filter(|tag| matches_compound(filter, tag))
                        .map(|tag| (next, Hit::Borrowed(tag))),
                );
            }
            (Self::Index(_) | Self::All, Tag::List(values)) => {
                pending.extend(
                    self.slice(values)
                        .iter()
                        .rev()
                        .map(|tag| (next, Hit::Borrowed(tag))),
                );
            }
            (Self::Index(_) | Self::All, Tag::ByteArray(values)) => {
                pending.extend(
                    self.slice(values)
                        .iter()
                        .rev()
                        .map(|v| (next, Hit::Owned(Tag::Byte(*v as i8)))),
                );
            }
            (Self::Index(_) | Self::All, Tag::IntArray(values)) => {
                pending.extend(
                    self.slice(values)
                        .iter()
                        .rev()
                        .map(|v| (next, Hit::Owned(Tag::Int(*v)))),
                );
            }
            (Self::Index(_) | Self::All, Tag::LongArray(values)) => {
                pending.extend(
                    self.slice(values)
                        .iter()
                        .rev()
                        .map(|v| (next, Hit::Owned(Tag::Long(*v)))),
                );
            }
            _ => {}
        }
    }

    fn slice<'a, T>(&self, values: &'a [T]) -> &'a [T] {
        if let Self::Index(index) = self {
            let index = if *index < 0 {
                values.len().checked_sub(index.unsigned_abs() as usize)
            } else {
                Some(*index as usize)
            };
            index
                .and_then(|i| values.get(i))
                .map_or(&[], std::slice::from_ref)
        } else {
            values
        }
    }
}

fn pattern(value: &str) -> Option<(Compound, &str)> {
    match nbt::snbt::prefix(value).ok()? {
        (Tag::Compound(compound), rest) => Some((compound, rest)),
        _ => None,
    }
}

pub(in crate::chat) fn key(text: &str) -> Option<(String, &str)> {
    let quote = text.chars().next()?;
    if !matches!(quote, '"' | '\'') {
        let end = text
            .find([' ', '"', '\'', '[', ']', '.', '{', '}'])
            .unwrap_or(text.len());
        return Some((text[..end].into(), &text[end..]));
    }
    let mut chars = text[1..].chars();
    let mut name = String::new();
    while let Some(ch) = chars.next() {
        if ch == quote {
            return Some((name, chars.as_str()));
        }
        if ch == '\\' {
            let escaped = chars.next()?;
            if escaped != quote && escaped != '\\' {
                return None;
            }
            name.push(escaped);
        } else {
            name.push(ch);
        }
    }
    None
}

fn matches_compound(expected: &Compound, actual: &Tag) -> bool {
    let Tag::Compound(actual) = actual else {
        return false;
    };
    expected.iter().all(|(key, want)| {
        actual
            .get_utf16(key.as_utf16())
            .is_some_and(|tag| matches_tag(want, tag))
    })
}

fn matches_tag(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(expected), _) => matches_compound(expected, actual),
        (Tag::List(expected), Tag::List(actual)) => {
            expected.is_empty() == actual.is_empty()
                && expected
                    .iter()
                    .all(|want| actual.iter().any(|v| matches_tag(want, v)))
        }
        _ => expected == actual,
    }
}
