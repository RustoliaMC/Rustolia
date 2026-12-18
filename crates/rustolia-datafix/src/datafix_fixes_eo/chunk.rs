use super::registry::Rule;
use std::collections::BTreeMap;

use super::{Dynamic as D, Options, Target, components, entity::fix_pos, nbt::namespaced};

pub(super) fn apply(rule: Rule, target: Target, tag: &mut D, options: &Options<'_>) {
    let id = tag.str("id").to_owned();
    let id = namespaced(&id);
    match rule {
        Rule::FilteredSignsFix if id == "minecraft:sign" => tag.remove_fields(&[
            "FilteredText1",
            "FilteredText2",
            "FilteredText3",
            "FilteredText4",
        ]),
        Rule::ForcePoiRebuild => tag.update("Sections", |sections| {
            if let Some(map) = sections.as_map_mut() {
                for section in map.values_mut() {
                    section.remove("Valid");
                }
            }
        }),
        Rule::ForcedChunkToTicketFix => tag.update("data", |data| {
            if let Some(forced) = data.remove("Forced") {
                let coords = forced.as_longs().unwrap_or_default();
                data.set(
                    "tickets",
                    D::List(
                        coords
                            .into_iter()
                            .map(|pos| {
                                D::compound([
                                    ("type", D::string("minecraft:forced")),
                                    ("level", D::Int(31)),
                                    ("ticks_left", D::Long(0)),
                                    ("chunk_pos", D::Long(pos)),
                                ])
                            })
                            .collect(),
                    ),
                );
            }
        }),
        Rule::FurnaceRecipeFix
            if matches!(
                id.as_ref(),
                "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker"
            ) =>
        {
            furnace(tag)
        }
        Rule::HeightmapRenamingFix => tag.update("Level", |level| {
            level.update("Heightmaps", |maps| {
                maps.renames(&[("LIQUID", "WORLD_SURFACE_WG"), ("LIGHT", "LIGHT_BLOCKING")]);
                for (old, first, second) in [
                    ("SOLID", "OCEAN_FLOOR_WG", "OCEAN_FLOOR"),
                    ("RAIN", "MOTION_BLOCKING", "MOTION_BLOCKING_NO_LEAVES"),
                ] {
                    if let Some(map) = maps.remove(old) {
                        maps.set(first, map.clone());
                        maps.set(second, map);
                    }
                }
            })
        }),
        Rule::IglooMetadataRemovalFix => {
            if let Some(D::List(children)) = tag.get_mut("Children") {
                if children.iter().all(|piece| piece.str("id") == "Iglu") {
                    tag.set("id", D::string("Igloo"));
                    tag.remove("Children");
                } else {
                    children.retain(|piece| piece.str("id") != "Iglu");
                }
            }
        }
        Rule::InvalidBlockEntityLockFix => components::remove_broken_lock(tag, "lock"),
        Rule::JigsawPropertiesFix if id == "minecraft:jigsaw" => {
            let old_name = tag.remove("attachement_type");
            let old_pool = tag.remove("target_pool");
            let name = old_name
                .as_ref()
                .and_then(D::as_str)
                .unwrap_or("minecraft:empty");
            let pool = old_pool
                .as_ref()
                .and_then(D::as_str)
                .unwrap_or("minecraft:empty");
            tag.set("name", D::string(name));
            tag.set("target", D::string(name));
            tag.set("pool", D::string(pool));
        }
        Rule::JukeboxTicksSinceSongStartedFix if id == "minecraft:jukebox" => {
            let elapsed = tag
                .long("TickCount", 0)
                .wrapping_sub(tag.long("RecordStartTick", 0));
            tag.remove_fields(&["IsPlaying", "TickCount", "RecordStartTick"]);
            if elapsed > 0 {
                tag.set("ticks_since_song_started", D::Long(elapsed));
            }
        }
        Rule::LeavesFix => tag.update("Level", leaves),
        Rule::LegacyAbstractBlockPropertyFix
        | Rule::LegacyBlockPropertyRenameAndFix
        | Rule::LegacyJigsawRotationFix => block_properties(rule, tag, options),
        Rule::LegacyBlockRenameFix => block_rename(target, tag, options),
        Rule::MapBannerBlockPosFormatFix => tag.update("data", |data| {
            data.update("banners", |banners| {
                banners.each(|banner| banner.update("Pos", fix_pos))
            })
        }),
        Rule::MapIdFix if tag.as_map().is_some() => {
            *tag = D::compound([("data", std::mem::replace(tag, D::End))])
        }
        Rule::MergeTerrainChunkStatusFix => merge_terrain(tag),
        Rule::MobSpawnerEntityIdentifiersFix if tag.as_map().is_some() => spawner(tag),
        Rule::NewVillageFix if target == Target::StructureFeature => village_id(tag),
        Rule::NewVillageFix => tag.update("Level", |level| {
            level.update("Structures", |structures| {
                structures.update("Starts", |starts| {
                    starts.remove("Village");
                    starts.rename("New_Village", "Village");
                    if let Some(map) = starts.as_map_mut() {
                        map.values_mut().for_each(village_id);
                    }
                });
                structures.update("References", |refs| {
                    refs.rename("New_Village", "Village");
                    refs.remove("Village");
                });
            })
        }),
        Rule::ObjectiveRenderTypeFix if tag.get("RenderType").and_then(D::as_str).is_none() => {
            tag.set(
                "RenderType",
                D::string(if tag.str("CriteriaName") == "health" {
                    "hearts"
                } else {
                    "integer"
                }),
            );
        }
        _ => {}
    }
}

