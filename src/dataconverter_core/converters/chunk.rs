//! Legacy chunk flattening and blending metadata.

use std::collections::HashMap;

use super::{
    super::{
        Error, Result,
        hooks::correct_namespace,
        types::{MapType, Value},
    },
    legacy::{block_state, block_state_for_id, item_name, pairs, table},
};

pub fn add_blending_data(map: &mut MapType) {
    map.remove("blending_data");
    if map
        .map("__context")
        .and_then(|ctx| ctx.string("dimension"))
        .as_deref()
        != Some("minecraft:overworld")
    {
        return;
    }
    let Some(status) = map.string("Status") else {
        return;
    };
    let skip = |status: &str| {
        matches!(
            correct_namespace(status).as_ref(),
            "minecraft:empty"
                | "minecraft:structure_starts"
                | "minecraft:structure_references"
                | "minecraft:biomes"
        )
    };
    let (min, max) = if !skip(&status) {
        (-4, 20)
    } else if map.map("below_zero_retrogen").is_some_and(|old| {
        !skip(
            &old.string("target_status")
                .unwrap_or_else(|| "empty".into()),
        )
    }) {
        (0, 16)
    } else {
        return;
    };
    map.insert(
        "blending_data",
        Value::Map(
            [
                ("min_section", Value::Int(min)),
                ("max_section", Value::Int(max)),
            ]
            .into_iter()
            .collect(),
        ),
    );
}

const VIRTUAL: &[i32] = &[
    54, 146, 25, 26, 51, 53, 67, 108, 109, 114, 128, 134, 135, 136, 156, 163, 164, 180, 203, 55,
    85, 113, 188, 189, 190, 191, 192, 93, 94, 101, 102, 160, 106, 107, 183, 184, 185, 186, 187,
    132, 139, 199,
];
const FIX: &[i32] = &[
    2, 3, 110, 140, 144, 25, 86, 26, 176, 177, 175, 64, 71, 193, 194, 195, 196, 197,
];
const COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

struct Section {
    map: MapType,
    palette: Vec<MapType>,
    states: Vec<usize>,
    indices: Vec<i32>,
    fixes: Vec<(i32, Vec<usize>)>,
}

fn side_mask(index: usize) -> u8 {
    match (index & 15, (index >> 4) & 15) {
        (0, 0) => 128,
        (15, 0) => 2,
        (_, 0) => 1,
        (0, 15) => 32,
        (15, 15) => 8,
        (_, 15) => 16,
        (0, _) => 64,
        (15, _) => 4,
        _ => 0,
    }
}

fn nibble(array: &[u8], index: usize) -> i32 {
    i32::from((array.get(index / 2).copied().unwrap_or_default() >> ((index & 1) * 4)) & 15)
}

impl Section {
    fn read(map: MapType, sides: &mut u8) -> Result<Self> {
        let mut result = Self {
            map,
            palette: Vec::new(),
            states: Vec::new(),
            indices: Vec::new(),
            fixes: Vec::new(),
        };
        let bytes = |key| match result.map.get(key) {
            Some(Value::ByteArray(bytes)) => Some(bytes.as_slice()),
            _ => None,
        };
        let Some(blocks) = bytes("Blocks") else {
            return Ok(result);
        };
        let data = bytes("Data");
        let add = bytes("Add");
        if blocks.len() != 4096
            || [data, add]
                .into_iter()
                .flatten()
                .any(|bytes| bytes.len() != 2048)
        {
            return Err(Error::UnsupportedValue(
                "invalid legacy chunk section array length",
            ));
        }
        let data = data.unwrap_or(&[]);
        let add = add.unwrap_or(&[]);

        result.palette.push(block_state("minecraft:air", &[]));
        let mut palette_by_legacy = HashMap::new();
        for (index, &block) in blocks.iter().enumerate() {
            let block = i32::from(block) | (nibble(add, index) << 8);
            if FIX.contains(&block) {
                if let Some((_, positions)) = result.fixes.iter_mut().find(|(id, _)| *id == block) {
                    positions.push(index);
                } else {
                    result.fixes.push((block, vec![index]));
                }
            }
            if VIRTUAL.contains(&block) {
                let side = side_mask(index);
                *sides |= side;
                if side == 0 {
                    result.indices.push(index as i32);
                }
            }
            let legacy = (block << 4) | nibble(data, index);
            let palette_index = *palette_by_legacy
                .entry(legacy)
                .or_insert_with(|| palette_id(&mut result.palette, block_state_for_id(legacy)));
            result.states.push(palette_index);
        }
        Ok(result)
    }

