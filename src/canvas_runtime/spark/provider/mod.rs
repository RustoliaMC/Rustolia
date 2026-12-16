//! Spark source, ping, configuration, and world providers.

#[cfg(test)]
mod provider_tests;
mod server_config;
mod world_info;

pub use server_config::*;
pub use world_info::*;

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassLoader<'a> {
    BukkitPlugin { plugin_name: &'a str },
    PaperPlugin { plugin_name: &'a str },
    Other,
}

pub struct FoliaClassSourceLookup;

pub trait ClassSourceHost {
    type Class;
    type Loader;
    type Error: From<MissingLoaderPlugin>;

    fn find_class(&self, name: &str) -> Result<Option<Self::Class>, Self::Error>;
    fn class_loader(&self, class: &Self::Class) -> Option<Self::Loader>;
    fn parent_loader(&self, loader: &Self::Loader) -> Option<Self::Loader>;
    /// Outer None means the loader is not Bukkit's PluginClassLoader.
    fn bukkit_plugin(&self, loader: &Self::Loader) -> Result<Option<Option<&str>>, Self::Error>;
    /// Outer None means the loader is not Paper's PaperPluginClassLoader.
    fn paper_plugin(&self, loader: &Self::Loader) -> Result<Option<Option<&str>>, Self::Error>;
    /// The host resolves file/JAR code-source URLs to local paths.
    fn code_source(&self, class: &Self::Class) -> Result<Option<&Path>, Self::Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingLoaderPlugin {
    Bukkit,
    Paper,
}

impl FoliaClassSourceLookup {
    pub fn identify<'a>(&self, loader: ClassLoader<'a>) -> Option<&'a str> {
        match loader {
            ClassLoader::BukkitPlugin { plugin_name }
            | ClassLoader::PaperPlugin { plugin_name } => Some(plugin_name),
            ClassLoader::Other => None,
        }
    }

    pub fn identify_loader<'a, H: ClassSourceHost>(
        &self,
        host: &'a H,
        loader: &H::Loader,
    ) -> Result<Option<&'a str>, H::Error> {
        if let Some(plugin) = host.bukkit_plugin(loader)? {
            return plugin
                .map(Some)
                .ok_or_else(|| MissingLoaderPlugin::Bukkit.into());
        }
        if let Some(plugin) = host.paper_plugin(loader)? {
            return plugin
                .map(Some)
                .ok_or_else(|| MissingLoaderPlugin::Paper.into());
        }
        Ok(None)
    }

    pub fn identify_class<'a, H: ClassSourceHost>(
        &self,
        host: &'a H,
        name: &str,
    ) -> Result<Option<&'a str>, H::Error> {
        match host.find_class(name)? {
            Some(class) => self.identify_class_loaders(host, &class),
            None => Ok(None),
        }
    }

    /// Combines Canvas loader attribution with Spark's separate JAR code-source lookup.
    pub fn identify_class_or_jar<'a, H: ClassSourceHost>(
        &self,
        host: &'a H,
        name: &str,
    ) -> Result<Option<&'a str>, H::Error> {
        let Some(class) = host.find_class(name)? else {
            return Ok(None);
        };
        if let Some(plugin) = self.identify_class_loaders(host, &class)? {
            return Ok(Some(plugin));
        }
        Ok(host
            .code_source(&class)?
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".jar")))
    }

    fn identify_class_loaders<'a, H: ClassSourceHost>(
        &self,
        host: &'a H,
        class: &H::Class,
    ) -> Result<Option<&'a str>, H::Error> {
        let mut loader = host.class_loader(class);
        while let Some(current) = loader {
            if let Some(plugin) = self.identify_loader(host, &current)? {
                return Ok(Some(plugin));
            }
            loader = host.parent_loader(&current);
        }
        Ok(None)
    }
}

pub struct FoliaPlayerPingProvider;

pub trait PlayerPingHost {
    fn online_players(&self) -> impl IntoIterator<Item = (String, i32)>;
}

impl FoliaPlayerPingProvider {
    pub fn poll(
        &self,
        players: impl IntoIterator<Item = (String, i32)>,
    ) -> Result<BTreeMap<String, i32>, String> {
        self.collect(players)
            .map(|players| players.into_iter().collect())
    }

    /// Polls the host once and preserves the online-player iteration order.
    pub fn poll_online(&self, host: &impl PlayerPingHost) -> Result<Box<[(String, i32)]>, String> {
        self.collect(host.online_players())
            .map(Vec::into_boxed_slice)
    }

    fn collect(
        &self,
        players: impl IntoIterator<Item = (String, i32)>,
    ) -> Result<Vec<(String, i32)>, String> {
        let players: Vec<_> = players.into_iter().collect();
        let mut names = std::collections::HashSet::new();
        for (name, _) in &players {
            if !names.insert(name) {
                return Err(format!("duplicate online player {name}"));
            }
        }
        Ok(players)
    }
}
