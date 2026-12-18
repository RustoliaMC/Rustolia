use super::{
    Key,
    text::{Component, Style, TextColor},
};
use std::collections::{BTreeMap, BTreeSet};
use std::{fmt, io, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    TooOld,
    TooNew,
    Compatible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatapackSource {
    Default,
    BuiltIn,
    Feature,
    World,
    Server,
    Plugin,
}

impl DatapackSource {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::BuiltIn => "built_in",
            Self::Feature => "feature",
            Self::World => "world",
            Self::Server => "server",
            Self::Plugin => "plugin",
        }
    }
    pub fn decorate(self, title: Component) -> Component {
        let source = match self {
            Self::Default => return title,
            Self::Plugin => Component::text("plugin"),
            Self::BuiltIn => Component::translatable("pack.source.builtin", Vec::new()),
            _ => Component::translatable(format!("pack.source.{}", self.name()), Vec::new()),
        };
        let mut description = Component::translatable("pack.nameAndSource", vec![title, source]);
        description.style.color = Some(TextColor::Gray);
        description
    }
}

impl fmt::Display for DatapackSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDatapack {
    pub name: String,
    pub title: Component,
    pub description: Component,
    pub required: bool,
    pub compatibility: Compatibility,
    pub required_features: BTreeSet<Key>,
    pub source: DatapackSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedInRegionThreading;

/// The available pack and its enabled state at lookup time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Datapack<'a> {
    pub discovered: &'a DiscoveredDatapack,
    enabled: bool,
}
impl Datapack<'_> {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn set_enabled(&self, _enabled: bool) -> Result<(), UnsupportedInRegionThreading> {
        Err(UnsupportedInRegionThreading)
    }
    pub fn compute_display_name(&self) -> Component {
        let pack = self.discovered;
        let name = &pack.name;
        let insertion = if name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'+'))
        {
            name.clone()
        } else {
            let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{escaped}\"")
        };
        let hover = Component::default()
            .append(pack.title.clone())
            .append(Component::text("\n"))
            .append(pack.description.clone());
        let mut link = Component::translatable(
            "chat.square_brackets",
            vec![pack.source.decorate(Component::text(name))],
        );
        link.style = Style {
            color: Some(if self.enabled {
                TextColor::Green
            } else {
                TextColor::Red
            }),
            insertion: Some(insertion),
            hover_text: Some(Box::new(hover)),
            ..Style::default()
        };
        link
    }
}

#[derive(Debug, Default)]
pub struct DatapackManager {
    available: BTreeMap<String, DiscoveredDatapack>,
    selected: Vec<String>,
}

pub trait DatapackRepository {
    type Error;
    fn reload(&mut self) -> Result<(Vec<DiscoveredDatapack>, Vec<String>), Self::Error>;
}