fn village_id(tag: &mut D) {
    if namespaced(tag.str("id")) == "minecraft:new_village" {
        tag.set("id", D::string("minecraft:village"));
    }
}

fn spawner(tag: &mut D) {
    tag.set("id", D::string("MobSpawner"));
    if let Some(D::String(entity)) = tag.get("EntityId").cloned() {
        tag.remove("EntityId");
        if let Some(data) = super::item::ensure_map(tag, "SpawnData") {
            data.set(
                "id",
                D::string(if entity.is_empty() {
                    "Pig".to_owned()
                } else {
                    entity
                }),
            );
        }
    }
    tag.update("SpawnPotentials", |potentials| {
        potentials.each(|entry| {
            if let Some(D::String(id)) = entry.get("Type").cloned() {
                let mut entity = entry.remove("Properties").unwrap_or_else(D::empty_map);
                entity.set("id", D::string(id));
                entry.set("Entity", entity);
                entry.remove("Type");
            }
        })
    });
}

fn furnace(tag: &mut D) {
    let count = tag
        .remove("RecipesUsedSize")
        .and_then(|v| v.as_i32())
        .unwrap_or(0);
    let Some(map) = tag.as_map() else { return };
    // Iterate present indices so a corrupt size field cannot cause billions of lookups.
    let mut indices = std::collections::BTreeSet::new();
    for key in map.keys() {
        if let Some(number) = key
            .strip_prefix("RecipeLocation")
            .or_else(|| key.strip_prefix("RecipeAmount"))
            && let Ok(index) = number.parse::<i32>()
            && (0..count).contains(&index)
            && number == index.to_string()
        {
            indices.insert(index);
        }
    }
    let mut recipes = D::empty_map();
    for index in indices {
        let location = tag.remove(&format!("RecipeLocation{index}"));
        let amount = tag
            .remove(&format!("RecipeAmount{index}"))
            .and_then(|v| v.as_i32())
            .unwrap_or(0);
        if let Some(D::String(recipe)) = location.filter(|_| amount > 0) {
            recipes.set(&namespaced(&recipe), D::Int(amount));
        }
    }
    tag.set("RecipesUsed", recipes);
}

