//! Vanilla lava lakes, layered amethyst geodes and underground monster rooms.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{list, text};
use serde_json::{Value, json};

mod geode;
mod lake;
mod room;
mod speleothem;
pub(super) mod sulfur;
mod threshold;
pub(super) use geode::Geode;
pub(super) use lake::Lake;
pub(super) use room::MonsterRoom;
pub(super) use speleothem::Speleothem;
pub(super) use threshold::Threshold;
pub const VANILLA_CAVERNS: &str = "target/registry/caverns.bin";
pub const VANILLA_MONSTER_ROOMS: &str = "target/registry/monster_rooms.bin";

type Pos = [i32; 3];

fn tag(root: &Value, registry: &RegistrySnapshot, key: &str) -> io::Result<Vec<u32>> {
    list(&root["tags"][key])?
        .iter()
        .map(|v| block_id(registry, text(v)?))
        .collect()
}

fn state(registry: &RegistrySnapshot, name: &str) -> io::Result<u32> {
    registry
        .default_block_state(name)
        .ok_or_else(|| invalid(format!("unknown cavern state {name}")))
}

fn pipeline(row: &Value, chance: i32) -> io::Result<&[Value]> {
    let [rare, square, rest @ .., biome] = list(&row["placement"])? else {
        return Err(invalid("missing cavern placement"));
    };
    if rare["type"] != "minecraft:rarity_filter"
        || rare["chance"] != chance
        || square["type"] != "minecraft:in_square"
        || biome["type"] != "minecraft:biome"
    {
        return Err(invalid("unexpected cavern placement"));
    }
    Ok(rest)
}
