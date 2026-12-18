use std::collections::{BTreeMap, BTreeSet};

use super::{
    MapTag, Tag,
    ir::{Fields, map, namespaced},
    names,
};

const SURFACE_STATUSES: &[&str] = &[
    "surface",
    "carvers",
    "liquid_carvers",
    "features",
    "light",
    "spawn",
    "heightmaps",
    "full",
];
const HEIGHTMAPS: &[&str] = &[
    "WORLD_SURFACE_WG",
    "WORLD_SURFACE",
    "WORLD_SURFACE_IGNORE_SNOW",
    "OCEAN_FLOOR_WG",
    "OCEAN_FLOOR",
    "MOTION_BLOCKING",
    "MOTION_BLOCKING_NO_LEAVES",
];

pub(super) fn volume_biomes(root: &mut MapTag) {
    let Some(level) = root.map_mut("Level") else {
        return;
    };
    let Some(Tag::IntArray(biomes)) = level.get("Biomes") else {
        return;
    };
    if biomes.len() == 256 {
        let surface: Vec<_> = (0..4)
            .flat_map(|z| (0..4).map(move |x| biomes[(z * 4 + 2) * 16 + x * 4 + 2]))
            .collect();
        level.put("Biomes", Tag::IntArray(surface.repeat(64)));
    }
}

fn bits_for(len: usize) -> usize {
    (usize::BITS - len.saturating_sub(1).leading_zeros()) as usize
}

fn mask(bits: usize) -> u64 {
    u64::MAX >> (64 - bits)
}

fn pack(values: impl Iterator<Item = u64>, bits: usize, len: usize) -> Vec<i64> {
    let per_word = 64 / bits;
    let mut output = vec![0; len.div_ceil(per_word)];
    for (index, value) in values.enumerate() {
        output[index / per_word] |= (value << ((index % per_word) * bits)) as i64;
    }
    output
}

fn padded_at(data: &[i64], bits: usize, index: usize) -> Option<u64> {
    let per_word = 64 / bits;
    let word = *data.get(index / per_word)? as u64;
    Some((word >> ((index % per_word) * bits)) & mask(bits))
}

fn repack_dense(data: &[i64], bits: usize, count: usize) -> Option<Vec<i64>> {
    if data.len() < (count * bits).div_ceil(64) {
        return None;
    }
    let values = (0..count).map(|index| {
        let offset = index * bits;
        let word = offset / 64;
        let shift = offset % 64;
        let mut value = (data[word] as u64) >> shift;
        if shift + bits > 64 {
            value |= (data[word + 1] as u64) << (64 - shift);
        }
        value & mask(bits)
    });
    Some(pack(values, bits, count))
}

pub(super) fn pad_storage(root: &mut MapTag) {
    let Some(level) = root.map_mut("Level") else {
        return;
    };
    for section in level.maps("Sections") {
        let Some(palette) = section.list("Palette") else {
            continue;
        };
        let bits = bits_for(palette.len()).max(4);
        if !bits.is_power_of_two()
            && let Some(Tag::LongArray(data)) = section.get_mut("BlockStates")
            && let Some(padded) = repack_dense(data, bits, 4096)
        {
            *data = padded;
        }
    }
    if let Some(heightmaps) = level.map_mut("Heightmaps") {
        for heightmap in heightmaps.values_mut() {
            if let Tag::LongArray(data) = heightmap
                && let Some(padded) = repack_dense(data, 9, 256)
            {
                *data = padded;
            }
        }
    }
}

fn palette(values: Vec<Tag>, data: Option<Vec<i64>>) -> MapTag {
    let mut ret = map([("palette", Tag::List(values))]);
    if let Some(data) = data {
        ret.put("data", Tag::LongArray(data));
    }
    ret
}

fn biome_palette(biomes: &[i32], offset: usize, repeat_surface: bool) -> MapTag {
    let mut order = Vec::new();
    let indices: Vec<_> = (0..64)
        .map(|index| {
            let id = biomes[offset + if repeat_surface { index % 16 } else { index }];
            if let Some(index) = order.iter().position(|&old| old == id) {
                index as u64
            } else {
                let index = order.len();
                order.push(id);
                index as u64
            }
        })
        .collect();
    let bits = bits_for(order.len());
    let values = order
        .into_iter()
        .map(|id| names::legacy_biome(id).into())
        .collect();
    palette(
        values,
        (bits != 0).then(|| pack(indices.into_iter(), bits, 64)),
    )
}

