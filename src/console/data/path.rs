//! NbtPathArgument keys, indexes, list wildcards and partial NBT predicates.
use super::*;
use std::cell::Cell;
use std::ops::Range;

enum Node {
    Key(String),
    Index(i32),
    All,
    Root(Pattern),
    Object(String, Pattern),
    Element(Pattern),
}

struct Pattern {
    tag: Tag,
    cost: usize,
    budget: Cell<usize>,
}

impl Pattern {
    fn parse(input: &str) -> Option<(Self, &str)> {
        let (tag @ Tag::Compound(_), rest) = snbt::prefix(input).ok()? else {
            return None;
        };
        let cost = crate::nbt::write_network(&tag).ok()?.len();
        Some((
            Self {
                tag,
                cost,
                budget: Cell::new(1_000_000),
            },
            rest,
        ))
    }

    // NbtUtils.compareNbt(..., true) treats compounds as subsets and
    // lists as unordered. Nested lists can otherwise take quadratic or
    // worse work on a tick owner. Exhaustion fails the entire operation.
    fn compare(&self, expected: &Tag, actual: &Tag) -> bool {
        let left = self.budget.get().saturating_sub(1);
        self.budget.set(left);
        if left == 0 {
            return false;
        }
        match (expected, actual) {
            (Tag::Compound(a), Tag::Compound(b)) => {
                a.len() <= b.len()
                    && a.iter().all(|(key, value)| {
                        b.get_utf16(key.as_utf16())
                            .is_some_and(|v| self.compare(value, v))
                    })
            }
            (Tag::List(a), Tag::List(b)) => {
                a.len() <= b.len()
                    && a.is_empty() == b.is_empty()
                    && a.iter().all(|want| b.iter().any(|v| self.compare(want, v)))
            }
            _ => expected == actual,
        }
    }

    fn matches(&self, value: &Tag) -> bool {
        self.compare(&self.tag, value)
    }
}

pub(super) fn matches_tag(expected: &Tag, actual: &Tag) -> bool {
    Pattern {
        tag: Tag::Byte(0),
        cost: 0,
        budget: Cell::new(1_000_000),
    }
    .compare(expected, actual)
}

pub(super) struct Path<'a> {
    pub name: &'a str,
    nodes: Vec<(Node, usize)>,
}

// Brigadier readString only escapes the matching delimiter and backslash.
fn key(input: &str) -> Option<(String, &str)> {
    let quote = input.chars().next()?;
    if !matches!(quote, '"' | '\'') {
        let end = input
            .find([' ', '"', '\'', '[', ']', '.', '{', '}'])
            .unwrap_or(input.len());
        return Some((input[..end].to_owned(), &input[end..]));
    }
    let mut chars = input[1..].chars();
    let mut name = String::new();
    while let Some(c) = chars.next() {
        match c {
            c if c == quote => return Some((name, chars.as_str())),
            '\\' => {
                let c = chars.next()?;
                if c != quote && c != '\\' {
                    return None;
                }
                name.push(c);
            }
            c => name.push(c),
        }
    }
    None
}

impl<'a> Path<'a> {
    pub fn parse(text: &'a str) -> Option<(Self, &'a str)> {
        let mut rest = text;
        let mut nodes = Vec::new();
        loop {
            if nodes.len() >= 64 {
                return None;
            }
            let node = if rest.starts_with('{') && nodes.is_empty() {
                let (pattern, tail) = Pattern::parse(rest)?;
                rest = tail;
                Node::Root(pattern)
            } else if rest.starts_with("[{") {
                let (pattern, tail) = Pattern::parse(&rest[1..])?;
                rest = tail.strip_prefix(']')?;
                Node::Element(pattern)
            } else if let Some(array) = rest.strip_prefix('[') {
                let (index, tail) = array.split_once(']')?;
                rest = tail;
                if index.is_empty() {
                    Node::All
                } else if index.starts_with('+') {
                    return None;
                } else {
                    Node::Index(index.parse().ok()?)
                }
            } else {
                let (name, tail) = key(rest)?;
                if name.is_empty() {
                    return None;
                }
                rest = tail;
                if rest.starts_with('{') {
                    let (pattern, tail) = Pattern::parse(rest)?;
                    rest = tail;
                    Node::Object(name, pattern)
                } else {
                    Node::Key(name)
                }
            };
            let end = text.len() - rest.len();
            nodes.push((node, end));
            if rest.is_empty() || rest.starts_with(' ') {
                return Some((
                    Self {
                        name: &text[..end],
                        nodes,
                    },
                    rest.trim_start(),
                ));
            }
            if !rest.starts_with('[') {
                rest = rest.strip_prefix('.')?;
            }
        }
    }

