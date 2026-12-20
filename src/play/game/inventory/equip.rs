//! Item.use → Equippable.swapWithEquipmentSlot. Only single-item armor
//! and elytra are swappable by a player in the pinned vanilla registry.
use super::*;
use crate::menu::{self, Inventory};
use crate::protocol::sound;

fn destination(item: &Item, registry: &RegistrySnapshot) -> Option<(usize, u32)> {
    // Items and ArmorMaterials supply the sound. A head slot alone would
    // also admit skulls and carved pumpkins, which are unswappable.
    let id = item.id.strip_prefix("minecraft:")?;
    let event = match id.split('_').next()? {
        "elytra" => "minecraft:item.armor.equip_elytra",
        "turtle" => "minecraft:item.armor.equip_turtle",
        "leather" => "minecraft:item.armor.equip_leather",
        "chainmail" => "minecraft:item.armor.equip_chain",
        "copper" => "minecraft:item.armor.equip_copper",
        "iron" => "minecraft:item.armor.equip_iron",
        "golden" => "minecraft:item.armor.equip_gold",
        "diamond" => "minecraft:item.armor.equip_diamond",
        "netherite" => "minecraft:item.armor.equip_netherite",
        _ => return None,
    };
    let meta = menu::metadata(registry, item).ok()?;
    let ordinal @ 2..=5 = meta.equipment_slot? else {
        return None;
    };
    if meta.max_stack_size != 1 || item.damage() > meta.max_damage {
        return None;
    }
    let sound = registry.id("minecraft:sound_event", event)?;
    Some((34 + usize::from(ordinal), sound))
}

fn swapped(inventory: &Inventory, hand: usize, armor: usize, creative: bool) -> Option<Inventory> {
    let held = inventory[hand].as_ref()?;
    if let Some(worn) = &inventory[armor]
        && ((!creative && worn.enchantment("binding_curse") != 0)
            || worn.id == held.id && worn.components() == held.components())
    {
        return None;
    }
    let mut next = inventory.clone();
    if creative && next[armor].is_none() {
        // Creative keeps the held item only for an empty destination.
        next[armor] = Some(held.clone());
    } else {
        next.swap(hand, armor);
    }
    Some(next)
}