fn empty_blocks() -> MapTag {
    palette(vec![map([("Name", "minecraft:air".into())]).into()], None)
}

fn block_state(container: &MapTag, index: usize) -> Option<&MapTag> {
    let palette = container.list("palette")?;
    if palette.len() == 1 {
        return palette.first()?.as_map();
    }
    let Tag::LongArray(words) = container.get("data")? else {
        return None;
    };
    let entry = padded_at(words, bits_for(palette.len()).max(4), index)?;
    palette.get(entry as usize)?.as_map()
}

fn repair_storage(words: Vec<i64>, entries: usize) -> Vec<i64> {
    if words.is_empty() {
        return words;
    }
    let target_bits = bits_for(entries).max(4);
    let old_bits = 64 / 4096_usize.div_ceil(words.len());
    if old_bits == 0 || target_bits == old_bits || 4096_usize.div_ceil(64 / old_bits) != words.len()
    {
        return words;
    }
    let values: Vec<_> = (0..4096)
        .filter_map(|index| padded_at(&words, old_bits, index))
        .collect();
    if values.len() == 4096 && values.iter().all(|&value| value <= mask(target_bits)) {
        pack(values.into_iter(), target_bits, 4096)
    } else {
        words
    }
}

fn section_blocks(section: &mut MapTag, identifiers: &mut BTreeSet<String>) -> MapTag {
    let palette_tag = section.remove("Palette");
    let words = section.remove("BlockStates");
    if let Some(Tag::List(entries)) = palette_tag {
        identifiers.extend(
            entries
                .iter()
                .filter_map(Tag::as_map)
                .map(|state| state.str("Name").unwrap_or("minecraft:air").to_owned()),
        );
        if let Some(Tag::LongArray(words)) = words {
            let words = (entries.len() != 1).then(|| repair_storage(words, entries.len()));
            return palette(entries, words);
        }
    }
    empty_blocks()
}

pub(super) fn change_height(root: &mut MapTag) {
    let context = root.map("__context");
    let overworld = context.and_then(|ctx| ctx.str("dimension")) == Some("minecraft:overworld");
    let noise = context.and_then(|ctx| ctx.str("generator")) == Some("minecraft:noise");
    let Some(level) = root.map_mut("Level") else {
        return;
    };
    let min_y = if overworld { -4 } else { 0 };
    let count = if overworld { 24 } else { 16 };
    let old_biomes = level.remove("Biomes");
    let mut extended = false;
    let biomes: Vec<_> = (0..count)
        .map(|index| match &old_biomes {
            Some(Tag::IntArray(old)) if old.len() == 1536 => {
                extended = true;
                biome_palette(old, index * 64, false)
            }
            Some(Tag::IntArray(old)) if old.len() == 1024 => {
                let y = index as i32 + min_y;
                match y {
                    ..0 => biome_palette(old, 0, true),
                    16.. => biome_palette(old, 1008, true),
                    _ => biome_palette(old, y as usize * 64, false),
                }
            }
            _ => palette(vec!["minecraft:plains".into()], None),
        })
        .collect();

    let mut sections = match level.remove("Sections") {
        Some(Tag::List(list)) => list,
        _ => Vec::new(),
    };
    let mut seen = BTreeSet::new();
    let mut blocks = BTreeSet::new();
    let mut bottom = None;
    for section in sections.iter_mut().filter_map(Tag::as_map_mut) {
        let y = section.int("Y");
        seen.insert(y);
        if let Some(biomes) = biomes.get(y.wrapping_sub(min_y) as usize) {
            section.put("biomes", biomes.clone());
        }
        let block_states = section_blocks(section, &mut blocks);
        if section.get("Y").and_then(Tag::nbt_int) == Some(0) {
            bottom = Some(block_states.clone());
        }
        section.put("block_states", block_states);
    }
    for (index, biomes) in biomes.into_iter().enumerate() {
        let y = index as i32 + min_y;
        if seen.insert(y) {
            sections.push(
                map([
                    ("Y", Tag::Byte(y as i8)),
                    ("block_states", empty_blocks().into()),
                    ("biomes", biomes.into()),
                ])
                .into(),
            );
        }
    }
    level.put("Sections", Tag::List(sections));

    let status = level.str("Status").unwrap_or("empty");
    if !SURFACE_STATUSES.contains(&status) {
        blocks.remove("minecraft:air");
        let status = if blocks
            .iter()
            .any(|id| !names::EARLY_TERRAIN.contains(&id.as_str()))
        {
            "liquid_carvers"
        } else if status == "noise" || !blocks.is_empty() {
            "noise"
        } else if status == "biomes" {
            "structure_references"
        } else {
            status
        };
        level.put("Status", status.to_owned());
    }

    let offset = if overworld && !extended { 4 } else { 0 };
    pad_carving_masks(level, count, offset);
    if offset == 0 {
        return;
    }
    offset_heightmaps(level);
    for key in [
        "Lights",
        "LiquidsToBeTicked",
        "PostProcessing",
        "ToBeTicked",
    ] {
        if let Some(list) = level.get_mut(key).and_then(Tag::as_list_mut)
            && list.len() != 24
        {
            list.splice(..0, (0..4).map(|_| Tag::List(Vec::new())));
            list.extend((0..4).map(|_| Tag::List(Vec::new())));
        }
    }
    if let Some(indices) = level
        .map_mut("UpgradeData")
        .and_then(|data| data.map_mut("Indices"))
    {
        *indices = std::mem::take(indices)
            .into_iter()
            .map(|(key, value)| {
                (
                    key.parse::<i32>()
                        .ok()
                        .map_or(key, |number| number.wrapping_add(4).to_string()),
                    value,
                )
            })
            .collect();
    }
    if noise {
        retrogen(level, bottom.as_ref());
    }
}

