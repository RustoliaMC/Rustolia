//! ItemStack component patches. The creative client sends delimited values,
//! whereas the server sends bare values and receives only hashes on clicks.
mod banner;
mod books;
mod bundle;
mod consumable;
mod container;
mod fireworks;
mod fish;
mod hive;
mod instrument;
mod lore;
mod patrol;
mod profile;
mod resistance;
use super::{COMPONENTS, StackView, finish};
use crate::anvil::{CUSTOM_NAME, REPAIRABLE, repairable};
use crate::books::{WRITABLE_CONTENT, WRITTEN_CONTENT};
use crate::brewing::{CONTENTS, POTIONS, potion_name};
use crate::components::ComponentValueCodec;
use crate::consumption::custom::{
    self, COOLDOWN, DEATH_PROTECTION, FOOD, REMAINDER, USE, USE_EFFECTS,
};
use crate::consumption::drink;
use crate::crafting::fireworks::{EXPLOSION, Explosion, FIREWORKS, Fireworks};
use crate::crafting::stew::{self, StewEffect};
use crate::crafting::{dye, pot};
use crate::enchanting::ENCHANTABLE;
use crate::enchantment_system::{Enchantable, Repairable};
use crate::enchantments::{ACTIVE, REGISTRY, STORED, valid_levels};
use crate::item_behaviors_inventory::charged;
use crate::item_components_crafting::{Identifier, component::BlocksAttacks, wire::StreamCodec};
use crate::nbt::{self, Compound, Tag};
use crate::player_data::StandAppearance;
use crate::player_data::{BANNER_PATTERNS, BASE_COLOR, Item, MapPostProcessing};
use crate::protocol::{invalid, put_varint, varint};
use crate::registry::RegistrySnapshot;
use crate::smithing::{ArmorTrim, MATERIAL, PATTERN, TRIM};
use std::io;

const DEBUG_STICK_STATE: &str = "minecraft:debug_stick_state";
const RARITIES: [&str; 4] = ["common", "uncommon", "rare", "epic"];

impl Item {
    /// ResolvableProfile.STREAM_CODEC is shared by item patches and entity metadata.
    pub(crate) fn write_profile_component(bytes: &mut Vec<u8>, value: &Tag) -> io::Result<()> {
        profile::write(bytes, value)
    }
}

fn debug_stick_state(item: &Item) -> Option<Tag> {
    // Item keeps the selection map alongside its general component patch.
    if !item.has_components() {
        return None;
    }
    let Tag::Compound(mut stack) = item.compound(None) else {
        unreachable!();
    };
    let Some(Tag::Compound(mut patch)) = stack.remove("components") else {
        return None;
    };
    match patch.remove(DEBUG_STICK_STATE) {
        Some(state @ Tag::Compound(_)) => Some(state),
        _ => None,
    }
}

fn read_debug_stick_state(
    body: &mut &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
) -> io::Result<bool> {
    let limits = nbt::Limits {
        max_depth: 2,
        ..nbt::Limits::default()
    };
    let Ok((Tag::Compound(fields), len)) = nbt::read_network_prefix(body, limits) else {
        return Ok(false);
    };
    let mut state = Compound::new();
    for (block, value) in fields.iter() {
        let Ok(block) = Identifier::parse(&block.to_string_lossy()) else {
            return Ok(false);
        };
        let Tag::String(property) = value else {
            return Ok(false);
        };
        let property = property.to_string_lossy();
        let has_property = registry
            .default_block_state(block.as_str())
            .and_then(|id| registry.block_state(id))
            .is_some_and(|state| state.pairs().any(|(name, _)| name == property));
        if !has_property || state.insert(block.as_str(), value.clone()).is_some() {
            return Ok(false);
        }
    }
    let Tag::Compound(mut stack) = item.compound(None) else {
        unreachable!();
    };
    let mut patch = match stack.remove("components") {
        Some(Tag::Compound(patch)) => patch,
        _ => Compound::new(),
    };
    if patch.get(DEBUG_STICK_STATE).is_some() {
        return Err(invalid("duplicate item component"));
    }
    patch.insert(DEBUG_STICK_STATE, Tag::Compound(state));
    stack.insert("components", Tag::Compound(patch));
    let mut decoded = Item::parse_template(&stack)?;
    if let Some(preview) = item.map_post_processing() {
        decoded.set_map_post_processing(Some(preview))?;
    }
    decoded.toggle_bundle_selection(item.bundle_selection());
    *item = decoded;
    *body = &body[len..];
    Ok(true)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn debug_stick_state_round_trips_protocol_777_slots() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut item = Item::new("debug_stick", 1)?;
    item.set_debug_stick_property("minecraft:oak_log", "axis");
    item.set_debug_stick_property("minecraft:oak_stairs", "facing");
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(item.clone());
    let packet = crate::menu::Menu::inventory().slot_sync(36, &inventory, &registry)?;
    let mut body = packet.as_slice();
    assert_eq!(varint(&mut body, 5)?, 0); // Player inventory menu
    assert_eq!(varint(&mut body, 5)?, 1); // State ID
    assert_eq!(super::take::<2>(&mut body)?, 36i16.to_be_bytes());
    assert_eq!(varint(&mut body, 5)?, 1); // Stack count
    let key = registry.name("minecraft:item", varint(&mut body, 5)?);
    assert_eq!(key, Some("minecraft:debug_stick"));

    let mut bare = body;
    let mut decoded = Item::new(key.unwrap(), 1)?;
    assert!(read_values(
        &mut bare,
        &registry,
        &mut decoded,
        PatchKind::Template,
        0,
        &mut 99,
    )?);
    finish(bare)?;
    assert_eq!(decoded, item);

    assert_eq!(varint(&mut body, 5)?, 1); // Added components
    assert_eq!(varint(&mut body, 5)?, 0); // Removed components
    let id = varint(&mut body, 5)?;
    assert_eq!(registry.name(COMPONENTS, id), Some(DEBUG_STICK_STATE));
    assert_eq!(body.first(), Some(&10)); // Unnamed NBT compound
    let mut creative = vec![1, 0];
    put_varint(&mut creative, id as usize);
    put_varint(&mut creative, body.len());
    creative.extend(body);
    let mut decoded = Item::new("debug_stick", 1)?;
    assert!(read_patch(&creative, &registry, &mut decoded)?);
    assert_eq!(decoded, item);
    Ok(())
}

fn valid(item: &Item, registry: Option<&RegistrySnapshot>) -> bool {
    valid_nested(item, registry, 0)
}

fn valid_nested(item: &Item, registry: Option<&RegistrySnapshot>, depth: u8) -> bool {
    let entry = |child: &Item| {
        valid_patch(child, registry)
            && (!child.has_container() || container::valid_contents(child, registry, depth))
    };
    entry(item)
        && (item.components().get(Item::BUNDLE_CONTENTS).is_none()
            || item.bundle_load(registry, entry).is_some())
}

