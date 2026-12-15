mod schedule;

pub use schedule::PIPELINE;

pub const BLENDING_VERSION: i32 = 4997;
pub const LATEST_FILE_FIX_VERSION: i32 = 4899;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaVersion {
    pub major: i32,
    pub subversion: u8,
}

impl SchemaVersion {
    pub const fn new(major: i32, subversion: u8) -> Self {
        Self { major, subversion }
    }
}

impl From<i32> for SchemaVersion {
    fn from(major: i32) -> Self {
        Self::new(major, 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaSource {
    Plain,
    Namespaced,
    Custom(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipelineEntry {
    pub version: SchemaVersion,
    pub source: SchemaSource,
    /// True for schemas registered through the file fixer builder.
    pub file_schema: bool,
    /// Canvas fixer class names, in registration order.
    pub data_fixes: &'static [&'static str],
    pub file_fixes: &'static [&'static str],
}

/// Returns every registration used when upgrading between two data versions,
/// including subversions of the target version and both declarations at 4997.
pub fn upgrade_pipeline(from: i32, to: i32) -> &'static [PipelineEntry] {
    if from >= to {
        return &[];
    }
    let start = PIPELINE.partition_point(|entry| entry.version.major <= from);
    let end = PIPELINE.partition_point(|entry| entry.version.major <= to);
    &PIPELINE[start..end]
}