fn pad_carving_masks(level: &mut MapTag, count: usize, offset: usize) {
    for tag in level.map_or_insert("CarvingMasks").values_mut() {
        if let Tag::ByteArray(bytes) = tag {
            let mut padded = vec![0; count * 64];
            for (target, source) in padded[offset * 64..].iter_mut().zip(bytes.chunks(8)) {
                let mut word = [0; 8];
                word[..source.len()].copy_from_slice(source);
                *target = i64::from_le_bytes(word);
            }
            *tag = Tag::LongArray(padded);
        }
    }
}

fn offset_heightmaps(level: &mut MapTag) {
    let Some(heightmaps) = level.map_mut("Heightmaps") else {
        return;
    };
    for key in HEIGHTMAPS {
        if let Some(Tag::LongArray(words)) = heightmaps.get_mut(*key) {
            for word in words {
                let mut updated = 0;
                for bit in (0..=55).step_by(9) {
                    let value = (*word >> bit) & 511;
                    if value != 0 {
                        updated |= (value + 64).min(511) << bit;
                    }
                }
                *word = updated;
            }
        }
    }
}

fn retrogen(level: &mut MapTag, bottom: Option<&MapTag>) {
    let Some(status) = level
        .str("Status")
        .filter(|&status| status != "empty")
        .map(str::to_owned)
    else {
        return;
    };
    let old_noise = status == "noise" || SURFACE_STATUSES.contains(&status.as_str());
    level.put(
        "blending_data",
        map([("old_noise", Tag::Byte(i8::from(old_noise)))]),
    );
    let Some(bottom) = bottom else { return };
    let mut missing = vec![0_i64; 4];
    let mut bedrock = status == "noise";
    for index in 0..256 {
        match block_state(bottom, index)
            .and_then(|state| state.str("Name").or(Some("minecraft:air")))
        {
            Some("minecraft:bedrock") => bedrock = true,
            Some("minecraft:air") => missing[index / 64] |= 1 << (index % 64),
            _ => {}
        }
    }
    if bedrock && missing.iter().any(|&word| word != -1) {
        while missing.last() == Some(&0) {
            missing.pop();
        }
        let target = if status == "full" {
            "heightmaps"
        } else {
            &status
        };
        level.put(
            "below_zero_retrogen",
            map([
                ("target_status", target.into()),
                ("missing_bedrock", Tag::LongArray(missing)),
            ]),
        );
        level.put("Status", "empty");
    }
    level.put("isLightOn", Tag::Byte(0));
}

