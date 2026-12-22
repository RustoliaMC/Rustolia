use crate::nbt::{Compound, NbtString, Tag};

/// Only fields outside the live codec. Nested extras stay attached to their
/// containing record, so an expired memory cannot be recreated by the overlay.
#[derive(Clone, Debug)]
pub(crate) struct ExtraNbt {
    fields: Compound,
    nested: Vec<(NbtString, Nested)>,
}

#[derive(Clone, Debug)]
enum Nested {
    Compound(ExtraNbt),
    List { len: usize, entries: Vec<ListEntry> },
}

#[derive(Clone, Debug)]
struct ListEntry {
    index: usize,
    identity: Compound,
    extra: Nested,
}

fn identity(tag: &Tag) -> Compound {
    let Tag::Compound(fields) = tag else {
        return Compound::new();
    };
    for keys in [
        &["Slot"][..],
        &["Target", "Type"],
        &["uuid"],
        &["buy", "sell", "buyB"],
        &["id"],
    ] {
        if fields.get(keys[0]).is_some() {
            return project(fields, keys);
        }
    }
    Compound::new()
}

impl ListEntry {
    fn target(&self, target: &[Tag], original_len: usize) -> Option<usize> {
        if self.identity.is_empty() {
            return (target.len() == original_len).then_some(self.index);
        }
        let matches = |tag: &Tag| {
            let Tag::Compound(fields) = tag else {
                return false;
            };
            self.identity
                .iter()
                .all(|(key, value)| fields.get_utf16(key.as_utf16()) == Some(value))
        };
        if target.get(self.index).is_some_and(matches) {
            return Some(self.index);
        }
        let mut indexes = target.iter().enumerate().filter(|(_, tag)| matches(tag));
        let (index, _) = indexes.next()?;
        indexes.next().is_none().then_some(index)
    }
}

impl ExtraNbt {
    pub(crate) fn remove(&mut self, key: &str) {
        self.fields.remove(key);
        self.nested.retain(|(name, _)| *name != key);
    }

    pub(crate) fn conversion_data(&self) -> Option<Self> {
        let data = self.fields.get("data")?.clone();
        Some(Self {
            fields: [("data", data)].into_iter().collect(),
            nested: Vec::new(),
        })
    }

    pub(super) fn read(
        original: &Compound,
        canonical: &Compound,
        managed: impl Fn(&NbtString) -> bool,
    ) -> Option<Self> {
        let mut fields = Compound::new();
        let mut nested = Vec::new();
        for (key, value) in original.iter() {
            if let Some(live) = canonical.get_utf16(key.as_utf16()) {
                if let Some(extra) = Nested::read(value, live) {
                    nested.push((key.clone(), extra));
                }
            } else if !managed(key) {
                fields.insert(key.clone(), value.clone());
            }
        }
        (!fields.is_empty() || !nested.is_empty()).then_some(Self { fields, nested })
    }

    pub(super) fn apply(&self, target: &mut Compound) {
        for (key, value) in self.fields.iter() {
            if target.get_utf16(key.as_utf16()).is_none() {
                target.insert(key.clone(), value.clone());
            }
        }
        for (key, extra) in &self.nested {
            if let Some(field) = target.get_mut_utf16(key.as_utf16()) {
                extra.apply(field);
            }
        }
    }
}

impl Nested {
    fn read(original: &Tag, canonical: &Tag) -> Option<Self> {
        match (original, canonical) {
            (Tag::Compound(original), Tag::Compound(live)) => {
                ExtraNbt::read(original, live, |_| false).map(Self::Compound)
            }
            (Tag::List(original), Tag::List(live)) if original.len() == live.len() => {
                let entries: Vec<_> = original
                    .iter()
                    .zip(live)
                    .enumerate()
                    .filter_map(|(index, (source, target))| {
                        Some(ListEntry {
                            index,
                            extra: Self::read(source, target)?,
                            identity: identity(target),
                        })
                    })
                    .collect();
                (!entries.is_empty()).then_some(Self::List {
                    len: live.len(),
                    entries,
                })
            }
            _ => None,
        }
    }

    fn apply(&self, target: &mut Tag) {
        match (self, target) {
            (Self::Compound(extra), Tag::Compound(target)) => extra.apply(target),
            (Self::List { len, entries }, Tag::List(target)) => {
                for entry in entries {
                    if let Some(index) = entry.target(target, *len) {
                        entry.extra.apply(&mut target[index]);
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn equipment(source: &Compound) -> Option<Compound> {
    let Some(Tag::Compound(slots)) = source.get("equipment") else {
        return None;
    };
    let mut projected = None;
    for (slot, stack) in slots.iter() {
        let Tag::Compound(stack) = stack else {
            continue;
        };
        let managed = project(stack, &["id", "count", "components"]);
        if managed.len() < stack.len() {
            projected
                .get_or_insert_with(|| slots.clone())
                .insert(slot.clone(), Tag::Compound(managed));
        }
    }
    projected.map(|slots| {
        let mut source = source.clone();
        source.insert("equipment", Tag::Compound(slots));
        source
    })
}

pub(super) fn project(source: &Compound, keys: &[&str]) -> Compound {
    keys.iter()
        .filter_map(|&key| Some((key, source.get(key)?.clone())))
        .collect()
}

pub(in crate::mobs) fn matches_managed(original: &Tag, canonical: &Tag) -> bool {
    match (original, canonical) {
        (Tag::Compound(original), Tag::Compound(canonical)) => {
            canonical.iter().all(|(key, value)| {
                original
                    .get_utf16(key.as_utf16())
                    .is_some_and(|original| matches_managed(original, value))
            })
        }
        (Tag::List(original), Tag::List(canonical)) => {
            original.len() == canonical.len()
                && original
                    .iter()
                    .zip(canonical)
                    .all(|(a, b)| matches_managed(a, b))
        }
        _ => original == canonical,
    }
}

/// Known memory names are still validated when they have the wrong type
/// and therefore did not produce an entry in the live projection.
pub(in crate::mobs) fn matches_brain(original: &Tag, canonical: &Tag, keys: &[&str]) -> bool {
    fn memories(tag: &Tag) -> Option<&Compound> {
        let Tag::Compound(brain) = tag else {
            return None;
        };
        let Tag::Compound(memories) = brain.get("memories")? else {
            return None;
        };
        Some(memories)
    }
    match (memories(original), memories(canonical)) {
        (Some(input), Some(saved)) => {
            keys.iter()
                .all(|key| input.get(key).is_none() || saved.get(key).is_some())
                && matches_managed(original, canonical)
        }
        _ => false,
    }
}