fn valid_patch(item: &Item, registry: Option<&RegistrySnapshot>) -> bool {
    item.components().iter().all(|(name, value)| {
        let name = name.to_string_lossy();
        match (name.as_str(), value) {
            (key, Tag::Compound(body)) if key.starts_with('!') => {
                let name = &key[1..];
                body.is_empty()
                    && crate::components::builtin_type(name).is_some()
                    && registry.is_none_or(|registry| registry.id(COMPONENTS, name).is_some())
                    && item.components().get(name).is_none()
            }
            (Item::MAX_DAMAGE, Tag::Int(n)) => {
                *n > 0
                    && item.count == 1
                    && registry.is_none_or(|registry| item.metadata(registry).is_some())
            }
            (Item::UNBREAKABLE, _) => item.unbreakable(),
            (Item::MAX_STACK_SIZE, Tag::Int(_)) => {
                item.stack_size(0).is_some_and(|limit| item.count <= limit)
                    && registry.is_none_or(|registry| item.metadata(registry).is_some())
            }
            (Item::DAMAGE_RESISTANT, Tag::Compound(_)) => item.valid_resistance(registry),
            (key @ (Item::PROFILE | Item::NOTE_SOUND), tag) => {
                Item::head_component(key, tag).as_ref() == Some(tag)
            }
            ("minecraft:damage", Tag::Int(n)) => {
                *n >= 0
                    && registry.is_none_or(|registry| {
                        item.metadata(registry).is_some_and(|meta| {
                            meta.max_damage != 0 && *n as u32 <= meta.max_damage
                        })
                    })
            }
            ("minecraft:repair_cost", Tag::Int(n)) => *n >= 0,
            (key @ (FOOD | USE | REMAINDER | COOLDOWN | USE_EFFECTS | DEATH_PROTECTION), tag) => {
                custom::Component::parse(key, tag, registry).is_some()
            }
            (key, tag) if fish::component(key) && !matches!(tag, Tag::ByteArray(_)) => {
                item.valid_fish_component(key, tag)
            }
            (Item::OMINOUS_AMPLIFIER, Tag::Int(value)) => (0..=4).contains(value),
            (Item::RECIPES, Tag::List(_)) => item.recipe_keys().is_some(),
            (Item::MAP_ID, Tag::Int(_)) => true,
            (Item::INSTRUMENT, tag) => instrument::valid(tag, registry),
            (Item::PAINTING_VARIANT, Tag::String(_)) => {
                item.painting_variant().is_some_and(|key| {
                    registry.is_none_or(|r| r.id(Item::PAINTING_TABLE, &key).is_some())
                })
            }
            (Item::MAP_DECORATIONS, Tag::Compound(markers)) => {
                let number = |value: Option<&Tag>| {
                    matches!(
                        value,
                        Some(
                            Tag::Byte(_)
                                | Tag::Short(_)
                                | Tag::Int(_)
                                | Tag::Long(_)
                                | Tag::Float(_)
                                | Tag::Double(_)
                        )
                    )
                };
                markers.iter().all(|(_, marker)| {
                    let Tag::Compound(fields) = marker else {
                        return false;
                    };
                    let Some(Tag::String(kind)) = fields.get("type") else {
                        return false;
                    };
                    Identifier::parse(&kind.to_string_lossy()).is_ok_and(|kind| {
                        registry.is_none_or(|r| {
                            r.id("minecraft:map_decoration_type", kind.as_str())
                                .is_some()
                        })
                    }) && ["x", "z", "rotation"]
                        .into_iter()
                        .all(|key| number(fields.get(key)))
                })
            }
            (MapPostProcessing::COMPONENT, _) => item.map_post_processing().is_some(),
            (dye::COMPONENT, Tag::Int(_)) => true,
            (Item::BEES, Tag::List(_)) => hive::valid(item, registry),
            (Item::ENTITY_DATA, Tag::Compound(_)) => {
                item.stand_appearance().is_ok()
                    && registry.is_none_or(|r| {
                        r.id("minecraft:entity_type", StandAppearance::ENTITY)
                            .is_some()
                    })
            }
            (Item::BLOCK_STATE, Tag::Compound(fields)) => fields
                .iter()
                .all(|(_, value)| matches!(value, Tag::String(_))),
            (Item::PATROL_NAME, tag) => {
                lore::valid_name(tag, false)
                    || item.patrol_component(&name).as_ref() == Some(tag)
                    || (item.id == "minecraft:abandoned_camp_map" && Item::camp_name(tag).is_some())
            }
            (Item::CHARGED_ARROW, Tag::List(_)) => charged::read(item).is_ok_and(|ammo| {
                // Only count-one arrows and rockets can be nested here.
                ammo.iter().all(|(projectile, _)| {
                    valid_patch(projectile, registry)
                        && registry.is_none_or(|r| {
                            projectile.metadata(r).is_some_and(|meta| meta.enabled)
                        })
                })
            }),
            (BANNER_PATTERNS, Tag::List(_)) => banner::valid(item, registry),
            (Item::BUNDLE_CONTENTS, Tag::List(_)) => item.is_bundle(),
            (Item::CONTAINER, Tag::List(_)) => item.container_capacity().is_some(),
            (Item::CONTAINER_LOOT, Tag::Compound(_)) => {
                item.is_shulker_box() && matches!(item.container_loot(), Ok(Some(_)))
            }
            (BASE_COLOR, Tag::String(color)) => {
                banner::write_color(&mut Vec::new(), &color.to_string_lossy()).is_ok()
            }
            (WRITABLE_CONTENT, tag) => books::valid(item, &name, tag),
            (WRITTEN_CONTENT, tag) => {
                item.id == crate::books::WRITTEN
                    && super::write_plugin_field(&mut Vec::new(), &name, tag).is_ok()
            }
            (Item::RARITY, Tag::String(rarity)) => RARITIES.iter().any(|name| *rarity == *name),
            (EXPLOSION, tag) => Explosion::parse(tag).is_some(),
            (FIREWORKS, tag) => Fireworks::parse(tag).is_some(),
            (CONTENTS, Tag::Compound(fields))
                if drink::carries_contents(&item.id) || item.components().get(USE).is_some() =>
            {
                drink::Bottle::parse(fields, registry).is_some()
            }
            (CONTENTS, Tag::Compound(fields)) => potion_name(fields, registry).is_some(),
            (drink::SCALE, value) => {
                (drink::carries_contents(&item.id) || item.components().get(USE).is_some())
                    && drink::scale(value).is_some()
            }
            (pot::COMPONENT, Tag::Compound(fields)) => {
                item.id == pot::ITEM
                    && pot::templates(fields).is_some_and(|sides| {
                        sides.iter().flatten().all(|side| match registry {
                            Some(r) => crate::menu::metadata(r, side).is_ok(),
                            None => supported(side),
                        })
                    })
            }
            (stew::COMPONENT, tag) => {
                (item.id == stew::ITEM || item.components().get(USE).is_some())
                    && StewEffect::parse_all(tag, registry).is_some()
            }
            (TRIM, Tag::Compound(fields)) => ArmorTrim::parse(fields, registry).is_some(),
            (CUSTOM_NAME, tag) => lore::valid_name(tag, true),
            (Item::LORE, Tag::List(lines)) => lore::valid(lines),
            (REPAIRABLE, tag) => repairable(tag, registry).is_ok(),
            (ENCHANTABLE, _) => Enchantable::from_components(item.components()).is_some(),
            (ACTIVE | STORED, Tag::Compound(levels)) => valid_levels(levels, registry),
            (ACTIVE | STORED, _) => false,
            _ => {
                registry.is_none_or(|registry| registry.id(COMPONENTS, &name).is_some())
                    && super::write_other_component(&mut Vec::new(), registry, &name, value).is_ok()
            }
        }
    })
}

