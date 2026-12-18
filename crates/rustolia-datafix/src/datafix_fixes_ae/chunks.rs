use super::{
    Dynamic as D,
    dynamic::{lookup, namespaced},
    tables,
};

mod height;
mod legacy_palette;

pub(super) use height::height_and_biome;
pub(super) use legacy_palette::paletted_storage;

fn bits_for(size: usize) -> usize {
    usize::BITS as usize - size.saturating_sub(1).leading_zeros() as usize
}

fn packed(values: &[usize], bits: usize, aligned: bool) -> Vec<i64> {
    let per_word = 64 / bits;
    let length = if aligned {
        values.len().div_ceil(per_word)
    } else {
        (values.len() * bits).div_ceil(64)
    };
    let mut words = vec![0u64; length];
    for (index, &value) in values.iter().enumerate() {
        let (word, shift) = if aligned {
            (index / per_word, index % per_word * bits)
        } else {
            (index * bits / 64, index * bits % 64)
        };
        words[word] |= (value as u64) << shift;
        if shift + bits > 64 {
            words[word + 1] |= (value as u64) >> (64 - shift);
        }
    }
    words.into_iter().map(|word| word as i64).collect()
}

fn long_values(tag: &D) -> Vec<i64> {
    match tag {
        D::LongArray(words) => words.clone(),
        D::ByteArray(words) => words.iter().map(|&value| value.into()).collect(),
        D::IntArray(words) => words.iter().map(|&value| value.into()).collect(),
        D::List(words) => words.iter().filter_map(D::as_i64).collect(),
        _ => Vec::new(),
    }
}

fn int_values(tag: &D) -> Option<Vec<i32>> {
    match tag {
        D::IntArray(values) => Some(values.clone()),
        D::ByteArray(values) => Some(values.iter().map(|&value| value.into()).collect()),
        D::LongArray(values) => Some(values.iter().map(|&value| value as i32).collect()),
        D::List(values) => values.iter().map(D::as_i32).collect(),
        _ => None,
    }
}

fn byte_values(tag: &D) -> Option<Vec<i8>> {
    if let D::ByteArray(bytes) = tag {
        Some(bytes.clone())
    } else {
        int_values(tag).map(|v| v.into_iter().map(|x| x as i8).collect())
    }
}

fn align_storage(tag: &mut D, size: usize, bits: usize) {
    let words = long_values(tag);
    if words.is_empty() || !(1..=32).contains(&bits) {
        *tag = D::LongArray(words);
        return;
    }
    let mask = (1u64 << bits) - 1;
    let word_at = |index| words.get(index).copied().unwrap_or_default() as u64;
    let values: Vec<_> = (0..size)
        .map(|index| {
            let start = index * bits;
            let base = start / 64;
            let shift = start % 64;
            let mut value = word_at(base) >> shift;
            if shift + bits > 64 {
                value |= word_at(base + 1) << (64 - shift);
            }
            (value & mask) as usize
        })
        .collect();
    *tag = D::LongArray(packed(&values, bits, true));
}

pub(super) fn align(tag: &mut D) {
    tag.update("Level", |level| {
        level.update("Sections", |sections| {
            sections.each(|section| {
                if let Some(palette) = section.get("Palette").and_then(D::as_list) {
                    let bits = bits_for(palette.len()).max(4);
                    if !bits.is_power_of_two() {
                        section.update("BlockStates", |states| align_storage(states, 4096, bits));
                    }
                }
            })
        });
        if let Some(maps) = level.get_mut("Heightmaps").and_then(D::as_map_mut) {
            for map in maps.values_mut() {
                align_storage(map, 256, 9);
            }
        }
    });
}

fn overworld(tag: &D) -> bool {
    tag.get("__context")
        .is_some_and(|context| context.string("dimension") == "minecraft:overworld")
}

