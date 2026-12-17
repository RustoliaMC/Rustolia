//! BundleContents stores ItemStackTemplate values, newest first. Selection
//! follows the active stack and isn't part of the saved or wire component.
use super::{Compound, Item, Tag, banner::DYE_COLORS, invalid};
use crate::registry::RegistrySnapshot;
use std::io;

// BundleContents uses fractions. A custom stack limit of e.g. 24 or 99
// can't be represented by adding integer sixty-fourths. Bound reduced
// fractions as Apache Fraction does and use wide intermediates.
#[derive(Clone, Copy)]
pub(crate) struct Weight(u64, u64);

impl Weight {
    fn add(self, other: Self) -> Option<Self> {
        let n = self.0 * other.1 + other.0 * self.1;
        let d = self.1 * other.1;
        let (mut a, mut b) = (n, d);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        (n <= d && d / a <= i32::MAX as u64).then(|| Self(n / a, d / a))
    }
}

impl Item {
    pub(crate) const BUNDLE_CONTENTS: &str = "minecraft:bundle_contents";

    pub fn is_bundle(&self) -> bool {
        self.id == "minecraft:bundle"
            || self
                .id
                .strip_prefix("minecraft:")
                .and_then(|name| name.strip_suffix("_bundle"))
                .is_some_and(|color| DYE_COLORS.contains(&color))
    }

    pub fn bundle_contents(&self) -> Option<Vec<Item>> {
        if !self.is_bundle() {
            return None;
        }
        match self.components.get(Self::BUNDLE_CONTENTS) {
            None => Some(Vec::new()),
            Some(Tag::List(entries)) if entries.len() <= 99 => {
                entries
                    .iter()
                    .map(|entry| {
                        let Tag::Compound(fields) = entry else {
                            return None;
                        };
                        let child = Self::parse_template(fields).ok()?;
                        // Reject lossy template edits, e.g. a Slot tag or a
                        // component that has no native representation.
                        (entry == &child.template_tag()).then_some(child)
                    })
                    .collect()
            }
            _ => None,
        }
    }

    pub(crate) fn bundle_selection(&self) -> i32 {
        self.bundle_selection.map_or(-1, i32::from)
    }

    pub(crate) fn toggle_bundle_selection(&mut self, index: i32) {
        let Some(Tag::List(entries)) = self.components.get(Self::BUNDLE_CONTENTS) else {
            return;
        };
        self.bundle_selection = u8::try_from(index)
            .ok()
            .filter(|&i| usize::from(i) < entries.len() && self.bundle_selection != Some(i));
    }

    pub(crate) fn remove_from_bundle(&mut self) -> io::Result<Option<Item>> {
        let mut entries = self
            .bundle_contents()
            .ok_or_else(|| invalid("invalid bundle"))?;
        if entries.is_empty() {
            return Ok(None);
        }
        let index = self
            .bundle_selection
            .take()
            .map(usize::from)
            .filter(|i| *i < entries.len())
            .unwrap_or(0);
        let removed = entries.remove(index);
        self.set_bundle_contents(&entries, false)?;
        Ok(Some(removed))
    }

    pub(super) fn template_tag(&self) -> Tag {
        let mut fields = Compound::new();
        fields.insert("id", Tag::String(self.id.as_str().into()));
        if self.count != 1 {
            fields.insert("count", Tag::Int(i32::from(self.count)));
        }
        if self.has_components() {
            fields.insert("components", Tag::Compound(self.saved_components()));
        }
        Tag::Compound(fields)
    }

    pub(crate) fn set_bundle_contents(
        &mut self,
        entries: &[Self],
        template: bool,
    ) -> io::Result<()> {
        if !self.is_bundle()
            || entries.len() > 99
            || entries
                .iter()
                .any(|stack| stack.map_post_processing().is_some())
        {
            return Err(invalid("invalid bundle contents"));
        }
        if !template && entries.is_empty() {
            self.components.remove(Self::BUNDLE_CONTENTS);
        } else {
            self.components.insert(
                Self::BUNDLE_CONTENTS,
                Tag::List(entries.iter().map(Self::template_tag).collect()),
            );
        }
        Ok(())
    }

    // Bound the entire traversal by remaining capacity, even when
    // checking saved data before a registry is available.
    pub(crate) fn bundle_load(
        &self,
        registry: Option<&RegistrySnapshot>,
        valid: impl Fn(&Item) -> bool,
    ) -> Option<Weight> {
        let mut entries = 99;
        self.charge_contents(registry, &valid, &mut entries, 0)
    }

    fn charge_contents(
        &self,
        registry: Option<&RegistrySnapshot>,
        valid: &impl Fn(&Item) -> bool,
        remaining: &mut u8,
        depth: usize,
    ) -> Option<Weight> {
        let mut used = Weight(0, 1);
        for entry in self.bundle_contents()? {
            *remaining = remaining.checked_sub(1)?;
            if depth >= 16 || !valid(&entry) {
                return None;
            }
            let mut unit = entry.bundle_unit(registry)?;
            if entry.is_bundle() {
                unit = unit.add(entry.charge_contents(registry, valid, remaining, depth + 1)?)?;
            }
            // Nested bundles are admitted as single holders only.
            unit.0 *= u64::from(entry.count);
            used = used.add(unit)?;
        }
        Some(used)
    }

    fn bundle_unit(&self, registry: Option<&RegistrySnapshot>) -> Option<Weight> {
        if self.id == "minecraft:shulker_box" || self.id.ends_with("_shulker_box") {
            return None;
        }
        let bundle = self.is_bundle();
        let maximum = if let Some(registry) = registry {
            let meta = self.metadata(registry)?;
            if !meta.enabled || self.count > meta.max_stack_size {
                return None;
            }
            meta.max_stack_size
        } else {
            self.stack_size(64)?
        };
        if bundle {
            return (self.count == 1).then_some(Weight(1, 16));
        }
        // BundleContents.getWeight checks the occupants, so a silk-touched
        // hive with bees takes the whole bundle even if it can stack outside.
        if matches!(self.components.get(Self::BEES), Some(Tag::List(bees)) if !bees.is_empty()) {
            return Some(Weight(1, 1));
        }
        Some(Weight(1, u64::from(maximum)))
    }

    /// Item count the carried or clicked bundle can accept.
    pub(crate) fn bundle_room(&self, other: &Self, registry: &RegistrySnapshot) -> u8 {
        let registry = Some(registry);
        let Some(used) = self.bundle_load(registry, |_| true) else {
            return 0;
        };
        let Some(mut unit) = other.bundle_unit(registry) else {
            return 0;
        };
        if other.is_bundle() {
            let Some(load) = other.bundle_load(registry, |_| true) else {
                return 0;
            };
            let Some(total) = unit.add(load) else {
                return 0;
            };
            unit = total;
        }
        let room = (used.1 - used.0) * unit.1 / (used.1 * unit.0);
        let count = room.min(u64::from(other.count));
        if used.add(Weight(count * unit.0, unit.1)).is_none() {
            return 0;
        }
        count as u8
    }
}