fn block_properties(rule: Rule, tag: &mut D, options: &Options<'_>) {
    let id = tag.str("Name").to_owned();
    let id = namespaced(&id);
    match rule {
        Rule::LegacyJigsawRotationFix if id == "minecraft:jigsaw" => {
            tag.update("Properties", |props| {
                let direction = match props.get("facing").and_then(D::as_str).unwrap_or("north") {
                    "down" => "down_south",
                    "up" => "up_north",
                    "north" => "north_up",
                    "south" => "south_up",
                    "west" => "west_up",
                    "east" => "east_up",
                    other => other,
                }
                .to_owned();
                props.remove("facing");
                props.set("orientation", D::string(direction));
            })
        }
        Rule::LegacyBlockPropertyRenameAndFix => {
            let default: Option<(&str, &str, super::Rename)> = match id.as_ref() {
                "minecraft:creaking_heart" => Some(("active", "creaking_heart_state", |s| {
                    if s == "true" {
                        "awake".to_owned()
                    } else {
                        "uprooted".to_owned()
                    }
                })),
                "minecraft:test_block" => Some(("test_block_mode", "mode", str::to_owned)),
                _ => None,
            };
            let settings = if options.choice.is_none() {
                default
            } else if options.choice == Some(&id) {
                options
                    .field
                    .zip(options.new_field)
                    .zip(options.rename)
                    .map(|((old, new), rename)| (old, new, rename))
            } else {
                None
            };
            if let Some((old, new, rename)) = settings {
                tag.update("Properties", |props| {
                    if let Some(value) = props.remove(old) {
                        props.set(new, D::string(rename(value.as_str().unwrap_or_default())));
                    }
                });
            }
        }
        Rule::LegacyAbstractBlockPropertyFix
            if options.choice == Some(&id)
                || options.item_filter.is_some_and(|filter| filter(&id)) =>
        {
            if let Some(rewrite) = options.rewrite {
                tag.update("Properties", rewrite);
            }
        }
        _ => {}
    }
}

fn block_rename(target: Target, tag: &mut D, options: &Options<'_>) {
    let Some(rename) = options.rename else { return };
    match target {
        Target::BlockState => tag.update("Name", |name| {
            if let Some(id) = name.as_str() {
                *name = D::string(rename(id));
            }
        }),
        Target::BlockName => {
            if let Some(id) = tag.as_str() {
                *tag = D::string(rename(&namespaced(id)));
            }
        }
        Target::FlatBlockState => {
            if let Some(state) = tag.as_str() {
                let end = ['[', '{']
                    .into_iter()
                    .filter_map(|c| state.find(c))
                    .filter(|i| *i > 0)
                    .min()
                    .unwrap_or(state.len());
                let (name, suffix) = state.split_at(end);
                *tag = D::string(format!("{}{suffix}", rename(name)));
            }
        }
        _ => {}
    }
}

fn merge_terrain(tag: &mut D) {
    fn intermediate(status: &str) -> bool {
        matches!(status, "minecraft:noise" | "minecraft:surface")
    }
    fn change(tag: &mut D, field: &str) -> bool {
        let id = namespaced(
            tag.get(field)
                .and_then(D::as_str)
                .unwrap_or("minecraft:empty"),
        );
        let mid = intermediate(&id);
        let new = match id.as_ref() {
            "minecraft:carvers" => "minecraft:terrain",
            _ if mid => "minecraft:biomes",
            old => old,
        };
        tag.set(field, D::string(new));
        mid
    }
    let mid = change(tag, "Status");
    let target = tag
        .get_mut("below_zero_retrogen")
        .map(|retro| change(retro, "target_status"));
    if mid || target == Some(true) {
        tag.remove_fields(&["Heightmaps", "blending_data"]);
        tag.update("sections", |sections| {
            sections.each(|section| {
                if target != Some(false) || (section.int("Y", 0) as i8) < 0 {
                    section.remove("block_states");
                }
            })
        });
    }
}

const WOODS: &[&str] = &["acacia", "birch", "dark_oak", "jungle", "oak", "spruce"];

#[derive(Clone, Copy)]
enum Block {
    Other,
    Log,
    Leaf {
        name: usize,
        persistent: bool,
        distance: u8,
    },
}

struct Section {
    source: usize,
    palette: Vec<D>,
    blocks: Vec<Block>,
    indices: Vec<usize>,
    by_state: BTreeMap<(usize, bool, u8), usize>,
    bits: usize,
}

fn leaf_tag(name: usize, persistent: bool, distance: u8) -> D {
    D::compound([
        (
            "Name",
            D::string(format!("minecraft:{}_leaves", WOODS[name])),
        ),
        (
            "Properties",
            D::compound([
                ("persistent", D::string(persistent.to_string())),
                ("distance", D::string(distance.to_string())),
            ]),
        ),
    ])
}

