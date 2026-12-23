//! Vanilla runtime IDs and client configuration from the compiled Canvas
//! server. Generate the local snapshot as described in parity/registry/README.md.
//! No Minecraft data files are compiled into this crate.

mod datapack;
mod display;
mod metadata;
mod mining;
pub use mining::{MiningResult, MiningTool};
mod packet;
mod read;
mod statistics;
pub(crate) use statistics::{StatId, StatRegistry, statistic_target};

pub(crate) use metadata::BlockSounds;
#[cfg(test)]
pub(crate) use metadata::tests::{heightmap_registry, terrain_registry};
pub use metadata::{BlockMetadata, CollisionBox, ItemMetadata};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const VANILLA_SNAPSHOT: &str = "target/registry/vanilla.bin";
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[cfg(test)]
pub(crate) fn component_test_registry() -> RegistrySnapshot {
    let mut registry = heightmap_registry();
    let tables = std::sync::Arc::get_mut(&mut registry.tables).unwrap();
    let components = crate::components::BUILTIN_TYPES.iter().map(|kind| kind.id);
    for (key, names) in [
        (
            "minecraft:data_component_type",
            components.collect::<Vec<_>>(),
        ),
        ("minecraft:attribute", vec!["minecraft:attack_damage"]),
        ("minecraft:damage_type", vec!["minecraft:generic"]),
    ] {
        tables.insert(
            key.into(),
            Table {
                ids: names
                    .iter()
                    .enumerate()
                    .map(|(id, name)| ((*name).into(), id as u32))
                    .collect(),
                entries: names.into_iter().map(str::to_owned).collect(),
            },
        );
    }
    registry
}

#[cfg(test)]
impl RegistrySnapshot {
    pub(crate) fn set_test_clocks(&mut self) {
        use crate::clocks::{DAY, OVERWORLD, THE_END};
        use crate::nbt::{self, Compound, Tag};
        use crate::protocol::{put_string, put_varint};

        let tables = std::sync::Arc::make_mut(&mut self.tables);
        for (key, entries) in [
            ("minecraft:world_clock", &[OVERWORLD, THE_END][..]),
            ("minecraft:timeline", &[DAY][..]),
        ] {
            tables.insert(
                key.into(),
                Table {
                    entries: entries.iter().map(|&name| name.to_owned()).collect(),
                    ids: entries
                        .iter()
                        .enumerate()
                        .map(|(id, &name)| (name.to_owned(), id as u32))
                        .collect(),
                },
            );
        }
        let fields: Compound = [
            ("clock", Tag::String(OVERWORLD.into())),
            ("period_ticks", Tag::Int(24_000)),
        ].into_iter().collect();
        let mut payload = Vec::new();
        put_string(&mut payload, "minecraft:timeline");
        put_varint(&mut payload, 1);
        put_string(&mut payload, DAY);
        payload.push(1);
        payload.extend(nbt::write_network(&Tag::Compound(fields)).unwrap());
        self.packets.push(ConfigPacket { id: 7, payload });
    }

    pub(crate) fn set_test_item_tags(&mut self, key: &str, members: &[u32]) {
        use crate::protocol::{put_string, put_varint};

        // Tag packets require both block and item registry sections.
        std::sync::Arc::make_mut(&mut self.tables)
            .entry("minecraft:block".into())
            .or_default();
        let mut payload = vec![2];
        put_string(&mut payload, "minecraft:block");
        payload.push(0);
        put_string(&mut payload, "minecraft:item");
        payload.push(1);
        put_string(&mut payload, key);
        put_varint(&mut payload, members.len());
        for &id in members {
            put_varint(&mut payload, id as usize);
        }
        self.packets.retain(|packet| packet.id != 14);
        self.packets.push(ConfigPacket { id: 14, payload });
    }
}

/// A clientbound configuration packet. The payload excludes the packet ID,
/// length prefix and any compression envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigPacket {
    pub id: u32,
    pub payload: Vec<u8>,
}

/// One complete choice of the named block's properties, sorted by key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockState {
    pub name: String,
    pub properties: Vec<(String, String)>,
}

impl BlockState {
    pub fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.properties
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

#[derive(Clone, Default)]
struct Table {
    entries: Vec<String>,
    ids: HashMap<String, u32>,
}

#[derive(Clone, Default)]
struct Family {
    base: Option<u32>,
    // Sorted by the complete property vector, independent of Java ID order.
    ids: Vec<u32>,
}

// Clones share the immutable mapping. Independently decoded snapshots can
// assign different numeric IDs to the same saved block.
#[derive(Clone, Copy)]
struct StateTableId(u64);

impl Default for StateTableId {
    fn default() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Default)]
struct States {
    identity: StateTableId,
    entries: Vec<BlockState>,
    families: HashMap<String, Family>,
}

