//! File relations and versioned NBT resources used by content fixes.

mod chunk;
pub use chunk::ChunkNbt;

use super::vfs::CopyOnWriteFileSystem;
use crate::nbt::{self, Compound, Limits, Tag};
use crate::storage::Compression;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    Level,
    Player,
    SavedData(&'static str),
    WorldGenSettings,
    Chunk,
    EntityChunk,
    PoiChunk,
}

/// The versioned tag converters called by file fixes. Chunk kinds use the
/// Canvas/Paper converter, with its context supplied in the `__context` tag.
pub trait DataFixer {
    fn update(&self, kind: DataType, tag: Tag, from: i32, to: i32) -> io::Result<Tag>;
}

pub(crate) fn update(
    fixer: &dyn DataFixer,
    kind: DataType,
    tag: Tag,
    from: i32,
    to: i32,
) -> io::Result<Tag> {
    if from < to {
        fixer.update(kind, tag, from, to)
    } else {
        Ok(tag)
    }
}

pub(crate) fn as_compound(tag: Tag) -> io::Result<Compound> {
    match tag {
        Tag::Compound(fields) => Ok(fields),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected NBT compound",
        )),
    }
}

pub(crate) fn field(tag: &Compound, key: &str) -> Compound {
    match tag.get(key) {
        Some(Tag::Compound(fields)) => fields.clone(),
        _ => Compound::new(),
    }
}

pub(crate) fn numeric(tag: Option<&Tag>) -> Option<f64> {
    match tag? {
        Tag::Byte(n) => Some(f64::from(*n)),
        Tag::Short(n) => Some(f64::from(*n)),
        Tag::Int(n) => Some(f64::from(*n)),
        Tag::Long(n) => Some(*n as f64),
        Tag::Float(n) => Some(f64::from(f32::from_bits(*n))),
        Tag::Double(n) => Some(f64::from_bits(*n)),
        _ => None,
    }
}

pub(crate) fn integer(tag: Option<&Tag>, default: i32) -> i32 {
    match tag {
        Some(Tag::Long(n)) => *n as i32,
        _ => numeric(tag).map_or(default, |n| n as i32),
    }
}

pub(crate) fn data_version(tag: &Compound) -> i32 {
    integer(tag.get("DataVersion"), -1)
}

#[derive(Clone, Debug)]
pub enum FileRelation {
    Origin,
    Region,
    Data,
    PlayerData,
    Dimensions,
    DimensionsData,
    GeneratedNamespaces,
    OldOverworld,
    OldNether,
    OldEnd,
    Relative(PathBuf),
    Resolve(Box<Self>, Box<Self>),
    Join(Vec<Self>),
}

impl FileRelation {
    pub fn for_data_file_in_dimension(dimension: &str, filename: &str) -> Self {
        Self::Relative(
            PathBuf::from("dimensions/minecraft")
                .join(dimension)
                .join("data")
                .join(filename),
        )
    }

    pub fn for_file(self, filename: impl Into<PathBuf>) -> Self {
        self.resolve(Self::Relative(filename.into()))
    }

    pub fn resolve(self, other: Self) -> Self {
        Self::Resolve(Box::new(self), Box::new(other))
    }

    pub fn join(relations: impl IntoIterator<Item = Self>) -> Self {
        Self::Join(relations.into_iter().collect())
    }

