use super::Key;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Default,
    BuiltIn,
    Feature,
    World,
    Server,
    Plugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    TooOld,
    Compatible,
    TooNew,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub id: String,
    pub title: String,
    pub description: String,
    pub position: Position,
    pub fixed: bool,
    pub required: bool,
    pub compatibility: Compatibility,
    pub features: Vec<Key>,
    pub source: Source,
}

#[derive(Clone, Copy)]
pub struct Datapack<'a> {
    pub pack: &'a Pack,
    pub enabled: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    RegionThreading,
    UnknownPack(String),
    DuplicatePack(String),
    InvalidName,
    OutsideLifecycle,
    Host(E),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runtime {
    Paper,
    Canvas,
}

pub trait DatapackHost {
    type Error;
    fn discover(&mut self) -> Result<Vec<Pack>, Self::Error>;
    fn reload_plugin_resources(&mut self, enabled: &[String]) -> Result<(), Self::Error>;
}

pub struct PaperDatapackManager {
    runtime: Runtime,
    available: BTreeMap<String, Pack>,
    enabled: Vec<String>,
}

fn insert_pack(available: &BTreeMap<String, Pack>, enabled: &mut Vec<String>, pack: &Pack) {
    let fixed = |id: &String| {
        available
            .get(id)
            .is_some_and(|p| p.fixed && p.position == pack.position)
    };
    let index = match pack.position {
        Position::Bottom => enabled.iter().take_while(|id| fixed(id)).count(),
        Position::Top => enabled.len() - enabled.iter().rev().take_while(|id| fixed(id)).count(),
    };
    enabled.insert(index, pack.id.clone());
}

impl PaperDatapackManager {
    pub fn new(runtime: Runtime) -> Self {
        Self {
            runtime,
            available: BTreeMap::new(),
            enabled: Vec::new(),
        }
    }

    fn replace_packs<E>(
        &mut self,
        packs: Vec<Pack>,
        selected: &[String],
        pending_reload: bool,
    ) -> Result<(), Error<E>> {
        let mut available = BTreeMap::new();
        for pack in packs {
            let id = pack.id.clone();
            if id.is_empty() || id.chars().any(char::is_control) {
                return Err(Error::InvalidName);
            }
            if available.insert(id.clone(), pack).is_some() {
                return Err(Error::DuplicatePack(id));
            }
        }
        let mut enabled = Vec::new();
        for id in selected {
            if available.contains_key(id) && !enabled.contains(id) {
                enabled.push(id.clone());
            }
        }
        for pack in available
            .values()
            .filter(|pack| pending_reload && pack.required)
        {
            if !enabled.contains(&pack.id) {
                insert_pack(&available, &mut enabled, pack);
            }
        }
        self.available = available;
        self.enabled = enabled;
        Ok(())
    }

    pub fn initialize(
        &mut self,
        packs: Vec<Pack>,
        selected: &[String],
    ) -> Result<(), Error<std::convert::Infallible>> {
        self.replace_packs(packs, selected, false)
    }

    pub fn initialize_pending_reload(
        &mut self,
        packs: Vec<Pack>,
        selected: &[String],
    ) -> Result<(), Error<std::convert::Infallible>> {
        self.replace_packs(packs, selected, true)
    }

    pub fn refresh<H: DatapackHost>(&mut self, host: &mut H) -> Result<(), Error<H::Error>> {
        let packs = host.discover().map_err(Error::Host)?;
        let selected = self.enabled.clone();
        self.replace_packs(packs, &selected, false)
    }

    pub fn get_pack(&self, id: &str) -> Option<Datapack<'_>> {
        let pack = self.available.get(id)?;
        Some(Datapack {
            pack,
            enabled: self.enabled.contains(&pack.id),
        })
    }

    pub fn packs(&self) -> impl Iterator<Item = Datapack<'_>> {
        self.available.values().map(|pack| Datapack {
            pack,
            enabled: self.enabled.contains(&pack.id),
        })
    }

    pub fn enabled(&self) -> &[String] {
        &self.enabled
    }

    pub fn enabled_packs(&self) -> impl Iterator<Item = Datapack<'_>> {
        self.enabled.iter().filter_map(|id| self.get_pack(id))
    }

    pub fn set_enabled<H: DatapackHost>(
        &mut self,
        host: &mut H,
        id: &str,
        enable: bool,
    ) -> Result<bool, Error<H::Error>> {
        if self.runtime == Runtime::Canvas {
            return Err(Error::RegionThreading);
        }
        let pack = self
            .available
            .get(id)
            .ok_or_else(|| Error::UnknownPack(id.to_owned()))?;
        let current = self.enabled.iter().position(|name| name == id);
        if enable == current.is_some() {
            return Ok(false);
        }
        let mut next = self.enabled.clone();
        if let Some(index) = current {
            next.remove(index);
        } else {
            insert_pack(&self.available, &mut next, pack);
        }
        host.reload_plugin_resources(&next).map_err(Error::Host)?;
        self.enabled = next;
        Ok(true)
    }
}

