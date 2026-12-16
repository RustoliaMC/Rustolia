use sha1::{Digest, Sha1 as Sha1Hasher};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use super::{
    CachedOutput, invalid,
    output::{atomic_write, checked_path, relative},
};

pub type Sha1 = [u8; 20];

pub fn sha1(bytes: &[u8]) -> Sha1 {
    Sha1Hasher::digest(bytes).into()
}

fn hex(hash: Sha1) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_hash(value: &str) -> Option<Sha1> {
    if value.len() != 40 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut result = [0; 20];
    for (index, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(result)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub written: usize,
    pub removed: usize,
    pub skipped_providers: usize,
}

#[derive(Default)]
struct Manifest {
    version: Option<String>,
    files: BTreeMap<PathBuf, Sha1>,
}

impl Manifest {
    fn load(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let version = lines
            .next()?
            .strip_prefix("// ")?
            .split('\t')
            .next()?
            .to_owned();
        let mut files = BTreeMap::new();
        for line in lines {
            let (hash, path) = line.split_once(' ')?;
            let path = Path::new(path);
            relative(path).ok()?;
            if path.starts_with(".cache")
                || files.insert(path.to_owned(), parse_hash(hash)?).is_some()
            {
                return None;
            }
        }
        Some(Self {
            version: Some(version),
            files,
        })
    }
}

/// Canvas-compatible per-provider SHA-1 manifests under .cache.
pub struct HashCache {
    output_root: PathBuf,
    root: PathBuf,
    version: String,
    providers: BTreeMap<String, Manifest>,
    dirty: BTreeSet<String>,
    stats: CacheStats,
}

impl HashCache {
    pub fn new(
        output_root: &Path,
        version: impl Into<String>,
        providers: impl IntoIterator<Item = String>,
    ) -> io::Result<Self> {
        let root = prepare_root(output_root)?;
        let version = version.into();
        if version.is_empty() || version.contains(['\t', '\r', '\n']) {
            return Err(invalid("invalid cache version"));
        }
        let mut manifests = BTreeMap::new();
        for id in providers {
            if id.is_empty() || id.contains(['\t', '\r', '\n']) {
                return Err(invalid("invalid provider name"));
            }
            let path = checked_path(&root, &manifest_path(&id), true)?;
            let manifest = match fs::read_to_string(path) {
                Ok(data) => Manifest::load(&data).unwrap_or_default(),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                    ) =>
                {
                    Manifest::default()
                }
                Err(err) => return Err(err),
            };
            manifests.insert(id, manifest);
        }
        Ok(Self {
            output_root: output_root.into(),
            root,
            version,
            providers: manifests,
            dirty: BTreeSet::new(),
            stats: CacheStats::default(),
        })
    }

    pub fn should_run(&self, id: &str) -> bool {
        self.providers
            .get(id)
            .and_then(|manifest| manifest.version.as_deref())
            != Some(&self.version)
    }

    pub fn update(
        &mut self,
        id: &str,
        run: impl FnOnce(&mut dyn CachedOutput) -> io::Result<()>,
    ) -> io::Result<()> {
        let old = self
            .providers
            .get(id)
            .ok_or_else(|| invalid(format!("unregistered provider {id}")))?;
        let mut writer = OutputWriter::new(&self.output_root, &self.root, &old.files);
        run(&mut writer)?;
        let OutputWriter { files, written, .. } = writer;
        self.providers.insert(
            id.into(),
            Manifest {
                version: Some(self.version.clone()),
                files,
            },
        );
        self.dirty.insert(id.into());
        self.stats.written += written;
        Ok(())
    }

    pub(crate) fn skip(&mut self) {
        self.stats.skipped_providers += 1;
    }

    /// Persist updated manifests and remove stale files from the dedicated output tree.
    pub fn finish(mut self) -> io::Result<CacheStats> {
        let mut keep = BTreeSet::new();
        for (id, manifest) in self.providers {
            let file = manifest_path(&id);
            if self.dirty.contains(&id) {
                let mut text = format!("// {}\t{}\t{id}\n", self.version, cache_timestamp());
                for (path, hash) in &manifest.files {
                    use std::fmt::Write;
                    writeln!(text, "{} {}", hex(*hash), relative(path)?)
                        .expect("writing to String");
                }
                atomic_write(&checked_path(&self.root, &file, true)?, text.as_bytes())?;
            }
            keep.insert(file);
            keep.extend(manifest.files.into_keys());
        }
        for path in walk_files(&self.root)? {
            if !keep.contains(&path) {
                fs::remove_file(self.root.join(path))?;
                self.stats.removed += 1;
            }
        }
        Ok(self.stats)
    }
}

