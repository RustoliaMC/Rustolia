use crate::nbt::{Compound, Tag};
use std::sync::Arc;

/// Empty entities need no allocation, and simulation snapshots share immutable tags.
#[derive(Clone, Debug, Default)]
pub(crate) struct PersistentData(Option<Arc<Compound>>);

impl PersistentData {
    pub const ENTITY_KEY: &str = "BukkitValues";

    pub fn read(fields: &Compound, key: &str) -> Self {
        match fields.get(key) {
            Some(Tag::Compound(data)) if !data.is_empty() => Self(Some(Arc::new(data.clone()))),
            _ => Self::default(),
        }
    }

    pub fn write(&self, fields: &mut Compound, key: &str) {
        if let Some(data) = &self.0 {
            fields.insert(key, Tag::Compound((**data).clone()));
        } else {
            fields.remove(key);
        }
    }

    pub fn snapshot(&self) -> Compound {
        self.0.as_deref().cloned().unwrap_or_default()
    }

    pub fn replace(&mut self, data: Compound) {
        self.0 = (!data.is_empty()).then(|| Arc::new(data));
    }
}
