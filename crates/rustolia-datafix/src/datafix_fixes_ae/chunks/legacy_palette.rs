use super::super::blocks::COLORS;
use super::super::state::{canonical_state_id, legacy_block_state};
use super::{D, bits_for, byte_values, lookup, packed, tables};
use std::collections::{BTreeMap, HashMap};

const VIRTUAL: &[i32] = &[
    54, 146, 25, 26, 51, 53, 67, 108, 109, 114, 128, 134, 135, 136, 156, 163, 164, 180, 203, 55,
    85, 113, 188, 189, 190, 191, 192, 93, 94, 101, 102, 160, 106, 107, 183, 184, 185, 186, 187,
    132, 139, 199,
];
const FIXED: &[i32] = &[
    2, 3, 110, 140, 144, 25, 86, 26, 176, 177, 175, 64, 71, 193, 194, 195, 196, 197,
];
const HORIZONTAL: &[&str] = &["north", "east", "south", "west"];

fn state(name: &str, props: &[(&str, &str)]) -> D {
    let mut state = D::compound([("Name", name.into())]);
    if !props.is_empty() {
        state.set(
            "Properties",
            D::Compound(
                props
                    .iter()
                    .map(|&(key, value)| (key.into(), value.into()))
                    .collect(),
            ),
        );
    }
    state
}

fn property<'a>(state: &'a D, field: &str) -> &'a str {
    state
        .get("Properties")
        .map_or("", |props| props.string(field))
}

fn nibble(array: &[i8], index: usize) -> i32 {
    let byte = array.get(index / 2).copied().unwrap_or_default();
    i32::from((byte >> ((index & 1) * 4)) & 15)
}

fn side_mask(x: usize, z: usize) -> u8 {
    match (x, z) {
        (0, 0) => 128,
        (15, 0) => 2,
        (0, 15) => 32,
        (15, 15) => 8,
        (_, 0) => 1,
        (_, 15) => 16,
        (0, _) => 64,
        (15, _) => 4,
        _ => 0,
    }
}

struct Section {
    original: D,
    indices: Vec<usize>,
    palette: Vec<D>,
    legacy_ids: HashMap<i32, usize>,
    adjusted_start: usize,
    fixes: Vec<(i32, Vec<usize>)>,
    updates: Vec<i32>,
}

impl Section {
    fn read(original: D, sides: &mut u8) -> Self {
        // The original converter reserves an air slot distinct from the legacy ID 0 slot.
        let mut section = Self {
            original,
            indices: Vec::new(),
            palette: vec![state("minecraft:air", &[])],
            legacy_ids: HashMap::new(),
            adjusted_start: 1,
            fixes: Vec::new(),
            updates: Vec::new(),
        };
        let Some(blocks) = section.original.get("Blocks").and_then(byte_values) else {
            return section;
        };
        let data = section
            .original
            .get("Data")
            .and_then(byte_values)
            .unwrap_or_default();
        let added = section
            .original
            .get("Add")
            .and_then(byte_values)
            .unwrap_or_default();
        section.indices.reserve(4096);
        for index in 0..4096 {
            let block = i32::from(blocks.get(index).copied().unwrap_or_default() as u8);
            let id = (nibble(&added, index) << 12) | (block << 4) | nibble(&data, index);
            let block_id = id >> 4;
            if FIXED.contains(&block_id) {
                if let Some((_, positions)) =
                    section.fixes.iter_mut().find(|(key, _)| *key == block_id)
                {
                    positions.push(index);
                } else {
                    section.fixes.push((block_id, vec![index]));
                }
            }
            if VIRTUAL.contains(&block_id) {
                let mask = side_mask(index & 15, index >> 4 & 15);
                if mask == 0 {
                    section.updates.push(index as i32);
                } else {
                    *sides |= mask;
                }
            }
            let palette_index = *section
                .legacy_ids
                .entry(canonical_state_id(id))
                .or_insert_with(|| {
                    let index = section.palette.len();
                    section.palette.push(legacy_block_state(id));
                    index
                });
            section.indices.push(palette_index);
        }
        section.adjusted_start = section.palette.len();
        section
    }

    fn set(&mut self, index: usize, value: D) {
        let Some(slot) = self.indices.get_mut(index) else {
            return;
        };
        *slot = self.palette[self.adjusted_start..]
            .iter()
            .position(|state| *state == value)
            .map(|index| index + self.adjusted_start)
            .unwrap_or_else(|| {
                self.palette.push(value);
                self.palette.len() - 1
            });
    }