    fn complete(&self) -> io::Result<()> {
        if self.nodes.iter().any(|(node, _)| match node {
            Node::Object(_, p) | Node::Element(p) | Node::Root(p) => p.budget.get() == 0,
            _ => false,
        }) {
            return Err(invalid("NBT path match too complex"));
        }
        Ok(())
    }

    fn walk(
        &self,
        data: &Compound,
        deepest: &mut usize,
        hit: &mut dyn FnMut(&Tag) -> io::Result<()>,
    ) -> io::Result<()> {
        let node = &self.nodes[0].0;
        if let Node::Root(pattern) = node {
            let root = Tag::Compound(data.clone());
            if pattern.matches(&root) {
                self.visit(&root, 1, deepest, hit)?;
            }
        } else if let Some(child) = node.child(data) {
            self.visit(child, 1, deepest, hit)?;
        }
        self.complete()
    }

    pub fn get(&self, data: &Compound) -> io::Result<Tag> {
        // Walk depth first, retaining a single answer even for large arrays.
        // The deepest matched prefix identifies Java's first empty result.
        let mut found = None;
        let mut deepest = 0;
        let mut hit = |tag: &Tag| {
            if found.is_some() {
                return Err(invalid("This argument accepts a single NBT value"));
            }
            found = Some(tag.clone());
            Ok(())
        };
        self.walk(data, &mut deepest, &mut hit)?;
        found.ok_or_else(|| {
            let prefix = &self.name[..self.nodes[deepest].1];
            invalid(format!("Found no elements matching {prefix}"))
        })
    }

    fn visit(
        &self,
        value: &Tag,
        depth: usize,
        deepest: &mut usize,
        hit: &mut dyn FnMut(&Tag) -> io::Result<()>,
    ) -> io::Result<()> {
        let Some((node, _)) = self.nodes.get(depth) else {
            return hit(value);
        };
        *deepest = (*deepest).max(depth);
        let mut next = |v: &Tag| self.visit(v, depth + 1, deepest, hit);
        match value {
            Tag::Compound(c) => {
                if let Some(v) = node.child(c) {
                    next(v)?;
                }
            }
            Tag::List(v) if matches!(node, Node::Element(_)) => {
                if let Node::Element(p) = node {
                    v.iter()
                        .filter(|value| p.matches(value))
                        .try_for_each(next)?;
                }
            }
            Tag::List(v) => v[node.range(v.len())].iter().try_for_each(next)?,
            // Scalar children either finish this path or all miss its remaining suffix.
            // A single-result query stops on the second match.
            Tag::ByteArray(v) => v[node.range(v.len())]
                .iter()
                .try_for_each(|&n| next(&Tag::Byte(n as i8)))?,
            Tag::IntArray(v) => v[node.range(v.len())]
                .iter()
                .try_for_each(|&n| next(&Tag::Int(n)))?,
            Tag::LongArray(v) => v[node.range(v.len())]
                .iter()
                .try_for_each(|&n| next(&Tag::Long(n)))?,
            _ => {}
        }
        Ok(())
    }

    pub(super) fn select(&self, data: &Compound) -> io::Result<Vec<Tag>> {
        let mut result = Vec::new();
        let mut deepest = 0;
        self.walk(data, &mut deepest, &mut |tag| {
            if result.len() >= 32_768 {
                return Err(invalid("Resulting NBT too large"));
            }
            result.push(tag.clone());
            Ok(())
        })?;
        if result.is_empty() {
            let prefix = &self.name[..self.nodes[deepest].1];
            return Err(invalid(format!("Found no elements matching {prefix}")));
        }
        Ok(result)
    }

    pub(super) fn modify(
        &self,
        data: &mut Compound,
        op: Operation,
        values: Vec<Tag>,
    ) -> io::Result<bool> {
        let mut editor = Editor::new(op, values)?;
        let mut root = Tag::Compound(std::mem::take(data));
        let changed = editor.apply(&mut root, &self.nodes)?;
        self.complete()?;
        if let Tag::Compound(updated) = root {
            *data = updated;
        }
        Ok(changed)
    }

    pub fn remove(&self, data: &mut Compound) -> bool {
        remove_key(data, &self.nodes) && self.complete().is_ok()
    }
}

impl Node {
    fn child<'a>(&self, data: &'a Compound) -> Option<&'a Tag> {
        match self {
            Self::Key(key) => data.get(key),
            Self::Object(key, pattern) => data.get(key).filter(|v| pattern.matches(v)),
            _ => None,
        }
    }

    fn range(&self, len: usize) -> Range<usize> {
        match *self {
            Self::All => 0..len,
            Self::Index(n) => {
                let i = if n < 0 {
                    len as i64 + i64::from(n)
                } else {
                    i64::from(n)
                };
                if (0..len as i64).contains(&i) {
                    i as usize..i as usize + 1
                } else {
                    0..0
                }
            }
            _ => 0..0,
        }
    }

    fn erase<T>(&self, items: &mut Vec<T>) -> bool {
        let range = self.range(items.len());
        let changed = !range.is_empty();
        items.drain(range);
        changed
    }
}

