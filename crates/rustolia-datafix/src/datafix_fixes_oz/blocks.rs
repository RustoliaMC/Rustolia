use super::dynamic::{lookup, namespaced};
use super::{Dynamic as D, FixOptions, MapTag, Node, snbt, tables};

pub(super) fn overreaching_ticks(chunk: &mut D) {
    let chunk_x = chunk.int("xPos", 0);
    let chunk_z = chunk.int("zPos", 0);
    let mut upgrades = chunk.map_or_empty("UpgradeData");
    let mut changed = false;
    for (field, target) in [
        ("block_ticks", "neighbor_block_ticks"),
        ("fluid_ticks", "neighbor_fluid_ticks"),
    ] {
        let ticks: Vec<D> = chunk
            .list(field)
            .iter()
            .filter(|tick| {
                let dx = chunk_x.wrapping_sub(tick.int("x", 0) >> 4).wrapping_abs();
                let dz = chunk_z.wrapping_sub(tick.int("z", 0) >> 4).wrapping_abs();
                (dx != 0 || dz != 0) && dx <= 1 && dz <= 1
            })
            .cloned()
            .collect();
        if !ticks.is_empty() {
            upgrades.set(target, D::List(ticks));
            changed = true;
        }
    }
    if changed {
        chunk.set("UpgradeData", upgrades);
    }
}

pub(super) fn redstone(tag: &mut D) {
    if tag.string("Name") != "minecraft:redstone_wire" {
        return;
    }
    tag.update("Properties", |p| {
        let directions = ["east", "west", "north", "south"];
        let connected =
            directions.map(|dir| p.get(dir).and_then(D::as_str).unwrap_or("none") != "none");
        let [east, west, north, south] = connected;
        for ((direction, connected), perpendicular) in directions.into_iter().zip(connected).zip([
            north || south,
            north || south,
            east || west,
            east || west,
        ]) {
            p.update(direction, |v| {
                if !connected && !perpendicular {
                    *v = "side".into();
                } else if v.as_str().is_none() {
                    *v = "none".into();
                }
            });
        }
    });
}

pub(super) fn remap_status(tag: &mut D, opts: &FixOptions<'_>) {
    let remap = |v: &mut D| {
        v.edit_string(|s| {
            opts.rename(
                &namespaced(s),
                &[
                    ("minecraft:liquid_carvers", "minecraft:carvers"),
                    ("minecraft:heightmaps", "minecraft:spawn"),
                ],
            )
            .into()
        })
    };
    tag.update("Status", remap);
    tag.update("below_zero_retrogen", |retrogen| {
        retrogen.update("target_status", remap)
    });
}

pub(super) fn remove_block_entity(node: Node, tag: &mut D, opts: &FixOptions<'_>) {
    let ids = opts.ids.unwrap_or(if opts.legacy {
        &["minecraft:noteblock", "minecraft:flower_pot"]
    } else {
        &["minecraft:bed"]
    });
    let drop_entity = |v: &D| ids.contains(&namespaced(v.string("id")).as_ref());
    let remove_field = |parent: &mut D, field| {
        if parent.get(field).is_some_and(drop_entity) {
            parent.remove(field);
        }
    };
    match node {
        Node::ItemStack if opts.legacy => {
            tag.update("tag", |item| remove_field(item, "BlockEntityTag"))
        }
        Node::ItemStack => tag.update("components", |item| {
            remove_field(item, "minecraft:block_entity_data")
        }),
        Node::Entity if tag.id_is("minecraft:falling_block") => remove_field(tag, "TileEntityData"),
        Node::Structure => tag.update("blocks", |blocks| {
            blocks.each(|block| remove_field(block, "nbt"))
        }),
        Node::Chunk if !opts.legacy => {
            let level_id = tag
                .path(&["__context", "level_identifier"])
                .and_then(D::as_str)
                .map(str::to_owned);
            tag.update("block_entities", |entities| {
                if let Some(list) = entities.as_list_mut() {
                    list.retain(|v| {
                        let drop = drop_entity(v);
                        if drop
                            && let (Some(notify), Some(level), Some(x), Some(y), Some(z)) = (
                                opts.block_entity_removed,
                                level_id.as_deref(),
                                v.get("x").and_then(D::as_i32),
                                v.get("y").and_then(D::as_i32),
                                v.get("z").and_then(D::as_i32),
                            )
                        {
                            let persistent = v.map_or_empty("PublicBukkitValues");
                            if let Some(values) = persistent.as_map() {
                                notify(level, &namespaced(v.string("id")), [x, y, z], values);
                            }
                        }
                        !drop
                    });
                }
            });
        }
        _ => {}
    }
}

pub(super) fn empty_brushable(tag: &mut D) {
    if tag.id_is("minecraft:brushable_block")
        && tag.get("item").is_some_and(|item| {
            let id = item
                .get("id")
                .and_then(D::as_str)
                .unwrap_or("minecraft:air");
            namespaced(id) == "minecraft:air" || item.int("count", 0) == 0
        })
    {
        tag.remove("item");
    }
}

