//! Anonymous, uncompressed NBT compounds for live plugin data.

use super::{containers::VisitWord, menus::ReadWord};
use crate::plugins::live_access;
use rustolia::{
    nbt::{self, Compound, Limits, Tag},
    play::PluginBlockError,
    region::ChunkPos,
};

pub(super) const LIMIT: usize = 1024 * 1024;

enum Holder {
    Player(i32),
    Entity(i32, i32),
    Event(i32, i32, i32),
    Tags(i32, i32, i32),
    Lightning(i32, i32, i32),
    Chunk(i32, ChunkPos),
    World(i32),
}

impl Holder {
    fn parse(kind: i32, dimension: i32, x: i32, z: i32) -> Option<Self> {
        let mounted = (0..=2).contains(&dimension);
        let column = |value| (-1_875_000..1_875_000).contains(&value);
        match kind {
            0 if dimension == 0 && x > 0 && z == 0 => Some(Self::Player(x)),
            1 if mounted && x > 0 && z == 0 => Some(Self::Entity(dimension, x)),
            2 if mounted && column(x) && column(z) => {
                Some(Self::Chunk(dimension, ChunkPos::new(x, z)))
            }
            4 if mounted && x > 0 => Some(Self::Event(dimension, x, z)),
            5 if mounted && x > 0 => Some(Self::Tags(dimension, x, z)),
            6 if mounted && x > 0 => Some(Self::Lightning(dimension, x, z)),
            3 if mounted && x == 0 && z == 0 => Some(Self::World(dimension)),
            _ => None,
        }
    }

    fn access(self, replacement: Option<Compound>) -> Result<Compound, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let live = live_access().ok_or(Unavailable)?;
        match self {
            Self::Player(id) => live.players.plugin_persistent_data(id, replacement),
            Self::Event(dimension, id, hash) => live
                .dimension(dimension)
                .ok_or(Unavailable)?
                .plugin_event_persistent_data(id, hash, replacement),
            Self::Tags(dimension, id, hash) => live
                .dimension(dimension)
                .ok_or(Unavailable)?
                .plugin_scoreboard_tags(id, hash, replacement, crate::live::in_event_frame()),
            Self::Lightning(dimension, id, hash) => live
                .dimension(dimension)
                .ok_or(Unavailable)?
                .plugin_lightning_fields(id, hash, replacement),
            Self::Entity(dimension, id) => live
                .dimension(dimension)
                .ok_or(Unavailable)?
                .plugin_entity_persistent_data(id, replacement),
            Self::Chunk(dimension, pos) => live
                .dimension(dimension)
                .ok_or(Unavailable)?
                .plugin_chunk_persistent_data(pos, replacement),
            Self::World(dimension) => live
                .dimension(dimension)
                .ok_or(Unavailable)?
                .plugin_world_persistent_data(live.dimension(0).ok_or(Unavailable)?, replacement),
        }
    }
}

pub(crate) fn read(kind: i32, dimension: i32, x: i32, z: i32, visit: VisitWord) -> Option<i32> {
    let data = Holder::parse(kind, dimension, x, z)?.access(None).ok()?;
    let bytes = nbt::write_network(&Tag::Compound(data)).ok()?;
    (bytes.len() <= LIMIT).then_some(())?;
    super::visit_bytes(&bytes, visit)
}

pub(super) fn payload(length: i32, read: Option<ReadWord>) -> Option<Compound> {
    let length = usize::try_from(length)
        .ok()
        .filter(|n| (2..=LIMIT).contains(n))?;
    let read = read?;
    let mut bytes = Vec::with_capacity(length);
    for offset in (0..length).step_by(8) {
        let word = read(offset as i32).to_be_bytes();
        bytes.extend_from_slice(&word[..(length - offset).min(8)]);
    }
    match nbt::read_network(&bytes, Limits::default()).ok()? {
        Tag::Compound(data) => Some(data),
        _ => None,
    }
}

pub(crate) fn write(
    kind: i32,
    dimension: i32,
    x: i32,
    z: i32,
    length: i32,
    read: Option<ReadWord>,
) -> Option<i32> {
    let holder = Holder::parse(kind, dimension, x, z)?;
    live_access()?;
    match holder.access(Some(payload(length, read)?)) {
        Ok(_) => Some(1),
        Err(PluginBlockError::WrongOwner) => Some(-2),
        Err(PluginBlockError::Unavailable) => None,
    }
}