    fn write(mut self) -> MapType {
        if self.states.is_empty() {
            return self.map;
        }
        let bits = ((usize::BITS - (self.palette.len() - 1).leading_zeros()) as usize).max(4);
        let mut storage = vec![0u64; (self.states.len() * bits).div_ceil(64)];
        for (index, value) in self.states.into_iter().enumerate() {
            let bit = index * bits;
            let word = bit / 64;
            let offset = bit % 64;
            storage[word] |= (value as u64) << offset;
            if offset + bits > 64 {
                storage[word + 1] |= (value as u64) >> (64 - offset);
            }
        }
        let palette = self
            .palette
            .into_iter()
            .map(|state| {
                if state.string("Name").as_deref() == Some("%%FILTER_ME%%") {
                    Value::Map(block_state("minecraft:air", &[]))
                } else {
                    Value::Map(state)
                }
            })
            .collect();
        self.map.insert("Palette", Value::List(palette));
        self.map.insert(
            "BlockStates",
            Value::LongArray(storage.into_iter().map(|word| word as i64).collect()),
        );
        for key in ["Blocks", "Data", "Add"] {
            self.map.remove(key);
        }
        self.map
    }
}

fn palette_id(palette: &mut Vec<MapType>, state: MapType) -> usize {
    if let Some(index) = palette.iter().position(|prior| *prior == state) {
        return index;
    }
    let index = palette.len();
    palette.push(state);
    index
}

fn state_at(sections: &[Option<Section>; 16], index: usize) -> Option<&MapType> {
    let section = sections.get(index >> 12)?.as_ref()?;
    section.palette.get(*section.states.get(index & 4095)?)
}

fn set_at(sections: &mut [Option<Section>; 16], index: usize, state: MapType) {
    if let Some(section) = sections.get_mut(index >> 12).and_then(Option::as_mut)
        && let Some(next) = section.states.get_mut(index & 4095)
    {
        *next = palette_id(&mut section.palette, state);
    }
}

fn name_at(sections: &[Option<Section>; 16], index: usize) -> String {
    state_at(sections, index)
        .and_then(|state| state.string("Name"))
        .unwrap_or_else(|| "minecraft:air".into())
}

fn property(state: &MapType, name: &str) -> String {
    state
        .map("Properties")
        .and_then(|props| props.string(name))
        .unwrap_or_default()
}

#[derive(Default)]
struct TileEntities {
    entries: Vec<Option<MapType>>,
    slots: HashMap<i32, usize>,
}

impl TileEntities {
    fn insert(&mut self, index: i32, tile: MapType) {
        if let Some(&slot) = self.slots.get(&index) {
            self.entries[slot] = Some(tile);
        } else {
            self.slots.insert(index, self.entries.len());
            self.entries.push(Some(tile));
        }
    }

    fn get(&self, index: usize) -> Option<&MapType> {
        self.entries[*self.slots.get(&(index as i32))?].as_ref()
    }

    fn slot(&mut self, index: usize) -> Option<&mut Option<MapType>> {
        self.entries.get_mut(*self.slots.get(&(index as i32))?)
    }
}

