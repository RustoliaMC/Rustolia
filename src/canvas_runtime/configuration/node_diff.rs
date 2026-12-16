use super::{FieldOrderPropertyUtils, Style, Token, YamlEntry, YamlMapping, YamlValue};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeType {
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change<'a> {
    pub kind: ChangeType,
    pub fully_qualified_name: String,
    pub object_tuple: Option<&'a YamlEntry>,
    pub style: Option<&'a Style>,
    pub child_tokens: Option<&'a [Token]>,
    parent: Vec<usize>,
}

pub struct NodeDiff<'file, 'schema> {
    file: &'file mut YamlMapping,
    changes: Vec<Change<'schema>>,
    cursor: usize,
    limit: usize,
    // For mappings that have lost tuples, map each current tuple position
    // back to its original position. A detached mapping stays detached even
    // if a later addition reuses the same key.
    positions: HashMap<Vec<usize>, Vec<usize>>,
}

impl<'file, 'schema> NodeDiff<'file, 'schema> {
    pub fn compute(
        file: &'file mut YamlValue,
        object: &'schema YamlValue,
        tokens: &'schema [Token],
        limit: impl TryInto<usize>,
    ) -> Result<Self, String> {
        let YamlValue::Mapping(file) = file else {
            return Err(format!(
                "File node must be a MappingNode, found {}",
                node_class(file)
            ));
        };
        let YamlValue::Mapping(object) = object else {
            return Err(format!(
                "Object node must be a MappingNode, found {}",
                node_class(object)
            ));
        };
        Ok(Self::between(file, object, tokens, limit))
    }

    pub fn between(
        file: &'file mut YamlMapping,
        object: &'schema YamlMapping,
        tokens: &'schema [Token],
        limit: impl TryInto<usize>,
    ) -> Self {
        let mut changes = Vec::new();
        collect_changes(file, object, tokens, "", &mut Vec::new(), &mut changes);
        Self {
            file,
            changes,
            cursor: 0,
            limit: limit.try_into().unwrap_or(0),
            positions: HashMap::new(),
        }
    }

    pub fn has_next(&self) -> bool {
        self.cursor < self.changes.len()
    }

    pub fn size(&self) -> usize {
        self.changes.len()
    }

    pub fn all(&self) -> &[Change<'schema>] {
        &self.changes
    }

    pub fn apply_next(
        &mut self,
        mut on_add: impl FnMut(&str),
        mut on_remove: impl FnMut(&str),
    ) -> Result<(), &'static str> {
        self.apply_one(&mut |kind, name| match kind {
            ChangeType::Add => on_add(name),
            ChangeType::Remove => on_remove(name),
        })
    }

    pub fn apply_all(
        &mut self,
        mut on_add: impl FnMut(&str),
        mut on_remove: impl FnMut(&str),
    ) -> Result<(), &'static str> {
        self.apply_with(|kind, name| match kind {
            ChangeType::Add => on_add(name),
            ChangeType::Remove => on_remove(name),
        })
    }

    pub(super) fn apply_with(
        &mut self,
        mut notify: impl FnMut(ChangeType, &str),
    ) -> Result<(), &'static str> {
        while self.has_next() {
            self.apply_one(&mut notify)?;
        }
        Ok(())
    }

    fn apply_one(&mut self, notify: &mut impl FnMut(ChangeType, &str)) -> Result<(), &'static str> {
        let change = self
            .changes
            .get(self.cursor)
            .ok_or("No more changes to apply")?;
        self.cursor += 1;
        let mut parent = Some(&mut *self.file);
        for (depth, &original) in change.parent.iter().enumerate() {
            let index = match self.positions.get(&change.parent[..depth]) {
                Some(positions) => positions.iter().position(|&position| position == original),
                None => Some(original),
            };
            parent = match (parent, index) {
                (Some(mapping), Some(index)) => match &mut mapping.0[index].value {
                    YamlValue::Mapping(nested) => Some(nested),
                    _ => unreachable!("diff parents are mappings"),
                },
                _ => None,
            };
            if parent.is_none() {
                break;
            }
        }
        if let Some(parent) = parent {
            match change.kind {
                ChangeType::Add => {
                    let mut tuple = change.object_tuple.ok_or("wtf")?.clone();
                    if let Some(style) = change.style {
                        tuple.comments = style.compile(self.limit);
                    }
                    if let (YamlValue::Mapping(nested), Some(tokens)) =
                        (&mut tuple.value, change.child_tokens)
                    {
                        Token::inject_comments(tokens, nested, self.limit);
                    }
                    parent.0.push(tuple);
                    if let Some(positions) = self.positions.get_mut(&change.parent) {
                        positions.push(usize::MAX);
                    }
                }
                ChangeType::Remove => {
                    // Canvas takes the final segment of the FQN, including
                    // when the original scalar key itself contained a dot.
                    let key = change.fully_qualified_name.rsplit('.').next().unwrap();
                    let positions = self
                        .positions
                        .entry(change.parent.clone())
                        .or_insert_with(|| (0..parent.0.len()).collect());
                    let mut original = std::mem::take(positions).into_iter();
                    parent.0.retain(|entry| {
                        let position = original.next().unwrap();
                        if entry.scalar_key() == Some(key) {
                            false
                        } else {
                            positions.push(position);
                            true
                        }
                    });
                }
            }
        }
        notify(change.kind, &change.fully_qualified_name);
        Ok(())
    }
}

