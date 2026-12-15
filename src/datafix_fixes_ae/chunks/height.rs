use super::{
    D, bits_for, byte_values, int_values, long_values, overworld, packed, palette_at, tables,
};
use std::collections::{BTreeSet, HashSet};

const SURFACE_OR_LATER: &[&str] = &[
    "surface",
    "carvers",
    "liquid_carvers",
    "features",
    "light",
    "spawn",
    "heightmaps",
    "full",
];
const BEFORE_FEATURES: &[&str] = &[
    "minecraft:air",
    "minecraft:basalt",
    "minecraft:bedrock",
    "minecraft:blackstone",
    "minecraft:calcite",
    "minecraft:cave_air",
    "minecraft:coarse_dirt",
    "minecraft:crimson_nylium",
    "minecraft:dirt",
    "minecraft:end_stone",
    "minecraft:grass_block",
    "minecraft:gravel",
    "minecraft:ice",
    "minecraft:lava",
    "minecraft:mycelium",
    "minecraft:nether_wart_block",
    "minecraft:netherrack",
    "minecraft:orange_terracotta",
    "minecraft:packed_ice",
    "minecraft:podzol",
    "minecraft:powder_snow",
    "minecraft:red_sand",
    "minecraft:red_sandstone",
    "minecraft:sand",
    "minecraft:sandstone",
    "minecraft:snow_block",
    "minecraft:soul_sand",
    "minecraft:soul_soil",
    "minecraft:stone",
    "minecraft:terracotta",
    "minecraft:warped_nylium",
    "minecraft:warped_wart_block",
    "minecraft:water",
    "minecraft:white_terracotta",
];

fn air() -> D {
    D::compound([("Name", "minecraft:air".into())])
}

fn biome_container(ids: impl IntoIterator<Item = i32>) -> D {
    let mut known = Vec::new();
    let values: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let id = id & 255;
            known
                .iter()
                .position(|&value| value == id)
                .unwrap_or_else(|| {
                    known.push(id);
                    known.len() - 1
                })
        })
        .collect();
    let mut container = D::compound([(
        "palette",
        D::List(
            known
                .iter()
                .map(|id| {
                    tables::BIOME_IDS
                        .iter()
                        .find_map(|&(name, key)| (key == *id).then_some(name))
                        .unwrap_or("minecraft:plains")
                        .into()
                })
                .collect(),
        ),
    )]);
    let bits = bits_for(known.len());
    if bits > 0 {
        container.set("data", D::LongArray(packed(&values, bits, true)));
    }
    container
}

fn biome_sections(old: &[i32], overworld: bool) -> Vec<D> {
    let count = if overworld { 24 } else { 16 };
    match old.len() {
        1536 => old
            .as_chunks::<64>()
            .0
            .iter()
            .take(count)
            .map(|slice| biome_container(slice.iter().copied()))
            .collect(),
        1024 => {
            let mut sections = Vec::with_capacity(count);
            if overworld {
                sections.extend(vec![
                    biome_container(
                        old[..16].iter().copied().cycle().take(64)
                    );
                    4
                ]);
            }
            sections.extend(
                old.as_chunks::<64>()
                    .0
                    .iter()
                    .map(|slice| biome_container(slice.iter().copied())),
            );
            if overworld {
                sections.extend(vec![
                    biome_container(
                        old[1008..].iter().copied().cycle().take(64)
                    );
                    4
                ]);
            }
            sections
        }
        _ => vec![biome_container([1; 64]); count],
    }
}

fn update_sections(
    level: &mut D,
    biomes: &[D],
    min_y: i32,
    blocks: &mut HashSet<String>,
) -> Option<D> {
    let Some(D::List(sections)) = level.get_mut("Sections") else {
        return None;
    };
    let mut seen = BTreeSet::new();
    let mut bottom = None;
    let air_container = D::compound([("palette", D::List(vec![air()]))]);
    for section in sections.iter_mut() {
        let y = section.int("Y", 0);
        seen.insert(y);
        if let Some(biome) = biomes.get(y.wrapping_sub(min_y) as usize) {
            section.set("biomes", biome.clone());
        }
        let palette = section.remove("Palette");
        let data = section.remove("BlockStates");
        if let Some(D::List(entries)) = &palette {
            blocks.extend(entries.iter().map(|state| {
                state
                    .get("Name")
                    .and_then(D::as_str)
                    .unwrap_or("minecraft:air")
                    .to_owned()
            }));
        }
        let container = match (palette, data) {
            (Some(D::List(mut palette)), Some(data)) => {
                let mut container = D::compound([]);
                if palette.len() != 1 {
                    let estimated = long_values(&data).len() / 64;
                    if estimated > bits_for(palette.len()) && (1..=12).contains(&estimated) {
                        let minimum_size = (1 << (estimated - 1)) + 1;
                        palette.resize_with(minimum_size.max(palette.len()), air);
                    }
                    container.set("data", data);
                }
                container.set("palette", D::List(palette));
                container
            }
            _ => air_container.clone(),
        };
        if section.int("Y", i32::MAX) == 0 {
            bottom = Some(container.clone());
        }
        section.set("block_states", container);
    }
    for (index, biome) in biomes.iter().enumerate() {
        let y = index as i32 + min_y;
        if seen.insert(y) {
            sections.push(D::compound([
                ("Y", D::Int(y)),
                ("block_states", air_container.clone()),
                ("biomes", biome.clone()),
            ]));
        }
    }
    bottom
}

