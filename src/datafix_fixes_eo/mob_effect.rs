use super::registry::Rule;
use super::{Dynamic as D, Options, Target, nbt::namespaced};

pub(super) fn apply(_: Rule, target: Target, tag: &mut D, _: &Options<'_>) {
    let id = tag.str("id").to_owned();
    let id = namespaced(&id);
    match target {
        Target::BlockEntity if id == "minecraft:beacon" => {
            effect_id(tag, "Primary", "primary_effect");
            effect_id(tag, "Secondary", "secondary_effect");
        }
        Target::Entity => {
            match id.as_ref() {
                "minecraft:mooshroom" => {
                    let mut entry = D::empty_map();
                    if let Some(id) = tag.remove("EffectId").and_then(|v| mapped(&v)) {
                        entry.set("id", id);
                    }
                    tag.move_field("EffectDuration", &mut entry, "duration");
                    if entry.as_map().is_some_and(|map| !map.is_empty()) {
                        tag.set("stew_effects", D::List(vec![entry]));
                    }
                }
                "minecraft:arrow" => effect_list(
                    tag,
                    "CustomPotionEffects",
                    "custom_potion_effects",
                    instance,
                ),
                "minecraft:area_effect_cloud" => effect_list(tag, "Effects", "effects", instance),
                _ => {}
            }
            effect_list(tag, "ActiveEffects", "active_effects", instance);
        }
        Target::Player => effect_list(tag, "ActiveEffects", "active_effects", instance),
        Target::ItemStack => match id.as_ref() {
            "minecraft:suspicious_stew" => {
                tag.update("tag", |data| effect_list(data, "Effects", "effects", stew))
            }
            "minecraft:potion"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:tipped_arrow" => {
                tag.update("tag", |data| {
                    effect_list(
                        data,
                        "CustomPotionEffects",
                        "custom_potion_effects",
                        instance,
                    )
                });
            }
            _ => {}
        },
        _ => {}
    }
}

fn mapped(value: &D) -> Option<D> {
    let id = value.as_i32()?;
    EFFECTS
        .get(id.checked_sub(1)? as usize)
        .map(|id| D::string(*id))
}

fn effect_id(tag: &mut D, old: &str, new: &str) {
    if let Some(id) = tag.remove(old).and_then(|v| mapped(&v)) {
        tag.set(new, id);
    }
}

fn effect_list(tag: &mut D, old: &str, new: &str, fix: fn(&mut D)) {
    if let Some(old) = tag.remove(old)
        && let Some(list) = old.elements()
    {
        let mut list = list.into_owned();
        list.iter_mut().for_each(fix);
        tag.set(new, D::List(list));
    }
}

fn instance(tag: &mut D) {
    // Walk the HiddenEffect chain without recursing on malformed deep data.
    let mut current = tag;
    loop {
        effect_id(current, "Id", "id");
        current.renames(&[
            ("Ambient", "ambient"),
            ("Amplifier", "amplifier"),
            ("Duration", "duration"),
            ("ShowParticles", "show_particles"),
            ("ShowIcon", "show_icon"),
        ]);
        let Some(hidden) = current.remove("HiddenEffect") else {
            break;
        };
        current.set("hidden_effect", hidden);
        let Some(next) = current.get_mut("hidden_effect") else {
            break;
        };
        current = next;
    }
}

fn stew(tag: &mut D) {
    effect_id(tag, "EffectId", "id");
    tag.rename("EffectDuration", "duration");
}

const EFFECTS: &[&str] = &[
    "minecraft:speed",
    "minecraft:slowness",
    "minecraft:haste",
    "minecraft:mining_fatigue",
    "minecraft:strength",
    "minecraft:instant_health",
    "minecraft:instant_damage",
    "minecraft:jump_boost",
    "minecraft:nausea",
    "minecraft:regeneration",
    "minecraft:resistance",
    "minecraft:fire_resistance",
    "minecraft:water_breathing",
    "minecraft:invisibility",
    "minecraft:blindness",
    "minecraft:night_vision",
    "minecraft:hunger",
    "minecraft:weakness",
    "minecraft:poison",
    "minecraft:wither",
    "minecraft:health_boost",
    "minecraft:absorption",
    "minecraft:saturation",
    "minecraft:glowing",
    "minecraft:levitation",
    "minecraft:luck",
    "minecraft:unluck",
    "minecraft:slow_falling",
    "minecraft:conduit_power",
    "minecraft:dolphins_grace",
    "minecraft:bad_omen",
    "minecraft:hero_of_the_village",
    "minecraft:darkness",
];
