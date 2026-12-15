use super::dynamic::{lookup, namespaced};
use super::{Dynamic as D, FixError, FixOptions, MapTag, Node};

pub(super) fn player_equipment(tag: &mut D) {
    let mut equipment = MapTag::new();
    tag.update("Inventory", |inventory| {
        inventory.stream_list().retain_mut(|item| {
            let slot = match item.int("Slot", -1) {
                100 => "feet",
                101 => "legs",
                102 => "chest",
                103 => "head",
                -106 => "offhand",
                _ => return true,
            };
            item.remove("Slot");
            equipment.insert(slot.into(), item.clone());
            false
        });
    });
    tag.set("equipment", D::Compound(equipment));
}

pub(super) fn head_profile(tag: &mut D) {
    if !tag.id_is("minecraft:skull") {
        return;
    }
    let owner = tag.remove("SkullOwner");
    let extra = tag.remove("ExtraType");
    let Some(old) = owner.or(extra) else { return };
    let mut profile = D::empty_map();
    let name = old.as_str().unwrap_or_else(|| old.string("Name"));
    if name.len() <= 16 && name.bytes().all(|ch| (33..127).contains(&ch)) {
        profile.set("name", name.into());
    }
    if let Some(id) = old.get("Id") {
        profile.set("id", id.clone());
    }
    if let Some(properties) = old
        .get("Properties")
        .and_then(D::as_map)
        .filter(|m| !m.is_empty())
    {
        let mut new = Vec::new();
        for (name, entries) in properties {
            for entry in entries.as_list().unwrap_or_default() {
                let mut property = D::compound([
                    ("name", name.as_str().into()),
                    ("value", entry.string("Value").into()),
                ]);
                if let Some(signature) = entry.get("Signature").and_then(D::as_str) {
                    property.set("signature", signature.into());
                }
                new.push(property);
            }
        }
        profile.set("properties", D::List(new));
    }
    tag.set("profile", profile);
}

pub(super) fn player_respawn(tag: &mut D) {
    tag.update("respawn", |respawn| {
        let dimension = respawn
            .get("dimension")
            .and_then(D::as_str)
            .unwrap_or("minecraft:overworld")
            .to_owned();
        respawn.set("dimension", dimension.into());
        respawn.set(
            "yaw",
            D::Float(respawn.number("angle").unwrap_or(0.0) as f32),
        );
        respawn.set("pitch", D::Float(0.0));
        respawn.remove("angle");
    });
}

pub(super) fn uuid_from_longs(tag: &D, most: &str, least: &str) -> Option<D> {
    let most = tag.long(most, 0);
    let least = tag.long(least, 0);
    (most != 0 && least != 0).then(|| {
        D::IntArray(vec![
            (most >> 32) as i32,
            most as i32,
            (least >> 32) as i32,
            least as i32,
        ])
    })
}

fn replace_uuid(tag: &mut D, field: &str) {
    let most = format!("{field}Most");
    let least = format!("{field}Least");
    if let Some(uuid) = uuid_from_longs(tag, &most, &least) {
        tag.remove(&most);
        tag.remove(&least);
        tag.set(field, uuid);
    }
}

pub(super) fn player_uuid(tag: &mut D) {
    tag.update("RootVehicle", |vehicle| replace_uuid(vehicle, "Attach"));
    tag.update("Attributes", |attributes| {
        for attribute in attributes.stream_list() {
            attribute.update("Modifiers", |modifiers| {
                for modifier in modifiers.stream_list() {
                    replace_uuid(modifier, "UUID");
                }
            });
        }
    });
    replace_uuid(tag, "UUID");
}

pub(super) fn tnt(tag: &mut D) {
    if tag.id_is("minecraft:tnt") {
        tag.set(
            "block_state",
            D::compound([("Name", "minecraft:tnt".into())]),
        );
        if let Some(fuse) = tag.get("Fuse").cloned() {
            tag.set("fuse", fuse);
        }
    }
}

pub(super) fn golem_gossip(tag: &mut D) {
    if tag.id_is("minecraft:villager") {
        tag.update("Gossips", |gossips| {
            gossips
                .stream_list()
                .retain(|e| e.string("Type") != "golem")
        });
    }
}

