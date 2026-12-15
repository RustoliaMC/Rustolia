//! Stream layouts for the variable-size values inside bare item component
//! patches. A value is retained as wire bytes after its boundary is checked.

use std::io;

use crate::components::BUILTIN_TYPES;
use crate::nbt::{self, Limits};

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
    Holder(&'static Layout),
    HolderSet,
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
const SOUND: Layout = Holder(&Sequence(&[Resource, Optional(&Float)]));
const COMPONENT_ID: Layout = Enum(BUILTIN_TYPES.len() as u32);
const GLOBAL_POS: Layout = Sequence(&[Resource, Fixed(8)]);
const TYPED_DATA: Layout = Sequence(&[VarInt, Compound]);
const EFFECT: Layout = Sequence(&[VarInt, EffectDetails]);
const CONSUME_EFFECT: Layout = Dispatch(&[
    Sequence(&[List(LIST_LIMIT, &EFFECT), Float]),
    HolderSet,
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
    Optional(&HolderSet),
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

impl Layout {
    fn read(self, input: &mut PacketReader<'_, '_>, depth: usize) -> io::Result<()> {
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
                    field.read(input, depth)?;
                }
            }
            List(max, element) => {
                let count = input.length(max, 1)?;
                for _ in 0..count {
                    element.read(input, depth)?;
                }
            }
            Optional(value) => {
                if bool::read(input)? {
                    value.read(input, depth)?;
                }
            }
            Either(left, right) => {
                let value = if bool::read(input)? { left } else { right };
                value.read(input, depth)?;
            }
            Holder(direct) => {
                if read_id(input)? == 0 {
                    direct.read(input, depth)?;
                }
            }
            HolderSet => match read_id(input)? {
                0 => Resource.read(input, depth)?,
                wire_count => {
                    let count = (wire_count - 1) as usize;
                    if count > input.remaining() {
                        return Err(invalid("truncated item component holder set"));
                    }
                    for _ in 0..count {
                        read_id(input)?;
                    }
                }
            },
            Dispatch(values) => {
                let value = values
                    .get(read_id(input)? as usize)
                    .ok_or_else(|| invalid("invalid item component variant"))?;
                value.read(input, depth)?;
            }
            ItemTemplate => skip_template(input, depth + 1)?,
            TypedComponent => {
                let key = component_key(read_id(input)?)?;
                read_value(input, key, depth + 1)?;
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
        "damage_type"
        | "block_transformer"
        | "provides_pottery_pattern"
        | "villager/variant"
        | "wolf/variant"
        | "wolf/sound_variant"
        | "pig/variant"
        | "pig/sound_variant"
        | "cow/variant"
        | "cow/sound_variant"
        | "chicken/variant"
        | "chicken/sound_variant"
        | "zombie_nautilus/variant"
        | "frog/variant"
        | "cat/variant"
        | "cat/sound_variant" => VarInt,
        "item_model" | "tooltip_style" | "note_block_sound" => Resource,
        "lore" => List(256, &Component),
        "rarity" => Enum(4),
        "enchantments" | "stored_enchantments" => List(LIST_LIMIT, &Sequence(&[VarInt, VarInt])),
        "can_place_on" | "can_break" => List(LIST_LIMIT, &BLOCK_PREDICATE),
        "attribute_modifiers" => List(
            LIST_LIMIT,
            &Sequence(&[
                VarInt,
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
        "damage_resistant" | "repairable" | "provides_banner_patterns" => HolderSet,
        "tool" => Sequence(&[
            List(
                LIST_LIMIT,
                &Sequence(&[HolderSet, Optional(&Float), Optional(&BOOL)]),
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
            Optional(&HolderSet),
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
                &Sequence(&[Float, Optional(&HolderSet), Float, Float]),
            ),
            Float,
            Float,
            Float,
            Optional(&HolderSet),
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
            Optional(&VarInt),
            Optional(&INT),
            List(LIST_LIMIT, &EFFECT),
            Optional(&STRING),
        ]),
        "suspicious_stew_effects" => List(LIST_LIMIT, &Sequence(&[VarInt, VarInt])),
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
            Holder(&Sequence(&[Resource, Component])),
            Holder(&Sequence(&[Resource, Component, BOOL])),
        ]),
        "entity_data" | "block_entity_data" => TYPED_DATA,
        "instrument" => Holder(&Sequence(&[SOUND, Float, Float, VarInt, Component])),
        "provides_trim_material" => Holder(&Sequence(&[Resource, Component])),
        "jukebox_playable" => Holder(&Sequence(&[SOUND, Component, Float, VarInt])),
        "lodestone_tracker" => Sequence(&[Optional(&GLOBAL_POS), BOOL]),
        "firework_explosion" => FIREWORK,
        "fireworks" => Sequence(&[VarInt, List(256, &FIREWORK)]),
        "profile" => Sequence(&[Either(&FULL_PROFILE, &PARTIAL_PROFILE), TEXTURE_PATCH]),
        "banner_patterns" => List(
            LIST_LIMIT,
            &Sequence(&[Holder(&Sequence(&[Resource, STRING])), DYE]),
        ),
        "pot_decorations" => Sequence(&[
            Optional(&ItemTemplate),
            Optional(&ItemTemplate),
            Optional(&ItemTemplate),
            Optional(&ItemTemplate),
        ]),
        "block_state" => List(LIST_LIMIT, &Sequence(&[STRING, STRING])),
        "bees" => List(LIST_LIMIT, &Sequence(&[TYPED_DATA, VarInt, VarInt])),
        "break_sound" => SOUND,
        "compostable" => RESOLVABLE_INT,
        "cooking_fuel" | "brewing_fuel" => Sequence(&[RESOLVABLE_INT, RESOLVABLE_FLOAT]),
        "mob_visibility" => Sequence(&[HolderSet, Float]),
        "salmon/size" => Enum(3),
        "parrot/variant" | "axolotl/variant" => Enum(5),
        "tropical_fish/pattern" => TropicalFishPattern,
        "rabbit/variant" => VarInt,
        "horse/variant" => Enum(7),
        "painting/variant" => Holder(&Sequence(&[
            VarInt,
            VarInt,
            Resource,
            Optional(&Component),
            Optional(&Component),
        ])),
        "llama/variant" => Enum(4),
        "sign_text_front" | "sign_text_back" => {
            Sequence(&[SIGN_MESSAGES, Optional(&SIGN_MESSAGES), DYE, BOOL])
        }
        _ => return Err(invalid("missing item component stream layout")),
    };
    layout.read(input, depth)
}
