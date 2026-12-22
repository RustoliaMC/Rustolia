//! Extra hands for data-driven death protection. Ordinary generated gear
//! remains in its species-specific representation and is never copied here.
use super::{Kind, Mob};
use crate::consumption::custom::{DEATH_PROTECTION, TOTEM};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use std::io;

type Hands = [Option<Item>; 2];
const SLOTS: [&str; 2] = ["mainhand", "offhand"];

pub(super) fn separate(tag: &Compound) -> io::Result<Option<(Compound, Hands)>> {
    let Some(Tag::Compound(gear)) = tag.get("equipment") else {
        return Ok(None);
    };
    let Some(Tag::String(id)) = tag.get("id") else {
        return Ok(None);
    };
    let mut hands = [None, None];
    for (slot, key) in SLOTS.iter().enumerate() {
        // These species already save and restore actual stacks. A second
        // main hand would also conflict with a witch's temporary drink.
        if *id == "minecraft:piglin"
            || *id == "minecraft:piglin_brute"
            || slot == 0
                && (*id == "minecraft:fox"
                    || *id == "minecraft:panda"
                    || *id == "minecraft:allay"
                    || *id == "minecraft:witch")
        {
            continue;
        }
        // Picked-up stacks are already restored by the equipment codec.
        if matches!(tag.get("drop_chances"), Some(Tag::Compound(chances))
            if chances.get(key) == Some(&Tag::Float(2f32.to_bits())))
        {
            continue;
        }
        let Some(Tag::Compound(raw)) = gear.get(key) else {
            continue;
        };
        if !matches!(raw.get("id"), Some(Tag::String(item)) if *item == TOTEM)
            && !matches!(raw.get("components"), Some(Tag::Compound(c)) if c.get(DEATH_PROTECTION).is_some())
        {
            continue;
        }
        let item = Item::parse(raw)?;
        if item.compound(None) != Tag::Compound(raw.clone()) || !crate::menu::supported(&item) {
            return Err(invalid("unsupported protection equipment"));
        }
        hands[slot] = Some(item);
    }
    if hands.iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut base = tag.clone();
    if let Some(Tag::Compound(slots)) = base.get_mut("equipment") {
        for (i, key) in SLOTS.iter().enumerate() {
            if hands[i].is_some() {
                slots.remove(key);
            }
        }
        if slots.is_empty() {
            base.remove("equipment");
        }
    }
    Ok(Some((base, hands)))
}

impl Mob {
    pub(super) fn install_protectors(&mut self, hands: Hands) -> io::Result<()> {
        if hands[0].is_some() && self.main_hand().is_some()
            || hands[1].is_some() && self.offhand().is_some()
        {
            return Err(invalid("protection item conflicts with equipped hand"));
        }
        self.protectors = Some(Box::new(hands));
        Ok(())
    }

    pub(super) fn save_protectors(&self, tag: &mut Compound) {
        let Some(hands) = &self.protectors else {
            return;
        };
        let mut slots = match tag.remove("equipment") {
            Some(Tag::Compound(slots)) => slots,
            _ => Compound::new(),
        };
        for (key, item) in SLOTS.into_iter().zip(hands.iter()) {
            if let Some(stack) = item {
                slots.insert(key, stack.compound(None));
            }
        }
        if !slots.is_empty() {
            tag.insert("equipment", Tag::Compound(slots));
        }
    }

    pub(crate) fn hand_item(&self, hand: usize) -> Option<&Item> {
        if self.gear.preserved(hand) {
            return self.plugin_equipment_slot(hand)?.as_ref();
        }
        if let Some(stack) = self
            .protectors
            .as_ref()
            .and_then(|hands| hands[hand].as_ref())
        {
            return Some(stack);
        }
        if hand == 0 {
            self.nether
                .as_ref()
                .and_then(|n| n.weapon.as_ref())
                .or_else(|| self.carried_item())
        } else {
            self.nether.as_ref()?.offhand.as_ref()
        }
    }

    pub(crate) fn consume_protector(&mut self, hand: usize) {
        fn shrink(slot: &mut Option<Item>) {
            if let Some(item) = slot {
                item.count -= 1;
                if item.count == 0 {
                    *slot = None;
                }
            }
        }
        if self.gear.preserved(hand)
            && let Some(slot) = self
                .plugin_equipment
                .as_mut()
                .and_then(|slots| slots[hand].as_mut())
        {
            shrink(slot);
        } else if let Some(hands) = &mut self.protectors
            && hands[hand].is_some()
        {
            shrink(&mut hands[hand]);
            if hands.iter().all(Option::is_none) {
                self.protectors = None;
            }
        } else if let Some(state) = &mut self.nether {
            if hand == 0 {
                shrink(&mut state.weapon);
            } else {
                shrink(&mut state.offhand);
                if state.offhand.is_none() {
                    state.admiring = 0;
                }
            }
        } else if let Some(copper) = self.copper.as_mut() {
            shrink(&mut copper.held);
        } else if self.kind == Kind::Allay {
            self.allay.held = None;
            self.allay.liked = None;
        } else if let Some(item) = &mut self.mouth {
            item.count -= 1;
            if item.count == 0 {
                self.mouth = None;
                self.mouth_drop = false;
            }
        }
    }
}