pub(super) fn nameplate(node: Node, tag: &mut D) {
    let rename = |e: &mut D, field| {
        e.update(field, |v| {
            v.edit_string(|s| {
                lookup(
                    s,
                    &[(
                        "minecraft:nameplate_distance",
                        "minecraft:name_tag_distance",
                    )],
                )
                .into()
            })
        });
    };
    if node == Node::DataComponents {
        tag.update("minecraft:attribute_modifiers", |modifiers| {
            modifiers.each(|entry| rename(entry, "type"))
        });
    } else {
        tag.update("attributes", |attributes| {
            attributes.each(|entry| rename(entry, "id"))
        });
    }
}

pub(super) fn saddle(tag: &mut D) {
    let has_saddle = match namespaced(tag.string("id")).as_ref() {
        "minecraft:horse"
        | "minecraft:skeleton_horse"
        | "minecraft:zombie_horse"
        | "minecraft:donkey"
        | "minecraft:mule"
        | "minecraft:camel"
        | "minecraft:llama"
        | "minecraft:trader_llama" => {
            let has_item = tag.get("SaddleItem").is_some();
            tag.rename("SaddleItem", "saddle");
            has_item
        }
        "minecraft:pig" | "minecraft:strider" => {
            let flag = tag
                .remove("Saddle")
                .and_then(|s| s.as_bool())
                .unwrap_or(false);
            if flag {
                tag.set(
                    "saddle",
                    D::compound([("id", "minecraft:saddle".into()), ("count", D::Int(1))]),
                );
            }
            flag
        }
        _ => false,
    };
    if has_saddle {
        let mut chances = tag.map_or_empty("drop_chances");
        chances.set("saddle", D::Float(2.0));
        tag.set("drop_chances", chances);
    }
}

pub(super) fn simple_entity(tag: &mut D, opts: &FixOptions<'_>) -> Result<(), FixError> {
    if opts.entity_renamer.is_none() && opts.renames.is_none() {
        return Err(FixError::MissingOption("entity_renamer or renames"));
    }
    if let Some(id) = tag.get("id").and_then(D::as_str) {
        let id = namespaced(id).into_owned();
        let new_id = match opts.entity_renamer {
            Some(rename) => {
                let typed: Vec<_> = opts
                    .entity_typed_fields
                    .iter()
                    .filter(|&&key| key != "id")
                    .filter_map(|&key| tag.remove(key).map(|value| (key, value)))
                    .collect();
                tag.remove("id");
                let new_id = rename(&id, tag);
                for (key, value) in typed {
                    tag.set(key, value);
                }
                new_id
            }
            None => opts.rename(&id, &[]).into(),
        };
        tag.set("id", new_id.into());
    }
    Ok(())
}

pub(super) fn simplest_entity(
    node: Node,
    tag: &mut D,
    opts: &FixOptions<'_>,
) -> Result<(), FixError> {
    if opts.renames.is_none() && opts.renamer.is_none() {
        return Err(FixError::MissingOption("renames or renamer"));
    }
    if node == Node::EntityName {
        tag.edit_string(|s| opts.rename(&namespaced(s), &[]).into());
    } else {
        tag.update("id", |v| {
            v.edit_string(|s| opts.rename(&namespaced(s), &[]).into())
        });
    }
    Ok(())
}

pub(super) fn spawner(tag: &mut D) {
    tag.update("SpawnData", |spawn| {
        if spawn.as_map().is_some() {
            *spawn = D::compound([("entity", std::mem::replace(spawn, D::empty_map()))]);
        }
    });
    tag.update("SpawnPotentials", |potentials| {
        potentials.each(|entry| {
            if let Some(entity) = entry.remove("Entity") {
                let weight = entry.remove("Weight").and_then(|w| w.as_i32()).unwrap_or(1);
                entry.set("entity", entity);
                *entry = D::compound([
                    ("data", std::mem::replace(entry, D::empty_map())),
                    ("weight", D::Int(weight)),
                ]);
            }
        })
    });
}

pub(super) fn strider(tag: &mut D) {
    if tag.id_is("minecraft:strider") && tag.boolean("NoGravity", false) {
        tag.set("NoGravity", false.into());
    }
}

pub(super) fn thrown_potion(tag: &mut D) {
    if tag.id_is("minecraft:potion") {
        let lingering = tag
            .get("Item")
            .is_some_and(|item| item.id_is("minecraft:lingering_potion"));
        tag.set(
            "id",
            if lingering {
                "minecraft:lingering_potion"
            } else {
                "minecraft:splash_potion"
            }
            .into(),
        );
    }
}

