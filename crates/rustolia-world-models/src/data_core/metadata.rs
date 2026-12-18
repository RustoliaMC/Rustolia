use serde_json::{Value, json};
use std::{collections::BTreeMap, io};

use super::{CachedOutput, DataProvider, Identifier, PackOutput, invalid, output::save_json};

pub const DATA_PACK_FORMAT: (u32, u32) = (121, 0);
pub const RESOURCE_PACK_FORMAT: (u32, u32) = (97, 1);

#[derive(Default)]
pub struct PackMetadataGenerator {
    sections: BTreeMap<String, Value>,
}

impl PackMetadataGenerator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: impl Into<String>, section: Value) -> io::Result<&mut Self> {
        if !section.is_object() {
            return Err(invalid("metadata section must be an object"));
        }
        self.sections.insert(name.into(), section);
        Ok(self)
    }

    pub fn feature_pack(description: Value, flags: impl IntoIterator<Item = Identifier>) -> Self {
        let major = DATA_PACK_FORMAT.0;
        let mut sections = BTreeMap::from([(
            "pack".into(),
            json!({
                "description": description, "min_format": major, "max_format": major,
            }),
        )]);
        let flags: Vec<_> = flags.into_iter().map(|id| id.to_string()).collect();
        if !flags.is_empty() {
            sections.insert("features".into(), json!({"enabled": flags}));
        }
        Self { sections }
    }

    pub fn document(&self) -> Value {
        Value::Object(
            self.sections
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )
    }
}

impl DataProvider for PackMetadataGenerator {
    fn name(&self) -> &str {
        "Pack Metadata"
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        save_json(cache, &output.file("pack.mcmeta")?, &self.document())
    }
}
