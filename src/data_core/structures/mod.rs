//! Canvas structure template conversion and data-fix orchestration.
mod palette;
mod text;
mod update;

pub use update::{SnbtDatafixer, StructureDataFix, StructureUpdater};

use crate::nbt::{self, Compound, Limits, Tag};
use flate2::read::MultiGzDecoder;
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use super::{CachedOutput, DataProvider, PackOutput, cache::walk_files, invalid, output::relative};

pub fn snbt_to_structure(input: &str) -> io::Result<Compound> {
    palette::unpack(text::parse(input)?)
}

/// Convert a template to Canvas SNBT, including its terminal line feed.
pub fn structure_to_snbt(input: Compound) -> io::Result<String> {
    text::format(palette::pack(input)?)
}

pub fn read_nbt(input: impl Read) -> io::Result<Compound> {
    let limits = Limits::uncompressed();
    let bytes = read_bounded(MultiGzDecoder::new(input), limits.max_bytes)?;
    nbt::read_file(&bytes, limits).map_err(|error| invalid(error.to_string()))
}

pub fn write_nbt(input: &Compound) -> io::Result<Vec<u8>> {
    nbt::encode_gzip_save(input)
}

fn read_bounded(input: impl Read, max: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(invalid("structure exceeds input limit"));
    }
    Ok(bytes)
}

pub(super) fn read_text(path: &Path) -> io::Result<String> {
    String::from_utf8(read_bounded(
        fs::File::open(path)?,
        Limits::uncompressed().max_bytes,
    )?)
    .map_err(|error| invalid(error.to_string()))
}

pub trait StructureFilter {
    fn apply(&self, name: &str, tag: Compound) -> io::Result<Compound>;
}

impl<F: Fn(&str, Compound) -> io::Result<Compound>> StructureFilter for F {
    fn apply(&self, name: &str, tag: Compound) -> io::Result<Compound> {
        self(name, tag)
    }
}

pub struct SnbtToNbt {
    inputs: Vec<PathBuf>,
    filters: Vec<Box<dyn StructureFilter>>,
}

impl SnbtToNbt {
    pub fn new(inputs: Vec<PathBuf>) -> Self {
        Self {
            inputs,
            filters: Vec::new(),
        }
    }
    pub fn add_filter(&mut self, filter: impl StructureFilter + 'static) -> &mut Self {
        self.filters.push(Box::new(filter));
        self
    }

    pub fn convert(&self, name: &str, input: &str) -> io::Result<Vec<u8>> {
        let mut template = snbt_to_structure(input)?;
        for filter in &self.filters {
            template = filter.apply(name, template)?;
        }
        write_nbt(&template)
    }
}

impl DataProvider for SnbtToNbt {
    fn name(&self) -> &str {
        "SNBT -> NBT"
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        convert_all(
            &self.inputs,
            ".snbt",
            ".nbt",
            output,
            cache,
            |name, path| self.convert(name, &read_text(path)?),
        )
    }
}

pub struct NbtToSnbt {
    inputs: Vec<PathBuf>,
    updater: StructureUpdater,
}

impl NbtToSnbt {
    pub fn new(inputs: Vec<PathBuf>) -> Self {
        Self {
            inputs,
            updater: StructureUpdater::default(),
        }
    }

    pub fn with_updater(mut self, updater: StructureUpdater) -> Self {
        self.updater = updater;
        self
    }

    pub fn convert(&self, input: impl Read) -> io::Result<String> {
        structure_to_snbt(self.updater.migrate(read_nbt(input)?)?)
    }
}

impl DataProvider for NbtToSnbt {
    fn name(&self) -> &str {
        "NBT -> SNBT"
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        convert_all(&self.inputs, ".nbt", ".snbt", output, cache, |_, path| {
            Ok(self.convert(fs::File::open(path)?)?.into_bytes())
        })
    }
}

fn convert_all(
    inputs: &[PathBuf],
    from: &str,
    to: &str,
    output: &PackOutput,
    cache: &mut dyn CachedOutput,
    convert: impl Fn(&str, &Path) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let mut targets = BTreeSet::new();
    for input in inputs {
        for path in walk_files(input)? {
            let path_name = relative(&path)?.to_owned();
            let Some(name) = path_name.strip_suffix(from) else {
                continue;
            };
            let source = input.join(path);
            if !fs::symlink_metadata(&source)?.is_file() {
                continue;
            }
            if !targets.insert(name.to_owned()) {
                return Err(invalid(format!("duplicate structure template {name}")));
            }
            let bytes = convert(name, &source).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", source.display()))
            })?;
            cache.write_if_needed(&output.file(format!("{name}{to}"))?, &bytes)?;
        }
    }
    Ok(())
}

fn as_compound(tag: &Tag) -> io::Result<&Compound> {
    if let Tag::Compound(value) = tag {
        Ok(value)
    } else {
        Err(invalid("expected compound tag"))
    }
}

fn as_list(tag: &Tag) -> io::Result<&[Tag]> {
    if let Tag::List(value) = tag {
        Ok(value)
    } else {
        Err(invalid("expected list tag"))
    }
}

fn list<'a>(tag: &'a Compound, key: &str) -> io::Result<&'a [Tag]> {
    tag.get(key)
        .map(as_list)
        .transpose()
        .map(Option::unwrap_or_default)
}

fn string(value: impl Into<nbt::NbtString>) -> Tag {
    Tag::String(value.into())
}

fn string_value(tag: &Tag) -> io::Result<String> {
    if let Tag::String(value) = tag {
        String::from_utf16(value.as_utf16()).map_err(|_| invalid("invalid UTF-16 NBT string"))
    } else {
        Err(invalid("expected string tag"))
    }
}

fn number(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(v) => f64::from(*v),
        Tag::Short(v) => f64::from(*v),
        Tag::Int(v) => f64::from(*v),
        Tag::Long(v) => *v as f64,
        Tag::Float(v) => f64::from(f32::from_bits(*v)),
        Tag::Double(v) => f64::from_bits(*v),
        _ => return None,
    })
}

fn data_version(tag: &Compound, fallback: i32) -> i32 {
    tag.get("DataVersion")
        .and_then(number)
        .map_or(fallback, |value| value as i32)
}

fn field<'a>(tag: &'a Compound, key: &str) -> io::Result<&'a Tag> {
    tag.get(key)
        .ok_or_else(|| invalid(format!("missing structure field {key}")))
}