impl Player {
    pub(in crate::play::game) fn plugin_equip_sound(
        &self,
        session: &mut Session<'_>,
        slot: usize,
        item: &Item,
        silent: bool,
    ) -> io::Result<()> {
        if silent || slot < 36 || self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        let ordinal = match slot {
            36..=39 => slot - 34,
            40 => 1,
            41 => 6,
            42 => 7,
            _ => return Ok(()),
        };
        if menu::metadata(session.registry, item)?.equipment_slot != Some(ordinal as u8) {
            return Ok(());
        }
        let fallback = match item.id.as_str() {
            "minecraft:saddle" => "minecraft:entity.horse.saddle",
            "minecraft:wolf_armor" => "minecraft:item.armor.equip_wolf",
            name if name.ends_with("_horse_armor") => "minecraft:entity.horse.armor",
            name if name.ends_with("_nautilus_armor") => "minecraft:item.armor.equip_nautilus",
            name if name.ends_with("_harness") => "minecraft:entity.happy_ghast.equip",
            name if name.ends_with("_carpet") => "minecraft:entity.llama.swag",
            _ => "minecraft:item.armor.equip_generic",
        };
        let sound = destination(item, session.registry)
            .map(|(_, sound)| sound)
            .or_else(|| session.registry.id("minecraft:sound_event", fallback));
        if let Some(sound) = sound {
            session
                .world
                .effects
                .sound_at(self.pose.pos, sound, sound::PLAYERS, 1., 1., None);
            session.flush_effects(true)?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn dispenser_equip(
        &mut self,
        session: &mut Session<'_>,
        request: crate::play::world::farming::Wear,
    ) -> io::Result<()> {
        if self.dead()
            || self.waiting
            || !self.client_load.ready()
            || self.abilities.mode == GameMode::Spectator
            || self.has_transient_items()
            || !(2..=5).contains(&request.ordinal)
            || !request
                .bounds
                .intersects_entity(&self.geometry().body(self.pose.pos))
        {
            return Ok(());
        }
        let index = 34 + request.ordinal;
        if self.inventory[index].is_some() {
            return Ok(());
        }
        let mut next = self.inventory.clone();
        next[index] = Some(request.item.clone());
        if session
            .armor
            .is_some_and(|table| table.stats(&next, session.registry).is_err())
        {
            return Ok(());
        }
        let sound = destination(&request.item, session.registry)
            .map(|(_, sound)| sound)
            .or_else(|| {
                session.registry.id(
                    "minecraft:sound_event",
                    "minecraft:item.armor.equip_generic",
                )
            });
        if !session
            .world
            .dispenser_equip(&session.view, session.slot, request)?
        {
            return Ok(());
        }
        self.inventory = next;
        if let Some(sound) = sound {
            session
                .world
                .effects
                .sound_at(self.pose.pos, sound, sound::PLAYERS, 1., 1., None);
            session.flush_effects(true)?;
        }
        self.sync_inventory_slot(session, 44 - index, None)?;
        session.refresh(self)?;
        session
            .world
            .player_game_event(session.slot.id, self.pose.pos, "minecraft:equip")
    }

    pub(in crate::play::game) fn use_equipment(
        &mut self,
        session: &mut Session<'_>,
        hand: usize,
    ) -> io::Result<bool> {
        let Some(held) = self.inventory[hand].as_ref() else {
            return Ok(false);
        };
        let Some((armor, sound)) = destination(held, session.registry) else {
            return Ok(false);
        };
        let creative = self.abilities.mode == GameMode::Creative;
        let Some(next) = swapped(&self.inventory, hand, armor, creative) else {
            // FAIL is already predicted by the client.
            return Ok(true);
        };
        if self.life.active.is_some()
            || self.has_transient_items()
            || session
                .armor
                .is_some_and(|table| table.stats(&next, session.registry).is_err())
        {
            self.sync_contents(session)?;
            return Ok(true);
        }
        if session.controls.is_some() {
            let reply = self.life_event(
                session,
                PlayerControl::SwapEquipment {
                    hand: held.clone(),
                    armor_slot: armor,
                    equipped: self.inventory[armor].clone(),
                },
            )?;
            if reply.cancelled {
                // CraftPlayer.updateInventory uses sendAllDataToRemote,
                // including Paper's extra InventoryMenu offhand sync.
                self.sync_contents(session)?;
                self.sync_inventory_hand(session, 40, false)?;
                return Ok(true);
            }
        }
        let original = held.clone();
        let hand_changed = self.inventory[hand] != next[hand];
        self.inventory = next;
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        self.complete_item_action(session, hand, &original, None)?;
        session
            .world
            .effects
            .sound_at(self.pose.pos, sound, sound::PLAYERS, 1., 1., None);
        session.flush_effects(true)?;
        // ServerPlayerGameMode.useItem broadcasts InventoryMenu in slot order.
        self.sync_inventory_slot(session, 44 - armor, None)?;
        if hand_changed {
            self.sync_inventory_hand(session, hand, false)?;
            let active = &mut self.menus.active;
            if active.id() != 0
                && let Some(slot) =
                    (0..active.slot_count()).find(|&i| active.player_index(i) == Some(hand))
            {
                let packet = active.slot_sync(slot, &self.inventory, session.registry)?;
                session.conn.send(menu::SET_SLOT, &packet)?;
            }
        }
        self.swing_interaction(session, hand == 40, true)?;
        session.refresh(self)?;
        Ok(true)
    }
}

#[test]
#[ignore = "requires vanilla registry and armor snapshots"]
fn armor_use_swaps_changed_stacks_and_respects_binding() -> io::Result<()> {
    let registry = &RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let table = crate::armor::Armor::load(crate::armor::VANILLA_ARMOR, registry)?;
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    let mut counts = [0; 4];
    for name in registry.entries("minecraft:item").unwrap() {
        let Ok(item) = Item::new(name, 1) else {
            continue;
        };
        let Some((armor, _)) = destination(&item, registry) else {
            continue;
        };
        counts[armor - 36] += 1;
        inventory[40] = Some(item.clone());
        let worn = swapped(&inventory, 40, armor, false).unwrap();
        table.stats(&worn, registry)?;
        assert_eq!(worn[armor], Some(item));
        assert!(worn[40].is_none());
        let creative = swapped(&inventory, 40, armor, true).unwrap();
        assert_eq!(creative[armor], creative[40]);
        assert!(swapped(&creative, 40, armor, true).is_none());
    }
    // ArmorMaterials plus the turtle helmet and elytra.
    assert_eq!(counts, [7, 7, 8, 8]);
    let mut boots = Item::new("diamond_boots", 1)?;
    inventory[3] = Some(boots.clone());
    boots.set_damage(17)?;
    inventory[36] = Some(boots.clone());
    let repaired = swapped(&inventory, 3, 36, false).unwrap();
    assert_eq!(repaired[3], inventory[36]);
    assert_eq!(repaired[36], inventory[3]);
    boots.set_enchantment("binding_curse", 1, registry)?;
    inventory[36] = Some(boots);
    assert!(swapped(&inventory, 3, 36, false).is_none());
    let overridden = swapped(&inventory, 3, 36, true).unwrap();
    assert_eq!(overridden[3], inventory[36]);
    assert_eq!(overridden[36], inventory[3]);
    Ok(())
}