fn manifest_path(id: &str) -> PathBuf {
    Path::new(".cache").join(hex(sha1(id.as_bytes())))
}

fn cache_timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Convert epoch days to a Gregorian date using March-based 400-year eras.
    let days = seconds / 86_400 + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    let hour = seconds / 3_600 % 24;
    let minute = seconds / 60 % 60;
    let second = seconds % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

pub(crate) fn prepare_root(root: &Path) -> io::Result<PathBuf> {
    let root = if root.as_os_str().is_empty() {
        Path::new(".")
    } else {
        root
    };
    fs::create_dir_all(root)?;
    root.canonicalize()
}

pub(crate) fn walk_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(root.join(&directory))? {
            let entry = entry?;
            let relative = directory.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                pending.push(relative);
            } else {
                files.push(relative);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Write every requested output without creating cache manifests.
pub struct NoCache {
    output_root: PathBuf,
    root: PathBuf,
    pub written: usize,
}

impl NoCache {
    pub fn new(output_root: impl Into<PathBuf>) -> io::Result<Self> {
        let output_root = output_root.into();
        let root = prepare_root(&output_root)?;
        Ok(Self {
            output_root,
            root,
            written: 0,
        })
    }
}

impl CachedOutput for NoCache {
    fn write_if_needed(&mut self, path: &Path, bytes: &[u8]) -> io::Result<bool> {
        let destination = destination(&self.output_root, &self.root, path)?.1;
        atomic_write(&destination, bytes)?;
        self.written += 1;
        Ok(true)
    }
}

fn destination<'a>(
    output_root: &Path,
    root: &Path,
    path: &'a Path,
) -> io::Result<(&'a Path, PathBuf)> {
    let relative = path
        .strip_prefix(output_root)
        .map_err(|_| invalid("output path is outside pack root"))?;
    if relative.starts_with(".cache") {
        return Err(invalid("provider output overlaps hash cache"));
    }
    Ok((relative, checked_path(root, relative, true)?))
}

pub(crate) struct OutputWriter<'a> {
    output_root: &'a Path,
    root: &'a Path,
    old: &'a BTreeMap<PathBuf, Sha1>,
    files: BTreeMap<PathBuf, Sha1>,
    pub written: usize,
}

impl<'a> OutputWriter<'a> {
    pub fn new(output_root: &'a Path, root: &'a Path, old: &'a BTreeMap<PathBuf, Sha1>) -> Self {
        Self {
            output_root,
            root,
            old,
            files: BTreeMap::new(),
            written: 0,
        }
    }
}

impl CachedOutput for OutputWriter<'_> {
    fn write_if_needed(&mut self, path: &Path, bytes: &[u8]) -> io::Result<bool> {
        let (relative, destination) = destination(self.output_root, self.root, path)?;
        let hash = sha1(bytes);
        let previous = self.files.get(relative).or_else(|| self.old.get(relative));
        let write = previous != Some(&hash) || !destination.is_file();
        if write {
            atomic_write(&destination, bytes)?;
            self.written += 1;
        }
        self.files.insert(relative.into(), hash);
        Ok(write)
    }
}