pub(super) fn migrate_ticks(root: &mut MapTag) {
    let Some(level) = root.map_mut("Level") else {
        return;
    };
    if level.map("LiquidTicks").is_some() {
        level.rename("LiquidTicks", "fluid_ticks");
    }

    let sections: BTreeMap<_, _> = level
        .list("Sections")
        .into_iter()
        .flatten()
        .filter_map(Tag::as_map)
        .map(|section| (section.int("Y"), section))
        .collect();
    let min_y = sections
        .iter()
        .filter(|(_, section)| section.contains_key("biomes"))
        .map(|(&y, _)| y)
        .min()
        .unwrap_or_default()
        .min(0);
    if level.contains_key("fluid_ticks") || level.contains_key("TileTicks") {
        level.put("yPos", Tag::Byte(min_y as i8));
        return;
    }

    let x = level.int("xPos") << 4;
    let z = level.int("zPos") << 4;
    let migrate = |source, fluid| {
        let mut ticks = Vec::new();
        for (index, layer) in level.list(source).into_iter().flatten().enumerate() {
            let y = min_y.wrapping_add(index as i32);
            let container = sections
                .get(&y)
                .and_then(|section| section.map("block_states"));
            for index in layer
                .as_list()
                .into_iter()
                .flatten()
                .filter_map(Tag::nbt_int)
            {
                let index = (index & 0xffff) as usize;
                let state = container.and_then(|palette| block_state(palette, index));
                let id = if fluid {
                    fluid_id(state)
                } else {
                    state
                        .and_then(|state| state.str("Name"))
                        .unwrap_or("minecraft:air")
                };
                ticks.push(
                    map([
                        ("i", id.into()),
                        ("x", Tag::Int(x | (index & 15) as i32)),
                        ("y", Tag::Int((y << 4) | ((index >> 8) & 15) as i32)),
                        ("z", Tag::Int(z | ((index >> 4) & 15) as i32)),
                        ("t", Tag::Int(0)),
                        ("p", Tag::Int(0)),
                    ])
                    .into(),
                );
            }
        }
        Tag::List(ticks)
    };
    let fluids = migrate("LiquidsToBeTicked", true);
    let blocks = migrate("ToBeTicked", false);
    level.put("yPos", Tag::Byte(min_y as i8));
    level.remove("LiquidsToBeTicked");
    level.remove("ToBeTicked");
    level.put("fluid_ticks", fluids);
    level.put("TileTicks", blocks);
}

fn fluid_id(state: Option<&MapTag>) -> &'static str {
    let Some(state) = state else {
        return "minecraft:empty";
    };
    let properties = state.map("Properties");
    let source = properties.and_then(|p| p.str("level")) == Some("0");
    match state.str("Name") {
        Some("minecraft:water") if source => "minecraft:water",
        Some("minecraft:water") => "minecraft:flowing_water",
        Some("minecraft:lava") if source => "minecraft:lava",
        Some("minecraft:lava") => "minecraft:flowing_lava",
        Some(
            "minecraft:bubble_column"
            | "minecraft:kelp"
            | "minecraft:kelp_plant"
            | "minecraft:seagrass"
            | "minecraft:tall_seagrass",
        ) => "minecraft:water",
        _ if properties.and_then(|p| p.str("waterlogged")) == Some("true") => "minecraft:water",
        _ => "minecraft:empty",
    }
}

pub(super) fn flatten(root: &mut MapTag) {
    if !matches!(root.get("Level"), Some(Tag::Compound(_))) {
        return;
    }
    let Some(Tag::Compound(mut level)) = root.remove("Level") else {
        return;
    };
    for (key, value) in std::mem::take(root) {
        level.entry(key).or_insert(value);
    }
    for (old, new) in [
        ("TileEntities", "block_entities"),
        ("TileTicks", "block_ticks"),
        ("Entities", "entities"),
        ("Sections", "sections"),
        ("Structures", "structures"),
    ] {
        level.rename(old, new);
    }
    if let Some(structures) = level.map_mut("structures") {
        structures.rename("Starts", "starts");
    }
    *root = level;
}

