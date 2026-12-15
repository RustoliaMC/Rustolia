//! Native mount storage is shared with HorseInventoryMenu. Resolve it on
//! the live owner so equipment and cargo changes retain movement state,
//! passenger leases and any open-menu compare-and-swap protections.
use super::*;
use crate::mobs::{Horse, Kind, Mob};
use crate::nbt::Tag;

fn supported(id: &str) -> bool {
    Kind::from_id(id).is_some_and(|kind| {
        kind.horse_family()
            || kind.nautilus()
            || matches!(kind, Kind::HappyGhast | Kind::Pig | Kind::Strider)
    })
}

pub(super) fn uses_slots(kind: &str, slots: &Slots) -> bool {
    supported(kind)
        && slots
            .ids
            .iter()
            .any(|id| matches!(id, 105 | 106 | 499..=514))
}

pub(super) fn read(mob: &Mob, slots: &Slots) -> io::Result<Vec<(u16, Stack)>> {
    let mut selected = Vec::new();
    for &slot in &slots.ids {
        let stack = match slot {
            105 => mob.horse.armor.clone(),
            106 => mob.saddle.clone(),
            499 if Horse::can_carry_chest(mob.kind) => mob
                .horse
                .chested
                .then(|| Item::new("minecraft:chest", 1))
                .transpose()?,
            500..=514 if Horse::can_carry_chest(mob.kind) && mob.horse.chested => {
                let Some(value) = mob.horse.slots.get(usize::from(slot - 500)) else {
                    continue;
                };
                value.clone()
            }
            _ => continue,
        };
        selected.push((slot, stack));
    }
    Ok(selected)
}

fn install(mob: &mut Mob, slot: u16, stack: &Stack) -> bool {
    match slot {
        105 => {
            if stack.as_ref().is_some_and(|item| {
                item.count != 1
                    || !Horse::equippable(mob.kind, 1, item)
                    || (mob.kind == Kind::HappyGhast && mob.baby())
                    || (mob.kind.nautilus() && (mob.baby() || !mob.horse.tamed))
            }) {
                return false;
            }
            mob.horse.armor = stack.clone();
        }
        106 => {
            let plain = matches!(mob.kind, Kind::Pig | Kind::Strider);
            let needs_tame = matches!(mob.kind, Kind::Donkey | Kind::Mule)
                || mob.kind.camel()
                || mob.kind.nautilus();
            if let Some(item) = stack {
                if item.count != 1
                    || (plain
                        && (item.id != "minecraft:saddle" || item.has_components() || mob.baby()))
                    || (!plain && !Horse::equippable(mob.kind, 0, item))
                    || (needs_tame && (mob.baby() || !mob.horse.tamed))
                {
                    return false;
                }
                if plain {
                    mob.saddle_drop = true;
                }
            }
            mob.saddle = stack.clone();
        }
        499 => {
            if stack
                .as_ref()
                .is_some_and(|item| item.id != "minecraft:chest")
            {
                return false;
            }
            mob.set_cargo_chest(stack.is_some());
        }
        500..=514 => {
            let Some(slot) = mob.horse.slots.get_mut(usize::from(slot - 500)) else {
                return false;
            };
            *slot = stack.clone();
        }
        _ => return false,
    }
    true
}

pub(super) fn write(mob: &mut Mob, edit: &Edit, registry: &RegistrySnapshot) -> io::Result<Reply> {
    let mut slots = read(mob, &edit.slots)?;
    edit.select(&mut slots, registry)?;
    for (_, stack) in &slots {
        if let Some(item) = stack {
            crate::drops::stack_limit(item, registry)?;
        }
    }
    // Canvas captures cargo SlotAccess handles before applying a chest edit.
    // Those handles still address the old inventory after chest removal.
    // Apply their writes before swapping the cargo container.
    let remove_chest = slots.iter().any(|(id, item)| *id == 499 && item.is_none());
    slots.retain(|(id, item)| (remove_chest && *id == 499) || install(mob, *id, item));
    if remove_chest {
        mob.set_cargo_chest(false);
    }
    if let Some(loot) = &edit.loot {
        return Ok(loot.entity(&slots, registry));
    }
    if slots.is_empty() {
        return Err(invalid("No targets accepted items into specified slots"));
    }
    let name = match &mob.custom_name {
        Some(name) => team::Arg(Tag::String(name.as_str().into()), name.clone()),
        None => super::super::data::entity_name(mob.kind.id()),
    };
    Ok(response::entity(edit, registry, name, slots.len()))
}