/// Checks the patch's structure before a registry is available.
pub fn supported(item: &Item) -> bool {
    valid(item, None)
}

pub fn supported_with_registry(item: &Item, registry: &RegistrySnapshot) -> bool {
    valid(item, Some(registry))
}

/// Decode only a creative DataComponentPatch.DELIMITED_STREAM_CODEC body.
/// A rejected or malformed patch leaves the original stack untouched.
pub fn read_patch(data: &[u8], registry: &RegistrySnapshot, item: &mut Item) -> io::Result<bool> {
    read_delimited(data, registry, item, PatchKind::Delimited)
}

fn read_delimited(
    mut data: &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
    kind: PatchKind,
) -> io::Result<bool> {
    let mut proposal = item.clone();
    let mut entries_left = 99;
    if !read_values(
        &mut data,
        registry,
        &mut proposal,
        kind,
        0,
        &mut entries_left,
    )? {
        return Ok(false);
    }
    finish(data)?;
    if proposal
        .metadata(registry)
        .is_none_or(|meta| proposal.count > meta.max_stack_size)
    {
        return Ok(false);
    }
    if (kind == PatchKind::Creative
        || entries_left < 99
        || proposal.has_container()
        || [
            CONTENTS,
            drink::SCALE,
            stew::COMPONENT,
            Item::MAX_DAMAGE,
            "minecraft:damage",
        ]
        .iter()
        .any(|name| proposal.components().get(name).is_some()))
        && !valid(&proposal, Some(registry))
    {
        return Ok(false);
    }
    *item = proposal;
    Ok(true)
}