fn bits_for(count: usize) -> usize {
    ((count.saturating_sub(1))
        .checked_ilog2()
        .map_or(0, |bits| bits + 1) as usize)
        .max(4)
}

impl Section {
    fn read(source: usize, tag: &D) -> Option<Self> {
        let mut palette = tag.list("Palette").to_vec();
        let mut blocks = Vec::with_capacity(palette.len());
        let mut by_state = BTreeMap::new();
        for (idx, state) in palette.iter_mut().enumerate() {
            let id = state
                .str("Name")
                .strip_prefix("minecraft:")
                .unwrap_or_default();
            let block = if let Some(name) = id
                .strip_suffix("_leaves")
                .and_then(|wood| WOODS.iter().position(|&w| wood == w))
            {
                let persistent = state
                    .get("Properties")
                    .is_some_and(|props| props.str("decayable") == "false");
                *state = leaf_tag(name, persistent, 7);
                by_state.insert((name, persistent, 7), idx);
                Block::Leaf {
                    name,
                    persistent,
                    distance: 7,
                }
            } else if id
                .strip_suffix("_log")
                .map(|wood| wood.strip_prefix("stripped_").unwrap_or(wood))
                .or_else(|| id.strip_suffix("_bark"))
                .is_some_and(|wood| WOODS.contains(&wood))
            {
                Block::Log
            } else {
                Block::Other
            };
            blocks.push(block);
        }
        if blocks.iter().all(|block| matches!(block, Block::Other)) {
            return None;
        }
        let bits = bits_for(palette.len());
        let raw = tag.get("BlockStates")?.as_longs()?;
        if bits > 32 || raw.len() != (4096 * bits).div_ceil(64) {
            return None;
        }
        let mask = (1_u64 << bits) - 1;
        let indices = (0..4096)
            .map(|position| {
                let index = position * bits;
                let start = index / 64;
                let offset = index % 64;
                let mut value = raw[start] as u64 >> offset;
                if offset + bits > 64 {
                    value |= (raw[start + 1] as u64) << (64 - offset);
                }
                (value & mask) as usize
            })
            .collect();
        Some(Self {
            source,
            palette,
            blocks,
            indices,
            by_state,
            bits,
        })
    }

    fn block(&self, index: usize) -> Block {
        self.blocks
            .get(self.indices[index])
            .copied()
            .unwrap_or(Block::Other)
    }

    fn set_distance(&mut self, index: usize, name: usize, persistent: bool, distance: u8) {
        let id = *self
            .by_state
            .entry((name, persistent, distance))
            .or_insert_with(|| {
                let id = self.palette.len();
                self.palette.push(leaf_tag(name, persistent, distance));
                self.blocks.push(Block::Leaf {
                    name,
                    persistent,
                    distance,
                });
                id
            });
        self.indices[index] = id;
        self.bits = self.bits.max(bits_for(id + 1));
    }

    fn write(self, tag: &mut D) {
        let mut raw = vec![0_u64; (4096 * self.bits).div_ceil(64)];
        for (position, value) in self.indices.into_iter().enumerate() {
            let index = position * self.bits;
            let word = index / 64;
            let offset = index % 64;
            raw[word] |= (value as u64) << offset;
            if offset + self.bits > 64 {
                raw[word + 1] |= (value as u64) >> (64 - offset);
            }
        }
        tag.set("Palette", D::List(self.palette));
        tag.set(
            "BlockStates",
            D::LongArray(raw.into_iter().map(|word| word as i64).collect()),
        );
    }
}

fn side_mask(x: i32, z: i32) -> i8 {
    match (x, z) {
        (0, 0) => -128,
        (_, 0) if x == 15 => 2,
        (_, 0) => 1,
        (0, 15) => 32,
        (15, 15) => 8,
        (_, 15) => 16,
        (0, _) => 64,
        (15, _) => 4,
        _ => 0,
    }
}

// New palette entries are allocated in the order Canvas visits the packed
// positions. Model the integer set's slot order to retain the same palette
// indices and packed words even when several kinds of leaves are adjacent.
struct PositionSet {
    slots: Vec<i32>,
    len: usize,
    zero: bool,
}

