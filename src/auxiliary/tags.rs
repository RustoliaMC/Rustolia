//! Vanilla scoreboard tags use a bounded set shared with the entity Tags list.
use crate::nbt::{Compound, Tag};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EntityTags(Vec<String>);

impl EntityTags {
    pub fn read(fields: &Compound) -> Self {
        let mut tags = Self::default();
        if let Some(Tag::List(list)) = fields.get("Tags") {
            for entry in list.iter().take(1024) {
                if let Tag::String(value) = entry {
                    tags.add(&value.to_string_lossy());
                }
            }
        }
        tags
    }

    pub fn write(&self, fields: &mut Compound) {
        if self.0.is_empty() {
            fields.remove("Tags");
        } else {
            fields.insert(
                "Tags",
                Tag::List(
                    self.0
                        .iter()
                        .map(|s| Tag::String(s.as_str().into()))
                        .collect(),
                ),
            );
        }
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    pub fn add(&mut self, value: &str) -> bool {
        if self.0.len() == 1024 || self.0.iter().any(|s| s == value) {
            return false;
        }
        self.0.push(value.to_owned());
        true
    }

    pub fn remove(&mut self, value: &str) -> bool {
        let Some(i) = self.0.iter().position(|s| s == value) else {
            return false;
        };
        self.0.remove(i);
        true
    }
}
