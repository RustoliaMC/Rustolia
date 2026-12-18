use super::registry::Rule;
use super::{Dynamic as D, Options, Target, nbt::namespaced, uuid};

pub(super) fn apply(rule: Rule, target: Target, tag: &mut D, options: &Options<'_>) {
    let id = tag.str("id").to_owned();
    let canonical = namespaced(options.choice.unwrap_or(&id));
    let entity = namespaced(&id);
    match rule {
        Rule::EntityPaintingMotiveFix if entity == "minecraft:painting" => {
            tag.update("Motive", |value| {
                if let Some(motive) = value.as_str() {
                    let lower = motive.to_lowercase();
                    let motive = match lower.as_str() {
                        "donkeykong" => "donkey_kong",
                        "burningskull" => "burning_skull",
                        "skullandroses" => "skull_and_roses",
                        other => other,
                    };
                    *value = D::string(namespaced(motive));
                }
            })
        }
        Rule::EntityProjectileOwnerFix => projectile_owner(tag, &entity),
        Rule::EntityPufferfishRenameFix => rename(
            tag,
            &entity,
            "minecraft:puffer_fish",
            "minecraft:pufferfish",
        ),
        Rule::EntityRavagerRenameFix => {
            rename(tag, &entity, "minecraft:illager_beast", "minecraft:ravager")
        }
        Rule::EntityRedundantChanceTagsFix => {
            for (field, count) in [("HandDropChances", 2), ("ArmorDropChances", 4)] {
                let chances = tag.get(field).and_then(D::elements).unwrap_or_default();
                if chances.len() == count
                    && chances
                        .iter()
                        .all(|v| v.as_f64().is_some_and(|n| n as f32 == 0.0))
                {
                    tag.remove(field);
                }
            }
        }
        Rule::EntityRenameFix => {
            if let Some(fix) = options.rewrite {
                fix(tag);
            }
            if let Some(fix) = options.rename {
                tag.update("id", |value| {
                    if let Some(id) = value.as_str() {
                        *value = D::string(fix(id));
                    }
                });
            }
        }
        Rule::EntityRidingToPassengersFix if target == Target::Player => {
            if let Some(fix) = options.rewrite {
                fix(tag);
            }
        }
        Rule::EntityRidingToPassengersFix => riding(tag),
        Rule::EntitySalmonSizeFix if entity == "minecraft:salmon" && tag.str("type") != "large" => {
            tag.set("type", D::string("medium"))
        }
        Rule::EntityShulkerColorFix
            if entity == "minecraft:shulker" && tag.get("Color").is_none() =>
        {
            tag.set("Color", D::Byte(10))
        }
        Rule::EntityShulkerRotationFix if entity == "minecraft:shulker" => {
            let rotation = tag
                .get("Rotation")
                .and_then(D::elements)
                .unwrap_or_default();
            if !rotation.is_empty() {
                tag.set(
                    "Rotation",
                    D::List(
                        rotation
                            .iter()
                            .enumerate()
                            .map(|(i, n)| {
                                D::double(
                                    n.as_f64().unwrap_or(180.0) - if i == 0 { 180.0 } else { 0.0 },
                                )
                            })
                            .collect(),
                    ),
                );
            }
        }
        Rule::EntitySkeletonSplitFix if id == "Skeleton" => match tag.int("SkeletonType", 0) {
            1 => tag.set("id", D::string("WitherSkeleton")),
            2 => tag.set("id", D::string("Stray")),
            _ => {}
        },
        Rule::EntityStringUuidFix => {
            if let Some((most, least)) = uuid::parse(tag.str("UUID")) {
                tag.remove("UUID");
                tag.set("UUIDMost", D::Long(most));
                tag.set("UUIDLeast", D::Long(least));
            }
        }
        Rule::EntityTheRenameningFix => {
            let name = entity
                .strip_prefix("minecraft:bred_")
                .map(|id| format!("minecraft:{id}"));
            let key = name.as_deref().unwrap_or(&entity);
            if let Some(new) = RENAMED
                .iter()
                .find_map(|&(old, new)| (old == key).then_some(new))
            {
                tag.set("id", D::string(new));
            } else if let Some(name) = name {
                tag.set("id", D::string(name));
            }
        }
        Rule::EntityTippedArrowFix => rename(tag, &id, "TippedArrow", "Arrow"),
        Rule::EntityUUIDFix => uuid::entity(tag, &entity),
        Rule::EntityVariantFix if canonical == entity => variant(tag, &entity, options),
        Rule::EntityWolfColorFix if entity == "minecraft:wolf" => tag
            .update("CollarColor", |value| {
                *value = D::Byte(15_i32.wrapping_sub(value.as_i32().unwrap_or(0)) as i8)
            }),
        Rule::EntityZombieSplitFix if id == "Zombie" => {
            let kind = tag.int("ZombieType", 0);
            match kind {
                1..=5 => {
                    tag.set("id", D::string("ZombieVillager"));
                    tag.set("Profession", D::Int(kind - 1));
                }
                6 => tag.set("id", D::string("Husk")),
                _ => {}
            }
            tag.remove("ZombieType");
        }
        Rule::EntityZombieVillagerTypeFix if id == "Zombie" && tag.flag("IsVillager", false) => {
            if tag.get("ZombieType").is_none() {
                let profession = tag.int("VillagerProfession", -1);
                let kind = if (0..6).contains(&profession) {
                    profession
                } else {
                    options
                        .zombie_profession
                        .map_or_else(random_profession, |choose| choose().rem_euclid(6))
                };
                tag.set("ZombieType", D::Int(kind));
            }
            tag.remove("IsVillager");
        }
        Rule::EntityZombifiedPiglinRenameFix => rename(
            tag,
            &entity,
            "minecraft:zombie_pigman",
            "minecraft:zombified_piglin",
        ),
        Rule::EquipmentFormatFix => equipment(tag),
        Rule::FixProjectileStoredItem => {
            let item = match entity.as_ref() {
                "minecraft:arrow" => match tag
                    .get("Potion")
                    .and_then(D::as_str)
                    .unwrap_or("minecraft:empty")
                {
                    "minecraft:empty" => "minecraft:arrow",
                    _ => "minecraft:tipped_arrow",
                },
                "minecraft:spectral_arrow" => "minecraft:spectral_arrow",
                _ => return,
            };
            tag.set(
                "item",
                D::compound([("id", D::string(item)), ("Count", D::Int(1))]),
            );
        }
        Rule::FixWolfHealth if entity == "minecraft:wolf" => wolf_health(tag),
        Rule::GossipUUIDFix
            if choice_matches(
                &entity,
                options,
                &["minecraft:villager", "minecraft:zombie_villager"],
            ) =>
        {
            tag.update("Gossips", |list| {
                list.each(|gossip| uuid::pair(gossip, "Target", "Target"))
            });
        }
        Rule::HorseBodyArmorItemFix
            if choice_matches(
                &entity,
                options,
                &[
                    "minecraft:horse",
                    "minecraft:llama",
                    "minecraft:trader_llama",
                ],
            ) =>
        {
            let horse = entity == "minecraft:horse";
            let field = options
                .field
                .unwrap_or(if horse { "ArmorItem" } else { "DecorItem" });
            if let Some(armor) = tag.remove(field) {
                if (horse && options.field.is_none() && options.choice.is_none())
                    || options.clear_armor_items
                {
                    for (key, replacement) in [
                        ("ArmorItems", D::empty_map()),
                        ("ArmorDropChances", D::float(0.085)),
                    ] {
                        tag.update(key, |list| match list {
                            D::List(items) => {
                                if let Some(item) = items.get_mut(2) {
                                    *item = replacement;
                                }
                            }
                            _ => *list = D::List(Vec::new()),
                        });
                    }
                }
                tag.set("body_armor_item", armor);
                tag.set("body_armor_drop_chance", D::float(2.0));
            }
        }
        Rule::InlineBlockPosFormatFix => inline_positions(tag, target, &entity),
        Rule::MemoryExpiryDataFix if choice_matches(&entity, options, &["minecraft:villager"]) => {
            tag.update("Brain", |brain| {
                brain.update("memories", |memories| {
                    if let Some(map) = memories.as_map_mut() {
                        for value in map.values_mut() {
                            *value = D::compound([("value", std::mem::replace(value, D::End))]);
                        }
                    }
                })
            });
        }
        Rule::NamedEntityFix | Rule::NamedEntityWriteReadFix
            if options.choice.is_some() && canonical == entity =>
        {
            if let Some(fix) = options.rewrite {
                fix(tag);
            }
        }
        Rule::NamedEntityConvertUncheckedFix
            if (options.choice.is_none() || canonical == entity) =>
        {
            let fields = match entity.as_ref() {
                "minecraft:potion" => Some(("Potion", "Item")),
                "minecraft:area_effect_cloud" => Some(("Particle", "custom_particle")),
                _ => None,
            };
            if let Some((old, new)) = options.field.zip(options.new_field).or(fields)
                && let Some(value) = tag.get(old).filter(|value| value.as_map().is_some())
            {
                tag.set(new, value.clone());
            }
        }
        _ => {}
    }
}

