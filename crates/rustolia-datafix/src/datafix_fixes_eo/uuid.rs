use super::Dynamic as D;

pub(super) fn parse(input: &str) -> Option<(i64, i64)> {
    if input.len() > 36 {
        return None;
    }
    let mut parts = input.split('-');
    let mut next = || {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u64::from_str_radix(part, 16).ok()
    };
    let most = ((next()? & 0xffff_ffff) << 32) | ((next()? & 0xffff) << 16) | (next()? & 0xffff);
    let least = ((next()? & 0xffff) << 48) | (next()? & 0xffff_ffff_ffff);
    parts
        .next()
        .is_none()
        .then_some((most as i64, least as i64))
}

pub(super) fn array(most: i64, least: i64) -> D {
    D::IntArray(vec![
        (most >> 32) as i32,
        most as i32,
        (least >> 32) as i32,
        least as i32,
    ])
}

pub(super) fn from_fields(tag: &D, most: &str, least: &str) -> Option<D> {
    let most = tag.long(most, 0);
    let least = tag.long(least, 0);
    (most != 0 && least != 0).then(|| array(most, least))
}

pub(super) fn pair(tag: &mut D, old: &str, new: &str) {
    let most = format!("{old}Most");
    let least = format!("{old}Least");
    if let Some(value) = from_fields(tag, &most, &least) {
        tag.remove_fields(&[&most, &least]);
        tag.set(new, value);
    }
}

pub(super) fn string(tag: &mut D, old: &str, new: &str) {
    if let Some((most, least)) = parse(tag.str(old)) {
        tag.remove(old);
        tag.set(new, array(most, least));
    }
}

fn ml(tag: &mut D) {
    if let Some(value) = from_fields(tag, "M", "L") {
        *tag = value;
    }
}

pub(super) fn entity(tag: &mut D, id: &str) {
    pair(tag, "UUID", "UUID");
    let tame = ABSTRACT_HORSES.contains(&id) || TAMEABLE_ANIMALS.contains(&id);
    let animal = tame || ANIMALS.contains(&id);
    let mob = animal || MOBS.contains(&id);
    if mob || LIVING_ENTITIES.contains(&id) {
        tag.update("Attributes", |attrs| {
            if attrs.as_list().is_none() {
                *attrs = D::List(Vec::new());
            }
            attrs.each(|attr| {
                attr.update("Modifiers", |mods| {
                    if mods.as_list().is_none() {
                        *mods = D::List(Vec::new());
                    }
                    mods.each(|modifier| pair(modifier, "UUID", "UUID"));
                })
            });
        });
    }
    if mob {
        tag.update("Leash", |leash| pair(leash, "UUID", "UUID"));
    }
    if animal {
        pair(tag, "LoveCause", "LoveCause");
    }
    if tame {
        string(tag, "OwnerUUID", "Owner");
    }
    if PROJECTILES.contains(&id) {
        tag.rename("OwnerUUID", "Owner");
    }
    match id {
        "minecraft:bee" | "minecraft:zombified_piglin" => string(tag, "HurtBy", "HurtBy"),
        "minecraft:fox" => {
            if let Some(mut trusted) = tag.remove("TrustedUUIDs") {
                if trusted.as_list().is_none() {
                    trusted = D::List(Vec::new());
                }
                trusted.each(ml);
                tag.set("Trusted", trusted);
            }
        }
        "minecraft:item" | "minecraft:shulker_bullet" => {
            tag.update("Owner", ml);
            tag.update(
                if id == "minecraft:item" {
                    "Thrower"
                } else {
                    "Target"
                },
                ml,
            );
        }
        "minecraft:area_effect_cloud" | "minecraft:evoker_fangs" => pair(tag, "OwnerUUID", "Owner"),
        "minecraft:zombie_villager" => pair(tag, "ConversionPlayer", "ConversionPlayer"),
        "minecraft:piglin" => tag.update("Brain", |brain| {
            brain.update("memories", |memories| {
                memories.update("minecraft:angry_at", |at| string(at, "value", "value"));
            })
        }),
        _ => {}
    }
}

pub(super) fn level(tag: &mut D) {
    string(tag, "WanderingTraderId", "WanderingTraderId");
    tag.update("DimensionData", |dimensions| {
        if let Some(map) = dimensions.as_map_mut() {
            for dimension in map.values_mut() {
                dimension.update("DragonFight", |fight| pair(fight, "DragonUUID", "Dragon"));
            }
        }
    });
    tag.update("CustomBossEvents", |events| {
        if let Some(map) = events.as_map_mut() {
            for event in map.values_mut() {
                event.update("Players", |players| {
                    if players.as_list().is_none() {
                        *players = D::List(Vec::new());
                    }
                    players.each(ml);
                });
            }
        }
    });
}

const ABSTRACT_HORSES: &[&str] = &[
    "minecraft:donkey",
    "minecraft:horse",
    "minecraft:llama",
    "minecraft:mule",
    "minecraft:skeleton_horse",
    "minecraft:trader_llama",
    "minecraft:zombie_horse",
];

const TAMEABLE_ANIMALS: &[&str] = &["minecraft:cat", "minecraft:parrot", "minecraft:wolf"];

const ANIMALS: &[&str] = &[
    "minecraft:bee",
    "minecraft:chicken",
    "minecraft:cow",
    "minecraft:fox",
    "minecraft:mooshroom",
    "minecraft:ocelot",
    "minecraft:panda",
    "minecraft:pig",
    "minecraft:polar_bear",
    "minecraft:rabbit",
    "minecraft:sheep",
    "minecraft:turtle",
    "minecraft:hoglin",
];

const MOBS: &[&str] = &[
    "minecraft:bat",
    "minecraft:blaze",
    "minecraft:cave_spider",
    "minecraft:cod",
    "minecraft:creeper",
    "minecraft:dolphin",
    "minecraft:drowned",
    "minecraft:elder_guardian",
    "minecraft:ender_dragon",
    "minecraft:enderman",
    "minecraft:endermite",
    "minecraft:evoker",
    "minecraft:ghast",
    "minecraft:giant",
    "minecraft:guardian",
    "minecraft:husk",
    "minecraft:illusioner",
    "minecraft:magma_cube",
    "minecraft:pufferfish",
    "minecraft:zombified_piglin",
    "minecraft:salmon",
    "minecraft:shulker",
    "minecraft:silverfish",
    "minecraft:skeleton",
    "minecraft:slime",
    "minecraft:snow_golem",
    "minecraft:spider",
    "minecraft:squid",
    "minecraft:stray",
    "minecraft:tropical_fish",
    "minecraft:vex",
    "minecraft:villager",
    "minecraft:iron_golem",
    "minecraft:vindicator",
    "minecraft:pillager",
    "minecraft:wandering_trader",
    "minecraft:witch",
    "minecraft:wither",
    "minecraft:wither_skeleton",
    "minecraft:zombie",
    "minecraft:zombie_villager",
    "minecraft:phantom",
    "minecraft:ravager",
    "minecraft:piglin",
];

const LIVING_ENTITIES: &[&str] = &["minecraft:armor_stand"];

const PROJECTILES: &[&str] = &[
    "minecraft:arrow",
    "minecraft:dragon_fireball",
    "minecraft:firework_rocket",
    "minecraft:fireball",
    "minecraft:llama_spit",
    "minecraft:small_fireball",
    "minecraft:snowball",
    "minecraft:spectral_arrow",
    "minecraft:egg",
    "minecraft:ender_pearl",
    "minecraft:experience_bottle",
    "minecraft:potion",
    "minecraft:trident",
    "minecraft:wither_skull",
];
