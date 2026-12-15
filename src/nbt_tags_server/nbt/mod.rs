//! Typed NBT visitation, selective collection, and styled SNBT display.

mod text;
pub mod visitors;
pub use text::*;

use std::fmt;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TagType {
    End,
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    ByteArray,
    String,
    List,
    Compound,
    IntArray,
    LongArray,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compound(Vec<(String, Tag)>);

impl Compound {
    pub fn get(&self, name: &str) -> Option<&Tag> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, tag)| tag)
    }

    pub fn insert(&mut self, name: String, value: Tag) {
        if let Some((_, tag)) = self.0.iter_mut().find(|(key, _)| *key == name) {
            *tag = value;
        } else {
            self.0.push((name, value));
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Tag)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }

    fn wrapped(&self) -> Option<&Tag> {
        match self.0.as_slice() {
            [(name, tag)] if name.is_empty() => Some(tag),
            _ => None,
        }
    }
}

impl<K: Into<String>> FromIterator<(K, Tag)> for Compound {
    fn from_iter<I: IntoIterator<Item = (K, Tag)>>(entries: I) -> Self {
        let mut compound = Self::default();
        for (name, value) in entries {
            compound.insert(name.into(), value);
        }
        compound
    }
}

#[derive(Debug)]
pub struct ReportedNbtException {
    pub report: String,
    pub cause: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl fmt::Display for ReportedNbtException {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(&self.report)
    }
}

impl std::error::Error for ReportedNbtException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as _)
    }
}

macro_rules! tag_visitor {
    ($($type:ident => $method:ident($value:ty)),+ $(,)?) => {
        pub trait TagVisitor {
            fn visit_end(&mut self);
            $(fn $method(&mut self, value: &$value);)+
        }
        impl Tag {
            pub fn tag_type(&self) -> TagType {
                match self {
                    Self::End => TagType::End,
                    $(Self::$type(_) => TagType::$type,)+
                }
            }

            pub fn accept(&self, visitor: &mut impl TagVisitor) {
                match self {
                    Self::End => visitor.visit_end(),
                    $(Self::$type(value) => visitor.$method(value),)+
                }
            }
        }
    };
}

tag_visitor! {
    Byte => visit_byte(i8), Short => visit_short(i16), Int => visit_int(i32),
    Long => visit_long(i64), Float => visit_float(f32), Double => visit_double(f64),
    ByteArray => visit_byte_array([i8]), String => visit_string(str), List => visit_list([Tag]),
    Compound => visit_compound(Compound), IntArray => visit_int_array([i32]),
    LongArray => visit_long_array([i64]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueResult {
    Continue,
    Break,
    Halt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryResult {
    Enter,
    Skip,
    Break,
    Halt,
}

pub trait StreamTagVisitor {
    /// Receives primitive values, including arrays, strings and the end tag.
    fn visit_value(&mut self, value: &Tag) -> ValueResult;
    fn visit_list(&mut self, _element: TagType, _size: usize) -> ValueResult {
        ValueResult::Continue
    }
    fn visit_entry(&mut self, _kind: TagType) -> EntryResult {
        EntryResult::Enter
    }
    fn visit_named_entry(&mut self, _kind: TagType, _name: &str) -> EntryResult {
        EntryResult::Enter
    }
    fn visit_element(&mut self, _kind: TagType, _index: usize) -> EntryResult {
        EntryResult::Enter
    }
    fn visit_container_end(&mut self) -> ValueResult {
        ValueResult::Continue
    }
    fn visit_root_entry(&mut self, _kind: TagType) -> ValueResult {
        ValueResult::Continue
    }
}

pub const MAX_STREAM_DEPTH: usize = 512;

pub fn visit_stream(tag: &Tag, visitor: &mut impl StreamTagVisitor) -> ValueResult {
    match visitor.visit_root_entry(tag.tag_type()) {
        ValueResult::Continue => stream(tag, visitor, 0),
        result => result,
    }
}

fn compound<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a Tag)>,
    visitor: &mut impl StreamTagVisitor,
    depth: usize,
) -> ValueResult {
    for (name, value) in entries {
        let kind = value.tag_type();
        let entry = match visitor.visit_entry(kind) {
            EntryResult::Enter => visitor.visit_named_entry(kind, name),
            result => result,
        };
        let result = match entry {
            EntryResult::Enter => stream(value, visitor, depth + 1),
            EntryResult::Skip => continue,
            EntryResult::Break => ValueResult::Break,
            EntryResult::Halt => ValueResult::Halt,
        };
        match result {
            ValueResult::Continue => {}
            ValueResult::Break => break,
            ValueResult::Halt => return ValueResult::Halt,
        }
    }
    visitor.visit_container_end()
}

fn stream(tag: &Tag, visitor: &mut impl StreamTagVisitor, depth: usize) -> ValueResult {
    if depth > MAX_STREAM_DEPTH {
        return ValueResult::Halt;
    }
    match tag {
        Tag::Compound(value) => compound(value.iter(), visitor, depth),
        Tag::List(list) => {
            let mut raw = TagType::End;
            for element in list {
                let kind = element.tag_type();
                if raw == TagType::End {
                    raw = kind;
                } else if raw != kind {
                    raw = TagType::Compound;
                    break;
                }
            }
            match visitor.visit_list(raw, list.len()) {
                ValueResult::Halt => return ValueResult::Halt,
                ValueResult::Break => return visitor.visit_container_end(),
                ValueResult::Continue => {}
            }
            for (index, element) in list.iter().enumerate() {
                let wrap = raw == TagType::Compound
                    && !matches!(element, Tag::Compound(value) if value.wrapped().is_none());
                let kind = if wrap {
                    TagType::Compound
                } else {
                    element.tag_type()
                };
                let result = match visitor.visit_element(kind, index) {
                    EntryResult::Enter if wrap && depth < MAX_STREAM_DEPTH => {
                        compound([("", element)], visitor, depth + 1)
                    }
                    EntryResult::Enter if wrap => ValueResult::Halt,
                    EntryResult::Enter => stream(element, visitor, depth + 1),
                    EntryResult::Skip => continue,
                    EntryResult::Break => ValueResult::Break,
                    EntryResult::Halt => ValueResult::Halt,
                };
                match result {
                    ValueResult::Continue => {}
                    ValueResult::Break => break,
                    ValueResult::Halt => return ValueResult::Halt,
                }
            }
            visitor.visit_container_end()
        }
        scalar => visitor.visit_value(scalar),
    }
}
