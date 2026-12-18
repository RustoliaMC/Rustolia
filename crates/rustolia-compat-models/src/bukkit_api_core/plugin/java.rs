//! Host boundary for Java plugin artifacts and their classloaders.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use super::{
    InvalidDescriptionException, InvalidPluginException, Plugin, PluginBase, PluginDescriptionFile,
    PluginError, PluginId, PluginLoader,
};

pub trait JavaPluginHooks: Send + Sync {
    fn on_load(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn on_enable(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn on_disable(&mut self) -> Result<(), String> {
        Ok(())
    }
}

impl JavaPluginHooks for () {}

pub struct JavaPlugin {
    base: PluginBase,
    pub artifact: PathBuf,
    resources: BTreeMap<String, Vec<u8>>,
    hooks: Box<dyn JavaPluginHooks>,
}

impl JavaPlugin {
    pub fn new(base: PluginBase, artifact: PathBuf, hooks: Box<dyn JavaPluginHooks>) -> Self {
        Self {
            base,
            artifact,
            hooks,
            resources: BTreeMap::new(),
        }
    }

    pub fn insert_resource(&mut self, name: String, data: Vec<u8>) {
        self.resources.insert(name.replace('\\', "/"), data);
    }

    pub fn save_resource(&self, name: &str, replace: bool) -> std::io::Result<bool> {
        use std::io::{Error, ErrorKind, Write};
        let name = name.replace('\\', "/");
        let path = Path::new(&name);
        if name.is_empty()
            || path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(Error::new(ErrorKind::InvalidInput, "invalid resource path"));
        }
        let bytes = self
            .resource(&name)
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "missing resource"))?;
        let output = self.data_folder().join(path);
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true);
        if replace {
            options.create(true).truncate(true);
        } else {
            options.create_new(true);
        }
        match options.open(output) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                Ok(true)
            }
            Err(error) if !replace && error.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        }
    }
}

impl Plugin for JavaPlugin {
    fn id(&self) -> &PluginId {
        self.base.id()
    }
    fn description(&self) -> &PluginDescriptionFile {
        self.base.description()
    }
    fn data_folder(&self) -> &Path {
        self.base.data_folder()
    }
    fn is_enabled(&self) -> bool {
        self.base.is_enabled()
    }
    fn set_enabled(&mut self, enabled: bool) {
        self.base.set_enabled(enabled);
    }
    fn on_load(&mut self) -> Result<(), String> {
        self.hooks.on_load()
    }
    fn on_enable(&mut self) -> Result<(), String> {
        self.hooks.on_enable()
    }
    fn on_disable(&mut self) -> Result<(), String> {
        self.hooks.on_disable()
    }
    fn resource(&self, name: &str) -> Option<&[u8]> {
        self.resources
            .get(&name.replace('\\', "/"))
            .map(Vec::as_slice)
    }
}

pub trait PluginClassLoader: Send + Sync {
    type Class;
    fn find_class(
        &self,
        binary_name: &str,
        check_group: bool,
        check_libraries: bool,
    ) -> Option<Self::Class>;
    fn resource(&self, name: &str) -> Option<Vec<u8>>;
    fn close(&mut self) -> std::io::Result<()>;
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LibraryCoordinate {
    pub group: String,
    pub artifact: String,
    pub version: String,
}

impl LibraryCoordinate {
    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split(':');
        let (group, artifact, version) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || [group, artifact, version].contains(&"") {
            return None;
        }
        Some(Self {
            group: group.into(),
            artifact: artifact.into(),
            version: version.into(),
        })
    }
}

pub trait LibraryLoader {
    fn resolve(
        &self,
        coordinate: &LibraryCoordinate,
    ) -> Result<Vec<PathBuf>, InvalidPluginException>;

    fn resolve_libraries(
        &self,
        description: &PluginDescriptionFile,
    ) -> Result<Vec<PathBuf>, InvalidPluginException> {
        let mut seen = BTreeSet::new();
        let mut result = Vec::new();
        for value in &description.libraries {
            let coordinate = LibraryCoordinate::parse(value).ok_or_else(|| {
                InvalidPluginException(format!("invalid library coordinate {value:?}"))
            })?;
            for path in self.resolve(&coordinate)? {
                if seen.insert(path.clone()) {
                    result.push(path);
                }
            }
        }
        Ok(result)
    }
}

pub trait JavaPluginHost: Send + Sync {
    fn descriptor(&self, file: &Path) -> Result<String, InvalidDescriptionException>;
    fn instantiate(
        &self,
        file: &Path,
        description: PluginDescriptionFile,
    ) -> Result<JavaPlugin, InvalidPluginException>;
}

pub struct JavaPluginLoader {
    host: Arc<dyn JavaPluginHost>,
}

impl JavaPluginLoader {
    pub fn new(host: Arc<dyn JavaPluginHost>) -> Self {
        Self { host }
    }
}

impl PluginLoader for JavaPluginLoader {
    fn can_load(&self, file: &Path) -> bool {
        file.extension().is_some_and(|extension| extension == "jar")
    }
    fn description(
        &self,
        file: &Path,
    ) -> Result<PluginDescriptionFile, InvalidDescriptionException> {
        PluginDescriptionFile::from_yaml(&self.host.descriptor(file)?)
    }

    fn load(&self, file: &Path) -> Result<Box<dyn Plugin>, PluginError> {
        if !self.can_load(file) {
            return Err(PluginError::Invalid(InvalidPluginException(format!(
                "unsupported Java plugin artifact {}",
                file.display()
            ))));
        }
        let description = self
            .description(file)
            .map_err(PluginError::InvalidDescription)?;
        let plugin = self
            .host
            .instantiate(file, description)
            .map_err(PluginError::Invalid)?;
        Ok(Box::new(plugin))
    }
}