fn choice_matches(id: &str, options: &Options<'_>, defaults: &[&str]) -> bool {
    options
        .choice
        .map_or_else(|| defaults.contains(&id), |choice| namespaced(choice) == id)
}

fn rename(tag: &mut D, id: &str, old: &str, new: &str) {
    if id == old {
        tag.set("id", D::string(new));
    }
}

fn riding(tag: &mut D) {
    let mut passenger = std::mem::replace(tag, D::End);
    // The old tree and its entity remainder both see the Riding field.
    // When DFU writes the passenger, its original remainder keeps that field.
    while let Some(mut vehicle) = passenger
        .get("Riding")
        .filter(|value| value.as_map().is_some())
        .cloned()
    {
        vehicle.set("Passengers", D::List(vec![passenger]));
        passenger = vehicle;
    }
    *tag = passenger;
}

fn random_profession() -> i32 {
    use std::hash::{BuildHasher, RandomState};
    // RandomState is independently seeded by the standard library.
    let state = RandomState::new();
    let mut attempt = 0_u64;
    loop {
        let sample = state.hash_one(attempt);
        if sample < u64::MAX - u64::MAX % 6 {
            return (sample % 6) as i32;
        }
        attempt = attempt.wrapping_add(1);
    }
}

fn projectile_owner(tag: &mut D, entity: &str) {
    let (old, most, least) = match entity {
        "minecraft:arrow" | "minecraft:spectral_arrow" | "minecraft:trident" => {
            ("", "OwnerUUIDMost", "OwnerUUIDLeast")
        }
        "minecraft:llama_spit" => ("Owner", "OwnerUUIDMost", "OwnerUUIDLeast"),
        "minecraft:egg"
        | "minecraft:ender_pearl"
        | "minecraft:experience_bottle"
        | "minecraft:snowball"
        | "minecraft:potion" => ("owner", "M", "L"),
        _ => return,
    };
    let new = if old.is_empty() {
        let value = uuid::from_fields(tag, most, least);
        tag.remove_fields(&[most, least]);
        value
    } else {
        tag.remove(old)
            .and_then(|owner| uuid::from_fields(&owner, most, least))
    };
    if let Some(value) = new {
        tag.set("OwnerUUID", value);
    }
}

