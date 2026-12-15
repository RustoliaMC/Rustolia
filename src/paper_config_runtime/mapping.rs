use super::{ConfigError, Node, Result, tree::Map};

/// Rust's field descriptors replace Configurate's reflective factory and field discovery.
pub trait ConfigurationPart {
    fn node(&self) -> &Node;

    fn setting(&self, path: &[&str]) -> Option<&Node> {
        self.node().get(path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeMap {
    pub restricted: bool,
}

impl Default for MergeMap {
    fn default() -> Self {
        Self { restricted: true }
    }
}

impl MergeMap {
    pub fn process(
        self,
        current: Option<Map>,
        loaded: Option<Map>,
    ) -> Result<(Option<Map>, Vec<String>)> {
        let current = match (current, loaded) {
            (Some(mut current), Some(loaded)) => {
                let mut rejected = Vec::new();
                for (key, value) in loaded {
                    if self.restricted && !current.contains_key(&key) {
                        rejected.push(key);
                    } else {
                        current.insert(key, value);
                    }
                }
                return Ok((Some(current), rejected));
            }
            (None, _) if self.restricted => {
                return Err(ConfigError::new(
                    "If marked as restricted, field must have a value",
                ));
            }
            (_, loaded) => loaded,
        };
        Ok((current, Vec::new()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpigotInitializer {
    MaxEntityCollisions,
    SpawnLoadedRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpigotWorldSettings {
    pub arrow_despawn_rate: i32,
    pub view_distance: i32,
    pub max_entity_collisions: Option<i32>,
}

impl Default for SpigotWorldSettings {
    fn default() -> Self {
        Self {
            arrow_despawn_rate: 1200,
            view_distance: 10,
            max_entity_collisions: None,
        }
    }
}

impl SpigotInitializer {
    pub fn apply(self, node: &mut Node, path: &[&str], spigot: SpigotWorldSettings) {
        if node.get(path).is_none() {
            let value = match self {
                Self::MaxEntityCollisions => {
                    spigot.max_entity_collisions.filter(|value| *value >= 0)
                }
                Self::SpawnLoadedRange => Some(spigot.view_distance.min(10)),
            };
            if let Some(value) = value {
                node.set(path, value.into());
            }
        }
    }
}