    fn write(mut self) -> D {
        if self.indices.is_empty() {
            return self.original;
        }
        let bits = bits_for(self.palette.len()).max(4);
        for block in &mut self.palette {
            if block.string("Name") == "%%FILTER_ME%%" {
                *block = state("minecraft:air", &[]);
            }
        }
        self.original.set("Palette", D::List(self.palette));
        self.original.set(
            "BlockStates",
            D::LongArray(packed(&self.indices, bits, false)),
        );
        for key in ["Blocks", "Data", "Add"] {
            self.original.remove(key);
        }
        self.original
    }
}

struct Upgrade {
    sections: BTreeMap<usize, Section>,
    block_entities: Vec<(i32, D)>,
    alpha: bool,
}

impl Upgrade {
    fn at(&self, pos: usize) -> Option<&D> {
        let section = self.sections.get(&(pos >> 12))?;
        section.palette.get(*section.indices.get(pos & 4095)?)
    }

    fn set(&mut self, pos: usize, block: D) {
        if let Some(section) = self.sections.get_mut(&(pos >> 12)) {
            section.set(pos & 4095, block);
        }
    }

    fn entity(&self, pos: usize) -> Option<&D> {
        self.block_entities
            .iter()
            .find_map(|(key, entity)| (*key == pos as i32).then_some(entity))
    }

    fn remove_entity(&mut self, pos: usize) -> Option<D> {
        let index = self
            .block_entities
            .iter()
            .position(|(key, _)| *key == pos as i32)?;
        Some(self.block_entities.remove(index).1)
    }

    fn fix(&mut self, id: i32, pos: usize) {
        let Some(current) = self.at(pos).cloned() else {
            return;
        };
        let above = pos + 256;
        let below = pos.checked_sub(256);
        let name = current.string("Name");
        let entity = self.entity(pos);
        let replacement = match id {
            2 | 3 | 110
                if matches!(
                    (id, name),
                    (2, "minecraft:grass_block")
                        | (3, "minecraft:podzol")
                        | (110, "minecraft:mycelium")
                ) =>
            {
                if !self.at(above).is_some_and(|block| {
                    matches!(
                        block.string("Name"),
                        "minecraft:snow" | "minecraft:snow_layer"
                    )
                }) {
                    return;
                }
                state(name, &[("snowy", "true")])
            }
            25 => {
                let Some(entity) = self.remove_entity(pos) else {
                    return;
                };
                let note = entity.int("note", 0).clamp(0, 24).to_string();
                let powered = if entity.boolean("powered", false) {
                    "true"
                } else {
                    "false"
                };
                state(
                    "minecraft:note_block",
                    &[("note", &note), ("powered", powered)],
                )
            }
            26 => {
                let Some(entity) = entity else { return };
                let color = entity.int("color", 0);
                let Some(dye) = COLORS.get(color as usize).filter(|_| color != 14) else {
                    return;
                };
                let facing = property(&current, "facing");
                let occupied = property(&current, "occupied");
                let part = property(&current, "part");
                if !HORIZONTAL.contains(&facing)
                    || !matches!(
                        (occupied, part),
                        ("false", "foot" | "head") | ("true", "head")
                    )
                {
                    return;
                }
                state(
                    &format!("minecraft:{dye}_bed"),
                    &[("facing", facing), ("occupied", occupied), ("part", part)],
                )
            }
            64 | 71 | 193..=197
                if name.ends_with("_door") && property(&current, "half") == "lower" =>
            {
                let Some(upper) = self.at(above).filter(|upper| upper.string("Name") == name)
                else {
                    return;
                };
                let facing = property(&current, "facing");
                let open = property(&current, "open");
                let (hinge, powered) = if self.alpha {
                    ("left", "false")
                } else {
                    (property(upper, "hinge"), property(upper, "powered"))
                };
                let make = |half| {
                    state(
                        name,
                        &[
                            ("facing", facing),
                            ("half", half),
                            ("hinge", hinge),
                            ("open", open),
                            ("powered", powered),
                        ],
                    )
                };
                let (lower, upper) = (make("lower"), make("upper"));
                self.set(pos, lower);
                self.set(above, upper);
                return;
            }
            86 if name == "minecraft:carved_pumpkin" => {
                if !below.and_then(|below| self.at(below)).is_some_and(|block| {
                    matches!(
                        block.string("Name"),
                        "minecraft:grass_block" | "minecraft:dirt"
                    )
                }) {
                    return;
                }
                state("minecraft:pumpkin", &[])
            }
            140 => {
                let Some(entity) = self.remove_entity(pos) else {
                    return;
                };
                let key = format!("{}{}", entity.string("Item"), entity.int("Data", 0));
                let mapped = lookup(&key, tables::FLOWER_POTS);
                state(
                    if mapped == key {
                        "minecraft:flower_pot"
                    } else {
                        mapped
                    },
                    &[],
                )
            }
            144 => {
                let Some(entity) = entity else { return };
                let skulls = [
                    ("skeleton", "skull"),
                    ("wither_skeleton", "skull"),
                    ("zombie", "head"),
                    ("player", "head"),
                    ("creeper", "head"),
                    ("dragon", "head"),
                ];
                let facing = property(&current, "facing");
                let rotation = entity.int("Rot", 0);
                match skulls.get(entity.int("SkullType", 0) as usize) {
                    Some(&(name, kind)) if HORIZONTAL.contains(&facing) => state(
                        &format!("minecraft:{name}_wall_{kind}"),
                        &[("facing", facing)],
                    ),
                    Some(&(name, kind))
                        if matches!(facing, "up" | "down") && (0..16).contains(&rotation) =>
                    {
                        state(
                            &format!("minecraft:{name}_{kind}"),
                            &[("rotation", &rotation.to_string())],
                        )
                    }
                    _ => state("minecraft:skeleton_wall_skull", &[("facing", "north")]),
                }
            }
            175 if property(&current, "half") == "upper" => {
                let Some(below) = below.and_then(|below| self.at(below)) else {
                    return;
                };
                let name = below.string("Name");
                if ![
                    "minecraft:sunflower",
                    "minecraft:lilac",
                    "minecraft:tall_grass",
                    "minecraft:large_fern",
                    "minecraft:rose_bush",
                    "minecraft:peony",
                ]
                .contains(&name)
                {
                    return;
                }
                state(name, &[("half", "upper")])
            }
            176 | 177 => {
                let Some(entity) = entity else { return };
                let color = entity.int("Base", 0);
                let Some(dye) = COLORS
                    .get(15i32.wrapping_sub(color) as usize)
                    .filter(|_| color != 15)
                else {
                    return;
                };
                if id == 176 {
                    let rotation = property(&current, "rotation");
                    if !rotation.parse::<u8>().is_ok_and(|value| value < 16) {
                        return;
                    }
                    state(
                        &format!("minecraft:{dye}_banner"),
                        &[("rotation", rotation)],
                    )
                } else {
                    let facing = property(&current, "facing");
                    if !HORIZONTAL.contains(&facing) {
                        return;
                    }
                    state(
                        &format!("minecraft:{dye}_wall_banner"),
                        &[("facing", facing)],
                    )
                }
            }
            _ => return,
        };
        self.set(pos, replacement);
    }
}