impl crate::menu::Menu {
    /// Creative edits propose a complete stack. Reject a bad proposal as
    /// a unit, including values whose component codecs report an error.
    pub(crate) fn creative_stack(
        registry: &RegistrySnapshot,
        id: u32,
        count: u32,
        patch: &[u8],
    ) -> Option<Item> {
        let meta = registry.item_metadata(id)?;
        let name = registry.name("minecraft:item", id)?;
        if !meta.enabled || name == "minecraft:air" || !(1..=99).contains(&count) {
            return None;
        }
        let mut stack = Item::new(name, count as u8).ok()?;
        matches!(
            read_delimited(patch, registry, &mut stack, PatchKind::Creative),
            Ok(true)
        )
        .then_some(stack)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PatchKind {
    Delimited,
    Creative,
    Template,
    Remainder,
}

// The outer creative patch delimits each component. ItemStackTemplate
// inside PotDecorations or BundleContents uses the bare DataComponentPatch codec.
// Its constructor also retains explicit defaults (empty enchantments,
// zero repair cost) that an ordinary ItemStack would drop.
fn read_values(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    proposal: &mut Item,
    kind: PatchKind,
    depth: u8,
    entries_left: &mut u8,
) -> io::Result<bool> {
    let creative = kind == PatchKind::Creative;
    let delimited = creative || kind == PatchKind::Delimited;
    let count = varint(data, 5)?;
    let removed = varint(data, 5)?;
    let types = registry.entries(COMPONENTS).map_or(0, <[String]>::len);
    if count.saturating_add(removed) as usize > types
        || count.saturating_add(removed) as usize > data.len()
        || kind == PatchKind::Remainder && count.saturating_add(removed) > 16
    {
        return Ok(false);
    }
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..count {
        let id = varint(data, 5)?;
        let Some(name) = registry.name(COMPONENTS, id) else {
            return Ok(false);
        };
        if kind == PatchKind::Remainder && (count > 16 || !custom::remainder_key(name)) {
            return Ok(false);
        }
        if !seen.insert(id) || proposal.components().get(name).is_some() {
            return Err(invalid("duplicate item component"));
        }
        let mut body = if delimited {
            let size = varint(data, 5)? as usize;
            let (value, rest) = data
                .split_at_checked(size)
                .ok_or_else(|| invalid("truncated item component"))?;
            *data = rest;
            value
        } else {
            *data
        };
        match name {
            key if creative && super::plugin_value(key) => {
                proposal.insert_patch_component(name, super::read_plugin_field(name, body)?);
                body = &[];
            }
            Item::BLOCK_STATE if creative => {
                let count = varint(&mut body, 5)? as usize;
                if count > body.len() / 2 {
                    return Ok(false);
                }
                let mut fields = Compound::new();
                for _ in 0..count {
                    let key = crate::protocol::read_string(&mut body, 32767)?;
                    let value = crate::protocol::read_string(&mut body, 32767)?;
                    if fields.insert(key, Tag::String(value.into())).is_some() {
                        return Ok(false);
                    }
                }
                proposal.insert_patch_component(name, Tag::Compound(fields));
            }
            Item::ENTITY_DATA
                if creative
                    && (proposal.id != StandAppearance::ENTITY
                        || registry.name("minecraft:entity_type", varint(&mut &*body, 5)?)
                            != Some(StandAppearance::ENTITY)) =>
            {
                let value = super::read_other_component(&mut body, registry, name, depth)?;
                proposal.insert_patch_component(name, value);
            }
            Item::PAINTING_VARIANT
                if creative && (proposal.id != Item::PAINTING || varint(&mut &*body, 5)? == 0) =>
            {
                let value = super::read_other_component(&mut body, registry, name, depth)?;
                proposal.insert_patch_component(name, value);
            }
            DEBUG_STICK_STATE => {
                if !read_debug_stick_state(&mut body, registry, proposal)? {
                    return Ok(false);
                }
            }
            Item::UNBREAKABLE => proposal.set_unbreakable(),
            Item::PROFILE | Item::NOTE_SOUND => {
                let value = if name == Item::PROFILE {
                    profile::read(&mut body)?
                } else {
                    Tag::String(crate::protocol::read_string(&mut body, 32767)?.into())
                };
                if !proposal.set_head_component(name, &value) {
                    return Ok(false);
                }
            }
            Item::MAX_DAMAGE => {
                let limit = varint(&mut body, 5)?;
                if !(1..=i32::MAX as u32).contains(&limit) {
                    return Ok(false);
                }
                let Some(meta) = registry
                    .id("minecraft:item", &proposal.id)
                    .and_then(|id| registry.item_metadata(id))
                else {
                    return Ok(false);
                };
                proposal.set_durability(limit, if delimited { meta.max_damage } else { 0 })?;
            }
            Item::MAX_STACK_SIZE => {
                let size = varint(&mut body, 5)?;
                if !(1..=99).contains(&size) {
                    return Ok(false);
                }
                let Some(id) = registry.id("minecraft:item", &proposal.id) else {
                    return Ok(false);
                };
                let Some(meta) = registry.item_metadata(id) else {
                    return Ok(false);
                };
                proposal.set_stack_size(size as u8, meta.max_stack_size, !delimited);
            }
            Item::DAMAGE_RESISTANT => {
                if !resistance::read(&mut body, registry, proposal, kind == PatchKind::Template)? {
                    return Ok(false);
                }
            }
            Item::INSTRUMENT => {
                proposal.set_instrument_component(instrument::read(&mut body, registry)?)?;
            }
            Item::PAINTING_VARIANT => {
                // PaintingVariant.STREAM_CODEC uses ByteBufCodecs.holder.
                // Inline variants lack a durable registry identity.
                let Some(key) = varint(&mut body, 5)?
                    .checked_sub(1)
                    .and_then(|id| registry.name(Item::PAINTING_TABLE, id))
                else {
                    return Ok(false);
                };
                proposal.set_painting_variant(key)?;
            }
            FOOD | USE | REMAINDER | COOLDOWN | USE_EFFECTS | DEATH_PROTECTION => {
                let Some(fields) = consumable::read(&mut body, registry, name) else {
                    return Ok(false);
                };
                proposal.set_use_component(name, fields);
            }
            key if fish::component(key) => {
                let original = body;
                if !fish::read(&mut body, proposal, name)? {
                    if !creative {
                        return Ok(false);
                    }
                    body = original;
                    let value = super::read_other_component(&mut body, registry, name, depth)?;
                    proposal.insert_patch_component(name, value);
                }
            }
            Item::CHARGED_ARROW => {
                if !patrol::read(&mut body, registry, proposal, name)? {
                    let value = super::read_other_component(&mut body, registry, name, depth)?;
                    proposal.insert_patch_component(name, value);
                }
            }
            Item::RARITY => {
                let rarity = varint(&mut body, 5)? as usize;
                let Some(&key) = RARITIES.get(rarity) else {
                    return Ok(false);
                };
                proposal.insert_patch_component(name, Tag::String(key.into()));
            }
            Item::ENTITY_DATA => {
                if registry.name("minecraft:entity_type", varint(&mut body, 5)?)
                    != Some(StandAppearance::ENTITY)
                {
                    return Ok(false);
                }
                let limits = nbt::Limits {
                    max_bytes: 4096,
                    max_tags: 64,
                    max_depth: 5,
                };
                let Ok((Tag::Compound(fields), len)) = nbt::read_network_prefix(body, limits)
                else {
                    return Ok(false);
                };
                if !proposal.add_stand_data(fields) {
                    return Ok(false);
                }
                body = &body[len..];
            }
            Item::BEES | Item::BLOCK_STATE => {
                let original = body;
                if !hive::read(&mut body, registry, proposal, name, delimited)? {
                    if !creative {
                        return Ok(false);
                    }
                    body = original;
                    let value = super::read_other_component(&mut body, registry, name, depth)?;
                    proposal.insert_patch_component(name, value);
                }
            }
            Item::CONTAINER => {
                if !container::read(&mut body, registry, proposal, depth)? {
                    return Ok(false);
                }
            }
            Item::BUNDLE_CONTENTS => {
                if !bundle::read(&mut body, registry, proposal, depth, entries_left)? {
                    return Ok(false);
                }
            }
            Item::MAP_DECORATIONS if creative => {
                let (value @ Tag::Compound(_), size) =
                    nbt::read_network_prefix(body, nbt::Limits::default())
                        .map_err(io::Error::other)?
                else {
                    return Ok(false);
                };
                proposal.insert_patch_component(name, value);
                body = &body[size..];
            }
            Item::MAP_DECORATIONS => {
                let Ok((tag, size)) =
                    nbt::read_network_prefix(&body[..body.len().min(192)], nbt::Limits::default())
                else {
                    return Ok(false);
                };
                let Some((icon, x, z)) = proposal.read_map_target(&tag) else {
                    return Ok(false);
                };
                if registry.id("minecraft:map_decoration_type", icon).is_none() {
                    return Ok(false);
                }
                proposal.set_map_target(x, z)?;
                body = &body[size..];
            }
            Item::MAP_ID if creative && !proposal.is_map() => {
                let id = varint(&mut body, 5)? as i32;
                proposal.insert_patch_component(name, Tag::Int(id));
            }
            Item::MAP_ID => {
                if !proposal.is_map() {
                    return Ok(false);
                }
                proposal.set_map_id(varint(&mut body, 5)? as i32)?;
            }
            REPAIRABLE => {
                let value = Repairable::read_stream(&mut body, registry)?;
                proposal.insert_patch_component(name, registry.decode_json(name, &value.to_json())?);
            }
            ENCHANTABLE => {
                let value = Enchantable::read_stream(&mut body)?;
                let mut fields = Compound::new();
                fields.insert("value", Tag::Int(value.value()));
                proposal.insert_patch_component(name, Tag::Compound(fields));
            }
            ACTIVE | STORED => {
                let count = varint(&mut body, 5)? as usize;
                if count > registry.entries(REGISTRY).map_or(0, <[String]>::len) {
                    return Ok(false);
                }
                let mut levels = Compound::new();
                for _ in 0..count {
                    let Some(key) = registry.name(REGISTRY, varint(&mut body, 5)?) else {
                        return Ok(false);
                    };
                    let level = varint(&mut body, 5)?;
                    if !(1..=255).contains(&level)
                        || levels.insert(key, Tag::Int(level as i32)).is_some()
                    {
                        return Err(invalid("invalid or duplicate enchantment"));
                    }
                }
                // An empty stored map on a non-book still changes anvil behavior.
                if delimited && (name == ACTIVE || proposal.id == "minecraft:enchanted_book") {
                    proposal.set_levels(name, levels);
                } else {
                    proposal.set_exact_levels(name, levels);
                }
            }
            dye::COMPONENT => {
                proposal.set_dyed_color(i32::from_be_bytes(super::take(&mut body)?));
            }
            BANNER_PATTERNS => {
                let original = body;
                if !banner::read(&mut body, registry, proposal)? {
                    if !creative {
                        return Ok(false);
                    }
                    body = original;
                    let value = super::read_other_component(&mut body, registry, name, depth)?;
                    proposal.insert_patch_component(name, value);
                }
            }
            BASE_COLOR if creative && proposal.id != "minecraft:shield" => {
                let color = banner::read_color(&mut body)?;
                proposal.insert_patch_component(name, Tag::String(color.into()));
            }
            BASE_COLOR => {
                if proposal.id != "minecraft:shield" {
                    return Ok(false);
                }
                proposal.set_base_color(Some(banner::read_color(&mut body)?))?;
            }
            WRITABLE_CONTENT | WRITTEN_CONTENT => {
                if !books::read(&mut body, name, proposal) {
                    return Ok(false);
                }
            }
            EXPLOSION | FIREWORKS => {
                if !fireworks::read(&mut body, name, proposal, creative)? {
                    return Ok(false);
                }
            }
            pot::COMPONENT => {
                if proposal.id != pot::ITEM {
                    return Ok(false);
                }
                let mut sides = [None, None, None, None];
                for slot in &mut sides {
                    match super::take::<1>(&mut body)? {
                        [0] => continue,
                        [1] => {}
                        _ => return Ok(false),
                    }
                    let id = varint(&mut body, 5)?;
                    let Some(name) = registry.name("minecraft:item", id) else {
                        return Ok(false);
                    };
                    if !pot::is_side(name)
                        || !registry.item_metadata(id).is_some_and(|meta| meta.enabled)
                        || varint(&mut body, 5)? != 1
                    {
                        return Ok(false);
                    }
                    let mut side = Item::new(name, 1)?;
                    if !read_values(
                        &mut body,
                        registry,
                        &mut side,
                        PatchKind::Template,
                        depth,
                        entries_left,
                    )? {
                        return Ok(false);
                    }
                    *slot = Some(side);
                }
                proposal.set_pot_sides(sides.each_ref().map(Option::as_ref))?;
            }
            stew::COMPONENT => {
                let count = varint(&mut body, 5)? as usize;
                if (proposal.id != stew::ITEM && count == 0) || count > custom::EFFECTS {
                    return Ok(false);
                }
                let mut effects = Vec::new();
                for _ in 0..count {
                    let Some(name) = registry.name(stew::EFFECTS, varint(&mut body, 5)?) else {
                        return Ok(false);
                    };
                    let Some(effect) = StewEffect::new(name, varint(&mut body, 5)? as i32) else {
                        return Ok(false);
                    };
                    effects.push(effect);
                }
                proposal.set_stew_effects(effects);
            }
            drink::SCALE => {
                let Some(value) = consumable::read_scale(&mut body) else {
                    return Ok(false);
                };
                proposal.set_potion_scale(value);
            }
            CONTENTS => {
                // A custom CONSUMABLE may occur later in the patch. Validate
                // cross-component eligibility once the full proposal exists.
                let Some(fields) = consumable::read_bottle(&mut body, registry) else {
                    return Ok(false);
                };
                // Potions and tipped arrows already have PotionContents.EMPTY.
                if fields.is_empty() {
                    if !drink::carries_contents(&proposal.id) || proposal.id == "minecraft:arrow" {
                        return Ok(false);
                    }
                } else {
                    proposal.set_use_component(CONTENTS, fields);
                }
            }
            TRIM => {
                // ByteBufCodecs.holder encodes references as id + 1 and
                // reserves zero for an inline definition.
                let original = body;
                let mut holder = |table| -> io::Result<Option<&str>> {
                    Ok(varint(&mut body, 5)?
                        .checked_sub(1)
                        .and_then(|id| registry.name(table, id)))
                };
                let material = holder(MATERIAL)?;
                let holders = match material {
                    Some(material) => holder(PATTERN)?.map(|pattern| (material, pattern)),
                    None => None,
                };
                if let Some((material, pattern)) = holders {
                    proposal.set_trim(material, pattern, registry)?;
                } else if creative {
                    body = original;
                    let value = super::read_other_component(&mut body, registry, name, depth)?;
                    proposal.insert_patch_component(name, value);
                } else {
                    return Ok(false);
                }
            }
            Item::LORE => {
                let Some(lines) = lore::read(&mut body) else {
                    return Ok(false);
                };
                proposal.add_lore(lines, !delimited)?;
            }
            CUSTOM_NAME | Item::PATROL_NAME => {
                let Some(tag) = lore::read_name(&mut body, name == CUSTOM_NAME) else {
                    return Ok(false);
                };
                if delimited && !body.is_empty() {
                    return Ok(false);
                }
                if name == Item::PATROL_NAME
                    && proposal.id == "minecraft:abandoned_camp_map"
                    && let Some(label) = Item::camp_name(&tag)
                {
                    proposal.set_camp_name(label)?;
                } else {
                    proposal.add_text_name(name, tag)?;
                }
            }
            Item::RECIPES => {
                // DataComponents.RECIPES uses fromCodecWithRegistries; the
                // network value is an unnamed NBT list of recipe resource keys.
                let limits = nbt::Limits {
                    max_bytes: 4090,
                    max_tags: 257,
                    max_depth: 2,
                };
                let Ok((value, len)) = nbt::read_network_prefix(body, limits) else {
                    return Ok(false);
                };
                if !proposal.set_recipe_keys(value) {
                    return Ok(false);
                }
                body = &body[len..];
            }
            Item::OMINOUS_AMPLIFIER => {
                let value = varint(&mut body, 5)?;
                if proposal.id == "minecraft:ominous_bottle" {
                    if value > 4 {
                        return Ok(false);
                    }
                    proposal.set_ominous_amplifier(value)?;
                } else if creative && value <= 4 {
                    proposal.set_number(name, value)?;
                } else {
                    return Ok(false);
                }
            }
            "minecraft:damage" => {
                let damage = varint(&mut body, 5)?;
                let Some(meta) = registry
                    .id("minecraft:item", &proposal.id)
                    .and_then(|id| registry.item_metadata(id))
                else {
                    return Ok(false);
                };
                // MAX_DAMAGE may follow DAMAGE. Defer range and count
                // validation until the complete patch has been read.
                if damage > i32::MAX as u32 {
                    return Ok(false);
                }
                if damage > 0 || !delimited || meta.max_damage == 0 {
                    proposal.set_number(name, damage)?;
                }
            }
            "minecraft:repair_cost" => {
                let cost = varint(&mut body, 5)?;
                if cost != 0 || !delimited {
                    proposal.set_number(name, cost)?;
                }
            }
            _ => {
                let value = super::read_other_component(&mut body, registry, name, depth)?;
                proposal.insert_patch_component(name, value);
            }
        }
        if delimited {
            finish(body)?;
        } else {
            *data = body;
        }
    }
    for _ in 0..removed {
        let id = varint(data, 5)?;
        let Some(name) = registry.name(COMPONENTS, id) else {
            return Ok(false);
        };
        let key = format!("!{name}");
        if !seen.insert(id)
            || proposal.components().get(name).is_some()
            || proposal.components().get(&key).is_some()
        {
            return Err(invalid("duplicate item component removal"));
        }
        if name == Item::INSTRUMENT {
            proposal.remove_instrument(!delimited);
        } else if let Some(key) = custom::removal::key(name) {
            proposal.remove_use_component(key, !delimited);
        } else if kind != PatchKind::Remainder {
            proposal.insert_patch_component(&key, Tag::Compound(Compound::new()));
        } else {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn write_patch(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
) -> io::Result<()> {
    write_patch_view(bytes, registry, item, StackView::Normal)
}

fn write_charged_projectile(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    id: u32,
    mut projectile: Item,
    intangible: bool,
) -> io::Result<()> {
    put_varint(bytes, id as usize);
    bytes.push(1); // ItemStackTemplate count
    if intangible {
        // This flag uses the network NBT codec for Unit.
        let flag = nbt::write_network(&Tag::Compound(Compound::new()))
            .map_err(|_| invalid("invalid intangible projectile"))?;
        projectile.insert_patch_component(charged::INTANGIBLE, Tag::ByteArray(flag));
    }
    write_patch(bytes, registry, &projectile)
}

#[test]
fn charged_rocket_template_preserves_flight_and_intangible_flag() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let mut rocket = Item::new(crate::crafting::fireworks::ROCKET, 1)?;
    rocket.set_fireworks(&Fireworks {
        flight_duration: 3,
        ..Default::default()
    })?;
    let mut bytes = Vec::new();
    write_charged_projectile(&mut bytes, &registry, 321, rocket, true)?;
    let mut input = bytes.as_slice();
    assert_eq!(varint(&mut input, 5)?, 321);
    assert_eq!(super::take::<3>(&mut input)?, [1, 2, 0]); // count, added, removed
    assert_eq!(
        registry.name(COMPONENTS, varint(&mut input, 5)?),
        Some(FIREWORKS)
    );
    assert_eq!(super::take::<2>(&mut input)?, [3, 0]); // flight, explosions
    assert_eq!(
        registry.name(COMPONENTS, varint(&mut input, 5)?),
        Some(charged::INTANGIBLE)
    );
    assert_eq!(input, [10, 0]); // unnamed empty compound
    Ok(())
}

pub(super) fn write_patch_view(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
    view: StackView,
) -> io::Result<()> {
    // Setting ItemLore.EMPTY restores the prototype, so the patch loses
    // one entry. Skip only the top-level value without cloning the stack.
    let omit = view == StackView::HideLore
        && matches!(item.components().get(Item::LORE), Some(Tag::List(lines)) if !lines.is_empty());
    let removed = item
        .components()
        .iter()
        .filter(|(name, _)| name.as_utf16().first() == Some(&u16::from(b'!')))
        .count();
    let debug_stick = debug_stick_state(item);
    let sword_blocking = view == StackView::SwordBlock
        && item.components().get(BlocksAttacks::ID).is_none()
        && item.components().get(BlocksAttacks::REMOVED).is_none();
    put_varint(
        bytes,
        item.components().len() - removed - usize::from(omit)
            - usize::from(item.components().get(Item::CONTAINER_LOOT).is_some())
            + usize::from(debug_stick.is_some())
            + usize::from(sword_blocking),
    );
    put_varint(bytes, removed);
    for (key, tag) in item.components().iter() {
        if *key == Item::CONTAINER_LOOT || omit && *key == Item::LORE {
            continue;
        }
        let key = key.to_string_lossy();
        if key.starts_with('!') {
            continue;
        }
        let id = registry
            .id(COMPONENTS, &key)
            .ok_or_else(|| invalid("unknown item component"))?;
        put_varint(bytes, id as usize);
        if key == Item::CHARGED_ARROW && matches!(tag, Tag::List(_)) {
            let ammo = charged::read(item)?;
            put_varint(bytes, ammo.len());
            for (projectile, intangible) in ammo {
                let id = registry
                    .id("minecraft:item", &projectile.id)
                    .ok_or_else(|| invalid("unknown charged projectile"))?;
                write_charged_projectile(bytes, registry, id, projectile, intangible)?;
            }
        } else if key == REPAIRABLE {
            repairable(tag, None)?.write_stream(bytes, registry)?;
        } else if key == ENCHANTABLE {
            Enchantable::from_components(item.components())
                .ok_or_else(|| invalid("invalid enchantability"))?
                .write_stream(bytes);
        } else if key == Item::RARITY
            && let Tag::String(rarity) = tag
        {
            let id = RARITIES
                .iter()
                .position(|name| *rarity == *name)
                .ok_or_else(|| invalid("invalid item rarity"))?;
            put_varint(bytes, id);
        } else if fish::component(&key) && !matches!(tag, Tag::ByteArray(_)) {
            fish::write(bytes, &key, tag)?;
        } else if key == BANNER_PATTERNS && matches!(tag, Tag::List(_)) {
            banner::write(bytes, registry, item)?;
        } else if key == Item::BEES && matches!(tag, Tag::List(_)) {
            hive::write(bytes, registry, item, &key)?;
        } else if key == Item::DAMAGE_RESISTANT {
            resistance::write(bytes, registry, tag)?;
        } else if key == Item::CONTAINER {
            container::write(bytes, registry, item)?;
        } else if key == Item::BUNDLE_CONTENTS {
            bundle::write(bytes, registry, item)?;
        } else if super::plugin_field(&key)
            || matches!(tag, Tag::ByteArray(_))
            || matches!(
                key.as_str(),
                super::ITEM_MODEL | super::ATTRIBUTE_MODIFIERS | super::TOOLTIP_STYLE
            )
            || super::UNIT_COMPONENTS.contains(&key.as_str())
            || matches!(key.as_str(), Item::HIDE_PATTERNS | BlocksAttacks::ID)
        {
            super::write_other_component(bytes, Some(registry), &key, tag)?;
        } else {
            write_value(bytes, registry, &key, tag)?;
        }
    }
    if let Some(state) = debug_stick {
        let id = registry
            .id(COMPONENTS, DEBUG_STICK_STATE)
            .ok_or_else(|| invalid("missing debug stick state component"))?;
        put_varint(bytes, id as usize);
        bytes.extend(nbt::write_network(&state).map_err(|_| invalid("invalid debug stick state"))?);
    }
    if sword_blocking {
        let id = registry
            .id(COMPONENTS, BlocksAttacks::ID)
            .ok_or_else(|| invalid("missing sword blocking component"))?;
        put_varint(bytes, id as usize);
        bytes.extend(
            BlocksAttacks::sword()
                .encode(registry)
                .map_err(io::Error::other)?,
        );
    }
    if removed != 0 {
        for (name, _) in item.components().iter() {
            let name = name.to_string_lossy();
            if let Some(key) = name.strip_prefix('!') {
                let id = registry
                    .id(COMPONENTS, key)
                    .ok_or_else(|| invalid("unknown removed item component"))?;
                put_varint(bytes, id as usize);
            }
        }
    }
    Ok(())
}

/// DataComponentExactPredicate.STREAM_CODEC is a list of typed values.
/// Unlike an ItemStack patch, it has no removed count or size prefixes.
pub(in crate::menu) fn write_predicate(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    cost: &Item,
) -> io::Result<()> {
    put_varint(bytes, cost.components().len());
    for (key, value) in cost.components().iter() {
        if *key != CONTENTS {
            return Err(invalid("unsupported trade predicate"));
        }
        let id = registry
            .id(COMPONENTS, CONTENTS)
            .ok_or_else(|| invalid("missing potion component"))?;
        put_varint(bytes, id as usize);
        write_value(bytes, registry, CONTENTS, value)?;
    }
    Ok(())
}

fn write_value(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    component: &str,
    value: &Tag,
) -> io::Result<()> {
    match value {
        Tag::Compound(fields) if component == Item::UNBREAKABLE && fields.is_empty() => {}
        _ if component == Item::PROFILE => Item::write_profile_component(bytes, value)?,
        Tag::String(name) if component == Item::NOTE_SOUND => {
            crate::protocol::put_string(bytes, &name.to_string_lossy());
        }
        _ if component == Item::INSTRUMENT => instrument::write(bytes, registry, value)?,
        Tag::String(name) if component == Item::PAINTING_VARIANT => {
            let id = registry
                .id(Item::PAINTING_TABLE, &name.to_string_lossy())
                .ok_or_else(|| invalid("unknown painting variant"))?;
            put_varint(bytes, id as usize + 1);
        }
        Tag::Compound(_)
            if matches!(
                component,
                FOOD | USE | REMAINDER | COOLDOWN | USE_EFFECTS | DEATH_PROTECTION
            ) =>
        {
            consumable::write(bytes, registry, component, value)?;
        }
        Tag::Compound(fields) if component == Item::BLOCK_STATE => {
            put_varint(bytes, fields.len());
            for (key, value) in fields.iter() {
                let Tag::String(value) = value else {
                    return Err(invalid("invalid block state property"));
                };
                crate::protocol::put_string(bytes, &key.to_string_lossy());
                crate::protocol::put_string(bytes, &value.to_string_lossy());
            }
        }
        Tag::Compound(data) if component == Item::ENTITY_DATA => {
            StandAppearance::parse(data, true)?;
            let id = registry
                .id("minecraft:entity_type", StandAppearance::ENTITY)
                .ok_or_else(|| invalid("missing armor stand entity type"))?;
            put_varint(bytes, id as usize);
            let mut fields = data.clone();
            fields.remove("id");
            bytes.extend(
                nbt::write_network(&Tag::Compound(fields))
                    .map_err(|_| invalid("invalid armor stand item data"))?,
            );
        }
        Tag::Int(n) if component == dye::COMPONENT => bytes.extend(n.to_be_bytes()),
        // MapId.CODEC is a signed int, including negative ids (five bytes).
        Tag::Int(n) => put_varint(bytes, *n as u32 as usize),
        Tag::Byte(id) if component == MapPostProcessing::COMPONENT => {
            put_varint(bytes, *id as usize)
        }
        Tag::String(name) if component == BASE_COLOR => {
            banner::write_color(bytes, &name.to_string_lossy())?;
        }
        Tag::String(_) | Tag::Compound(_)
            if matches!(component, CUSTOM_NAME | Item::PATROL_NAME) =>
        {
            bytes.extend(nbt::write_network(value).map_err(|_| invalid("invalid item name"))?)
        }
        Tag::List(lines) if component == Item::LORE => lore::write(bytes, lines)?,
        Tag::List(_) if component == Item::RECIPES => {
            bytes.extend(nbt::write_network(value).map_err(|_| invalid("invalid recipe keys"))?);
        }
        Tag::List(_) if component == stew::COMPONENT => {
            let effects = StewEffect::parse_all(value, None)
                .ok_or_else(|| invalid("invalid stew effects"))?;
            put_varint(bytes, effects.len());
            for effect in effects {
                let id = registry
                    .id(stew::EFFECTS, effect.kind.name())
                    .ok_or_else(|| invalid("unknown stew effect"))?;
                put_varint(bytes, id as usize);
                put_varint(bytes, effect.duration as usize);
            }
        }
        Tag::Compound(_) if matches!(component, WRITABLE_CONTENT | WRITTEN_CONTENT) => {
            books::write(bytes, component, value)?;
        }
        Tag::Compound(_) if matches!(component, EXPLOSION | FIREWORKS) => {
            fireworks::write(bytes, component, value)?;
        }
        Tag::Compound(_) if component == Item::MAP_DECORATIONS => {
            // No dedicated stream codec. DataComponentType uses the
            // persistent codec with RegistryOps over network NBT.
            bytes
                .extend(nbt::write_network(value).map_err(|_| invalid("invalid map decorations"))?);
        }
        Tag::Compound(fields) if component == pot::COMPONENT => {
            let sides = pot::templates(fields).ok_or_else(|| invalid("invalid pot decorations"))?;
            for side in sides {
                let Some(side) = side else {
                    bytes.push(0);
                    continue;
                };
                let id = registry
                    .id("minecraft:item", &side.id)
                    .ok_or_else(|| invalid("unknown pot decoration"))?;
                bytes.push(1); // present Optional<ItemStackTemplate>
                put_varint(bytes, id as usize);
                bytes.push(1); // template count follows the item ID
                write_patch(bytes, registry, &side)?;
            }
        }
        Tag::Compound(fields) if component == CONTENTS => {
            consumable::write_bottle(bytes, registry, fields)?;
        }
        Tag::Float(bits) if component == drink::SCALE && drink::scale(value).is_some() => {
            bytes.extend(bits.to_be_bytes());
        }
        Tag::Compound(fields) if component == TRIM => {
            for (key, table) in [("material", MATERIAL), ("pattern", PATTERN)] {
                let Some(Tag::String(name)) = fields.get(key) else {
                    return Err(invalid("missing trim field"));
                };
                let id = registry
                    .id(table, &name.to_string_lossy())
                    .ok_or_else(|| invalid("unknown trim holder"))?;
                put_varint(bytes, id as usize + 1);
            }
        }
        Tag::Compound(levels) => {
            // Paper's ItemEnchantments uses Object2IntAVLTreeMap, sorted by
            // Holder.getRegisteredName, independent of NBT insertion order.
            let mut entries: Vec<_> = levels.iter().collect();
            entries.sort_unstable_by_key(|(key, _)| *key);
            put_varint(bytes, entries.len());
            for (key, level) in entries {
                let id = registry
                    .id(REGISTRY, &key.to_string_lossy())
                    .ok_or_else(|| invalid("unknown enchantment"))?;
                let Tag::Int(level) = level else {
                    return Err(invalid("invalid enchantment level"));
                };
                put_varint(bytes, id as usize);
                put_varint(bytes, *level as usize);
            }
        }
        _ => return Err(invalid("unsupported item component")),
    }
    Ok(())
}

fn crc32c(bytes: impl IntoIterator<Item = u8>) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0x82f63b78
            };
        }
    }
    !crc
}

