//! Startup discovery and archive descriptor selection.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::metadata::{MetadataError, PAPER_DESCRIPTOR, PluginMeta, SPIGOT_DESCRIPTOR};

#[derive(Clone, Debug)]
pub struct PluginSource {
    pub path: PathBuf,
    pub meta: PluginMeta,
}

/// The archive adapter opens the same trusted JAR that the classloader will use.
pub trait DescriptorArchive {
    fn read_descriptor(&mut self, jar: &Path, entry: &str) -> io::Result<Option<String>>;

    fn is_server_archive(&mut self, _jar: &Path) -> io::Result<bool> {
        Ok(false)
    }
}

#[derive(Debug)]
pub enum SourceError {
    Io(io::Error),
    InvalidJar(PathBuf),
    ServerJar(PathBuf),
    InvalidMetadata(MetadataError),
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::InvalidJar(path) => write!(f, "{} is not a plugin JAR file", path.display()),
            Self::ServerJar(path) => write!(f, "{} is a server JAR", path.display()),
            Self::InvalidMetadata(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SourceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::InvalidMetadata(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for SourceError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<MetadataError> for SourceError {
    fn from(error: MetadataError) -> Self {
        Self::InvalidMetadata(error)
    }
}

#[derive(Clone, Debug)]
pub struct PluginInitializer {
    pub directory: PathBuf,
    pub update_directory: Option<PathBuf>,
    pub extra_files: Vec<PathBuf>,
    pub extra_directories: Vec<PathBuf>,
    pub prefer_spark_plugin: bool,
}

impl PluginInitializer {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        Self {
            update_directory: Some(directory.join("update")),
            directory,
            extra_files: Vec::new(),
            extra_directories: Vec::new(),
            prefer_spark_plugin: false,
        }
    }

    pub fn discover(&self, archives: &mut impl DescriptorArchive) -> Discovery {
        let mut discovery = Discovery::default();
        if let Err(error) = fs::create_dir_all(&self.directory) {
            discovery
                .errors
                .push((self.directory.clone(), error.into()));
        } else {
            self.discover_directory(&self.directory, archives, &mut discovery);
        }
        for file in &self.extra_files {
            self.discover_file(file, archives, &mut discovery);
        }
        for directory in &self.extra_directories {
            if directory.is_dir() {
                self.discover_directory(directory, archives, &mut discovery);
            }
        }
        discovery
    }

    fn discover_directory(
        &self,
        directory: &Path,
        archives: &mut impl DescriptorArchive,
        discovery: &mut Discovery,
    ) {
        match jar_files(directory) {
            Ok((files, errors)) => {
                discovery.errors.extend(
                    errors
                        .into_iter()
                        .map(|error| (directory.to_owned(), error.into())),
                );
                for file in files {
                    self.discover_file(&file, archives, discovery);
                }
            }
            Err(error) => discovery.errors.push((directory.to_owned(), error.into())),
        }
    }

    fn discover_file(
        &self,
        file: &Path,
        archives: &mut impl DescriptorArchive,
        discovery: &mut Discovery,
    ) {
        match self.load_file(file, archives) {
            Ok(source)
                if self.prefer_spark_plugin
                    || source.meta.name() != "spark"
                    || source.meta.main() != "me.lucko.spark.bukkit.BukkitSparkPlugin" =>
            {
                discovery.providers.push(source)
            }
            Ok(_) => {}
            Err(error) => discovery.errors.push((file.to_owned(), error)),
        }
    }

    pub fn load_file(
        &self,
        file: &Path,
        archives: &mut impl DescriptorArchive,
    ) -> Result<PluginSource, SourceError> {
        let mut source = inspect(file, archives)?;
        if let Some(directory) = self.update_directory.as_ref().filter(|path| path.is_dir())
            && directory.canonicalize()? != self.directory.canonicalize()?
        {
            let (updates, _) = jar_files(directory)?;
            for update in updates {
                if let Ok(replacement) = inspect(&update, archives)
                    && replacement.meta.name() == source.meta.name()
                {
                    source = PluginSource {
                        path: install_update(file, &update)?,
                        meta: replacement.meta,
                    };
                    break;
                }
            }
        }
        Ok(source)
    }
}

#[derive(Debug, Default)]
pub struct Discovery {
    pub providers: Vec<PluginSource>,
    pub errors: Vec<(PathBuf, SourceError)>,
}

pub fn inspect(
    file: &Path,
    archives: &mut impl DescriptorArchive,
) -> Result<PluginSource, SourceError> {
    if !jar_file(file) {
        return Err(SourceError::InvalidJar(file.to_owned()));
    }
    let paper = archives.read_descriptor(file, PAPER_DESCRIPTOR)?;
    let spigot = if paper.is_none() {
        archives.read_descriptor(file, SPIGOT_DESCRIPTOR)?
    } else {
        None
    };
    if paper.is_none() && spigot.is_none() && archives.is_server_archive(file)? {
        return Err(SourceError::ServerJar(file.to_owned()));
    }
    let meta = PluginMeta::from_descriptors(paper.as_deref(), spigot.as_deref())?;
    Ok(PluginSource {
        path: file.to_owned(),
        meta,
    })
}

fn jar_file(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|ext| ext == "jar")
}

fn jar_files(directory: &Path) -> io::Result<(Vec<PathBuf>, Vec<io::Error>)> {
    let mut paths = Vec::new();
    let mut errors = Vec::new();
    for entry in fs::read_dir(directory)? {
        match entry {
            Ok(entry)
                if !entry.file_name().to_string_lossy().starts_with('.')
                    && jar_file(&entry.path()) =>
            {
                paths.push(entry.path())
            }
            Ok(_) => {}
            Err(error) => errors.push(error),
        }
    }
    paths.sort();
    Ok((paths, errors))
}

/// Stage the replacement beside the old archive and publish it before removing
/// the update file. If publishing fails, the original archive is still present.
fn install_update(current: &Path, update: &Path) -> io::Result<PathBuf> {
    let parent = current
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = update.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let target = parent.join(name);
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut fs::File::open(update)?, staged.as_file_mut())?;
    staged.as_file().sync_all()?;
    if current == target {
        staged.persist(&target)?;
    } else {
        staged.persist_noclobber(&target)?;
        if let Err(error) = fs::remove_file(current) {
            let _ = fs::remove_file(&target);
            return Err(error);
        }
    }
    fs::remove_file(update)?;
    Ok(target)
}