pub(super) fn tipped_arrow(tag: &mut D) {
    if !tag.id_is("minecraft:arrow") {
        return;
    }
    let mut fields = MapTag::new();
    for (from, to) in [
        ("Potion", "Potion"),
        ("custom_potion_effects", "custom_potion_effects"),
        ("Color", "CustomPotionColor"),
    ] {
        if let Some(value) = tag.remove(from) {
            fields.insert(to.into(), value);
        }
    }
    if !fields.is_empty() {
        tag.update("item", |item| {
            let mut nested = item.map_or_empty("tag");
            if let Some(map) = nested.as_map_mut() {
                map.extend(fields);
            }
            item.set("tag", nested);
        });
    }
}

pub(super) fn variant(tag: &mut D, opts: &FixOptions<'_>) {
    if tag.id_is(opts.choice.unwrap_or("minecraft:cat")) {
        tag.update("variant", |v| {
            v.edit_string(|s| {
                opts.rename(s, &[("minecraft:british", "minecraft:british_shorthair")])
                    .into()
            })
        });
    }
}

pub(super) fn villager_data(tag: &mut D, opts: &FixOptions<'_>) {
    if let Some(choice) = opts.choice {
        if !tag.id_is(choice) {
            return;
        }
    } else if !tag.id_is("minecraft:villager") && !tag.id_is("minecraft:zombie_villager") {
        return;
    }
    let profession = match (tag.int("Profession", 0), tag.int("Career", 0)) {
        (0, 2) => "fisherman",
        (0, 3) => "shepherd",
        (0, 4) => "fletcher",
        (0, _) => "farmer",
        (1, 2) => "cartographer",
        (1, _) => "librarian",
        (2, _) => "cleric",
        (3, 2) => "weaponsmith",
        (3, 3) => "toolsmith",
        (3, _) => "armorer",
        (4, 2) => "leatherworker",
        (4, _) => "butcher",
        (5, _) => "nitwit",
        _ => "none",
    };
    tag.remove("Profession");
    tag.remove("Career");
    let level = tag.remove("CareerLevel").unwrap_or(D::Int(1));
    tag.set(
        "VillagerData",
        D::compound([
            ("type", "minecraft:plains".into()),
            ("profession", format!("minecraft:{profession}").into()),
            ("level", level),
        ]),
    );
}

pub(super) fn villager_range(tag: &mut D) {
    if tag.id_is("minecraft:villager") {
        tag.update("Attributes", |attributes| {
            for attribute in attributes.stream_list() {
                if attribute.string("Name") == "generic.follow_range"
                    && attribute.number("Base") == Some(16.0)
                {
                    attribute.set("Base", D::Double(48.0));
                }
            }
        });
    }
}

pub(super) fn villager_level(tag: &mut D) {
    if !tag.id_is("minecraft:villager") {
        return;
    }
    let mut level = tag.get("VillagerData").map_or(0, |d| d.int("level", 0));
    if matches!(level, 0 | 1) {
        let count = tag
            .path(&["Offers", "Recipes"])
            .and_then(D::as_list)
            .map_or(0, <[D]>::len);
        level = (count / 2).clamp(1, 5) as i32;
        if level > 1 {
            tag.update("VillagerData", |d| d.set("level", D::Int(level)));
        }
    }
    set_xp(tag, level);
}

fn set_xp(tag: &mut D, level: i32) {
    if tag.number("Xp").is_none() {
        let xp = [0, 10, 50, 100, 150][level.wrapping_sub(1).clamp(0, 4) as usize];
        tag.set("Xp", D::Int(xp));
    }
}

pub(super) fn villager_trade(tag: &mut D) {
    for field in ["buy", "buyB", "sell"] {
        tag.update(field, |item| {
            if item.id_is("minecraft:carved_pumpkin") {
                item.set("id", "minecraft:pumpkin".into());
            }
        });
    }
}

pub(super) fn zombie_xp(tag: &mut D) {
    if tag.id_is("minecraft:zombie_villager") {
        set_xp(
            tag,
            tag.get("VillagerData").map_or(1, |d| d.int("level", 1)),
        );
    }
}