fn string_hash(units: &[u16]) -> u32 {
    crc32c(
        [12].into_iter()
            .chain((units.len() as u32).to_le_bytes())
            .chain(units.iter().copied().flat_map(u16::to_le_bytes)),
    )
}

fn int_hash(n: i32) -> u32 {
    crc32c([8].into_iter().chain(n.to_le_bytes()))
}

/// HashOps sorts map entries by the unsigned CRC32C of each key and
/// value, then hashes their little-endian bytes with the map delimiters.
pub(super) fn component_hash(key: &str, value: &Tag) -> Option<u32> {
    if key == Item::INSTRUMENT {
        return instrument::hash(value);
    }
    let typed = matches!(value, Tag::Compound(data)
        if matches!(data.get("id"), Some(Tag::String(id)) if *id == StandAppearance::ENTITY));
    hash(value, typed)
}

// TypedEntityData.codec converts its compound from NbtOps, where a byte
// remains a numeric byte even when the stored field represents a flag.
fn hash(value: &Tag, raw: bool) -> Option<u32> {
    match value {
        Tag::Byte(n) if raw => Some(crc32c([6, *n as u8])),
        Tag::Short(n) if raw => Some(crc32c([7].into_iter().chain(n.to_le_bytes()))),
        Tag::Long(n) if raw => Some(crc32c([9].into_iter().chain(n.to_le_bytes()))),
        Tag::Float(n) => Some(crc32c([10].into_iter().chain(n.to_le_bytes()))),
        Tag::Double(n) if raw => Some(crc32c([11].into_iter().chain(n.to_le_bytes()))),
        Tag::ByteArray(v) if raw => Some(crc32c(
            [14].into_iter().chain(v.iter().copied()).chain([15]),
        )),
        Tag::IntArray(v) if raw => Some(crc32c(
            [16].into_iter()
                .chain(v.iter().copied().flat_map(i32::to_le_bytes))
                .chain([17]),
        )),
        Tag::LongArray(v) if raw => Some(crc32c(
            [18].into_iter()
                .chain(v.iter().copied().flat_map(i64::to_le_bytes))
                .chain([19]),
        )),
        // MapPostProcessing has no persistent codec for HashOps, so its
        // preview cannot match any client prediction.
        Tag::Byte(_) => None,
        Tag::Int(n) => Some(int_hash(*n)),
        Tag::String(name) => Some(string_hash(name.as_utf16())),
        Tag::List(values) => {
            // HashOps.createList hashes the ordered little-endian child
            // hashes between TAG_LIST_START and TAG_LIST_END.
            let mut bytes = vec![4];
            for entry in values {
                bytes.extend(hash(entry, raw)?.to_le_bytes());
            }
            bytes.push(5);
            Some(crc32c(bytes))
        }
        Tag::Compound(fields) => {
            let mut pairs = Vec::with_capacity(fields.len());
            for (name, value) in fields.iter() {
                // NBT represents both types with a byte. HashOps sees the
                // original codecs, UNSIGNED_BYTE and BOOL, as distinct.
                let hash = match value {
                    // MapDecorations.Entry uses the numeric DOUBLE and FLOAT codecs.
                    _ if raw || *name == "entity_data" || *name == "+" => hash(value, true)?,
                    // ResolvableProfile stores UUIDUtil.CODEC as an int stream.
                    Tag::IntArray(words) if *name == "id" && words.len() == 4 => hash(value, true)?,
                    Tag::Float(_) if *name == "use_duration" || *name == "range" => {
                        hash(value, true)?
                    }
                    Tag::Byte(n) if *name == "flight_duration" || *name == "amplifier" => {
                        crc32c([6, *n as u8])
                    }
                    Tag::Byte(n)
                        if *name == "bold"
                            || *name == "italic"
                            || *name == "underlined"
                            || *name == "strikethrough"
                            || *name == "obfuscated"
                            || *name == "has_trail"
                            || *name == "has_twinkle"
                            || *name == "resolved"
                            || *name == "can_always_eat"
                            || *name == "has_consume_particles"
                            || *name == "directional_particles"
                            || *name == "can_sprint"
                            || *name == "interact_vibrations"
                            || *name == "ambient"
                            || *name == "show_particles"
                            || *name == "show_icon" =>
                    {
                        crc32c([13, u8::from(*n != 0)])
                    }
                    _ => hash(value, false)?,
                };
                pairs.push((string_hash(name.as_utf16()), hash));
            }
            pairs.sort_unstable();
            Some(crc32c(
                [2].into_iter()
                    .chain(
                        pairs
                            .into_iter()
                            .flat_map(|(k, v)| k.to_le_bytes().into_iter().chain(v.to_le_bytes())),
                    )
                    .chain([3]),
            ))
        }
        _ => None,
    }
}