fn wolf_health(tag: &mut D) {
    let mut adjusted = false;
    tag.update("Attributes", |attributes| {
        if attributes.as_list().is_none() {
            *attributes = D::List(Vec::new());
        }
        attributes.each(|attr| {
            if namespaced(attr.str("Name")) == "minecraft:generic.max_health"
                && attr.number("Base", 0.0) == 20.0
            {
                attr.set("Base", D::double(40.0));
                adjusted = true;
            }
        });
    });
    if adjusted {
        tag.update("Health", |v| {
            *v = D::float(v.as_f64().unwrap_or(0.0) as f32 * 2.0)
        });
    }
}

fn equipment(tag: &mut D) {
    let mut equipment = D::empty_map();
    for (field, slots) in [
        ("ArmorItems", &["feet", "legs", "chest", "head"][..]),
        ("HandItems", &["mainhand", "offhand"][..]),
    ] {
        for (slot, item) in slots.iter().zip(tag.list(field)) {
            if let Some(id) = item.get("id").and_then(D::as_str) {
                let mut item = item.clone();
                item.set("id", D::string(namespaced(id)));
                equipment.set(slot, item);
            }
        }
    }
    // The enclosing entity remainder still contains these former typed fields.
    for (old, new) in [("body_armor_item", "body"), ("saddle", "saddle")] {
        if let Some(mut item) = tag.get(old).filter(|item| item.as_map().is_some()).cloned() {
            item.update("id", |value| {
                if let Some(id) = value.as_str() {
                    *value = D::string(namespaced(id));
                }
            });
            equipment.set(new, item);
        }
    }
    if equipment.as_map().is_some_and(|m| !m.is_empty()) {
        tag.set("equipment", equipment);
    }
}