pub(super) fn blending(tag: &mut D) {
    fn skip(status: &str) -> bool {
        [
            "minecraft:empty",
            "minecraft:structure_starts",
            "minecraft:structure_references",
            "minecraft:biomes",
        ]
        .contains(&namespaced(status).as_ref())
    }
    tag.remove("blending_data");
    if !overworld(tag) || tag.get("Status").is_none() {
        return;
    }
    let status = tag.get("Status").and_then(D::as_str).unwrap_or("empty");
    let (min, max) = if !skip(status) {
        (-4, 20)
    } else if tag.get("below_zero_retrogen").is_some_and(|data| {
        data.get("target_status")
            .and_then(D::as_str)
            .is_some_and(|status| !skip(status))
    }) {
        (0, 16)
    } else {
        return;
    };
    tag.set(
        "blending_data",
        D::compound([("min_section", D::Int(min)), ("max_section", D::Int(max))]),
    );
}

pub(super) fn blending_heights(tag: &mut D) {
    tag.update("blending_data", |data| {
        data.update("heights", |heights| {
            *heights = D::List(
                long_or_float_values(heights)
                    .into_iter()
                    .map(|height| {
                        let height = height.as_f64().unwrap_or(f64::MAX);
                        D::Float(if height == f64::MAX {
                            f32::MAX
                        } else {
                            height as f32
                        })
                    })
                    .collect(),
            );
        })
    });
}