fn update_state(
    sections: &mut [Option<Section>; 16],
    tiles: &mut TileEntities,
    index: usize,
    block: i32,
    alpha: bool,
) {
    let Some(state) = state_at(sections, index) else {
        return;
    };
    let name = state.string("Name").unwrap_or_default();
    let above = index + 256;
    let below = index.wrapping_sub(256);
    let tile = tiles.get(index);
    let replacement = match block {
        2 | 3 | 110
            if matches!(
                name.as_str(),
                "minecraft:grass_block" | "minecraft:podzol" | "minecraft:mycelium"
            ) && matches!(
                name_at(sections, above).as_str(),
                "minecraft:snow" | "minecraft:snow_layer"
            ) =>
        {
            block_state(&name, &[("snowy", "true")])
        }
        25 if tile.is_some() => {
            let Some(tile) = tiles.slot(index).and_then(Option::take) else {
                return;
            };
            let powered = if tile.boolean("powered") {
                "true"
            } else {
                "false"
            };
            let note = tile
                .integer("note")
                .unwrap_or_default()
                .clamp(0, 24)
                .to_string();
            block_state(
                "minecraft:note_block",
                &[("powered", powered), ("note", &note)],
            )
        }
        26 => {
            let Some(color) = tile
                .and_then(|tile| COLORS.get(tile.integer("color").unwrap_or_default() as usize))
                .filter(|&&color| color != "red")
            else {
                return;
            };
            let (facing, occupied, part) = (
                property(state, "facing"),
                property(state, "occupied"),
                property(state, "part"),
            );
            if facing.is_empty() || occupied.is_empty() || part.is_empty() {
                return;
            }
            block_state(
                &format!("minecraft:{color}_bed"),
                &[
                    ("facing", &facing),
                    ("occupied", &occupied),
                    ("part", &part),
                ],
            )
        }
        64 | 71 | 193..=197 if name.ends_with("_door") && property(state, "half") == "lower" => {
            let Some(upper) = state_at(sections, above)
                .filter(|upper| upper.string("Name").as_deref() == Some(&name))
            else {
                return;
            };
            let (facing, open) = (property(state, "facing"), property(state, "open"));
            let hinge = if alpha {
                "left".into()
            } else {
                property(upper, "hinge")
            };
            let powered = if alpha {
                "false".into()
            } else {
                property(upper, "powered")
            };
            let door = |half| {
                block_state(
                    &name,
                    &[
                        ("facing", &facing),
                        ("half", half),
                        ("hinge", &hinge),
                        ("open", &open),
                        ("powered", &powered),
                    ],
                )
            };
            set_at(sections, index, door("lower"));
            set_at(sections, above, door("upper"));
            return;
        }
        86 if name == "minecraft:carved_pumpkin"
            && matches!(
                name_at(sections, below).as_str(),
                "minecraft:grass_block" | "minecraft:dirt"
            ) =>
        {
            block_state("minecraft:pumpkin", &[])
        }
        140 if tile.is_some() => {
            let Some(tile) = tiles.slot(index).and_then(Option::take) else {
                return;
            };
            let item = tile
                .integer("Item")
                .and_then(item_name)
                .map(str::to_owned)
                .or_else(|| tile.string("Item"))
                .unwrap_or_default();
            let key = format!("{item}{}", tile.integer("Data").unwrap_or_default());
            let name = pairs(table!("flower_pot"))
                .find(|&(item, _)| item == key)
                .map_or("minecraft:flower_pot", |(_, name)| name);
            block_state(name, &[])
        }
        144 if tile.is_some() => {
            let facing = property(state, "facing");
            let Some(tile) = tiles.slot(index).and_then(Option::as_mut) else {
                return;
            };
            let mob = [
                "skeleton",
                "wither_skeleton",
                "zombie",
                "player",
                "creeper",
                "dragon",
            ]
            .get(tile.integer("SkullType").unwrap_or_default() as usize);
            let rotation = tile.integer("Rot").unwrap_or_default();
            for key in ["SkullType", "facing", "Rot"] {
                tile.remove(key);
            }
            match (mob, facing.as_str(), rotation) {
                (Some(&mob), facing @ ("north" | "east" | "south" | "west"), _) => {
                    let kind = if mob.ends_with("skeleton") {
                        "skull"
                    } else {
                        "head"
                    };
                    block_state(
                        &format!("minecraft:{mob}_wall_{kind}"),
                        &[("facing", facing)],
                    )
                }
                (Some(&mob), "up" | "down", 0..=15) => {
                    let kind = if mob.ends_with("skeleton") {
                        "skull"
                    } else {
                        "head"
                    };
                    block_state(
                        &format!("minecraft:{mob}_{kind}"),
                        &[("rotation", &rotation.to_string())],
                    )
                }
                _ => block_state("minecraft:skeleton_wall_skull", &[("facing", "north")]),
            }
        }
        175 if property(state, "half") == "upper" => {
            let below = name_at(sections, below);
            if !matches!(
                below.as_str(),
                "minecraft:sunflower"
                    | "minecraft:lilac"
                    | "minecraft:tall_grass"
                    | "minecraft:large_fern"
                    | "minecraft:rose_bush"
                    | "minecraft:peony"
            ) {
                return;
            }
            block_state(&below, &[("half", "upper")])
        }
        176 | 177 => {
            let Some(base) = tile
                .map(|tile| tile.integer("Base").unwrap_or_default())
                .filter(|base| (0..15).contains(base))
            else {
                return;
            };
            let color = COLORS[15 - base as usize];
            let (key, suffix) = if block == 176 {
                ("rotation", "banner")
            } else {
                ("facing", "wall_banner")
            };
            let value = property(state, key);
            if value.is_empty() {
                return;
            }
            block_state(&format!("minecraft:{color}_{suffix}"), &[(key, &value)])
        }
        _ => return,
    };
    set_at(sections, index, replacement);
}

