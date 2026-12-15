//! Streaming NBT collectors and field-path selectors.

use super::{Compound, EntryResult, MAX_STREAM_DEPTH, StreamTagVisitor, Tag, TagType, ValueResult};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldSelector {
    pub path: Vec<String>,
    pub kind: TagType,
    pub name: String,
}

impl FieldSelector {
    pub fn new(
        path: impl IntoIterator<Item = impl Into<String>>,
        kind: TagType,
        name: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into_iter().map(Into::into).collect(),
            kind,
            name: name.into(),
        }
    }
}

#[derive(Debug)]
struct Frame {
    depth: usize,
    selected: HashMap<String, TagType>,
    children: HashMap<String, usize>,
}

#[derive(Debug)]
pub struct FieldTree(Vec<Frame>);

impl Default for FieldTree {
    fn default() -> Self {
        Self(vec![Frame {
            depth: 1,
            selected: HashMap::new(),
            children: HashMap::new(),
        }])
    }
}

impl FieldTree {
    pub fn add_entry(&mut self, field: &FieldSelector) -> bool {
        if field.path.len() > MAX_STREAM_DEPTH {
            return false;
        }
        let mut node = 0;
        for part in &field.path {
            if let Some(child) = self.0[node].children.get(part) {
                node = *child;
            } else {
                let child = self.0.len();
                let depth = self.0[node].depth + 1;
                self.0[node].children.insert(part.clone(), child);
                self.0.push(Frame {
                    depth,
                    selected: HashMap::new(),
                    children: HashMap::new(),
                });
                node = child;
            }
        }
        self.0[node].selected.insert(field.name.clone(), field.kind);
        true
    }
}

enum Container {
    List(Vec<Tag>),
    Compound { value: Compound, key: String },
}

#[derive(Default)]
pub struct CollectToTag {
    result: Option<Tag>,
    stack: Vec<Container>,
}

impl CollectToTag {
    pub fn result(&self) -> Option<&Tag> {
        self.result.as_ref()
    }
    pub fn into_result(self) -> Option<Tag> {
        self.result
    }
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    fn append(&mut self, tag: Tag) {
        match self.stack.last_mut() {
            None => self.result = Some(tag),
            Some(Container::List(list)) => {
                let tag = match tag {
                    Tag::Compound(mut compound) if compound.wrapped().is_some() => {
                        match compound.0.pop() {
                            Some((_, value)) => value,
                            None => Tag::Compound(compound),
                        }
                    }
                    other => other,
                };
                list.push(tag);
            }
            Some(Container::Compound { value, key }) => value.insert(std::mem::take(key), tag),
        }
    }

    fn enter(&mut self, kind: TagType) -> EntryResult {
        if matches!(kind, TagType::List | TagType::Compound) && self.depth() > MAX_STREAM_DEPTH {
            return EntryResult::Halt;
        }
        match kind {
            TagType::List => self.stack.push(Container::List(Vec::new())),
            TagType::Compound => self.stack.push(Container::Compound {
                value: Compound::default(),
                key: String::new(),
            }),
            _ => {}
        }
        EntryResult::Enter
    }
}

impl StreamTagVisitor for CollectToTag {
    fn visit_value(&mut self, value: &Tag) -> ValueResult {
        if matches!(value, Tag::List(_) | Tag::Compound(_)) {
            return ValueResult::Halt;
        }
        self.append(value.clone());
        ValueResult::Continue
    }

    fn visit_named_entry(&mut self, kind: TagType, name: &str) -> EntryResult {
        if let Some(Container::Compound { key, .. }) = self.stack.last_mut() {
            name.clone_into(key);
        }
        self.enter(kind)
    }

    fn visit_element(&mut self, kind: TagType, _: usize) -> EntryResult {
        self.enter(kind)
    }

    fn visit_container_end(&mut self) -> ValueResult {
        let tag = match self.stack.pop() {
            Some(Container::List(value)) => Tag::List(value),
            Some(Container::Compound { value, .. }) => Tag::Compound(value),
            None => return ValueResult::Halt,
        };
        self.append(tag);
        ValueResult::Continue
    }

    fn visit_root_entry(&mut self, kind: TagType) -> ValueResult {
        self.stack.clear();
        self.result = None;
        self.enter(kind);
        ValueResult::Continue
    }
}

enum Selection {
    Include {
        missing: usize,
        wanted: HashSet<TagType>,
    },
    Exclude,
}