pub(in super::super) fn paletted_storage(tag: &mut D) {
    tag.update("Level", |level| {
        let Some(sections) = level.get("Sections").and_then(D::as_list) else {
            return;
        };
        let x = level.int("xPos", 0) << 4;
        let z = level.int("zPos", 0) << 4;
        let mut sides = 0;
        let mut upgrade = Upgrade {
            sections: sections
                .iter()
                .filter_map(|section| {
                    let y = section.int("Y", 0);
                    (0..16)
                        .contains(&y)
                        .then(|| (y as usize, Section::read(section.clone(), &mut sides)))
                })
                .collect(),
            block_entities: Vec::new(),
            alpha: level.boolean("convertedFromAlphaFormat", false),
        };
        for entity in level.list("TileEntities") {
            let key = (entity.int("y", 0) << 8)
                | ((entity.int("z", 0).wrapping_sub(z) & 15) << 4)
                | (entity.int("x", 0).wrapping_sub(x) & 15);
            if let Some((_, old)) = upgrade
                .block_entities
                .iter_mut()
                .find(|(pos, _)| *pos == key)
            {
                *old = entity.clone();
            } else {
                upgrade.block_entities.push((key, entity.clone()));
            }
        }
        for y in 0..16 {
            if let Some(section) = upgrade.sections.get_mut(&y) {
                for (id, positions) in std::mem::take(&mut section.fixes) {
                    for pos in positions {
                        upgrade.fix(id, (y << 12) | pos);
                    }
                }
            }
        }
        if upgrade.block_entities.is_empty() {
            level.remove("TileEntities");
        } else {
            level.set(
                "TileEntities",
                D::List(
                    upgrade
                        .block_entities
                        .into_iter()
                        .map(|(_, entity)| entity)
                        .collect(),
                ),
            );
        }
        let mut indices = D::compound([]);
        let mut sections = Vec::new();
        for (y, mut section) in upgrade.sections {
            indices.set(
                &y.to_string(),
                D::IntArray(std::mem::take(&mut section.updates)),
            );
            sections.push(section.write());
        }
        level.set("Sections", D::List(sections));
        level.set(
            "UpgradeData",
            D::compound([("Sides", D::Byte(sides as i8)), ("Indices", indices)]),
        );
    });
}
