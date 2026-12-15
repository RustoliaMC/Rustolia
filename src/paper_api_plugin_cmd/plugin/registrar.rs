use super::super::{Component, Key};
use super::{PluginMeta, Registrar};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredDatapack {
    pub name: String,
    pub title: Component,
    pub description: Component,
    pub required: bool,
    pub compatibility: DatapackCompatibility,
    pub required_features: BTreeSet<Key>,
    pub source: DatapackSource,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatapackCompatibility {
    TooOld,
    TooNew,
    Compatible,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatapackSource {
    Default,
    BuiltIn,
    Feature,
    World,
    Server,
    Plugin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatapackPosition {
    Top,
    Bottom,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DatapackOptions {
    pub title: Option<Component>,
    pub auto_enable_on_server_start: bool,
    pub position: Option<(bool, DatapackPosition)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatapackLocation<'a> {
    Path(&'a Path),
    Uri(&'a str),
}

/// The host resolves datapack locations and validates their contents.
pub trait DatapackRegistrar: Registrar {
    fn discovered_packs(&self) -> &BTreeMap<String, DiscoveredDatapack>;
    fn remove_discovered_pack(&mut self, name: &str) -> bool;

    fn has_pack_discovered(&self, name: &str) -> bool {
        self.discovered_packs().contains_key(name)
    }

    fn discovered_pack(&self, name: &str) -> Option<&DiscoveredDatapack> {
        self.discovered_packs().get(name)
    }

    /// An omitted owner uses the current lifecycle handler's plugin.
    fn discover_pack(
        &mut self,
        owner: Option<&PluginMeta>,
        location: DatapackLocation<'_>,
        id: &str,
        options: DatapackOptions,
    ) -> std::io::Result<Option<DiscoveredDatapack>>;
}

/// Unflattened tags can contain other tags and can have optional entries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TagEntry {
    Value { key: Key, required: bool },
    Tag { key: Key, required: bool },
}

pub trait TagRegistrar<E>: Registrar {
    fn registry_key(&self) -> &Key;
    fn all_tags(&self) -> &BTreeMap<Key, Vec<E>>;
    fn add_to_tag(&mut self, tag: Key, entries: Vec<E>);
    fn set_tag(&mut self, tag: Key, entries: Vec<E>);

    fn has_tag(&self, tag: &Key) -> bool {
        self.all_tags().contains_key(tag)
    }

    fn tag(&self, tag: &Key) -> Option<&[E]> {
        self.all_tags().get(tag).map(Vec::as_slice)
    }
}

pub type PreFlattenTagRegistrar = dyn TagRegistrar<TagEntry>;
pub type PostFlattenTagRegistrar = dyn TagRegistrar<Key>;