fn remove_key(data: &mut Compound, nodes: &[(Node, usize)]) -> bool {
    let key = match &nodes[0].0 {
        Node::Root(pattern) => {
            return nodes.len() > 1
                && pattern.matches(&Tag::Compound(data.clone()))
                && remove_key(data, &nodes[1..]);
        }
        Node::Key(key) => key,
        Node::Object(key, pattern) if data.get(key).is_some_and(|v| pattern.matches(v)) => key,
        _ => return false,
    };
    if nodes.len() == 1 {
        data.remove(key).is_some()
    } else {
        data.get_mut(key)
            .is_some_and(|tag| remove(tag, &nodes[1..]))
    }
}

fn remove(tag: &mut Tag, nodes: &[(Node, usize)]) -> bool {
    let node = &nodes[0].0;
    match tag {
        Tag::Compound(data) => remove_key(data, nodes),
        Tag::List(items) if matches!(node, Node::Element(_)) => {
            let Node::Element(p) = node else {
                unreachable!()
            };
            if nodes.len() == 1 {
                let old = items.len();
                items.retain(|v| !p.matches(v));
                return items.len() != old;
            }
            let mut changed = false;
            for child in items.iter_mut().filter(|v| p.matches(v)) {
                changed |= remove(child, &nodes[1..]);
            }
            changed
        }
        Tag::List(items) if nodes.len() == 1 => node.erase(items),
        Tag::ByteArray(items) if nodes.len() == 1 => node.erase(items),
        Tag::IntArray(items) if nodes.len() == 1 => node.erase(items),
        Tag::LongArray(items) if nodes.len() == 1 => node.erase(items),
        Tag::List(items) => {
            let range = node.range(items.len());
            let mut changed = false;
            for child in &mut items[range] {
                changed |= remove(child, &nodes[1..]);
            }
            changed
        }
        _ => false,
    }
}

// Bound the product of two wildcard selections before allocating their
// Cartesian expansion. Storage validates the final SavedData root as well.
struct Editor {
    op: Operation,
    values: Vec<Tag>,
    cost: usize,
    left: usize,
}

impl Editor {
    fn new(op: Operation, mut values: Vec<Tag>) -> io::Result<Self> {
        if values.is_empty() {
            return Err(invalid("No source values"));
        }
        match op {
            Operation::Set => {
                let last = values.pop().unwrap();
                values = vec![last];
            }
            Operation::Merge => {
                let mut combined = Compound::new();
                for value in values {
                    let Tag::Compound(other) = value else {
                        return Err(invalid(format!(
                            "Expected an object: got {}",
                            snbt::pretty(&value)?
                        )));
                    };
                    merge(&mut combined, &other);
                }
                values = vec![Tag::Compound(combined)];
            }
            Operation::Insert(_) => {}
        }
        let mut cost = 0;
        for value in &values {
            cost += crate::nbt::write_network(value)
                .map_err(io::Error::other)?
                .len();
        }
        Ok(Self {
            op,
            values,
            cost,
            left: crate::nbt::Limits::default().max_bytes as usize,
        })
    }

    fn reserve(&mut self, bytes: usize) -> io::Result<()> {
        self.left = self
            .left
            .checked_sub(bytes)
            .ok_or_else(|| invalid("Resulting NBT too large"))?;
        Ok(())
    }

    fn default_child(&self, nodes: &[(Node, usize)]) -> Tag {
        match nodes.first().map(|(node, _)| node) {
            Some(Node::Key(_) | Node::Object(..)) => Tag::Compound(Compound::new()),
            Some(_) => Tag::List(Vec::new()),
            None => match self.op {
                Operation::Set => Tag::End,
                Operation::Merge => Tag::Compound(Compound::new()),
                Operation::Insert(_) => Tag::List(Vec::new()),
            },
        }
    }