fn long_or_float_values(tag: &D) -> Vec<D> {
    match tag {
        D::List(values) => values.clone(),
        D::ByteArray(values) => values.iter().copied().map(D::Byte).collect(),
        D::IntArray(values) => values.iter().copied().map(D::Int).collect(),
        D::LongArray(values) => values.iter().copied().map(D::Long).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn blending_dimension(tag: &mut D) {
    if !overworld(tag) {
        tag.remove("blending_data");
    }
}

pub(super) fn beds(tag: &mut D) {
    tag.update("Level", |level| {
        let mut entities = level.list("TileEntities").to_vec();
        let x = level.int("xPos", 0) << 4;
        let z = level.int("zPos", 0) << 4;
        for section in level.list("Sections") {
            let y = section.int("Y", 0) << 4;
            if let Some(blocks) = section.get("Blocks").and_then(int_values) {
                for (index, block) in blocks.into_iter().enumerate() {
                    if block & 255 != 26 {
                        continue;
                    }
                    entities.push(D::compound([
                        ("id", "minecraft:bed".into()),
                        ("color", D::Short(14)),
                        ("x", D::Int(x + (index as i32 & 15))),
                        ("y", D::Int(y + (index as i32 >> 8 & 15))),
                        ("z", D::Int(z + (index as i32 >> 4 & 15))),
                    ]));
                }
            }
        }
        if !entities.is_empty() {
            level.set("TileEntities", D::List(entities));
        }
    });
}

pub(super) fn biomes(tag: &mut D) {
    tag.update("Level", |level| {
        level.update("Biomes", |biomes| {
            if let Some(old) = int_values(biomes)
                && old.len() == 256
            {
                let slice: [i32; 16] = std::array::from_fn(|index| {
                    old[((index / 4 * 4 + 2) << 4) | (index % 4 * 4 + 2)]
                });
                *biomes = D::IntArray(slice.repeat(64));
            }
        })
    });
}

fn clear_light(tag: &mut D) {
    tag.update("sections", |sections| {
        sections.each(|section| {
            section.remove("BlockLight");
            section.remove("SkyLight");
        })
    });
}
pub(super) fn delete_ignored_light(tag: &mut D) {
    if !tag.boolean("isLightOn", false) {
        clear_light(tag);
    }
}
pub(super) fn delete_light(tag: &mut D) {
    tag.remove("isLightOn");
    clear_light(tag);
}
pub(super) fn remove_light(tag: &mut D) {
    tag.update("Level", |level| {
        level.remove("isLightOn");
    });
}

fn palette_at(container: &D, index: usize) -> Option<&D> {
    let palette = container.list("palette");
    if palette.len() <= 1 {
        return palette.first();
    }
    let bits = bits_for(palette.len()).max(4);
    let per_word = 64 / bits;
    let position = index / per_word;
    let data = container.get("data")?;
    let word = match data {
        D::LongArray(words) => *words.get(position)?,
        D::List(words) => words.get(position)?.as_i64()?,
        _ => return None,
    } as u64;
    let index = (word >> (index % per_word * bits)) & ((1u64 << bits) - 1);
    palette.get(index as usize)
}

fn liquid(state: Option<&D>) -> &str {
    let Some(state) = state else {
        return "minecraft:empty";
    };
    let props = state.get("Properties");
    let level = props.map_or(0, |props| props.int("level", 0));
    match state.string("Name") {
        "minecraft:water" if level != 0 => "minecraft:flowing_water",
        "minecraft:lava" if level != 0 => "minecraft:flowing_lava",
        name @ ("minecraft:water" | "minecraft:lava") => name,
        "minecraft:bubble_column"
        | "minecraft:kelp"
        | "minecraft:kelp_plant"
        | "minecraft:seagrass"
        | "minecraft:tall_seagrass" => "minecraft:water",
        _ if props.is_some_and(|p| p.boolean("waterlogged", false)) => "minecraft:water",
        _ => "minecraft:empty",
    }
}

fn ticks(level: &D, field: &str, min_y: i8, containers: &std::collections::BTreeMap<i32, &D>) -> D {
    let mut ticks = Vec::new();
    let base_x = level.int("xPos", 0) << 4;
    let base_z = level.int("zPos", 0) << 4;
    for (index, section) in level.list(field).iter().enumerate() {
        let section_y = (index as i32).wrapping_add(i32::from(min_y));
        for pos in long_or_float_values(section)
            .iter()
            .filter_map(D::as_i32)
            .map(|p| p as i16)
            .filter(|&p| p > 0)
        {
            let (x, y, z) = (pos & 15, pos >> 4 & 15, pos >> 8 & 15);
            let index = ((y << 8) | (z << 4) | x) as usize;
            let state = containers
                .get(&section_y)
                .and_then(|container| palette_at(container, index));
            let id = if field == "LiquidsToBeTicked" {
                liquid(state)
            } else {
                state
                    .and_then(|s| s.get("Name"))
                    .and_then(D::as_str)
                    .unwrap_or("minecraft:air")
            };
            ticks.push(D::compound([
                ("i", id.into()),
                ("x", D::Int(base_x + i32::from(x))),
                ("y", D::Int((section_y << 4) + i32::from(y))),
                ("z", D::Int(base_z + i32::from(z))),
                ("t", D::Int(0)),
                ("p", D::Int(0)),
            ]));
        }
    }
    D::List(ticks)
}

pub(super) fn proto_tick_list(tag: &mut D) {
    tag.update("Level", |level| {
        level.rename("LiquidTicks", "fluid_ticks");
        let mut min_y = 0;
        let mut containers = std::collections::BTreeMap::new();
        for section in level.list("Sections") {
            let y = section.int("Y", i32::MAX);
            if y == i32::MAX {
                continue;
            }
            if section.get("biomes").and_then(D::as_map).is_some() {
                min_y = min_y.min(y);
            }
            if let Some(container) = section.get("block_states") {
                containers.insert(y, container);
            }
        }
        let output = if level.get("TileTicks").and_then(D::as_list).is_none()
            && level.get("fluid_ticks").is_none()
        {
            Some((
                ticks(level, "ToBeTicked", min_y as i8, &containers),
                ticks(level, "LiquidsToBeTicked", min_y as i8, &containers),
            ))
        } else {
            None
        };
        level.update("yPos", |y| *y = D::Byte(min_y as i8));
        if let Some((blocks, fluids)) = output {
            level.remove("ToBeTicked");
            level.remove("LiquidsToBeTicked");
            level.set("TileTicks", blocks);
            level.set("fluid_ticks", fluids);
        }
    });
}

pub(super) fn rename(tag: &mut D) {
    let Some(level) = tag.get("Level").and_then(D::as_map).cloned() else {
        return;
    };
    tag.remove("Level");
    if let Some(root) = tag.as_map_mut() {
        root.extend(level);
    }
    tag.rename_fields(&[
        ("TileEntities", "block_entities"),
        ("TileTicks", "block_ticks"),
        ("Entities", "entities"),
        ("Sections", "sections"),
        ("Structures", "structures"),
    ]);
    tag.update("structures", |structures| {
        structures.rename("Starts", "starts")
    });
}

pub(super) fn status(tag: &mut D) {
    tag.update("Level", |level| {
        if level.string("Status") == "postprocessed" {
            level.set("Status", "fullchunk".into());
        }
    });
}

pub(super) fn status2(tag: &mut D) {
    tag.update("Level", |level| {
        let old = level.get("Status").and_then(D::as_str).unwrap_or("empty");
        let status = match old {
            "base" => "surface",
            "carved" => "carvers",
            "liquid_carved" => "liquid_carvers",
            "decorated" => "features",
            "lighted" => "light",
            "mobs_spawned" => "spawn",
            "finalized" => "heightmaps",
            "fullchunk" => "full",
            _ => "empty",
        };
        if status != old {
            level.set("Status", status.into());
        }
    });
}

pub(super) fn structure_templates(tag: &mut D) {
    let pairs = match tag.string("id") {
        "EndCity" => "ECP",
        "Mansion" => "WMP",
        "Igloo" => "Iglu",
        "Ocean_Ruin" => "ORP",
        _ => "",
    };
    tag.update("Children", |children| {
        if children.as_list().is_none() {
            *children = D::List(Vec::new());
        }
        if pairs.is_empty() {
            return;
        }
        children.each(|child| {
            if child.string("id") == pairs {
                let template = child.string("Template");
                let range = match pairs {
                    "ECP" => 0..3,
                    "WMP" => 3..7,
                    "Iglu" => 7..10,
                    _ => 10..tables::STRUCTURE_TEMPLATES.len(),
                };
                child.set(
                    "Template",
                    lookup(template, &tables::STRUCTURE_TEMPLATES[range]).into(),
                );
            }
        });
    });
}

pub(super) fn tickets(tag: &mut D) {
    tag.update("data", |data| {
        data.update("tickets", |tickets| {
            tickets.each(|ticket| {
                ticket.update("chunk_pos", |pos| {
                    let packed = pos.as_i64().unwrap_or_default();
                    *pos = D::IntArray(vec![packed as i32, (packed >> 32) as i32]);
                })
            })
        })
    });
}

pub(super) fn to_protochunk(tag: &mut D) {
    tag.update("Level", |level| {
        let terrain = level.boolean("TerrainPopulated", false);
        let light = level.boolean("LightPopulated", true);
        let status = if !terrain {
            "carved"
        } else if light {
            "mobs_spawned"
        } else {
            "decorated"
        };
        level.update("Biomes", |biomes| {
            if let Some(old) = byte_values(biomes) {
                let mut values = vec![0; 256];
                for (value, byte) in values.iter_mut().zip(old) {
                    *value = i32::from(byte as u8);
                }
                *biomes = D::IntArray(values);
            }
        });
        if let Some(ticks) = level.get("TileTicks").and_then(D::as_list) {
            let mut pending = vec![Vec::new(); 16];
            for tick in ticks {
                let (x, y, z) = (tick.int("x", 0), tick.int("y", 0), tick.int("z", 0));
                if let Some(section) = pending.get_mut((y >> 4) as usize) {
                    section.push(D::Short(
                        ((x & 15) | ((y & 15) << 4) | ((z & 15) << 8)) as i16,
                    ));
                }
            }
            level.remove("TileTicks");
            level.set(
                "ToBeTicked",
                D::List(pending.into_iter().map(D::List).collect()),
            );
        }
        level.set("Status", status.into());
        level.set("hasLegacyStructureData", true.into());
    });
}