struct FieldCollector {
    output: CollectToTag,
    tree: FieldTree,
    frames: Vec<usize>,
    selection: Selection,
}

impl FieldCollector {
    fn new(fields: &[FieldSelector], include: bool) -> Self {
        let mut tree = FieldTree::default();
        for field in fields {
            tree.add_entry(field);
        }
        Self {
            output: CollectToTag::default(),
            tree,
            frames: vec![0],
            selection: if include {
                Selection::Include {
                    missing: fields.len(),
                    wanted: fields
                        .iter()
                        .map(|field| field.kind)
                        .chain([TagType::Compound])
                        .collect(),
                }
            } else {
                Selection::Exclude
            },
        }
    }

    fn frame(&self) -> usize {
        self.frames.last().copied().unwrap_or(0)
    }
}

impl StreamTagVisitor for FieldCollector {
    fn visit_root_entry(&mut self, kind: TagType) -> ValueResult {
        if matches!(self.selection, Selection::Include { .. }) && kind != TagType::Compound {
            return ValueResult::Halt;
        }
        self.frames.clear();
        self.frames.push(0);
        self.output.visit_root_entry(kind)
    }

    fn visit_entry(&mut self, kind: TagType) -> EntryResult {
        if let Selection::Include { missing, wanted } = &self.selection
            && self.output.depth() <= self.tree.0[self.frame()].depth
        {
            if *missing == 0 {
                return EntryResult::Break;
            }
            if !wanted.contains(&kind) {
                return EntryResult::Skip;
            }
        }
        EntryResult::Enter
    }

    fn visit_named_entry(&mut self, kind: TagType, name: &str) -> EntryResult {
        let index = self.frame();
        let frame = &mut self.tree.0[index];
        let selected = frame.selected.get(name) == Some(&kind);
        match &mut self.selection {
            Selection::Include { missing, .. } => {
                if self.output.depth() > frame.depth {
                    return self.output.visit_named_entry(kind, name);
                }
                if selected {
                    frame.selected.remove(name);
                    *missing -= 1;
                    return self.output.visit_named_entry(kind, name);
                }
            }
            Selection::Exclude if selected => return EntryResult::Skip,
            Selection::Exclude => {}
        }
        if let Some(child) = frame
            .children
            .get(name)
            .filter(|_| kind == TagType::Compound)
        {
            self.frames.push(*child);
        } else if matches!(self.selection, Selection::Include { .. }) {
            return EntryResult::Skip;
        }
        self.output.visit_named_entry(kind, name)
    }

    fn visit_value(&mut self, value: &Tag) -> ValueResult {
        self.output.visit_value(value)
    }
    fn visit_element(&mut self, kind: TagType, index: usize) -> EntryResult {
        self.output.visit_element(kind, index)
    }

    fn visit_container_end(&mut self) -> ValueResult {
        if self.output.depth() == self.tree.0[self.frame()].depth {
            self.frames.pop();
        }
        self.output.visit_container_end()
    }
}

macro_rules! collector {
    ($name:ident, $include:literal) => {
        pub struct $name(FieldCollector);
        impl $name {
            pub fn new(fields: &[FieldSelector]) -> Self {
                Self(FieldCollector::new(fields, $include))
            }
            pub fn result(&self) -> Option<&Tag> {
                self.0.output.result()
            }
            pub fn into_result(self) -> Option<Tag> {
                self.0.output.into_result()
            }
        }
        impl StreamTagVisitor for $name {
            fn visit_value(&mut self, value: &Tag) -> ValueResult {
                self.0.visit_value(value)
            }
            fn visit_root_entry(&mut self, kind: TagType) -> ValueResult {
                self.0.visit_root_entry(kind)
            }
            fn visit_entry(&mut self, kind: TagType) -> EntryResult {
                self.0.visit_entry(kind)
            }
            fn visit_named_entry(&mut self, kind: TagType, name: &str) -> EntryResult {
                self.0.visit_named_entry(kind, name)
            }
            fn visit_element(&mut self, kind: TagType, index: usize) -> EntryResult {
                self.0.visit_element(kind, index)
            }
            fn visit_container_end(&mut self) -> ValueResult {
                self.0.visit_container_end()
            }
        }
    };
}
collector!(CollectFields, true);
collector!(SkipFields, false);

impl CollectFields {
    pub fn missing_field_count(&self) -> usize {
        match self.0.selection {
            Selection::Include { missing, .. } => missing,
            Selection::Exclude => 0,
        }
    }
}
