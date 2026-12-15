use super::{DataComponentMap, compound, identifier, integer, invalid, json_tag, list, string};
use crate::nbt::{self, Compound, Tag};
use serde_json::Value;
use std::io;

/// Registry metadata in Canvas registration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataComponentType {
    pub id: &'static str,
    pub persistent: bool,
    pub explicit_stream_codec: bool,
    pub cache_encoding: bool,
    pub ignore_swap_animation: bool,
}

impl DataComponentType {
    pub const fn is_transient(self) -> bool {
        !self.persistent
    }
}

macro_rules! types {
    ($($id:literal, $persistent:literal, $stream:literal, $cache:literal, $ignore:literal;)*) => {
        pub const BUILTIN_TYPES: &[DataComponentType] = &[$(
            DataComponentType {
                id: concat!("minecraft:", $id),
                persistent: $persistent,
                explicit_stream_codec: $stream,
                cache_encoding: $cache,
                ignore_swap_animation: $ignore,
            },
        )*];
    };
}

types! {
    "custom_data", true, false, false, false;
    "max_stack_size", true, true, false, false;
    "max_damage", true, true, false, false;
    "damage", true, true, false, true;
    "unbreakable", true, true, false, false;
    "use_effects", true, true, false, false;
    "custom_name", true, true, true, false;
    "minimum_attack_charge", true, true, false, false;
    "damage_type", true, true, false, false;
    "item_name", true, true, true, false;
    "item_model", true, true, true, false;
    "lore", true, true, true, false;
    "rarity", true, true, false, false;
    "enchantments", true, true, true, false;
    "can_place_on", true, true, true, false;
    "can_break", true, true, true, false;
    "attribute_modifiers", true, true, true, false;
    "custom_model_data", true, true, false, false;
    "tooltip_display", true, true, true, false;
    "repair_cost", true, true, false, false;
    "creative_slot_lock", false, true, false, false;
    "enchantment_glint_override", true, true, false, false;
    "intangible_projectile", true, false, false, false;
    "food", true, true, true, false;
    "consumable", true, true, true, false;
    "use_remainder", true, true, true, false;
    "use_cooldown", true, true, true, false;
    "damage_resistant", true, true, true, false;
    "tool", true, true, true, false;
    "weapon", true, true, true, false;
    "attack_range", true, true, true, false;
    "enchantable", true, true, true, false;
    "equippable", true, true, true, false;
    "repairable", true, true, true, false;
    "glider", true, true, false, false;
    "tooltip_style", true, true, true, false;
    "death_protection", true, true, true, false;
    "blocks_attacks", true, true, true, false;
    "piercing_weapon", true, true, true, false;
    "kinetic_weapon", true, true, true, false;
    "attack_animation", true, true, false, false;
    "interact_animation", true, true, false, false;
    "additional_trade_cost", false, true, false, false;
    "block_transformer", true, true, true, false;
    "villager_food", true, true, false, false;
    "stored_enchantments", true, true, true, false;
    "dye", true, true, false, false;
    "dyed_color", true, true, false, false;
    "map_id", true, true, false, false;
    "map_decorations", true, false, true, false;
    "map_post_processing", false, true, false, false;
    "charged_projectiles", true, true, true, false;
    "bundle_contents", true, true, true, false;
    "potion_contents", true, true, true, false;
    "potion_duration_scale", true, true, true, false;
    "suspicious_stew_effects", true, true, true, false;
    "writable_book_content", true, true, true, false;
    "written_book_content", true, true, true, false;
    "trim", true, true, true, false;
    "debug_stick_state", true, false, true, false;
    "entity_data", true, true, false, false;
    "bucket_entity_data", true, true, false, false;
    "block_entity_data", true, true, false, false;
    "instrument", true, true, true, false;
    "provides_trim_material", true, true, true, false;
    "ominous_bottle_amplifier", true, true, false, false;
    "jukebox_playable", true, true, false, false;
    "provides_banner_patterns", true, true, true, false;
    "recipes", true, false, true, false;
    "lodestone_tracker", true, true, true, false;
    "firework_explosion", true, true, true, false;
    "fireworks", true, true, true, false;
    "profile", true, true, true, false;
    "note_block_sound", true, true, false, false;
    "banner_patterns", true, true, true, false;
    "base_color", true, true, false, false;
    "pot_decorations", true, true, true, false;
    "container", true, true, true, false;
    "block_state", true, true, true, false;
    "bees", true, true, true, false;
    "sulfur_cube_content", true, true, true, false;
    "lock", true, false, false, false;
    "container_loot", true, false, false, false;
    "break_sound", true, true, true, false;
    "compostable", true, true, false, false;
    "cooking_fuel", true, true, false, false;
    "brewing_fuel", true, true, false, false;
    "mob_visibility", true, true, false, false;
    "villager/variant", true, true, false, false;
    "wolf/variant", true, true, false, false;
    "wolf/sound_variant", true, true, false, false;
    "wolf/collar", true, true, false, false;
    "fox/variant", true, true, false, false;
    "salmon/size", true, true, false, false;
    "parrot/variant", true, true, false, false;
    "tropical_fish/pattern", true, true, false, false;
    "tropical_fish/base_color", true, true, false, false;
    "tropical_fish/pattern_color", true, true, false, false;
    "mooshroom/variant", true, true, false, false;
    "rabbit/variant", true, true, false, false;
    "pig/variant", true, true, false, false;
    "pig/sound_variant", true, true, false, false;
    "cow/variant", true, true, false, false;
    "cow/sound_variant", true, true, false, false;
    "chicken/variant", true, true, false, false;
    "chicken/sound_variant", true, true, false, false;
    "zombie_nautilus/variant", true, true, false, false;
    "frog/variant", true, true, false, false;
    "horse/variant", true, true, false, false;
    "painting/variant", true, true, false, false;
    "llama/variant", true, true, false, false;
    "axolotl/variant", true, true, false, false;
    "cat/variant", true, true, false, false;
    "cat/sound_variant", true, true, false, false;
    "cat/collar", true, true, false, false;
    "sheep/color", true, true, false, false;
    "shulker/color", true, true, false, false;
    "provides_pottery_pattern", true, true, false, false;
    "sign_text_front", true, true, true, false;
    "sign_text_back", true, true, true, false;
    "waxed", true, true, false, false;
    "cushion/color", true, true, false, false;
}

