//! Read-only command NBT paths used by the storage number providers.

use std::io;

use crate::{
    command_args::Reader,
    nbt::{Compound, Tag, snbt},
    predicates::NbtPredicate,
};

use super::codec::invalid;

#[derive(Clone, Debug)]
pub(super) struct NbtPath {
    text: String,
    nodes: Vec<Node>,
}

#[derive(Clone, Debug)]
enum Node {
    Key(String, Option<NbtPredicate>),
    Index(i32),
    All,
    MatchElement(NbtPredicate),
    MatchRoot(NbtPredicate),
}

impl NbtPath {
    pub(super) fn parse(input: &str) -> io::Result<Self> {
        let mut reader = Reader::new(input);
        let mut nodes = Vec::new();
        while let Some(next) = reader.peek().filter(|&next| next != ' ') {
            let node = match next {
                '[' => {
                    reader.read();
                    let node = match reader.peek() {
                        Some('{') => Node::MatchElement(pattern(&mut reader)?),
                        Some(']') => Node::All,
                        _ => Node::Index(reader.read_int().map_err(invalid)?),
                    };
                    reader.expect(']').map_err(invalid)?;
                    node
                }
                '{' if nodes.is_empty() => Node::MatchRoot(pattern(&mut reader)?),
                _ => {
                    let name = match next {
                        '"' | '\'' => reader.read_quoted().map_err(invalid)?,
                        _ => reader
                            .take_while(|ch| {
                                !matches!(ch, ' ' | '"' | '\'' | '[' | ']' | '.' | '{' | '}')
                            })
                            .to_owned(),
                    };
                    if name.is_empty() {
                        return Err(invalid("invalid NBT path node"));
                    }
                    let test = (reader.peek() == Some('{'))
                        .then(|| pattern(&mut reader))
                        .transpose()?;
                    Node::Key(name, test)
                }
            };
            nodes.push(node);
            if reader
                .peek()
                .is_some_and(|ch| !matches!(ch, ' ' | '[' | '{'))
            {
                reader.expect('.').map_err(invalid)?;
            }
        }
        Ok(Self {
            text: input[..reader.offset()].to_owned(),
            nodes,
        })
    }

    pub(super) fn as_str(&self) -> &str {
        &self.text
    }

    pub(super) fn single_number(&self, root: &Compound) -> Option<Tag> {
        let mut matches = None;
        let mut stack = vec![(0, Hit::Root(root))];
        while let Some((index, current)) = stack.pop() {
            if let Some(node) = self.nodes.get(index) {
                node.expand(current, |hit| stack.push((index + 1, hit)));
            } else if matches.replace(current).is_some() {
                return None;
            }
        }
        match matches? {
            Hit::Root(_) => None,
            Hit::Borrowed(
                tag @ (Tag::Byte(_)
                | Tag::Short(_)
                | Tag::Int(_)
                | Tag::Long(_)
                | Tag::Float(_)
                | Tag::Double(_)),
            ) => Some(tag.clone()),
            Hit::PrimitiveArrayElement(value) => Some(value.into_tag()),
            Hit::Borrowed(_) => None,
        }
    }
}

fn pattern(reader: &mut Reader<'_>) -> io::Result<NbtPredicate> {
    let (tag, rest) = snbt::prefix(reader.remaining())?;
    reader.reset(reader.input().len() - rest.len());
    match tag {
        Tag::Compound(compound) => Ok(NbtPredicate(compound)),
        _ => Err(invalid("expected NBT path compound")),
    }
}

enum Hit<'a> {
    Root(&'a Compound),
    Borrowed(&'a Tag),
    PrimitiveArrayElement(Primitive),
}

enum Primitive {
    Byte(i8),
    Int(i32),
    Long(i64),
}

impl Primitive {
    fn into_tag(self) -> Tag {
        match self {
            Self::Byte(value) => Tag::Byte(value),
            Self::Int(value) => Tag::Int(value),
            Self::Long(value) => Tag::Long(value),
        }
    }
}

impl Node {
    fn expand<'a>(&self, hit: Hit<'a>, mut output: impl FnMut(Hit<'a>)) {
        match self {
            Self::Key(name, test) => {
                if let Hit::Root(compound) | Hit::Borrowed(Tag::Compound(compound)) = hit {
                    if let Some(value) = compound
                        .get(name)
                        .filter(|value| test.as_ref().is_none_or(|test| test.matches(Some(value))))
                    {
                        output(Hit::Borrowed(value));
                    }
                }
            }
            Self::MatchRoot(test) => {
                if let Hit::Root(compound) = hit {
                    if test.matches_compound(compound) {
                        output(hit);
                    }
                }
            }
            Self::MatchElement(test) => {
                if let Hit::Borrowed(Tag::List(values)) = hit {
                    values
                        .iter()
                        .filter(|value| test.matches(Some(value)))
                        .map(Hit::Borrowed)
                        .for_each(output);
                }
            }
            Self::Index(_) | Self::All => {
                let Hit::Borrowed(tag) = hit else { return };
                match tag {
                    Tag::List(values) => self
                        .elements(values)
                        .iter()
                        .map(Hit::Borrowed)
                        .for_each(output),
                    Tag::ByteArray(values) => self
                        .elements(values)
                        .iter()
                        .map(|&value| Hit::PrimitiveArrayElement(Primitive::Byte(value as i8)))
                        .for_each(output),
                    Tag::IntArray(values) => self
                        .elements(values)
                        .iter()
                        .map(|&value| Hit::PrimitiveArrayElement(Primitive::Int(value)))
                        .for_each(output),
                    Tag::LongArray(values) => self
                        .elements(values)
                        .iter()
                        .map(|&value| Hit::PrimitiveArrayElement(Primitive::Long(value)))
                        .for_each(output),
                    _ => {}
                }
            }
        }
    }

    fn elements<'a, T>(&self, values: &'a [T]) -> &'a [T] {
        let Self::Index(index) = *self else {
            return values;
        };
        let index = if index < 0 {
            values.len().checked_sub(index.unsigned_abs() as usize)
        } else {
            Some(index as usize)
        };
        index
            .and_then(|index| values.get(index))
            .map_or(&[], std::slice::from_ref)
    }
}