impl PositionSet {
    fn with_capacity(expected: usize) -> Self {
        let slots = expected
            .saturating_mul(4)
            .div_ceil(3)
            .next_power_of_two()
            .max(2);
        Self {
            slots: vec![0; slots],
            len: 0,
            zero: false,
        }
    }

    fn insert_slot(slots: &mut [i32], value: i32) -> bool {
        let mask = slots.len() - 1;
        let hash = (value as u32).wrapping_mul(0x9e37_79b9);
        let mut i = (hash ^ (hash >> 16)) as usize & mask;
        while slots[i] != 0 {
            if slots[i] == value {
                return false;
            }
            i = (i + 1) & mask;
        }
        slots[i] = value;
        true
    }

    fn insert(&mut self, value: i32) {
        let inserted = if value == 0 {
            !std::mem::replace(&mut self.zero, true)
        } else {
            Self::insert_slot(&mut self.slots, value)
        };
        if !inserted {
            return;
        }
        self.len += 1;
        let capacity = self.slots.len();
        if self.len > (capacity * 3).div_ceil(4).min(capacity - 1) {
            let mut grown = vec![0; capacity * 2];
            for value in self.slots.iter().rev().copied().filter(|n| *n != 0) {
                Self::insert_slot(&mut grown, value);
            }
            self.slots = grown;
        }
    }

    fn iter(&self) -> impl Iterator<Item = i32> + '_ {
        self.zero
            .then_some(0)
            .into_iter()
            .chain(self.slots.iter().rev().copied().filter(|n| *n != 0))
    }
}

fn leaves(level: &mut D) {
    let Some(D::List(raw)) = level.get_mut("Sections") else {
        return;
    };
    let mut sections: BTreeMap<i32, Section> = raw
        .iter()
        .enumerate()
        .filter_map(|(i, tag)| Section::read(i, tag).map(|data| (tag.int("Y", 0), data)))
        .collect();
    // The legacy chunk schema has at most sixteen ordinary section indices.
    // Insert them in integer-key map order before visiting the packed sections.
    let section_indices: std::collections::BTreeSet<_> =
        raw.iter().map(|tag| tag.int("Y", 0)).collect();
    let mut order = PositionSet::with_capacity(section_indices.len());
    for index in section_indices {
        order.insert(index);
    }
    let mut queue = PositionSet::with_capacity(16);
    let mut sides = 0;
    for section_y in order.iter() {
        let Some(section) = sections.get(&section_y) else {
            continue;
        };
        for index in 0..4096 {
            let x = (index & 15) as i32;
            let z = ((index >> 4) & 15) as i32;
            match section.block(index) {
                Block::Log if (0..16).contains(&section_y) => {
                    queue.insert((section_y << 12) | index as i32)
                }
                Block::Leaf { .. } => sides |= side_mask(x, z),
                _ => {}
            }
        }
    }
    for distance in 1..7 {
        let mut next = PositionSet::with_capacity(16);
        for position in queue.iter() {
            let (x, y, z) = (position & 15, (position >> 8) & 255, (position >> 4) & 15);
            for (dx, dy, dz) in [
                (-1, 0, 0),
                (1, 0, 0),
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
            ] {
                let (x, y, z) = (x + dx, y + dy, z + dz);
                if !(0..16).contains(&x) || !(0..256).contains(&y) || !(0..16).contains(&z) {
                    continue;
                }
                let Some(section) = sections.get_mut(&(y >> 4)) else {
                    continue;
                };
                let index = (((y & 15) << 8) | (z << 4) | x) as usize;
                if let Block::Leaf {
                    name,
                    persistent,
                    distance: old,
                } = section.block(index)
                    && old > distance
                {
                    section.set_distance(index, name, persistent, distance);
                    next.insert((y << 8) | (z << 4) | x);
                }
            }
        }
        queue = next;
        if queue.len == 0 {
            break;
        }
    }
    for section in sections.into_values() {
        if let Some(tag) = raw.get_mut(section.source) {
            section.write(tag);
        }
    }
    if sides != 0
        && let Some(data) = super::item::ensure_map(level, "UpgradeData")
    {
        data.set("Sides", D::Byte(data.int("Sides", 0) as i8 | sides));
    }
}
