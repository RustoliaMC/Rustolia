use super::{PluginMeta, PluginProviderContext};
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

pub trait PluginLoader {
    fn classloader(&mut self, classpath: &mut PluginClasspathBuilder<'_>);
}

pub struct PluginClasspathBuilder<'a> {
    context: &'a dyn PluginProviderContext,
    libraries: Vec<Box<dyn ClassPathLibrary>>,
}

impl<'a> PluginClasspathBuilder<'a> {
    pub fn new(context: &'a dyn PluginProviderContext) -> Self {
        Self {
            context,
            libraries: Vec::new(),
        }
    }

    pub fn context(&self) -> &dyn PluginProviderContext {
        self.context
    }

    pub fn add_library(&mut self, library: impl ClassPathLibrary + 'static) -> &mut Self {
        self.libraries.push(Box::new(library));
        self
    }

    pub fn resolve(&self) -> Result<Vec<PathBuf>, LibraryLoadingException> {
        let mut paths = Vec::new();
        for library in &self.libraries {
            library.register(&mut paths)?;
        }
        Ok(paths)
    }
}

pub trait ClassPathLibrary {
    fn register(&self, store: &mut dyn LibraryStore) -> Result<(), LibraryLoadingException>;
}

pub trait LibraryStore {
    fn add_library(&mut self, path: PathBuf);
}

impl LibraryStore for Vec<PathBuf> {
    fn add_library(&mut self, path: PathBuf) {
        self.push(path);
    }
}

#[derive(Debug)]
pub struct LibraryLoadingException {
    message: String,
    cause: Option<Box<dyn Error + Send + Sync>>,
}

impl LibraryLoadingException {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cause: None,
        }
    }

    pub fn with_cause(
        message: impl Into<String>,
        cause: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            message: message.into(),
            cause: Some(Box::new(cause)),
        }
    }
}

impl fmt::Display for LibraryLoadingException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for LibraryLoadingException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as &dyn Error)
    }
}

pub struct JarLibrary(pub PathBuf);

impl ClassPathLibrary for JarLibrary {
    fn register(&self, store: &mut dyn LibraryStore) -> Result<(), LibraryLoadingException> {
        // Files.notExists is false when the filesystem cannot establish existence.
        if matches!(self.0.try_exists(), Ok(false)) {
            return Err(LibraryLoadingException::new(format!(
                "Could not find library at {}",
                self.0.display()
            )));
        }
        store.add_library(self.0.clone());
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MavenDependency {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub extension: String,
    pub classifier: Option<String>,
    pub scope: String,
    pub optional: bool,
    pub exclusions: Vec<(String, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteRepository {
    pub id: String,
    pub url: String,
}

/// The host resolves the dependency graph and returns artifacts in resolver order.
pub trait MavenRepositorySystem {
    fn resolve_dependencies(
        &self,
        dependencies: &[MavenDependency],
        repositories: &[RemoteRepository],
        local_repository: &Path,
        fail_on_checksum_error: bool,
    ) -> Result<Vec<PathBuf>, Box<dyn Error + Send + Sync>>;

    fn warn_direct_central(&self, repository: &RemoteRepository);
}

pub struct MavenLibraryResolver<R> {
    repository: R,
    repositories: Vec<RemoteRepository>,
    dependencies: Vec<MavenDependency>,
}

impl<R: MavenRepositorySystem> MavenLibraryResolver<R> {
    pub const MAVEN_CENTRAL_DEFAULT_MIRROR: &str =
        "https://maven-central.storage-download.googleapis.com/maven2";

    pub fn default_maven_central_mirror(java_property: Option<&str>) -> String {
        std::env::var("PAPER_DEFAULT_CENTRAL_REPOSITORY")
            .ok()
            .or_else(|| java_property.map(str::to_owned))
            .unwrap_or_else(|| Self::MAVEN_CENTRAL_DEFAULT_MIRROR.into())
    }

    pub fn new(repository: R) -> Self {
        Self {
            repository,
            repositories: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    pub fn add_dependency(&mut self, dependency: MavenDependency) {
        self.dependencies.push(dependency);
    }

    pub fn add_repository(&mut self, repository: RemoteRepository) {
        const CENTRAL: [&str; 4] = [
            "https://repo1.maven.org/maven2",
            "http://repo1.maven.org/maven2",
            "https://repo.maven.apache.org/maven2",
            "http://repo.maven.apache.org/maven2",
        ];
        if CENTRAL
            .iter()
            .any(|central| repository.url.starts_with(central))
        {
            self.repository.warn_direct_central(&repository);
        }
        self.repositories.push(repository);
    }
}

impl<R: MavenRepositorySystem> ClassPathLibrary for MavenLibraryResolver<R> {
    fn register(&self, store: &mut dyn LibraryStore) -> Result<(), LibraryLoadingException> {
        let artifacts = self
            .repository
            .resolve_dependencies(
                &self.dependencies,
                &self.repositories,
                Path::new("libraries"),
                true,
            )
            .map_err(|cause| LibraryLoadingException {
                message: "Error resolving libraries".into(),
                cause: Some(cause),
            })?;
        for path in artifacts {
            store.add_library(path);
        }
        Ok(())
    }
}

pub trait DependencyContext {
    fn is_transitive_dependency(&self, plugin: &PluginMeta, dependency: &PluginMeta) -> bool;
    fn has_dependency(&self, identifier: &str) -> bool;
}

pub trait ClassLoaderAccess<L> {
    fn can_access(&self, loader: &L) -> bool;
}

impl<L, F: Fn(&L) -> bool> ClassLoaderAccess<L> for F {
    fn can_access(&self, loader: &L) -> bool {
        self(loader)
    }
}

pub trait PluginClassLoaderGroup {
    type Loader;
    type Class;

    fn class_by_name(
        &self,
        name: &str,
        resolve: bool,
        requester: &Self::Loader,
    ) -> Option<Self::Class>;
    fn remove(&mut self, loader: &Self::Loader);
    fn add(&mut self, loader: Self::Loader);
    fn access(&self) -> &dyn ClassLoaderAccess<Self::Loader>;
}

/// Host-provided Paper class loader storage service.
pub trait PaperClassLoaderStorageAccess {
    type Storage: ?Sized;

    fn storage(&self) -> &Self::Storage;
}