#[test]
fn repair_and_enchanting_patch_round_trips_empty_stored_presence() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let mut patch = vec![3, 0];
    for (name, body) in [
        (REPAIRABLE, &[2u8, 0][..]),
        (ENCHANTABLE, &[37][..]),
        (STORED, &[0][..]),
    ] {
        put_varint(&mut patch, registry.id(COMPONENTS, name).unwrap() as usize);
        put_varint(&mut patch, body.len());
        patch.extend_from_slice(body);
    }
    let mut item = Item::new("stone", 1)?;
    assert!(read_patch(&patch, &registry, &mut item)?);
    assert!(supported_with_registry(&item, &registry));
    assert_eq!(Enchantable::from_components(item.components()).unwrap().value(), 37);
    assert_eq!(item.components().get(STORED), Some(&Tag::Compound(Compound::new())));
    let mut bytes = Vec::new();
    write_patch(&mut bytes, &registry, &item)?;
    let mut input = bytes.as_slice();
    let mut copy = Item::new("stone", 1)?;
    assert!(read_values(&mut input, &registry, &mut copy, PatchKind::Template, 0, &mut 99)?);
    assert!(input.is_empty());
    assert_eq!(item, copy);

    let mut removed = vec![0, 3];
    for key in [REPAIRABLE, ENCHANTABLE, STORED] {
        put_varint(&mut removed, registry.id(COMPONENTS, key).unwrap() as usize);
    }
    let mut item = Item::new("stone", 1)?;
    assert!(read_patch(&removed, &registry, &mut item)?);
    assert!(supported_with_registry(&item, &registry));
    for key in [REPAIRABLE, ENCHANTABLE, STORED] {
        assert!(item.components().get(&format!("!{key}")).is_some());
    }
    Ok(())
}