pub(super) fn node_class(value: &YamlValue) -> &'static str {
    match value {
        YamlValue::Mapping(_) => "MappingNode",
        YamlValue::Sequence(_) => "SequenceNode",
        _ => "ScalarNode",
    }
}

/// Like LinkedHashMap.put, duplicates retain their first position in the
/// index while the last tuple supplies the value.
pub(super) fn index_by_key(mapping: &YamlMapping) -> Vec<(usize, &YamlEntry)> {
    let mut positions = HashMap::new();
    let mut index = Vec::new();
    for (position, tuple) in mapping.0.iter().enumerate() {
        let Some(key) = tuple.scalar_key() else {
            continue;
        };
        let next = index.len();
        let slot = *positions.entry(key).or_insert(next);
        if slot == next {
            index.push((position, tuple));
        } else {
            index[slot] = (position, tuple);
        }
    }
    index
}

fn collect_changes<'a>(
    file: &YamlMapping,
    object: &'a YamlMapping,
    tokens: &'a [Token],
    prefix: &str,
    parent: &mut Vec<usize>,
    changes: &mut Vec<Change<'a>>,
) {
    let file_keys = index_by_key(file);
    let object_keys = index_by_key(object);
    let file_lookup: HashMap<_, _> = file_keys
        .iter()
        .map(|&(i, t)| (t.key.as_str(), (i, t)))
        .collect();
    let object_lookup: HashMap<_, _> = object_keys
        .iter()
        .map(|&(_, t)| (t.key.as_str(), t))
        .collect();
    let token_lookup: HashMap<_, _> = tokens
        .iter()
        .map(|token| (FieldOrderPropertyUtils::to_kebab_case(&token.name), token))
        .collect();

    for (_, tuple) in object_keys {
        let name = fqn(prefix, &tuple.key);
        let token = token_lookup.get(&tuple.key);
        let children = token.map_or(&[][..], |token| token.children.as_slice());
        if let Some(&(index, file_tuple)) = file_lookup.get(tuple.key.as_str()) {
            let YamlValue::Mapping(object_section) = &tuple.value else {
                continue;
            };
            if let YamlValue::Mapping(file_section) = &file_tuple.value {
                parent.push(index);
                collect_changes(
                    file_section,
                    object_section,
                    children,
                    &name,
                    parent,
                    changes,
                );
                parent.pop();
                continue;
            }
            changes.push(Change {
                kind: ChangeType::Remove,
                fully_qualified_name: name.clone(),
                object_tuple: None,
                style: None,
                child_tokens: Some(children),
                parent: parent.clone(),
            });
        }
        changes.push(Change {
            kind: ChangeType::Add,
            fully_qualified_name: name,
            object_tuple: Some(tuple),
            style: token.and_then(|token| token.style.as_ref()),
            child_tokens: Some(children),
            parent: parent.clone(),
        });
    }

    for (_, tuple) in file_keys {
        if !object_lookup.contains_key(tuple.key.as_str()) {
            changes.push(Change {
                kind: ChangeType::Remove,
                fully_qualified_name: fqn(prefix, &tuple.key),
                object_tuple: None,
                style: None,
                child_tokens: None,
                parent: parent.clone(),
            });
        }
    }
}

fn fqn(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}