    pub fn get_paths(&self, fs: &CopyOnWriteFileSystem, base: &Path) -> Vec<PathBuf> {
        match self {
            Self::Origin | Self::OldOverworld => vec![base.into()],
            Self::Region => vec![base.join("region")],
            Self::Data => vec![base.join("data")],
            Self::PlayerData => vec![base.join("players/data")],
            Self::OldNether => vec![base.join("DIM-1")],
            Self::OldEnd => vec![base.join("DIM1")],
            Self::Relative(path) => vec![base.join(path)],
            Self::GeneratedNamespaces => Self::directories_in_path(fs, &base.join("generated")),
            Self::Dimensions => {
                let dimensions = base.join("dimensions");
                let mut found: Vec<_> = Self::directories_in_path(fs, &dimensions)
                    .iter()
                    .flat_map(|p| Self::directories_in_path(fs, p))
                    .collect();
                if found.is_empty() {
                    found.extend(
                        ["overworld", "the_nether", "the_end"]
                            .map(|d| dimensions.join("minecraft").join(d)),
                    );
                }
                found
            }
            Self::DimensionsData => Self::Dimensions
                .get_paths(fs, base)
                .into_iter()
                .map(|p| p.join("data"))
                .collect(),
            Self::Resolve(first, second) => first
                .get_paths(fs, base)
                .iter()
                .flat_map(|p| second.get_paths(fs, p))
                .collect(),
            Self::Join(relations) => {
                let mut seen = HashSet::new();
                relations
                    .iter()
                    .flat_map(|r| r.get_paths(fs, base))
                    .filter(|p| seen.insert(p.clone()))
                    .collect()
            }
        }
    }

    pub fn directories_in_path(fs: &CopyOnWriteFileSystem, path: &Path) -> Vec<PathBuf> {
        fs.read_dir(path)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| fs.is_dir(p))
            .collect()
    }
}

pub struct FileResourceType<T>(Box<dyn Fn(PathBuf, i32) -> T + Send + Sync>);

impl<T> FileResourceType<T> {
    pub fn new(factory: impl Fn(PathBuf, i32) -> T + Send + Sync + 'static) -> Self {
        Self(Box::new(factory))
    }

    pub fn create(&self, path: PathBuf, version: i32) -> T {
        self.0(path, version)
    }
}

pub struct FileAccess<T> {
    resource: FileResourceType<T>,
    relation: FileRelation,
    target_version: i32,
}

impl<T> FileAccess<T> {
    pub fn get(&self, fs: &CopyOnWriteFileSystem, base: &Path) -> Vec<T> {
        self.relation
            .get_paths(fs, base)
            .into_iter()
            .map(|p| self.resource.create(p, self.target_version))
            .collect()
    }

    pub fn get_only_file(&self, fs: &CopyOnWriteFileSystem, base: &Path) -> io::Result<T> {
        let mut resources = self.get(fs, base);
        if resources.len() == 1 {
            Ok(resources.pop().expect("one resource"))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("expected one resource, found {}", resources.len()),
            ))
        }
    }
}

pub struct FileAccessProvider {
    pub data_version: i32,
    frozen: bool,
}

impl FileAccessProvider {
    pub fn new(data_version: i32) -> Self {
        Self {
            data_version,
            frozen: false,
        }
    }