    fn apply(&mut self, target: &mut Tag, nodes: &[(Node, usize)]) -> io::Result<bool> {
        let Some(((node, _), rest)) = nodes.split_first() else {
            self.reserve(self.cost)?;
            return match self.op {
                Operation::Set => {
                    if *target == self.values[0] {
                        return Ok(false);
                    }
                    *target = self.values[0].clone();
                    Ok(true)
                }
                Operation::Merge => match (target, &self.values[0]) {
                    (Tag::Compound(current), Tag::Compound(add)) => Ok(merge(current, add)),
                    (other, _) => Err(invalid(format!(
                        "Expected an object: got {}",
                        snbt::pretty(other)?
                    ))),
                },
                Operation::Insert(index) => match target {
                    Tag::List(items) => insert(items, index, self.values.iter().cloned()),
                    Tag::ByteArray(items) => insert(
                        items,
                        index,
                        self.values.iter().filter_map(int).map(|n| n as u8),
                    ),
                    Tag::IntArray(items) => {
                        insert(items, index, self.values.iter().filter_map(int))
                    }
                    Tag::LongArray(items) => {
                        insert(items, index, self.values.iter().filter_map(long))
                    }
                    other => Err(invalid(format!(
                        "Expected a list: got {}",
                        snbt::pretty(other)?
                    ))),
                },
            };
        };
        let setting = rest.is_empty() && matches!(self.op, Operation::Set);
        if let Node::Root(pattern) = node {
            if setting || !pattern.matches(target) {
                return Ok(false);
            }
            return self.apply(target, rest);
        }
        if let Node::Object(key, pattern) = node {
            let Tag::Compound(entries) = target else {
                return Ok(false);
            };
            if let Some(v) = entries.get(key) {
                if !pattern.matches(v) {
                    return Ok(false);
                }
            } else if setting {
                return Ok(false);
            } else {
                self.reserve(pattern.cost + key.len())?;
                entries.insert(key.as_str(), pattern.tag.clone());
            }
            return self.apply(entries.get_mut(key).unwrap(), rest);
        }
        if let Node::Key(key) = node {
            let Tag::Compound(entries) = target else {
                return Ok(false);
            };
            if entries.get(key).is_none() {
                self.reserve(key.len() + 8)?;
                entries.insert(key.as_str(), self.default_child(rest));
            }
            return self.apply(entries.get_mut(key).unwrap(), rest);
        }
        if let Tag::List(items) = target {
            if let Node::Element(pattern) = node {
                let mut found = false;
                let mut changed = false;
                for item in items.iter_mut().filter(|v| pattern.matches(v)) {
                    found = true;
                    changed |= self.apply(item, rest)?;
                }
                if !found && (!setting || items.is_empty()) {
                    self.reserve(pattern.cost)?;
                    let mut child = if setting {
                        Tag::End
                    } else {
                        pattern.tag.clone()
                    };
                    changed = self.apply(&mut child, rest)?;
                    items.push(child);
                }
                return Ok(changed);
            }
            if matches!(node, Node::All) && items.is_empty() {
                self.reserve(8)?;
                items.push(self.default_child(rest));
            }
            let range = node.range(items.len());
            let mut changed = false;
            for child in &mut items[range] {
                changed |= self.apply(child, rest)?;
            }
            return Ok(changed);
        }
        if !rest.is_empty() || !matches!(self.op, Operation::Set) {
            return Ok(false);
        }
        let value = &self.values[0];
        Ok(match target {
            Tag::ByteArray(items) => set_numeric(items, node, int(value).map(|v| v as u8)),
            Tag::IntArray(items) => set_numeric(items, node, int(value)),
            Tag::LongArray(items) => set_numeric(items, node, long(value)),
            _ => false,
        })
    }
}

fn insert<T>(items: &mut Vec<T>, index: i32, values: impl Iterator<Item = T>) -> io::Result<bool> {
    let index = if index < 0 {
        items.len() as i64 + i64::from(index) + 1
    } else {
        i64::from(index)
    };
    if !(0..=items.len() as i64).contains(&index) {
        return Err(invalid(format!("Invalid list index: {index}")));
    }
    let len = items.len();
    items.splice(index as usize..index as usize, values);
    Ok(items.len() != len)
}

fn set_numeric<T: PartialEq + Copy>(items: &mut Vec<T>, node: &Node, value: Option<T>) -> bool {
    let Some(value) = value else { return false };
    if items.is_empty() && matches!(node, Node::All) {
        items.push(value);
        return true;
    }
    let range = node.range(items.len());
    let selected = &mut items[range];
    if selected.iter().all(|&v| v == value) {
        return false;
    }
    selected.fill(value);
    true
}

fn long(tag: &Tag) -> Option<i64> {
    match tag {
        Tag::Byte(n) => Some(i64::from(*n)),
        Tag::Short(n) => Some(i64::from(*n)),
        Tag::Int(n) => Some(i64::from(*n)),
        Tag::Long(n) => Some(*n),
        Tag::Float(n) => Some(f32::from_bits(*n) as i64),
        Tag::Double(n) => Some(f64::from_bits(*n).floor() as i64),
        _ => None,
    }
}

fn int(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Float(n) => Some(f32::from_bits(*n).floor() as i32),
        Tag::Double(n) => Some(f64::from_bits(*n).floor() as i32),
        _ => long(tag).map(|n| n as i32),
    }
}