pub fn builtin_type(id: &str) -> Option<DataComponentType> {
    BUILTIN_TYPES.iter().copied().find(|ty| ty.id == id)
}

/// Converts registry-specific payloads to and from the representation used
/// by component getters. The default implementation handles raw NBT and
/// canonicalizes the simple built-in codecs used by the component layer.
pub trait ComponentValueCodec {
    fn component_type(&self, id: &str) -> Option<DataComponentType> {
        builtin_type(id)
    }

    fn validate_holder(&self, _registry: &str, _id: &str, _is_tag: bool) -> io::Result<()> {
        Ok(())
    }

    fn require_persistent(&self, id: &str) -> io::Result<()> {
        match self.component_type(id) {
            Some(ty) if ty.persistent => Ok(()),
            Some(_) => Err(invalid(format!("transient component {id}"))),
            None => Err(invalid(format!("unknown component {id}"))),
        }
    }

    fn decode_persistent(&self, id: &str, value: &Tag) -> io::Result<Tag> {
        self.require_persistent(id)?;
        canonical_value(id, value)
    }

    fn encode_persistent(&self, id: &str, value: &Tag) -> io::Result<Tag> {
        self.decode_persistent(id, value)
    }

    fn decode_json(&self, id: &str, value: &Value) -> io::Result<Tag> {
        self.decode_persistent(id, &json_tag(value)?)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NbtValues;
impl ComponentValueCodec for NbtValues {}

impl ComponentValueCodec for crate::registry::RegistrySnapshot {
    fn validate_holder(&self, registry: &str, id: &str, is_tag: bool) -> io::Result<()> {
        let exists = if is_tag {
            self.tag_ids(registry, id)?.is_some()
        } else {
            self.id(registry, id).is_some()
        };
        if !exists {
            return Err(invalid(format!("unknown {registry} holder {id}")));
        }
        Ok(())
    }
}

pub(super) fn same_value(id: &str, left: Option<&Tag>, right: Option<&Tag>) -> bool {
    left == right
        || matches!((left, right), (Some(left), Some(right))
        if matches!((canonical_value(id, left), canonical_value(id, right)), (Ok(left), Ok(right)) if left == right))
}

fn canonical_value(id: &str, value: &Tag) -> io::Result<Tag> {
    let bad = || invalid(format!("invalid value for {id}"));
    let bounds = match id {
        "minecraft:max_stack_size" => Some(1..=99),
        "minecraft:max_damage" => Some(1..=i32::MAX),
        "minecraft:damage" | "minecraft:repair_cost" => Some(0..=i32::MAX),
        "minecraft:map_id" => Some(i32::MIN..=i32::MAX),
        "minecraft:ominous_bottle_amplifier" => Some(0..=4),
        _ => None,
    };
    if let Some(bounds) = bounds {
        return integer(value)
            .filter(|v| bounds.contains(v))
            .map(Tag::Int)
            .ok_or_else(bad);
    }
    match id {
        "minecraft:custom_data" => match value {
            Tag::Compound(_) => Ok(value.clone()),
            Tag::String(_) => {
                nbt::snbt::compound(&string(value).ok_or_else(bad)?).map(Tag::Compound)
            }
            _ => Err(bad()),
        },
        "minecraft:unbreakable"
        | "minecraft:glider"
        | "minecraft:intangible_projectile"
        | "minecraft:waxed" => compound(value)
            .map(|_| Tag::Compound(Compound::new()))
            .ok_or_else(bad),
        "minecraft:enchantment_glint_override" => super::boolean(value)
            .map(|v| Tag::Byte(v.into()))
            .ok_or_else(bad),
        "minecraft:enchantments" | "minecraft:stored_enchantments" => {
            let fields = compound(value).ok_or_else(bad)?;
            fields
                .iter()
                .map(|(key, level)| {
                    let key = identifier(&String::from_utf16(key.as_utf16()).map_err(invalid)?)?;
                    let level = integer(level)
                        .filter(|v| (1..=255).contains(v))
                        .ok_or_else(bad)?;
                    Ok((key, Tag::Int(level)))
                })
                .collect::<io::Result<Compound>>()
                .map(Tag::Compound)
        }
        "minecraft:item_model"
        | "minecraft:note_block_sound"
        | "minecraft:tooltip_style"
        | "minecraft:villager/variant"
        | "minecraft:block_transformer"
        | "minecraft:jukebox_playable"
        | "minecraft:break_sound"
            if matches!(value, Tag::String(_)) =>
        {
            resource(value)
        }
        "minecraft:bundle_contents" | "minecraft:charged_projectiles" => list(value)
            .filter(|items| {
                items.len()
                    <= if id == "minecraft:bundle_contents" {
                        256
                    } else {
                        1024
                    }
            })
            .ok_or_else(bad)?
            .iter()
            .map(item_template)
            .collect::<io::Result<_>>()
            .map(Tag::List),
        "minecraft:container" => container_contents(value),
        "minecraft:custom_name" | "minecraft:item_name" => {
            super::predicates::normalize_text(value).ok_or_else(bad)
        }
        "minecraft:lore" => list(value)
            .ok_or_else(bad)?
            .iter()
            .map(|line| super::predicates::normalize_text(line).ok_or_else(bad))
            .collect::<io::Result<_>>()
            .map(Tag::List),
        "minecraft:potion_contents" => potion_contents(value),
        "minecraft:trim" => {
            let fields = compound(value).ok_or_else(bad)?;
            ["material", "pattern"]
                .into_iter()
                .map(|key| Ok((key, resource(fields.get(key).ok_or_else(bad)?)?)))
                .collect::<io::Result<Compound>>()
                .map(Tag::Compound)
        }
        "minecraft:firework_explosion" => firework(value),
        "minecraft:fireworks" => {
            let source = compound(value).ok_or_else(bad)?;
            let mut result = Compound::new();
            if let Some(flight) = source.get("flight_duration") {
                let flight = super::unsigned_byte(flight).ok_or_else(bad)?;
                if flight != 0 {
                    result.insert("flight_duration", Tag::Byte(flight as i8));
                }
            }
            if let Some(explosions) = source.get("explosions") {
                let explosions = list(explosions)
                    .filter(|values| values.len() <= 256)
                    .ok_or_else(bad)?;
                if !explosions.is_empty() {
                    result.insert(
                        "explosions",
                        Tag::List(explosions.iter().map(firework).collect::<io::Result<_>>()?),
                    );
                }
            }
            Ok(Tag::Compound(result))
        }
        _ => Ok(value.clone()),
    }
}

pub fn common_item_components() -> DataComponentMap {
    let mut builder = DataComponentMap::builder();
    for (key, value) in [
        ("minecraft:max_stack_size", Tag::Int(64)),
        ("minecraft:lore", Tag::List(Vec::new())),
        ("minecraft:enchantments", Tag::Compound(Compound::new())),
        ("minecraft:repair_cost", Tag::Int(0)),
        ("minecraft:use_effects", Tag::Compound(Compound::new())),
        ("minecraft:attribute_modifiers", Tag::List(Vec::new())),
        ("minecraft:rarity", Tag::String("common".into())),
        (
            "minecraft:break_sound",
            Tag::String("minecraft:entity.item.break".into()),
        ),
        ("minecraft:tooltip_display", Tag::Compound(Compound::new())),
        ("minecraft:attack_animation", Tag::Compound(Compound::new())),
        (
            "minecraft:interact_animation",
            Tag::Compound(Compound::new()),
        ),
    ] {
        builder.set(key, Some(value));
    }
    builder
        .build()
        .expect("common item components have no validators")
}

fn resource(value: &Tag) -> io::Result<Tag> {
    identifier(&string(value).ok_or_else(|| invalid("expected resource location"))?)
        .map(|id| Tag::String(id.into()))
}

fn potion_contents(value: &Tag) -> io::Result<Tag> {
    if matches!(value, Tag::String(_)) {
        return Ok(Tag::Compound(
            [("potion", resource(value)?)].into_iter().collect(),
        ));
    }
    let bad = || invalid("invalid potion contents");
    let source = compound(value).ok_or_else(bad)?;
    let mut result = Compound::new();
    if let Some(potion) = source.get("potion") {
        result.insert("potion", resource(potion)?);
    }
    if let Some(color) = source.get("custom_color") {
        result.insert("custom_color", Tag::Int(integer(color).ok_or_else(bad)?));
    }
    if let Some(name) = source.get("custom_name") {
        result.insert(
            "custom_name",
            Tag::String(string(name).ok_or_else(bad)?.into()),
        );
    }
    if let Some(effects) = source.get("custom_effects") {
        let effects = list(effects).ok_or_else(bad)?;
        if !effects.is_empty() {
            result.insert(
                "custom_effects",
                Tag::List(
                    effects
                        .iter()
                        .map(|effect| {
                            let fields = compound(effect).ok_or_else(bad)?;
                            let mut result = effect_details(fields)?;
                            result.insert("id", resource(fields.get("id").ok_or_else(bad)?)?);
                            Ok(Tag::Compound(result))
                        })
                        .collect::<io::Result<_>>()?,
                ),
            );
        }
    }
    Ok(Tag::Compound(result))
}

fn effect_details(source: &Compound) -> io::Result<Compound> {
    let bad = || invalid("invalid potion effect");
    let mut result = Compound::new();
    for key in ["amplifier", "duration"] {
        if let Some(value) = source.get(key) {
            if key == "amplifier" {
                let amplifier = super::unsigned_byte(value).ok_or_else(bad)?;
                if amplifier != 0 {
                    result.insert(key, Tag::Byte(amplifier as i8));
                }
            } else {
                let duration = integer(value).ok_or_else(bad)?;
                if duration != 0 {
                    result.insert(key, Tag::Int(duration));
                }
            }
        }
    }
    let mut particles = true;
    for (key, default) in [("ambient", false), ("show_particles", true)] {
        if let Some(value) = source.get(key) {
            let value = super::boolean(value).ok_or_else(bad)?;
            if value != default {
                result.insert(key, Tag::Byte(value.into()));
            }
            if key == "show_particles" {
                particles = value;
            }
        }
    }
    let icon = source
        .get("show_icon")
        .map(|value| super::boolean(value).ok_or_else(bad))
        .transpose()?;
    result.insert("show_icon", Tag::Byte(icon.unwrap_or(particles).into()));
    if let Some(hidden) = source.get("hidden_effect") {
        result.insert(
            "hidden_effect",
            Tag::Compound(effect_details(compound(hidden).ok_or_else(bad)?)?),
        );
    }
    Ok(result)
}

fn firework(value: &Tag) -> io::Result<Tag> {
    use crate::crafting::fireworks::{Explosion, shape_id};
    let bad = || invalid("invalid firework explosion");
    let source = compound(value).ok_or_else(bad)?;
    let shape = source
        .get("shape")
        .and_then(string)
        .and_then(|name| shape_id(&name))
        .ok_or_else(bad)?;
    let colors = |key| {
        source
            .get(key)
            .map(|colors| {
                list(colors)
                    .ok_or_else(bad)?
                    .iter()
                    .map(|value| integer(value).ok_or_else(bad))
                    .collect::<io::Result<Vec<_>>>()
            })
            .transpose()
            .map(Option::unwrap_or_default)
    };
    let flag = |key| {
        source
            .get(key)
            .map(|flag| super::boolean(flag).ok_or_else(bad))
            .transpose()
            .map(Option::unwrap_or_default)
    };
    Explosion {
        shape,
        colors: colors("colors")?,
        fade_colors: colors("fade_colors")?,
        has_trail: flag("has_trail")?,
        has_twinkle: flag("has_twinkle")?,
    }
    .to_nbt()
    .ok_or_else(bad)
}

fn item_template(value: &Tag) -> io::Result<Tag> {
    let bad = || invalid("invalid item template");
    let Some(fields) = compound(value) else {
        return resource(value).map(|id| Tag::Compound([("id", id)].into_iter().collect()));
    };
    let mut result = Compound::new();
    result.insert("id", resource(fields.get("id").ok_or_else(bad)?)?);
    if let Some(count) = fields.get("count") {
        let count = integer(count)
            .filter(|count| (1..=99).contains(count))
            .ok_or_else(bad)?;
        if count != 1 {
            result.insert("count", Tag::Int(count));
        }
    }
    if let Some(patch) = fields.get("components") {
        let patch =
            super::DataComponentPatch::from_nbt(compound(patch).ok_or_else(bad)?, &NbtValues)?;
        if !patch.is_empty() {
            result.insert("components", Tag::Compound(patch.to_nbt(&NbtValues)?));
        }
    }
    Ok(Tag::Compound(result))
}

fn container_contents(value: &Tag) -> io::Result<Tag> {
    let bad = || invalid("invalid container slot");
    let mut slots = std::collections::BTreeMap::new();
    for entry in list(value)
        .filter(|entries| entries.len() <= 256)
        .ok_or_else(bad)?
    {
        let fields = compound(entry).ok_or_else(bad)?;
        let slot = fields
            .get("slot")
            .and_then(integer)
            .filter(|slot| (0..=255).contains(slot))
            .ok_or_else(bad)?;
        let item = item_template(fields.get("item").ok_or_else(bad)?)?;
        slots.insert(slot, item);
    }
    Ok(Tag::List(
        slots
            .into_iter()
            .map(|(slot, item)| {
                Tag::Compound(
                    [("slot", Tag::Int(slot)), ("item", item)]
                        .into_iter()
                        .collect(),
                )
            })
            .collect(),
    ))
}