impl DatapackManager {
    pub fn new(
        packs: impl IntoIterator<Item = DiscoveredDatapack>,
        selected: impl IntoIterator<Item = String>,
    ) -> Self {
        let available: BTreeMap<_, _> = packs
            .into_iter()
            .map(|pack| (pack.name.clone(), pack))
            .collect();
        let mut seen = BTreeSet::new();
        let selected = selected
            .into_iter()
            .filter(|name| available.contains_key(name) && seen.insert(name.clone()))
            .collect();
        Self {
            available,
            selected,
        }
    }
    pub fn refresh_packs<R: DatapackRepository>(
        &mut self,
        repository: &mut R,
    ) -> Result<(), R::Error> {
        let (packs, selected) = repository.reload()?;
        *self = Self::new(packs, selected);
        Ok(())
    }
    pub fn get_pack(&self, name: &str) -> Option<Datapack<'_>> {
        self.available.get(name).map(|discovered| Datapack {
            discovered,
            enabled: self.selected.iter().any(|id| id == name),
        })
    }
    pub fn packs(&self) -> impl Iterator<Item = Datapack<'_>> {
        self.available.keys().filter_map(|name| self.get_pack(name))
    }
    pub fn enabled_packs(&self) -> impl Iterator<Item = Datapack<'_>> {
        self.selected.iter().filter_map(|name| self.get_pack(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configurer {
    pub title: Component,
    pub auto_enable_on_server_start: bool,
    pub fixed_position: bool,
    pub position: Position,
}

impl Configurer {
    pub fn title(&mut self, title: impl Into<Component>) -> &mut Self {
        self.title = title.into();
        self
    }
    pub fn auto_enable_on_server_start(&mut self, enabled: bool) -> &mut Self {
        self.auto_enable_on_server_start = enabled;
        self
    }
    pub fn position(&mut self, fixed: bool, position: Position) -> &mut Self {
        self.fixed_position = fixed;
        self.position = position;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackLocation<'a> {
    Path(&'a Path),
    Uri(&'a str),
}

pub trait PackDiscovery {
    type Candidate;
    /// The host validates the path and resolves a resource supplier.
    fn detect(&mut self, location: PackLocation<'_>) -> io::Result<Option<Self::Candidate>>;
    fn read_metadata(
        &mut self,
        candidate: Self::Candidate,
        name: &str,
        config: &Configurer,
    ) -> io::Result<Option<DiscoveredDatapack>>;
}

#[derive(Debug, Default)]
pub struct DatapackRegistrar {
    owner: Option<String>,
    discovered: BTreeMap<String, DiscoveredDatapack>,
}

#[derive(Debug)]
pub enum DiscoveryError {
    OutsideLifecycle,
    Io(io::Error),
}

impl From<io::Error> for DiscoveryError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl DatapackRegistrar {
    pub fn set_owner(&mut self, owner: Option<String>) {
        self.owner = owner;
    }
    pub fn has_pack_discovered(&self, name: &str) -> bool {
        self.discovered.contains_key(name)
    }
    pub fn get_discovered_pack(&self, name: &str) -> Option<&DiscoveredDatapack> {
        self.discovered.get(name)
    }
    pub fn remove_discovered_pack(&mut self, name: &str) -> bool {
        self.discovered.remove(name).is_some()
    }
    pub fn discovered_packs(&self) -> &BTreeMap<String, DiscoveredDatapack> {
        &self.discovered
    }

    pub fn discover_pack(
        &mut self,
        host: &mut impl PackDiscovery,
        location: PackLocation<'_>,
        id: &str,
    ) -> Result<Option<&DiscoveredDatapack>, DiscoveryError> {
        self.discover_configured(host, location, id, |_| {})
    }
    pub fn discover_configured(
        &mut self,
        host: &mut impl PackDiscovery,
        location: PackLocation<'_>,
        id: &str,
        configure: impl FnOnce(&mut Configurer),
    ) -> Result<Option<&DiscoveredDatapack>, DiscoveryError> {
        let owner = self.owner.clone().ok_or(DiscoveryError::OutsideLifecycle)?;
        self.discover_for(host, &owner, location, id, configure)
    }
    pub fn discover_for(
        &mut self,
        host: &mut impl PackDiscovery,
        plugin: &str,
        location: PackLocation<'_>,
        id: &str,
        configure: impl FnOnce(&mut Configurer),
    ) -> Result<Option<&DiscoveredDatapack>, DiscoveryError> {
        if self.owner.is_none() {
            return Err(DiscoveryError::OutsideLifecycle);
        }
        let Some(candidate) = host.detect(location)? else {
            return Ok(None);
        };
        let name = format!("{plugin}/{id}");
        let mut config = Configurer {
            title: Component::text(&name),
            auto_enable_on_server_start: false,
            fixed_position: false,
            position: Position::Top,
        };
        configure(&mut config);
        let Some(mut pack) = host.read_metadata(candidate, &name, &config)? else {
            return Ok(None);
        };
        pack.name.clone_from(&name);
        pack.title = config.title;
        pack.required = config.auto_enable_on_server_start;
        pack.source = DatapackSource::Plugin;
        Ok(Some(
            self.discovered.entry(name).insert_entry(pack).into_mut(),
        ))
    }
}
