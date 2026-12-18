use super::dynamic::lookup;
use super::{Dynamic as D, FixOptions, MapTag, entities, tables};

pub(super) fn poi_remove(tag: &mut D, opts: &FixOptions<'_>) {
    let remove = opts
        .ids
        .unwrap_or(&["minecraft:unemployed", "minecraft:nitwit"]);
    poi_records(tag, |records| {
        records.stream_list().retain(|r| {
            r.get("type").and_then(D::as_str).is_some_and(|id| {
                !opts
                    .predicate
                    .map_or_else(|| remove.contains(&id), |test| test(id))
            })
        });
    });
}

pub(super) fn poi_rename(tag: &mut D, opts: &FixOptions<'_>) {
    poi_records(tag, |records| {
        for record in records.stream_list() {
            record.update("type", |v| {
                v.edit_string(|s| {
                    opts.rename(s, &[("minecraft:bee_hive", "minecraft:beehive")])
                        .into()
                })
            });
        }
    });
}

fn poi_records(tag: &mut D, mut update: impl FnMut(&mut D)) {
    tag.update("Sections", |sections| {
        sections.map_values(|section| {
            section.update("Records", |records| {
                if records.is_collection() {
                    update(records);
                }
            })
        })
    });
}

pub(super) fn reorganize_poi(tag: &mut D) {
    let mut sections = MapTag::new();
    for n in 0..16 {
        let name = n.to_string();
        if let Some(records) = tag.remove(&name) {
            sections.insert(name, D::compound([("Records", records)]));
        }
    }
    tag.set("Sections", D::Compound(sections));
}

pub(super) fn raid_renames(tag: &mut D) {
    tag.update("data", |data| {
        data.rename_with("Raids", "raids", |raids| {
            for raid in raids.stream_list() {
                let [x, y, z] = ["CX", "CY", "CZ"].map(|key| raid.get(key).and_then(D::as_i32));
                if let [Some(x), Some(y), Some(z)] = [x, y, z] {
                    for key in ["CX", "CY", "CZ"] {
                        raid.remove(key);
                    }
                    raid.set("center", D::IntArray(vec![x, y, z]));
                }
                raid.rename_fields(&[
                    ("Id", "id"),
                    ("Started", "started"),
                    ("Active", "active"),
                    ("TicksActive", "ticks_active"),
                    ("BadOmenLevel", "raid_omen_level"),
                    ("GroupsSpawned", "groups_spawned"),
                    ("PreRaidTicks", "cooldown_ticks"),
                    ("PostRaidTicks", "post_raid_ticks"),
                    ("TotalHealth", "total_health"),
                    ("NumGroups", "group_count"),
                    ("Status", "status"),
                    ("HeroesOfTheVillage", "heroes_of_the_village"),
                ]);
            }
        });
        data.rename_fields(&[("Tick", "tick"), ("NextAvailableID", "next_id")]);
    });
}

pub(super) fn raid_uuid(tag: &mut D) {
    tag.update("data", |data| {
        data.update("Raids", |raids| {
            for raid in raids.stream_list() {
                raid.update("HeroesOfTheVillage", |heroes| {
                    for hero in heroes.stream_list() {
                        if let Some(uuid) = entities::uuid_from_longs(hero, "UUIDMost", "UUIDLeast")
                        {
                            *hero = uuid;
                        }
                    }
                });
            }
        })
    });
}

pub(super) fn display_slots(tag: &mut D) {
    tag.update("data", |data| {
        data.update("DisplaySlots", |slots| {
            slots.rewrite_keys(|key| lookup(key, tables::DISPLAY_SLOTS).into());
        })
    });
}

pub(super) fn feature_pool(tag: &mut D) {
    tag.update("Children", |children| {
        children.each(|child| {
            if ![
                "minecraft:jigsaw",
                "minecraft:nvi",
                "minecraft:pcp",
                "minecraft:bastionremnant",
                "minecraft:runtime",
            ]
            .contains(&child.string("id"))
            {
                return;
            }
            child.update("pool_element", |pool| {
                if pool.string("element_type") == "minecraft:feature_pool_element" {
                    pool.update("feature", |feature| {
                        if let Some(replacement) = feature_id(feature) {
                            *feature = replacement.into();
                        }
                    });
                }
            });
        })
    });
}

fn feature_id(feature: &D) -> Option<&'static str> {
    let kind = match feature.string("type") {
        "" if feature.string("name") == "minecraft:normal_tree" => "minecraft:tree",
        "" => feature.string("name"),
        kind => kind,
    };
    let empty = D::empty_map();
    let config = feature.get("config").unwrap_or(&empty);
    let provider = config.get("state_provider");
    let provider_type = provider.map_or("", |p| p.string("type"));
    let state = provider
        .and_then(|p| p.get("state"))
        .map_or("", |v| v.string("Name"));
    let weighted = provider
        .and_then(|p| p.list("entries").first())
        .and_then(|e| e.get("data"))
        .map_or("", |v| v.string("Name"));
    match kind {
        "minecraft:flower" => Some("minecraft:flower_plain"),
        "minecraft:random_patch" => match (provider_type, state, weighted) {
            ("minecraft:simple_state_provider", "minecraft:sweet_berry_bush", _) => {
                Some("minecraft:patch_berry_bush")
            }
            ("minecraft:simple_state_provider", "minecraft:cactus", _) => {
                Some("minecraft:patch_cactus")
            }
            ("minecraft:weighted_state_provider", _, "minecraft:grass" | "minecraft:fern") => {
                Some("minecraft:patch_taiga_grass")
            }
            _ => None,
        },
        "minecraft:block_pile" => match (provider_type, state, weighted) {
            (
                "minecraft:simple_state_provider" | "minecraft:rotated_block_provider",
                "minecraft:hay_block",
                _,
            ) => Some("minecraft:pile_hay"),
            (
                "minecraft:simple_state_provider" | "minecraft:rotated_block_provider",
                "minecraft:melon",
                _,
            ) => Some("minecraft:pile_melon"),
            (
                "minecraft:simple_state_provider" | "minecraft:rotated_block_provider",
                "minecraft:snow",
                _,
            ) => Some("minecraft:pile_snow"),
            (
                "minecraft:weighted_state_provider",
                _,
                "minecraft:packed_ice" | "minecraft:blue_ice",
            ) => Some("minecraft:pile_ice"),
            (
                "minecraft:weighted_state_provider",
                _,
                "minecraft:jack_o_lantern" | "minecraft:pumpkin",
            ) => Some("minecraft:pile_pumpkin"),
            _ => None,
        },
        "minecraft:tree" => match config
            .get("foliage_placer")
            .map_or("", |f| f.string("type"))
        {
            "minecraft:acacia_foliage_placer" => Some("minecraft:acacia"),
            "minecraft:pine_foliage_placer" => Some("minecraft:pine"),
            "minecraft:spruce_foliage_placer" => Some("minecraft:spruce"),
            "minecraft:blob_foliage_placer"
                if config
                    .path(&["leaves_provider", "state", "Name"])
                    .and_then(D::as_str)
                    == Some("minecraft:oak_leaves") =>
            {
                Some("minecraft:oak")
            }
            _ => None,
        },
        _ => None,
    }
}