pub(super) fn neighbor_ticks(root: &mut MapTag) {
    let (x, z) = (root.int("xPos"), root.int("zPos"));
    for (from, to) in [
        ("block_ticks", "neighbor_block_ticks"),
        ("fluid_ticks", "neighbor_fluid_ticks"),
    ] {
        let moved: Vec<_> = root
            .list(from)
            .into_iter()
            .flatten()
            .filter_map(Tag::as_map)
            .filter(|tick| {
                x.abs_diff(tick.int("x") >> 4)
                    .max(z.abs_diff(tick.int("z") >> 4))
                    == 1
            })
            .cloned()
            .map(Tag::Compound)
            .collect();
        if !moved.is_empty() {
            root.map_or_insert("UpgradeData").put(to, Tag::List(moved));
        }
    }
}

pub(super) fn is_overworld(root: &MapTag) -> bool {
    root.map("__context").and_then(|ctx| ctx.str("dimension")) == Some("minecraft:overworld")
}

pub(super) fn blending(root: &mut MapTag) {
    const SKIP: &[&str] = &[
        "minecraft:empty",
        "minecraft:structure_starts",
        "minecraft:structure_references",
        "minecraft:biomes",
    ];
    root.remove("blending_data");
    if !is_overworld(root) {
        return;
    }
    let Some(status) = root.str("Status").map(namespaced) else {
        return;
    };
    let min = if !SKIP.contains(&status.as_ref()) {
        -4
    } else if root
        .map("below_zero_retrogen")
        .and_then(|retrogen| retrogen.str("target_status"))
        .is_some_and(|status| !SKIP.contains(&namespaced(status).as_ref()))
    {
        0
    } else {
        return;
    };
    root.put(
        "blending_data",
        map([
            ("min_section", Tag::Int(min)),
            ("max_section", Tag::Int(if min == 0 { 16 } else { 20 })),
        ]),
    );
}

pub(super) fn remove_section_light(root: &mut MapTag) {
    for section in root.maps("sections") {
        section.remove("BlockLight");
        section.remove("SkyLight");
    }
}

type BiomeVariants = &'static [(&'static [&'static str], &'static str)];
fn structure_variants(id: &str) -> Option<(&'static str, BiomeVariants)> {
    Some(match id {
        "mineshaft" => (
            "minecraft:mineshaft",
            &[(
                &[
                    "minecraft:badlands",
                    "minecraft:eroded_badlands",
                    "minecraft:wooded_badlands",
                ],
                "minecraft:mineshaft_mesa",
            )],
        ),
        "shipwreck" => (
            "minecraft:shipwreck",
            &[(
                &["minecraft:beach", "minecraft:snowy_beach"],
                "minecraft:shipwreck_beached",
            )],
        ),
        "ocean_ruin" => (
            "minecraft:ocean_ruin_cold",
            &[(
                &[
                    "minecraft:warm_ocean",
                    "minecraft:lukewarm_ocean",
                    "minecraft:deep_lukewarm_ocean",
                ],
                "minecraft:ocean_ruin_warm",
            )],
        ),
        "village" => (
            "minecraft:village_plains",
            &[
                (&["minecraft:desert"], "minecraft:village_desert"),
                (&["minecraft:savanna"], "minecraft:village_savanna"),
                (&["minecraft:snowy_plains"], "minecraft:village_snowy"),
                (&["minecraft:taiga"], "minecraft:village_taiga"),
            ],
        ),
        "ruined_portal" => (
            "minecraft:ruined_portal",
            &[
                (&["minecraft:desert"], "minecraft:ruined_portal_desert"),
                (
                    &[
                        "minecraft:badlands",
                        "minecraft:eroded_badlands",
                        "minecraft:wooded_badlands",
                        "minecraft:windswept_hills",
                        "minecraft:windswept_forest",
                        "minecraft:windswept_gravelly_hills",
                        "minecraft:savanna_plateau",
                        "minecraft:windswept_savanna",
                        "minecraft:stony_shore",
                        "minecraft:meadow",
                        "minecraft:frozen_peaks",
                        "minecraft:jagged_peaks",
                        "minecraft:stony_peaks",
                        "minecraft:snowy_slopes",
                    ],
                    "minecraft:ruined_portal_mountain",
                ),
                (
                    &[
                        "minecraft:bamboo_jungle",
                        "minecraft:jungle",
                        "minecraft:sparse_jungle",
                    ],
                    "minecraft:ruined_portal_jungle",
                ),
                (
                    &[
                        "minecraft:deep_frozen_ocean",
                        "minecraft:deep_cold_ocean",
                        "minecraft:deep_ocean",
                        "minecraft:deep_lukewarm_ocean",
                        "minecraft:frozen_ocean",
                        "minecraft:ocean",
                        "minecraft:cold_ocean",
                        "minecraft:lukewarm_ocean",
                        "minecraft:warm_ocean",
                    ],
                    "minecraft:ruined_portal_ocean",
                ),
            ],
        ),
        "pillager_outpost" => ("minecraft:pillager_outpost", &[]),
        "mansion" => ("minecraft:mansion", &[]),
        "jungle_pyramid" => ("minecraft:jungle_pyramid", &[]),
        "desert_pyramid" => ("minecraft:desert_pyramid", &[]),
        "igloo" => ("minecraft:igloo", &[]),
        "swamp_hut" => ("minecraft:swamp_hut", &[]),
        "stronghold" => ("minecraft:stronghold", &[]),
        "monument" => ("minecraft:monument", &[]),
        "fortress" => ("minecraft:fortress", &[]),
        "endcity" => ("minecraft:end_city", &[]),
        "buried_treasure" => ("minecraft:buried_treasure", &[]),
        "nether_fossil" => ("minecraft:nether_fossil", &[]),
        "bastion_remnant" => ("minecraft:bastion_remnant", &[]),
        _ => return None,
    })
}