fn predict_status(level: &mut D, blocks: &HashSet<String>) {
    level.update("Status", |status| {
        let name = status.as_str().unwrap_or("empty");
        if SURFACE_OR_LATER.contains(&name) {
            return;
        }
        if blocks
            .iter()
            .any(|name| !BEFORE_FEATURES.contains(&name.as_str()))
        {
            *status = "liquid_carvers".into();
        } else if name == "noise" || blocks.iter().any(|name| name != "minecraft:air") {
            *status = "noise".into();
        } else if name == "biomes" {
            *status = "structure_references".into();
        }
    });
}

fn carving_masks(level: &mut D, count: usize, below: usize) {
    let mut masks = level
        .remove("CarvingMasks")
        .and_then(|value| {
            if let D::Compound(mask) = value {
                Some(mask)
            } else {
                None
            }
        })
        .unwrap_or_default();
    for mask in masks.values_mut() {
        let old = byte_values(mask).unwrap_or_default();
        let mut words = vec![0i64; 64 * count];
        for (word, bytes) in words.iter_mut().skip(64 * below).zip(old.chunks(8)) {
            let mut data = [0u8; 8];
            for (dst, &src) in data.iter_mut().zip(bytes) {
                *dst = src as u8;
            }
            *word = i64::from_le_bytes(data);
        }
        *mask = D::LongArray(words);
    }
    level.set("CarvingMasks", D::Compound(masks));
}

fn increase_height(level: &mut D) {
    level.update("Heightmaps", |maps| {
        for key in [
            "WORLD_SURFACE_WG",
            "WORLD_SURFACE",
            "WORLD_SURFACE_IGNORE_SNOW",
            "OCEAN_FLOOR_WG",
            "OCEAN_FLOOR",
            "MOTION_BLOCKING",
            "MOTION_BLOCKING_NO_LEAVES",
        ] {
            maps.update(key, |map| {
                *map = D::LongArray(
                    long_values(map)
                        .into_iter()
                        .map(|word| {
                            (0..63).step_by(9).fold(0, |acc, offset| {
                                let old = (word >> offset) & 511;
                                let new = if old == 0 { 0 } else { (old + 64).min(511) };
                                acc | (new << offset)
                            })
                        })
                        .collect(),
                );
            });
        }
    });
    for key in ["LiquidsToBeTicked", "PostProcessing", "ToBeTicked"] {
        let list = level.list(key);
        if list.len() == 24 {
            continue;
        }
        let empty = D::List(Vec::new());
        let mut padded = vec![empty.clone(); 4];
        padded.extend_from_slice(list);
        padded.extend(vec![empty; 4]);
        level.set(key, D::List(padded));
    }
    carving_masks(level, 24, 4);
    level.update("UpgradeData", |upgrade| {
        upgrade.update("Indices", |indices| {
            let shifted = indices
                .as_map()
                .into_iter()
                .flatten()
                .filter_map(|(key, value)| {
                    Some((
                        key.parse::<i32>().ok()?.wrapping_add(4).to_string(),
                        value.clone(),
                    ))
                })
                .collect();
            *indices = D::Compound(shifted);
        })
    });
}

fn retrogen(level: &mut D, bottom: Option<&D>) {
    let Some(status) = level.get("Status").cloned() else {
        return;
    };
    let name = status.as_str().unwrap_or("");
    if name == "empty" {
        return;
    }
    let old_noise = name == "noise" || SURFACE_OR_LATER.contains(&name);
    level.set(
        "blending_data",
        D::compound([("old_noise", old_noise.into())]),
    );
    let Some(bottom) = bottom else { return };
    let mut missing = vec![0u64; 4];
    let mut has_bedrock = name == "noise";
    for index in 0..256 {
        match palette_at(bottom, index).map(|state| state.string("Name")) {
            Some("minecraft:air") => missing[index / 64] |= 1 << (index % 64),
            Some("minecraft:bedrock") => has_bedrock = true,
            _ => {}
        }
    }
    if has_bedrock && missing.iter().any(|&word| word != u64::MAX) {
        while missing.last() == Some(&0) {
            missing.pop();
        }
        level.set(
            "below_zero_retrogen",
            D::compound([
                (
                    "target_status",
                    if name == "full" {
                        "heightmaps".into()
                    } else {
                        status
                    },
                ),
                (
                    "missing_bedrock",
                    D::LongArray(missing.into_iter().map(|word| word as i64).collect()),
                ),
            ]),
        );
        level.set("Status", "empty".into());
    }
    level.set("isLightOn", false.into());
}

pub(in super::super) fn height_and_biome(tag: &mut D) {
    let is_overworld = overworld(tag);
    let noise = tag
        .get("__context")
        .is_some_and(|ctx| ctx.string("generator") == "minecraft:noise");
    tag.update("Level", |level| {
        let old = level
            .remove("Biomes")
            .and_then(|value| int_values(&value))
            .unwrap_or_default();
        let biomes = biome_sections(&old, is_overworld);
        let mut blocks = HashSet::new();
        let bottom = update_sections(
            level,
            &biomes,
            if is_overworld { -4 } else { 0 },
            &mut blocks,
        );
        if !is_overworld {
            carving_masks(level, 16, 0);
            return;
        }
        predict_status(level, &blocks);
        if old.len() == 1536 {
            carving_masks(level, 24, 0);
            return;
        }
        increase_height(level);
        if noise {
            retrogen(level, bottom.as_ref());
        }
    });
}