    pub fn get_file_access<T>(
        &self,
        resource: FileResourceType<T>,
        relation: FileRelation,
    ) -> io::Result<FileAccess<T>> {
        if self.frozen {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot request new file access",
            ));
        }
        Ok(FileAccess {
            resource,
            relation,
            target_version: self.data_version,
        })
    }

    pub fn freeze(&mut self) {
        self.frozen = true;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingSeverity {
    Important,
    Neutral,
    Minor,
}

#[derive(Debug)]
pub struct CompressedNbt {
    pub path: PathBuf,
    pub missing_severity: MissingSeverity,
}

impl CompressedNbt {
    pub fn new(path: PathBuf, missing_severity: MissingSeverity) -> Self {
        Self {
            path,
            missing_severity,
        }
    }

    pub fn read(&self, fs: &CopyOnWriteFileSystem) -> io::Result<Option<Compound>> {
        self.read_with_limits(
            fs,
            Limits {
                max_bytes: u64::MAX,
                max_tags: usize::MAX,
                ..Limits::default()
            },
        )
    }

    pub(crate) fn read_with_limits(
        &self,
        fs: &CopyOnWriteFileSystem,
        limits: Limits,
    ) -> io::Result<Option<Compound>> {
        use std::io::Read;
        let input = match fs.backing_file(&self.path).and_then(fs::File::open) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        flate2::read::MultiGzDecoder::new(input)
            .take(limits.max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        nbt::read_file(&bytes, limits)
            .map(Some)
            .map_err(io::Error::other)
    }

    pub fn write(&self, fs: &mut CopyOnWriteFileSystem, root: &Compound) -> io::Result<()> {
        let raw = nbt::write_file_with_fallback(root).map_err(io::Error::other)?;
        let bytes = Compression::Gzip.encode(&raw)?;
        if let Some(parent) = self.path.parent() {
            fs.create_dir_all(parent)?;
        }
        fs.write(&self.path, &bytes)
    }
}

pub struct LevelDat(pub CompressedNbt, pub i32);
pub struct PlayerData(pub CompressedNbt, pub i32);
pub struct SavedDataNbt(pub CompressedNbt, pub i32, pub &'static str);

impl LevelDat {
    pub fn read(
        &self,
        fs: &CopyOnWriteFileSystem,
        fixer: &dyn DataFixer,
    ) -> io::Result<Option<Compound>> {
        self.0
            .read(fs)?
            .map(|root| {
                let data = field(&root, "Data");
                let from = data_version(&data);
                as_compound(update(
                    fixer,
                    DataType::Level,
                    Tag::Compound(data),
                    from,
                    self.1,
                )?)
            })
            .transpose()
    }

    pub fn write(&self, fs: &mut CopyOnWriteFileSystem, mut data: Compound) -> io::Result<()> {
        data.insert("DataVersion", Tag::Int(self.1));
        self.0
            .write(fs, &[("Data", Tag::Compound(data))].into_iter().collect())
    }
}

impl PlayerData {
    pub fn read(
        &self,
        fs: &CopyOnWriteFileSystem,
        fixer: &dyn DataFixer,
    ) -> io::Result<Option<Compound>> {
        self.0
            .read(fs)?
            .map(|data| {
                let from = data_version(&data);
                as_compound(update(
                    fixer,
                    DataType::Player,
                    Tag::Compound(data),
                    from,
                    self.1,
                )?)
            })
            .transpose()
    }

    pub fn write(&self, fs: &mut CopyOnWriteFileSystem, mut data: Compound) -> io::Result<()> {
        data.insert("DataVersion", Tag::Int(self.1));
        self.0.write(fs, &data)
    }
}

impl SavedDataNbt {
    pub fn read(
        &self,
        fs: &CopyOnWriteFileSystem,
        fixer: &dyn DataFixer,
    ) -> io::Result<Option<Tag>> {
        self.0
            .read(fs)?
            .map(|root| {
                let from = data_version(&root);
                let mut fixed = as_compound(update(
                    fixer,
                    DataType::SavedData(self.2),
                    Tag::Compound(root),
                    from,
                    self.1,
                )?)?;
                Ok(fixed
                    .remove("data")
                    .unwrap_or_else(|| Tag::Compound(Compound::new())))
            })
            .transpose()
    }

    pub fn write(&self, fs: &mut CopyOnWriteFileSystem, data: Tag) -> io::Result<()> {
        self.0.write(
            fs,
            &[("data", data), ("DataVersion", Tag::Int(self.1))]
                .into_iter()
                .collect(),
        )
    }
}

pub struct FileResourceTypes;

impl FileResourceTypes {
    pub fn level_dat() -> FileResourceType<LevelDat> {
        FileResourceType::new(|p, v| LevelDat(CompressedNbt::new(p, MissingSeverity::Important), v))
    }

    pub fn player_data() -> FileResourceType<PlayerData> {
        FileResourceType::new(|p, v| PlayerData(CompressedNbt::new(p, MissingSeverity::Neutral), v))
    }

    pub fn saved_data(
        kind: &'static str,
        severity: MissingSeverity,
    ) -> FileResourceType<SavedDataNbt> {
        FileResourceType::new(move |p, v| SavedDataNbt(CompressedNbt::new(p, severity), v, kind))
    }

    pub fn chunk(kind: DataType) -> FileResourceType<ChunkNbt> {
        FileResourceType::new(move |path, target_version| ChunkNbt {
            path,
            kind,
            target_version,
        })
    }
}
