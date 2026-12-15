//! Anvil region allocation, chunk I/O, and section/entity persistence.

mod region;
mod sections;
mod worker;

pub use region::{RegionBitmap, RegionFileVersion};
pub use sections::{EntityStorage, EntityTagCodec, SectionLoad, SectionStorage};
pub use worker::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegionStorageInfo {
    pub level: String,
    pub dimension: String,
    pub kind: String,
}

impl RegionStorageInfo {
    pub fn with_type_suffix(&self, suffix: &str) -> Self {
        Self {
            kind: format!("{}{suffix}", self.kind),
            ..self.clone()
        }
    }
}
