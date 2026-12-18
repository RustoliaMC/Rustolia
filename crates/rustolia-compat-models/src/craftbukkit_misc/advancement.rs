use super::{ItemStack, Key};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayType {
    Task,
    Challenge,
    Goal,
}

#[derive(Clone, Debug)]
pub struct CraftAdvancementDisplay {
    pub title: String,
    pub description: String,
    pub icon: ItemStack,
    pub show_toast: bool,
    pub announce_chat: bool,
    pub hidden: bool,
    pub kind: DisplayType,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftAdvancementRequirement(pub Vec<String>);

impl CraftAdvancementRequirement {
    pub fn is_strict(&self) -> bool {
        self.0.len() == 1
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftAdvancementRequirements(pub Vec<CraftAdvancementRequirement>);

impl CraftAdvancementRequirements {
    pub fn satisfied(&self, mut awarded: impl FnMut(&str) -> bool) -> bool {
        !self.0.is_empty()
            && self
                .0
                .iter()
                .all(|group| group.0.iter().any(|criterion| awarded(criterion)))
    }
}

#[derive(Clone, Debug)]
pub struct CraftAdvancement {
    pub key: Key,
    pub criteria: BTreeSet<String>,
    pub requirements: CraftAdvancementRequirements,
    pub display: Option<CraftAdvancementDisplay>,
    pub display_name: Option<String>,
    pub parent: Option<Key>,
}

#[derive(Default)]
pub struct AdvancementTree(pub BTreeMap<Key, CraftAdvancement>);

impl AdvancementTree {
    pub fn parent(&self, entry: &CraftAdvancement) -> Option<&CraftAdvancement> {
        self.0.get(entry.parent.as_ref()?)
    }
    pub fn children<'a>(&'a self, parent: &'a Key) -> impl Iterator<Item = &'a CraftAdvancement> {
        self.0
            .values()
            .filter(move |entry| entry.parent.as_ref() == Some(parent))
    }
    pub fn root(&self, key: &Key) -> Option<&CraftAdvancement> {
        let mut entry = self.0.get(key)?;
        for _ in 0..self.0.len() {
            match &entry.parent {
                None => return Some(entry),
                Some(parent) => entry = self.0.get(parent)?,
            }
        }
        None
    }
}

pub struct CraftAdvancementProgress<'a> {
    pub advancement: &'a CraftAdvancement,
    awarded: BTreeMap<String, i64>,
}

impl<'a> CraftAdvancementProgress<'a> {
    pub fn new(advancement: &'a CraftAdvancement) -> Self {
        Self {
            advancement,
            awarded: BTreeMap::new(),
        }
    }
    pub fn award(&mut self, criterion: &str, at: i64) -> bool {
        if !self.advancement.criteria.contains(criterion) || self.awarded.contains_key(criterion) {
            return false;
        }
        self.awarded.insert(criterion.into(), at);
        true
    }
    pub fn revoke(&mut self, criterion: &str) -> bool {
        self.awarded.remove(criterion).is_some()
    }
    pub fn date_awarded(&self, criterion: &str) -> Option<i64> {
        self.awarded.get(criterion).copied()
    }
    pub fn is_done(&self) -> bool {
        self.advancement
            .requirements
            .satisfied(|criterion| self.awarded.contains_key(criterion))
    }
    pub fn awarded_criteria(&self) -> impl Iterator<Item = &str> {
        self.awarded.keys().map(String::as_str)
    }
    pub fn remaining_criteria(&self) -> impl Iterator<Item = &str> {
        self.advancement
            .criteria
            .iter()
            .filter(|key| !self.awarded.contains_key(*key))
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirements_are_and_of_or_groups() {
        let advancement = CraftAdvancement {
            key: "test:goal".parse().unwrap(),
            criteria: ["a".into(), "b".into(), "c".into()].into(),
            requirements: CraftAdvancementRequirements(vec![
                CraftAdvancementRequirement(vec!["a".into(), "b".into()]),
                CraftAdvancementRequirement(vec!["c".into()]),
            ]),
            display: None,
            display_name: None,
            parent: None,
        };
        let mut progress = CraftAdvancementProgress::new(&advancement);
        assert!(progress.award("b", 20));
        assert!(!progress.award("b", 30));
        assert!(!progress.is_done());
        assert!(progress.award("c", 30));
        assert_eq!(progress.date_awarded("b"), Some(20));
        assert!(progress.is_done());
        assert_eq!(progress.remaining_criteria().collect::<Vec<_>>(), ["a"]);
        progress.revoke("b");
        assert!(!progress.is_done());
    }
}