impl States {
    fn id(&self, name: &str, properties: &[(&str, &str)]) -> Option<u32> {
        let family = self.families.get(name)?;
        let default = self.entries.get(family.base? as usize)?;
        if properties.len() != default.properties.len() {
            return None;
        }
        let mut sorted;
        let pairs = if properties.windows(2).all(|p| p[0].0 < p[1].0) {
            properties
        } else {
            sorted = properties.to_vec();
            sorted.sort_unstable();
            &sorted
        };
        let slot = family
            .ids
            .binary_search_by(|&id| self.entries[id as usize].pairs().cmp(pairs.iter().copied()))
            .ok()?;
        Some(family.ids[slot])
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct JukeboxSong {
    pub id: u32,
    pub stop_at: i64,
    pub signal: u8,
}

#[derive(Clone)]
pub(crate) struct DamageDefinition {
    pub exhaustion: f32,
    pub scaling: String,
    pub message_id: String,
    pub fall_message: bool,
}

#[derive(Clone)]
pub struct RegistrySnapshot {
    protocol: u32,
    data_version: u32,
    tables: std::sync::Arc<BTreeMap<String, Table>>,
    stat_names: std::sync::OnceLock<Vec<String>>,
    damage_types: std::sync::OnceLock<Vec<DamageDefinition>>,
    damage_tags: std::sync::OnceLock<HashMap<String, Vec<u32>>>,
    blocks: States,
    fluids: States,
    metadata: metadata::Metadata,
    tools: Vec<Option<MiningTool>>,
    packets: Vec<ConfigPacket>,
    songs: HashMap<String, JukeboxSong>,
    displays: Vec<(crate::nbt::Tag, String)>,
}

impl RegistrySnapshot {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }

    pub(crate) fn jukebox_song(&self, item: &str) -> Option<JukeboxSong> {
        self.id("minecraft:item", item)?;
        let name = item.strip_prefix("minecraft:music_disc_")?;
        self.songs.get(&format!("minecraft:{name}")).copied()
    }

    pub fn protocol_version(&self) -> u32 {
        self.protocol
    }

    pub fn data_version(&self) -> u32 {
        self.data_version
    }

    pub fn registries(&self) -> impl ExactSizeIterator<Item = (&str, &[String])> {
        self.tables
            .iter()
            .map(|(k, v)| (k.as_str(), v.entries.as_slice()))
    }

    /// Names are fully qualified. Entries are in numeric runtime ID order.
    pub fn entries(&self, registry: &str) -> Option<&[String]> {
        Some(&self.tables.get(registry)?.entries)
    }

    pub fn id(&self, registry: &str, name: &str) -> Option<u32> {
        self.tables.get(registry)?.ids.get(name).copied()
    }

    pub fn name(&self, registry: &str, id: u32) -> Option<&str> {
        Some(self.entries(registry)?.get(id as usize)?)
    }

    pub(crate) fn block_table_id(&self) -> u64 {
        self.blocks.identity.0
    }

    pub fn block_states(&self) -> &[BlockState] {
        &self.blocks.entries
    }

    pub fn block_state(&self, id: u32) -> Option<&BlockState> {
        self.blocks.entries.get(id as usize)
    }

    /// Require every property exactly once. Pair order does not matter.
    pub fn block_state_id(&self, name: &str, properties: &[(&str, &str)]) -> Option<u32> {
        self.blocks.id(name, properties)
    }

    /// Resolve saved properties over the block's default state.
    pub(crate) fn resolve_block_state_id(
        &self,
        name: &str,
        properties: &[(&str, &str)],
    ) -> Option<u32> {
        if let Some(id) = self.block_state_id(name, properties) {
            return Some(id);
        }
        let mut id = self.default_block_state(name)?;
        let mut resolved: Vec<_> = self.block_state(id)?.pairs().collect();
        for &(key, value) in properties {
            let Ok(slot) = resolved.binary_search_by_key(&key, |pair| pair.0) else {
                continue;
            };
            let previous = std::mem::replace(&mut resolved[slot].1, value);
            if let Some(next) = self.block_state_id(name, &resolved) {
                id = next;
            } else {
                resolved[slot].1 = previous;
            }
        }
        Some(id)
    }

    pub fn default_block_state(&self, name: &str) -> Option<u32> {
        self.blocks.families.get(name)?.base
    }

    pub fn fluid_states(&self) -> &[BlockState] {
        &self.fluids.entries
    }

    pub fn fluid_state(&self, id: u32) -> Option<&BlockState> {
        self.fluids.entries.get(id as usize)
    }

    pub fn fluid_state_id(&self, name: &str, properties: &[(&str, &str)]) -> Option<u32> {
        self.fluids.id(name, properties)
    }

    pub fn default_fluid_state(&self, name: &str) -> Option<u32> {
        self.fluids.families.get(name)?.base
    }

    /// Features, empty known-pack request, full registry data, then tags.
    /// The connection must wait for the known-pack response after packet 15.
    pub fn configuration_packets(&self) -> &[ConfigPacket] {
        &self.packets
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