fn structure_name(id: &str, biomes: &BTreeMap<String, usize>) -> Option<&'static str> {
    let (fallback, variants) = structure_variants(&id.to_ascii_lowercase())?;
    variants
        .iter()
        .map(|(names, id)| {
            let count = names
                .iter()
                .filter_map(|&name| biomes.get(name))
                .sum::<usize>();
            // Fastutil walks its default 32-slot string hash table in reverse order.
            let hash = id.bytes().fold(0_u32, |hash, byte| {
                hash.wrapping_mul(31).wrapping_add(u32::from(byte))
            });
            let hash = hash.wrapping_mul(0x9e37_79b9);
            (count, (hash ^ (hash >> 16)) & 31, *id)
        })
        .filter(|(count, _, _)| *count != 0)
        .max()
        .map_or(Some(fallback), |(_, _, id)| Some(id))
}

pub(super) fn remap_structures(root: &mut MapTag) {
    if root.map("structures").is_none_or(MapTag::is_empty) {
        return;
    }
    let mut biomes = BTreeMap::new();
    for section in root
        .list("sections")
        .into_iter()
        .flatten()
        .filter_map(Tag::as_map)
    {
        for biome in section
            .map("biomes")
            .and_then(|map| map.list("palette"))
            .into_iter()
            .flatten()
            .filter_map(Tag::as_str)
        {
            *biomes.entry(biome.to_owned()).or_default() += 1;
        }
    }
    let Some(structures) = root.map_mut("structures") else {
        return;
    };
    if let Some(starts) = structures.map_mut("starts") {
        *starts = std::mem::take(starts)
            .into_iter()
            .filter_map(|(key, value)| {
                let Tag::Compound(mut start) = value else {
                    return None;
                };
                if start.str("id").unwrap_or("INVALID") == "INVALID" {
                    return None;
                }
                let id = structure_name(&key, &biomes)?;
                start.put("id", id);
                Some((id.into(), start.into()))
            })
            .collect();
    }
    if let Some(references) = structures.map_mut("References") {
        *references = std::mem::take(references)
            .into_iter()
            .filter_map(|(key, value)| {
                let Tag::LongArray(array) = value else {
                    return None;
                };
                if array.is_empty() {
                    return None;
                }
                Some((structure_name(&key, &biomes)?.into(), Tag::LongArray(array)))
            })
            .collect();
    }
}
