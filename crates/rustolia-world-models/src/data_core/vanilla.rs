//! Encoded provider data exported by the pinned Canvas 0cb80d2c (26.3) generator.
use flate2::read::GzDecoder;
use std::{collections::BTreeMap, io, sync::LazyLock};

use super::{CachedOutput, PackOutput};

type Files = BTreeMap<String, String>;
type Providers = BTreeMap<String, Files>;

fn read(data: &[u8]) -> Providers {
    serde_json::from_reader(GzDecoder::new(data)).expect("valid bundled Canvas provider data")
}

pub(crate) static TAGS: LazyLock<Providers> =
    LazyLock::new(|| read(include_bytes!("data/tags.json.gz")));
pub(crate) static REPORTS: LazyLock<Providers> =
    LazyLock::new(|| read(include_bytes!("data/reports.json.gz")));
pub(crate) static REGISTRIES: LazyLock<Providers> =
    LazyLock::new(|| read(include_bytes!("data/registries.json.gz")));

pub(crate) fn write_files(
    files: &Files,
    output: &PackOutput,
    cache: &mut dyn CachedOutput,
    include: impl Fn(&str) -> bool,
) -> io::Result<()> {
    for (path, contents) in files.iter().filter(|(path, _)| include(path)) {
        cache.write_if_needed(&output.file(path)?, contents.as_bytes())?;
    }
    Ok(())
}