pub fn valid_pack_segment(segment: &str) -> bool {
    if segment.is_empty()
        || segment.ends_with('.')
        || !segment.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'.' | b'_')
        })
    {
        return false;
    }
    let stem = segment.split('.').next().unwrap_or_default();
    !matches!(stem, "com" | "clock$" | "con" | "prn" | "aux" | "nul")
        && !matches!(
            stem.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        )
}

#[derive(Default)]
pub struct PaperDatapackRegistrar {
    owner: Option<String>,
    packs: BTreeMap<String, Pack>,
}

pub trait PackDetector {
    type Error;
    /// Resolves the path, checks symlink policy and supplies valid server pack metadata.
    fn detect(&mut self, path: &Path, template: Pack) -> Result<Option<Pack>, Self::Error>;
}

impl PaperDatapackRegistrar {
    pub fn set_owner(&mut self, owner: Option<String>) {
        self.owner = owner;
    }
    pub fn packs(&self) -> &BTreeMap<String, Pack> {
        &self.packs
    }
    pub fn remove(&mut self, id: &str) -> Option<Pack> {
        self.packs.remove(id)
    }

    pub fn discover<H: PackDetector>(
        &mut self,
        host: &mut H,
        path: &Path,
        id: &str,
        configure: impl FnOnce(&mut Pack),
    ) -> Result<Option<&Pack>, Error<H::Error>> {
        let owner = self.owner.as_ref().ok_or(Error::OutsideLifecycle)?;
        if id.is_empty() || !id.split('/').all(valid_pack_segment) {
            return Err(Error::InvalidName);
        }
        let id = format!("{owner}/{id}");
        let mut template = Pack {
            id: id.clone(),
            title: id.clone(),
            description: String::new(),
            position: Position::Top,
            required: false,
            fixed: false,
            compatibility: Compatibility::Compatible,
            features: Vec::new(),
            source: Source::Plugin,
        };
        configure(&mut template);
        template.id.clone_from(&id);
        template.source = Source::Plugin;
        if let Some(mut pack) = host.detect(path, template).map_err(Error::Host)? {
            pack.id.clone_from(&id);
            pack.source = Source::Plugin;
            self.packs.insert(id.clone(), pack);
            return Ok(self.packs.get(&id));
        }
        Ok(None)
    }
}

pub struct DynamicBuiltinPack {
    name: String,
    pub description: String,
}

impl DynamicBuiltinPack {
    pub fn bukkit() -> Self {
        Self {
            name: "bukkit".into(),
            description: "Persistent resources provided by plugins".into(),
        }
    }

    pub fn new(name: String, description: String) -> Option<Self> {
        valid_pack_segment(&name).then_some(Self { name, description })
    }

    pub fn root(&self, datapack_directory: &Path) -> PathBuf {
        datapack_directory.join(&self.name)
    }

    pub fn create_if_needed(
        &self,
        datapack_directory: &Path,
        metadata: impl FnOnce(&str) -> std::io::Result<Vec<u8>>,
    ) -> std::io::Result<()> {
        let root = self.root(datapack_directory);
        let file = root.join("pack.mcmeta");
        if file.is_file() {
            return Ok(());
        }
        let bytes = metadata(&self.description)?;
        std::fs::create_dir(root)?;
        super::util_support::atomic_write(&file, |out| std::io::Write::write_all(out, &bytes))
    }

    pub fn refresh_metadata(
        &self,
        datapack_directory: &Path,
        compatible: impl FnOnce(&[u8]) -> bool,
        metadata: impl FnOnce(&str) -> std::io::Result<Vec<u8>>,
    ) -> std::io::Result<()> {
        let file = self.root(datapack_directory).join("pack.mcmeta");
        if !file.is_file() || compatible(&std::fs::read(&file)?) {
            return Ok(());
        }
        let bytes = metadata(&self.description)?;
        super::util_support::atomic_write(&file, |out| std::io::Write::write_all(out, &bytes))
    }
}