pub(super) fn fix_pos(value: &mut D) {
    if let Some(pos) = position(value, ["X", "Y", "Z"]) {
        *value = pos;
    }
}

pub(super) fn position(tag: &D, [x, y, z]: [&str; 3]) -> Option<D> {
    Some(D::IntArray(vec![
        tag.get(x)?.as_i32()?,
        tag.get(y)?.as_i32()?,
        tag.get(z)?.as_i32()?,
    ]))
}

fn inline(tag: &mut D, keys: [&str; 3], to: &str) {
    if let Some(pos) = position(tag, keys) {
        tag.remove_fields(&keys);
        tag.set(to, pos);
    }
}

fn inline_positions(tag: &mut D, target: Target, id: &str) {
    inline(tag, ["SleepingX", "SleepingY", "SleepingZ"], "sleeping_pos");
    if target == Target::Player {
        let keys = ["SpawnX", "SpawnY", "SpawnZ"];
        if let Some(pos) = position(tag, keys) {
            let mut respawn = D::compound([("pos", pos)]);
            for (old, new) in [
                ("SpawnAngle", "angle"),
                ("SpawnDimension", "dimension"),
                ("SpawnForced", "forced"),
            ] {
                tag.move_field(old, &mut respawn, new);
            }
            tag.remove_fields(&keys);
            tag.set("respawn", respawn);
        }
        if let Some(old) = tag.remove("enteredNetherPosition") {
            tag.set(
                "entered_nether_pos",
                D::List(
                    ["x", "y", "z"]
                        .map(|key| D::double(old.number(key, 0.0)))
                        .to_vec(),
                ),
            );
        }
        return;
    }
    match id {
        "minecraft:vex" => {
            tag.rename("LifeTicks", "life_ticks");
            inline(tag, ["BoundX", "BoundY", "BoundZ"], "bound_pos");
        }
        "minecraft:phantom" => {
            tag.rename("Size", "size");
            inline(tag, ["AX", "AY", "AZ"], "anchor_pos");
        }
        "minecraft:turtle" => {
            tag.remove_fields(&["TravelPosX", "TravelPosY", "TravelPosZ"]);
            inline(tag, ["HomePosX", "HomePosY", "HomePosZ"], "home_pos");
            tag.rename("HasEgg", "has_egg");
        }
        "minecraft:item_frame"
        | "minecraft:glow_item_frame"
        | "minecraft:painting"
        | "minecraft:leash_knot" => {
            inline(tag, ["TileX", "TileY", "TileZ"], "block_pos");
        }
        _ => {}
    }
}

fn variant(tag: &mut D, id: &str, options: &Options<'_>) {
    let (field, names): (&str, &[&str]) = match id {
        "minecraft:cat" => (
            "CatType",
            &[
                "tabby",
                "black",
                "red",
                "siamese",
                "british",
                "calico",
                "persian",
                "ragdoll",
                "white",
                "jellie",
                "all_black",
            ],
        ),
        "minecraft:frog" => ("Variant", &["temperate", "warm", "cold"]),
        _ => ("", &[]),
    };
    let Some(value) = tag.get(options.field.unwrap_or(field)).cloned() else {
        return;
    };
    let converted = value.as_i32().and_then(|n| {
        if let Some(convert) = options.variant_name {
            return Some(D::string(convert(n)));
        }
        names
            .get(n as usize)
            .copied()
            .or_else(|| names.first().copied())
            .map(|name| D::string(format!("minecraft:{name}")))
    });
    tag.set("variant", converted.unwrap_or(value));
}

const RENAMED: &[(&str, &str)] = &[
    (
        "minecraft:commandblock_minecart",
        "minecraft:command_block_minecart",
    ),
    ("minecraft:ender_crystal", "minecraft:end_crystal"),
    ("minecraft:snowman", "minecraft:snow_golem"),
    ("minecraft:evocation_illager", "minecraft:evoker"),
    ("minecraft:evocation_fangs", "minecraft:evoker_fangs"),
    ("minecraft:illusion_illager", "minecraft:illusioner"),
    ("minecraft:vindication_illager", "minecraft:vindicator"),
    ("minecraft:villager_golem", "minecraft:iron_golem"),
    ("minecraft:xp_orb", "minecraft:experience_orb"),
    ("minecraft:xp_bottle", "minecraft:experience_bottle"),
    ("minecraft:eye_of_ender_signal", "minecraft:eye_of_ender"),
    ("minecraft:fireworks_rocket", "minecraft:firework_rocket"),
];
