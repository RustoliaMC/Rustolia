//! Stream layouts for the variable-size values inside bare item component
//! patches. A value is retained as wire bytes after its boundary is checked.

use std::io;

use crate::components::BUILTIN_TYPES;
use crate::nbt::{self, Limits};
use crate::registry::RegistrySnapshot;

use super::{component_key, skip_template};
use crate::protocol_game::{
    Identifier, PacketReader, SwingAnimation, WireCodec,
    wire::{LIST_LIMIT, STRING_LIMIT, invalid, read_id},
};

#[derive(Clone, Copy)]
enum Layout {
    Fixed(usize),
    Float,
    Double,
    VarInt,
    Enum(u32),
    Text(usize),
    Resource,
    Component,
    Compound,
    Tag,
    Sequence(&'static [Layout]),
    List(usize, &'static Layout),
    Optional(&'static Layout),
    Either(&'static Layout, &'static Layout),
    RegistryId(&'static str),
    Holder(&'static str, &'static Layout),
    HolderSet(&'static str),
    Dispatch(&'static [Layout]),
    ItemTemplate,
    TypedComponent,
    TropicalFishPattern,
    EffectDetails,
}

use Layout::*;

const UNIT: Layout = Fixed(0);
const BOOL: Layout = Fixed(1);
const INT: Layout = Fixed(4);
const UUID: Layout = Fixed(16);
const STRING: Layout = Text(STRING_LIMIT);
const DYE: Layout = Enum(16);
const SOUND: Layout = Holder(
    "minecraft:sound_event",
    &Sequence(&[Resource, Optional(&Float)]),
);
const COMPONENT_ID: Layout = Enum(BUILTIN_TYPES.len() as u32);
const GLOBAL_POS: Layout = Sequence(&[Resource, Fixed(8)]);
const ENTITY_DATA: Layout = Sequence(&[RegistryId("minecraft:entity_type"), Compound]);
const EFFECT: Layout = Sequence(&[RegistryId("minecraft:mob_effect"), EffectDetails]);
const CONSUME_EFFECT: Layout = Dispatch(&[
    Sequence(&[List(LIST_LIMIT, &EFFECT), Float]),
    HolderSet("minecraft:mob_effect"),
    UNIT,
    Sequence(&[Float, BOOL]),
    SOUND,
]);
const FIREWORK: Layout = Sequence(&[
    Enum(5),
    List(LIST_LIMIT, &INT),
    List(LIST_LIMIT, &INT),
    BOOL,
    BOOL,
]);
const PROPERTY: Layout = Sequence(&[Text(64), STRING, Optional(&Text(1024))]);
const PROFILE_PROPERTIES: Layout = List(16, &PROPERTY);
const FULL_PROFILE: Layout = Sequence(&[UUID, Text(16), PROFILE_PROPERTIES]);
const PARTIAL_PROFILE: Layout =
    Sequence(&[Optional(&Text(16)), Optional(&UUID), PROFILE_PROPERTIES]);
const TEXTURE_PATCH: Layout = Sequence(&[
    Optional(&Resource),
    Optional(&Resource),
    Optional(&Resource),
    Optional(&BOOL),
]);
const KINETIC_CONDITION: Layout = Sequence(&[VarInt, Float, Float]);
const RESOLVABLE_INT: Layout = Either(&INT, &Resource);
const RESOLVABLE_FLOAT: Layout = Either(&Float, &Resource);
const SIGN_MESSAGES: Layout = Sequence(&[Component, Component, Component, Component]);
const BLOCK_PREDICATE: Layout = Sequence(&[
    Optional(&HolderSet("minecraft:block")),
    Optional(&List(
        LIST_LIMIT,
        &Sequence(&[
            STRING,
            Either(&STRING, &Sequence(&[Optional(&STRING), Optional(&STRING)])),
        ]),
    )),
    Optional(&Compound),
    List(LIST_LIMIT, &TypedComponent),
    List(64, &Sequence(&[BOOL, VarInt, Tag])),
]);

pub(crate) fn adventure_state_matches<'a>(
    payload: &[u8],
    registry: &RegistrySnapshot,
    state: &crate::registry::BlockState,
    domain: impl Fn(&str) -> Option<crate::predicates::world::PropertyDomain<'a>>,
) -> io::Result<bool> {
    use crate::predicates::world::{StatePropertiesPredicate, ValueMatcher};
    const BLOCKS: &str = "minecraft:block";
    let mut input = PacketReader::new(payload, None)?;
    let mut matches = false;
    for _ in 0..input.length(LIST_LIMIT, 1)? {
        let mut block_matches = true;
        if bool::read(&mut input)? {
            let block = registry.id(BLOCKS, &state.name);
            let count = read_id(&mut input)?;
            if count == 0 {
                let tag = Identifier::read(&mut input)?;
                block_matches = registry
                    .tag_ids(BLOCKS, tag.as_str())?
                    .is_some_and(|ids| block.is_some_and(|id| ids.contains(&id)));
            } else {
                block_matches = false;
                for _ in 1..count {
                    block_matches |= Some(read_id(&mut input)?) == block;
                }
            }
        }
        if bool::read(&mut input)? {
            let mut fields = Vec::new();
            for _ in 0..input.length(LIST_LIMIT, 1)? {
                let name = input.string(STRING_LIMIT)?;
                let value = if bool::read(&mut input)? {
                    ValueMatcher::Exact(input.string(STRING_LIMIT)?)
                } else {
                    let mut bound = || {
                        bool::read(&mut input)?
                            .then(|| input.string(STRING_LIMIT))
                            .transpose()
                    };
                    ValueMatcher::Range {
                        min: bound()?,
                        max: bound()?,
                    }
                };
                fields.push((name, value));
            }
            block_matches &= StatePropertiesPredicate(fields).matches(state, &domain);
        }
        // This caller matches a block without a block entity. The
        // BlockInWorld overload ignores component matchers.
        if bool::read(&mut input)? {
            Compound.read(&mut input, 0, Some(registry))?;
            block_matches = false;
        }
        List(LIST_LIMIT, &TypedComponent).read(&mut input, 0, Some(registry))?;
        List(64, &Sequence(&[BOOL, VarInt, Tag])).read(&mut input, 0, Some(registry))?;
        matches |= block_matches;
    }
    input.finish()?;
    Ok(matches)
}

fn check_registry_id(registry: Option<&RegistrySnapshot>, table: &str, id: u32) -> io::Result<()> {
    if registry.is_some_and(|registry| registry.name(table, id).is_none()) {
        return Err(invalid("unknown item component registry entry"));
    }
    Ok(())
}

impl Layout {
    fn read(
        self,
        input: &mut PacketReader<'_, '_>,
        depth: usize,
        registry: Option<&RegistrySnapshot>,
    ) -> io::Result<()> {
        match self {
            Fixed(count) => {
                input.take(count)?;
            }
            Float => {
                f32::read(input)?;
            }
            Double => {
                f64::read(input)?;
            }
            VarInt => {
                input.var_int()?;
            }
            Enum(count) => {
                if read_id(input)? >= count {
                    return Err(invalid("invalid item component ordinal or ID"));
                }
            }
            Text(max) => {
                input.string(max)?;
            }
            Resource => {
                Identifier::read(input)?;
            }
            Component => {
                crate::protocol_game::Component::read(input)?;
            }
            Compound | Tag => {
                let (tag, bytes) = nbt::read_network_prefix(input.input, Limits::default())
                    .map_err(io::Error::other)?;
                if matches!(self, Compound) && !matches!(tag, nbt::Tag::Compound(_)) {
                    return Err(invalid("expected compound item component NBT"));
                }
                input.take(bytes)?;
            }
            Sequence(fields) => {
                for field in fields {
                    field.read(input, depth, registry)?;
                }
            }
            List(max, element) => {
                let count = input.length(max, 1)?;
                for _ in 0..count {
                    element.read(input, depth, registry)?;
                }
            }
            Optional(value) => {
                if bool::read(input)? {
                    value.read(input, depth, registry)?;
                }
            }
            Either(left, right) => {
                let value = if bool::read(input)? { left } else { right };
                value.read(input, depth, registry)?;
            }
            RegistryId(table) => check_registry_id(registry, table, read_id(input)?)?,
            Holder(table, direct) => match read_id(input)? {
                0 => direct.read(input, depth, registry)?,
                reference => check_registry_id(registry, table, reference - 1)?,
            },
            HolderSet(table) => match read_id(input)? {
                0 => Resource.read(input, depth, registry)?,
                wire_count => {
                    let count = (wire_count - 1) as usize;
                    if count > input.remaining() {
                        return Err(invalid("truncated item component holder set"));
                    }
                    for _ in 0..count {
                        check_registry_id(registry, table, read_id(input)?)?;
                    }
                }
            },
            Dispatch(values) => {
                let value = values
                    .get(read_id(input)? as usize)
                    .ok_or_else(|| invalid("invalid item component variant"))?;
                value.read(input, depth, registry)?;
            }
            ItemTemplate => skip_template(input, depth + 1, registry)?,
            TypedComponent => {
                let id = read_id(input)?;
                let key = match registry {
                    Some(registry) => registry
                        .name("minecraft:data_component_type", id)
                        .ok_or_else(|| invalid("unknown typed item component"))?,
                    None => component_key(id)?,
                };
                read_registered_value(input, key, depth + 1, registry)?;
            }
            TropicalFishPattern => {
                let id = read_id(input)?;
                if id >> 8 > 5 || id & 255 > 1 {
                    return Err(invalid("invalid tropical fish pattern"));
                }
            }
            EffectDetails => {
                for _ in 0..=64 - depth {
                    input.var_int()?;
                    input.var_int()?;
                    input.take(3)?;
                    if !bool::read(input)? {
                        return Ok(());
                    }
                }
                return Err(invalid("mob effect details exceed codec depth limit"));
            }
        }
        Ok(())
    }
}

pub(super) fn read_value(
    input: &mut PacketReader<'_, '_>,
    key: &str,
    depth: usize,
) -> io::Result<()> {
    read_registered_value(input, key, depth, None)
}

pub(super) fn read_registered_value(
    input: &mut PacketReader<'_, '_>,
    key: &str,
    depth: usize,
    registry: Option<&RegistrySnapshot>,
) -> io::Result<()> {
    if depth > 64 {
        return Err(invalid("item component nesting exceeds codec depth limit"));
    }
    let key = key
        .strip_prefix("minecraft:")
        .ok_or_else(|| invalid("unknown item component namespace"))?;
    let layout = match key {
        "custom_data" | "bucket_entity_data" => Compound,
        "map_decorations"
        | "debug_stick_state"
        | "recipes"
        | "lock"
        | "container_loot"
        | "intangible_projectile" => Tag,
        "max_stack_size"
        | "max_damage"
        | "damage"
        | "repair_cost"
        | "enchantable"
        | "additional_trade_cost"
        | "villager_food"
        | "map_id"
        | "ominous_bottle_amplifier" => VarInt,
        "unbreakable" | "creative_slot_lock" | "glider" | "waxed" => UNIT,
        "use_effects" => Sequence(&[BOOL, BOOL, Float]),
        "custom_name" | "item_name" => Component,
        "minimum_attack_charge" | "potion_duration_scale" => Float,
        "damage_type" => RegistryId("minecraft:damage_type"),
        "block_transformer" => RegistryId("minecraft:block_transformer"),
        "provides_pottery_pattern" => RegistryId("minecraft:decorated_pot_pattern"),
        "villager/variant" => RegistryId("minecraft:villager_type"),
        "wolf/variant" => RegistryId("minecraft:wolf_variant"),
        "wolf/sound_variant" => RegistryId("minecraft:wolf_sound_variant"),
        "pig/variant" => RegistryId("minecraft:pig_variant"),
        "pig/sound_variant" => RegistryId("minecraft:pig_sound_variant"),
        "cow/variant" => RegistryId("minecraft:cow_variant"),
        "cow/sound_variant" => RegistryId("minecraft:cow_sound_variant"),
        "chicken/variant" => RegistryId("minecraft:chicken_variant"),
        "chicken/sound_variant" => RegistryId("minecraft:chicken_sound_variant"),
        "zombie_nautilus/variant" => RegistryId("minecraft:zombie_nautilus_variant"),
        "frog/variant" => RegistryId("minecraft:frog_variant"),
        "cat/variant" => RegistryId("minecraft:cat_variant"),
        "cat/sound_variant" => RegistryId("minecraft:cat_sound_variant"),
        "item_model" | "tooltip_style" | "note_block_sound" => Resource,
        "lore" => List(256, &Component),
        "rarity" => Enum(4),
        "enchantments" | "stored_enchantments" => List(
            LIST_LIMIT,
            &Sequence(&[RegistryId("minecraft:enchantment"), VarInt]),
        ),
        "can_place_on" | "can_break" => List(LIST_LIMIT, &BLOCK_PREDICATE),
        "attribute_modifiers" => List(
            LIST_LIMIT,
            &Sequence(&[
                RegistryId("minecraft:attribute"),
                Resource,
                Double,
                Enum(3),
                Enum(11),
                Dispatch(&[UNIT, UNIT, Component]),
            ]),
        ),
        "custom_model_data" => Sequence(&[
            List(LIST_LIMIT, &Float),
            List(LIST_LIMIT, &BOOL),
            List(LIST_LIMIT, &STRING),
            List(LIST_LIMIT, &INT),
        ]),
        "tooltip_display" => Sequence(&[BOOL, List(LIST_LIMIT, &COMPONENT_ID)]),
        "enchantment_glint_override" => BOOL,
        "food" => Sequence(&[VarInt, Float, BOOL]),
        "consumable" => Sequence(&[
            Float,
            Enum(12),
            SOUND,
            BOOL,
            List(LIST_LIMIT, &CONSUME_EFFECT),
        ]),
        "use_remainder" | "sulfur_cube_content" => ItemTemplate,
        "use_cooldown" => Sequence(&[Float, Optional(&Resource)]),
        "damage_resistant" => HolderSet("minecraft:damage_type"),
        "repairable" => HolderSet("minecraft:item"),
        "provides_banner_patterns" => HolderSet("minecraft:banner_pattern"),
        "tool" => Sequence(&[
            List(
                LIST_LIMIT,
                &Sequence(&[
                    HolderSet("minecraft:block"),
                    Optional(&Float),
                    Optional(&BOOL),
                ]),
            ),
            Float,
            VarInt,
            BOOL,
        ]),
        "weapon" => Sequence(&[VarInt, Float]),
        "attack_range" => Sequence(&[Float, Float, Float, Float, Float, Float]),
        "equippable" => Sequence(&[
            Enum(8),
            SOUND,
            Optional(&Resource),
            Optional(&Resource),
            Optional(&HolderSet("minecraft:entity_type")),
            BOOL,
            BOOL,
            BOOL,
            BOOL,
            BOOL,
            SOUND,
        ]),
        "death_protection" => List(LIST_LIMIT, &CONSUME_EFFECT),
        "blocks_attacks" => Sequence(&[
            Float,
            Float,
            List(
                LIST_LIMIT,
                &Sequence(&[
                    Float,
                    Optional(&HolderSet("minecraft:damage_type")),
                    Float,
                    Float,
                ]),
            ),
            Float,
            Float,
            Float,
            Optional(&HolderSet("minecraft:damage_type")),
            Optional(&SOUND),
            Optional(&SOUND),
        ]),
        "piercing_weapon" => Sequence(&[BOOL, BOOL, Optional(&SOUND), Optional(&SOUND)]),
        "kinetic_weapon" => Sequence(&[
            VarInt,
            VarInt,
            Optional(&KINETIC_CONDITION),
            Optional(&KINETIC_CONDITION),
            Optional(&KINETIC_CONDITION),
            Float,
            Float,
            Optional(&SOUND),
            Optional(&SOUND),
        ]),
        "attack_animation" | "interact_animation" => {
            return SwingAnimation::read(input).map(|_| ());
        }
        "dye"
        | "base_color"
        | "wolf/collar"
        | "tropical_fish/base_color"
        | "tropical_fish/pattern_color"
        | "cat/collar"
        | "sheep/color"
        | "shulker/color"
        | "cushion/color" => DYE,
        "dyed_color" => INT,
        "map_post_processing" | "fox/variant" | "mooshroom/variant" => Enum(2),
        "charged_projectiles" => List(1024, &ItemTemplate),
        "bundle_contents" => List(256, &ItemTemplate),
        "container" => List(256, &Optional(&ItemTemplate)),
        "potion_contents" => Sequence(&[
            Optional(&RegistryId("minecraft:potion")),
            Optional(&INT),
            List(LIST_LIMIT, &EFFECT),
            Optional(&STRING),
        ]),
        "suspicious_stew_effects" => List(
            LIST_LIMIT,
            &Sequence(&[RegistryId("minecraft:mob_effect"), VarInt]),
        ),
        "writable_book_content" => List(100, &Sequence(&[Text(1024), Optional(&Text(1024))])),
        "written_book_content" => Sequence(&[
            Text(32),
            Optional(&Text(32)),
            STRING,
            VarInt,
            List(LIST_LIMIT, &Sequence(&[Component, Optional(&Component)])),
            BOOL,
        ]),
        "trim" => Sequence(&[
            Holder("minecraft:trim_material", &Sequence(&[Resource, Component])),
            Holder(
                "minecraft:trim_pattern",
                &Sequence(&[Resource, Component, BOOL]),
            ),
        ]),
        "entity_data" => ENTITY_DATA,
        "block_entity_data" => Sequence(&[RegistryId("minecraft:block_entity_type"), Compound]),
        "instrument" => Holder(
            "minecraft:instrument",
            &Sequence(&[SOUND, Float, Float, VarInt, Component]),
        ),
        "provides_trim_material" => {
            Holder("minecraft:trim_material", &Sequence(&[Resource, Component]))
        }
        "jukebox_playable" => Holder(
            "minecraft:jukebox_song",
            &Sequence(&[SOUND, Component, Float, VarInt]),
        ),
        "lodestone_tracker" => Sequence(&[Optional(&GLOBAL_POS), BOOL]),
        "firework_explosion" => FIREWORK,
        "fireworks" => Sequence(&[VarInt, List(256, &FIREWORK)]),
        "profile" => Sequence(&[Either(&FULL_PROFILE, &PARTIAL_PROFILE), TEXTURE_PATCH]),
        "banner_patterns" => List(
            LIST_LIMIT,
            &Sequence(&[
                Holder("minecraft:banner_pattern", &Sequence(&[Resource, STRING])),
                DYE,
            ]),
        ),
        "pot_decorations" => Sequence(&[
            Optional(&ItemTemplate),
            Optional(&ItemTemplate),
            Optional(&ItemTemplate),
            Optional(&ItemTemplate),
        ]),
        "block_state" => List(LIST_LIMIT, &Sequence(&[STRING, STRING])),
        "bees" => List(LIST_LIMIT, &Sequence(&[ENTITY_DATA, VarInt, VarInt])),
        "break_sound" => SOUND,
        "compostable" => RESOLVABLE_INT,
        "cooking_fuel" | "brewing_fuel" => Sequence(&[RESOLVABLE_INT, RESOLVABLE_FLOAT]),
        "mob_visibility" => Sequence(&[HolderSet("minecraft:entity_type"), Float]),
        "salmon/size" => Enum(3),
        "parrot/variant" | "axolotl/variant" => Enum(5),
        "tropical_fish/pattern" => TropicalFishPattern,
        "rabbit/variant" => VarInt,
        "horse/variant" => Enum(7),
        "painting/variant" => Holder(
            "minecraft:painting_variant",
            &Sequence(&[
                VarInt,
                VarInt,
                Resource,
                Optional(&Component),
                Optional(&Component),
            ]),
        ),
        "llama/variant" => Enum(4),
        "sign_text_front" | "sign_text_back" => {
            Sequence(&[SIGN_MESSAGES, Optional(&SIGN_MESSAGES), DYE, BOOL])
        }
        _ => return Err(invalid("missing item component stream layout")),
    };
    layout.read(input, depth, registry)
}