pub(super) fn rename_enchantments(tag: &mut D, opts: &FixOptions<'_>) {
    tag.update("tag", |data| {
        for field in ["Enchantments", "StoredEnchantments"] {
            data.update(field, |list| {
                list.each(|entry| {
                    entry.update("id", |id| {
                        id.edit_string(|old| {
                            let normalized = namespaced(old);
                            let new = opts.rename(
                                &normalized,
                                &[("minecraft:sweeping", "minecraft:sweeping_edge")],
                            );
                            if new == normalized {
                                old.into()
                            } else {
                                new.into()
                            }
                        })
                    });
                })
            });
        }
    });
}

pub(super) fn rename_legacy_block(node: Node, tag: &mut D, renames: &[(&str, &str)]) {
    match node {
        Node::BlockName => tag.edit_string(|s| lookup(&namespaced(s), renames).into()),
        Node::FlatBlockState => tag.edit_string(|s| {
            let end = s
                .char_indices()
                .find_map(|(index, c)| (index > 0 && matches!(c, '[' | '{')).then_some(index))
                .unwrap_or(s.len());
            let (name, suffix) = s.split_at(end);
            format!("{}{suffix}", lookup(name, renames))
        }),
        _ => tag.update("Name", |v| v.edit_string(|s| lookup(s, renames).into())),
    }
}

pub(super) fn wall(tag: &mut D) {
    if ![
        "minecraft:andesite_wall",
        "minecraft:brick_wall",
        "minecraft:cobblestone_wall",
        "minecraft:diorite_wall",
        "minecraft:end_stone_brick_wall",
        "minecraft:granite_wall",
        "minecraft:mossy_cobblestone_wall",
        "minecraft:mossy_stone_brick_wall",
        "minecraft:nether_brick_wall",
        "minecraft:prismarine_wall",
        "minecraft:red_nether_brick_wall",
        "minecraft:red_sandstone_wall",
        "minecraft:sandstone_wall",
        "minecraft:stone_brick_wall",
    ]
    .contains(&tag.string("Name"))
    {
        return;
    }
    tag.update("Properties", |properties| {
        for key in ["east", "west", "north", "south"] {
            properties.update(key, |v| {
                v.edit_string(|s| if s == "true" { "low" } else { "none" }.into())
            });
        }
    });
}

pub(super) fn pot_block(tag: &mut D) {
    if tag.id_is("minecraft:decorated_pot") {
        if tag.get("sherds").is_none() {
            tag.set("sherds", D::List(Vec::new()));
        }
        tag.update("sherds", unpack_sherds);
    }
}

pub(super) fn unpack_sherds(tag: &mut D) {
    let Some(list) = tag.as_list() else { return };
    let ids = [0, 1, 2, 3].map(|i| list.get(i).and_then(D::as_str).unwrap_or("minecraft:brick"));
    if ids.contains(&"") {
        return;
    }
    *tag = D::Compound(
        ["back", "left", "right", "front"]
            .into_iter()
            .zip(ids)
            .map(|(side, id)| (side.into(), D::compound([("id", id.into())])))
            .collect(),
    );
}

pub(super) fn trapped_chest(tag: &mut D) {
    tag.update("Level", |level| {
        let mut trapped = std::collections::HashSet::new();
        for section in level.list("Sections") {
            let palette = section.list("Palette");
            if !palette
                .iter()
                .any(|b| b.string("Name") == "minecraft:trapped_chest")
            {
                continue;
            }
            let Some(D::LongArray(words)) = section.get("BlockStates") else {
                continue;
            };
            let bits = (usize::BITS - palette.len().saturating_sub(1).leading_zeros()).max(4);
            let mask = (1u64 << bits.min(63)) - 1;
            for index in 0..4096 {
                let bit = index * bits as usize;
                let offset = bit % 64;
                let Some(word) = words.get(bit / 64) else {
                    break;
                };
                let mut id = (*word as u64) >> offset;
                if offset + bits as usize > 64 {
                    let Some(next) = words.get(bit / 64 + 1) else {
                        break;
                    };
                    id |= (*next as u64) << (64 - offset);
                }
                if palette
                    .get((id & mask) as usize)
                    .is_some_and(|b| b.string("Name") == "minecraft:trapped_chest")
                {
                    trapped.insert((section.int("Y", 0) << 12) | index as i32);
                }
            }
        }
        let chunk_x = level.int("xPos", 0) << 4;
        let chunk_z = level.int("zPos", 0) << 4;
        level.update("TileEntities", |entities| {
            entities.each(|entity| {
                let x = entity.int("x", 0).wrapping_sub(chunk_x);
                let z = entity.int("z", 0).wrapping_sub(chunk_z);
                let y = entity.int("y", 0);
                if trapped.contains(&(y << 8 | z << 4 | x)) {
                    entity.set("id", "minecraft:trapped_chest".into());
                }
            })
        });
    });
}