pub fn flatten_chunk(root: &mut MapType) -> Result<()> {
    let Some(level) = root.map_mut("Level") else {
        return Ok(());
    };
    let Some(sections) = level.list("Sections") else {
        return Ok(());
    };
    let mut sides = 0;
    let mut by_height: [Option<Section>; 16] = std::array::from_fn(|_| None);
    for section in sections.iter().filter_map(Value::as_map) {
        if let Some(slot) = by_height.get_mut(section.integer("Y").unwrap_or_default() as usize) {
            *slot = Some(Section::read(section.clone(), &mut sides)?);
        }
    }
    let mut tiles = TileEntities::default();
    if let Some(entities) = level.list("TileEntities") {
        for tile in entities.iter().filter_map(Value::as_map) {
            let x = tile.integer("x").unwrap_or_default() & 15;
            let y = tile.integer("y").unwrap_or_default();
            let z = tile.integer("z").unwrap_or_default() & 15;
            let index = (y << 8) | (z << 4) | x;
            tiles.insert(index, tile.clone());
        }
    }
    let alpha = level.boolean("convertedFromAlphaFormat");
    for y in 0..16 {
        if let Some(section) = by_height[y].as_mut() {
            let fixes = std::mem::take(&mut section.fixes);
            for (block, indices) in fixes {
                for index in indices {
                    update_state(&mut by_height, &mut tiles, (y << 12) | index, block, alpha);
                }
            }
        }
    }
    let tiles: Vec<_> = tiles
        .entries
        .into_iter()
        .flatten()
        .map(Value::Map)
        .collect();
    if tiles.is_empty() {
        level.remove("TileEntities");
    } else {
        level.insert("TileEntities", Value::List(tiles));
    }
    let mut indices = MapType::new();
    let mut sections = Vec::new();
    for (y, section) in by_height.into_iter().enumerate() {
        if let Some(mut section) = section {
            indices.insert(
                y.to_string(),
                Value::IntArray(std::mem::take(&mut section.indices)),
            );
            sections.push(Value::Map(section.write()));
        }
    }
    level.insert("Sections", Value::List(sections));
    level.insert(
        "UpgradeData",
        Value::Map(
            [
                ("Sides", Value::Byte(sides as i8)),
                ("Indices", Value::Map(indices)),
            ]
            .into_iter()
            .collect(),
        ),
    );
    Ok(())
}