#[test]
fn creative_specialized_components_survive_save_and_slot_encoding() -> io::Result<()> {
    let mut registry = crate::registry::component_test_registry();
    registry.test_table("minecraft:entity_type", &["minecraft:pig"]);
    let id = registry.id("minecraft:item", "minecraft:stone").unwrap();

    let mut state = vec![1];
    crate::protocol::put_string(&mut state, "facing");
    crate::protocol::put_string(&mut state, "east");
    let mut painting = vec![0, 2, 1];
    crate::protocol::put_string(&mut painting, "test:painting");
    painting.extend([0, 0]);
    let values: [(&str, &[u8]); 10] = [
        (Item::BLOCK_STATE, &state),
        (Item::ENTITY_DATA, &[0, 10, 0]),
        (Item::PAINTING_VARIANT, &painting),
        (Item::MAP_ID, &[42]),
        (BASE_COLOR, &[4]),
        (FIREWORKS, &[2, 0]),
        (Item::OMINOUS_AMPLIFIER, &[2]),
        (Item::BUCKET_DATA, &[10, 0]),
        (Item::BEES, &[0]),
        (Item::MAP_DECORATIONS, &[10, 0]),
    ];
    for (key, payload) in values {
        let mut patch = vec![1, 0];
        super::append_delimited_component(&mut patch, &registry, key, payload);
        let decoded = crate::menu::Menu::creative_stack(&registry, id, 1, &patch)
            .unwrap_or_else(|| panic!("creative rejected {key}"));
        let Tag::Compound(saved) = decoded.compound(None) else {
            unreachable!()
        };
        let saved = Item::parse_template(&saved)?;
        assert_eq!(saved, decoded);
        let mut bare = Vec::new();
        write_patch(&mut bare, &registry, &saved)?;
        let mut bare = &bare[..];
        assert_eq!(super::take::<2>(&mut bare)?, [1, 0]);
        assert_eq!(registry.name(COMPONENTS, varint(&mut bare, 5)?), Some(key));
        assert_eq!(bare, payload);
        patch.push(0);
        assert!(crate::menu::Menu::creative_stack(&registry, id, 1, &patch).is_none());
    }
    Ok(())
}