pub(super) fn trial_config(tag: &mut D) {
    if !tag.id_is("minecraft:trial_spawner") {
        return;
    }
    let config: MapTag = [
        "spawn_range",
        "total_mobs",
        "simultaneous_mobs",
        "total_mobs_added_per_player",
        "simultaneous_mobs_added_per_player",
        "ticks_between_spawn",
        "spawn_potentials",
        "loot_tables_to_eject",
        "items_to_drop_when_ominous",
    ]
    .into_iter()
    .filter_map(|key| tag.remove(key).map(|v| (key.into(), v)))
    .collect();
    if !config.is_empty() {
        tag.set("normal_config", D::Compound(config));
    }
}

pub(super) fn trial_registry(tag: &mut D) {
    if !tag.id_is("minecraft:trial_spawner") {
        return;
    }
    let (Some(normal), Some(ominous)) = (tag.get("normal_config"), tag.get("ominous_config"))
    else {
        return;
    };
    type Config = (&'static str, D, [D; 3]);
    static CONFIGS: std::sync::OnceLock<Vec<Config>> = std::sync::OnceLock::new();
    let configs = CONFIGS.get_or_init(|| {
        tables::TRIAL_CONFIGS
            .iter()
            .filter_map(|&(id, normal, ominous)| {
                let normal = snbt::parse(normal)?;
                let ominous = snbt::parse(ominous)?;
                let mut merged = normal.clone();
                merge(&mut merged, &ominous);
                let mut omitted = merged.clone();
                for (key, default) in [
                    ("spawn_range", 4.0),
                    ("total_mobs", 6.0),
                    ("simultaneous_mobs", 2.0),
                    ("total_mobs_added_per_player", 2.0),
                    ("simultaneous_mobs_added_per_player", 1.0),
                    ("ticks_between_spawn", 40.0),
                ] {
                    if omitted.number(key) == Some(default) {
                        omitted.remove(key);
                    }
                }
                Some((id, normal, [ominous, merged, omitted]))
            })
            .collect()
    });
    if let Some((key, _, _)) = configs
        .iter()
        .find(|(_, a, b)| a == normal && b.contains(ominous))
    {
        tag.set("normal_config", format!("minecraft:{key}/normal").into());
        tag.set("ominous_config", format!("minecraft:{key}/ominous").into());
    }
}

fn merge(target: &mut D, source: &D) {
    if let (Some(target), Some(source)) = (target.as_map_mut(), source.as_map()) {
        for (key, value) in source {
            if let Some(entry) = target.get_mut(key) {
                merge(entry, value);
            } else {
                target.insert(key.clone(), value.clone());
            }
        }
    } else {
        *target = source.clone();
    }
}

pub(super) fn configured_structures(chunk: &mut D) {
    let biomes: Vec<&str> = chunk
        .list("sections")
        .iter()
        .filter_map(|s| s.get("biomes"))
        .flat_map(|b| b.list("palette"))
        .filter_map(D::as_str)
        .collect();
    let Some(mut structures) = chunk.get("structures").cloned() else {
        return;
    };
    structures.update("starts", |starts| {
        let mut result = MapTag::new();
        if let Some(values) = starts.as_map() {
            for (key, start) in values {
                if start.get("id").and_then(D::as_str).unwrap_or("INVALID") == "INVALID" {
                    continue;
                }
                if let Some(id) = configured_id(key, &biomes) {
                    result.entry(id.into()).or_insert_with(|| {
                        let mut start = start.clone();
                        start.set("id", id.into());
                        start
                    });
                }
            }
        }
        *starts = D::Compound(result);
    });
    structures.update("References", |refs| {
        let mut result = MapTag::new();
        if let Some(values) = refs.as_map() {
            for (key, refs) in values {
                let Some(longs) = refs.longs() else { continue };
                if longs.is_empty() {
                    continue;
                }
                if let Some(id) = configured_id(key, &biomes) {
                    use std::collections::btree_map::Entry;
                    match result.entry(id.into()) {
                        Entry::Vacant(entry) => {
                            entry.insert(refs.clone());
                        }
                        Entry::Occupied(mut entry) => {
                            let mut merged = match entry.get_mut() {
                                D::LongArray(values) => std::mem::take(values),
                                old => old.longs().unwrap_or_default(),
                            };
                            merged.extend(longs);
                            entry.insert(D::LongArray(merged));
                        }
                    }
                }
            }
        }
        *refs = D::Compound(result);
    });
    chunk.set("structures", structures);
}

fn configured_id(key: &str, biomes: &[&str]) -> Option<&'static str> {
    let key = key.to_lowercase();
    let (fallback, mapping) = tables::STRUCTURES
        .iter()
        .find_map(|&(old, fallback, mapping)| (key == old).then_some((fallback, mapping)))?;
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for biome in biomes {
        if let Some(&(_, id)) = mapping.iter().find(|&&(source, _)| source == *biome) {
            if let Some((_, count)) = counts.iter_mut().find(|(key, _)| *key == id) {
                *count += 1;
            } else {
                counts.push((id, 1));
            }
        }
    }
    Some(
        counts
            .into_iter()
            .rev()
            .max_by_key(|&(_, count)| count)
            .map_or(fallback, |(id, _)| id),
    )
}
