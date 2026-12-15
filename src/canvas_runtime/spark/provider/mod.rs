//! Spark source, ping, configuration, and world providers.

mod server_config;
mod world_info;

pub use server_config::*;
pub use world_info::*;

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassLoader<'a> {
    BukkitPlugin { plugin_name: &'a str },
    PaperPlugin { plugin_name: &'a str },
    Other,
}

pub struct FoliaClassSourceLookup;

impl FoliaClassSourceLookup {
    pub fn identify<'a>(&self, loader: ClassLoader<'a>) -> Option<&'a str> {
        match loader {
            ClassLoader::BukkitPlugin { plugin_name }
            | ClassLoader::PaperPlugin { plugin_name } => Some(plugin_name),
            ClassLoader::Other => None,
        }
    }
}

pub struct FoliaPlayerPingProvider;

impl FoliaPlayerPingProvider {
    pub fn poll(
        &self,
        players: impl IntoIterator<Item = (String, i32)>,
    ) -> Result<BTreeMap<String, i32>, String> {
        let mut pings = BTreeMap::new();
        for (name, ping) in players {
            if pings.insert(name.clone(), ping).is_some() {
                return Err(format!("duplicate online player {name}"));
            }
        }
        Ok(pings)
    }
}
