//! Item.use and Equippable.swapWithEquipmentSlot.
use super::*;
use crate::item_components_crafting::equipment::Sound;
use crate::menu;
use crate::protocol::sound;

fn destination(item: &Item, registry: &RegistrySnapshot) -> Option<(usize, Sound)> {
    let gear = item.player_equipment(registry)?;
    if !gear.swappable {
        return None;
    }
    let meta = menu::metadata(registry, item).ok()?;
    (item.damage() <= meta.max_damage)
        .then_some((usize::from(meta.equipment_slot?), gear.equip_sound))
}

struct Swap {
    hand: Option<Item>,
    equipped: Item,
    displaced: Option<Item>,
}

fn swapped(held: &Item, worn: Option<&Item>, creative: bool) -> Option<Swap> {
    if let Some(worn) = worn
        && ((!creative && worn.enchantment("binding_curse") != 0)
            || worn.id == held.id && worn.components() == held.components())
    {
        return None;
    }
    let mut equipped = held.clone();
    equipped.count = 1;
    let mut displaced = worn.cloned();
    let hand = if held.count > 1 {
        let mut remaining = held.clone();
        remaining.count -= u8::from(!creative);
        Some(remaining)
    } else {
        displaced.take().or_else(|| creative.then(|| held.clone()))
    };
    Some(Swap {
        hand,
        equipped,
        displaced,
    })
}

impl Player {
    /// Inventory indices in EquipmentSlot.VALUES order, including the two
    /// slots stored separately from the personal inventory menu.
    pub(in crate::play::game) fn equipment_indices(&self) -> [usize; 8] {
        [self.selected, 40, 36, 37, 38, 39, 41, 42]
    }

    fn play_equip_sound(&mut self, session: &mut Session<'_>, event: Sound) -> io::Result<()> {
        let origin = self.pose.pos;
        match &event {
            Sound::Reference(key) => {
                let Some(id) = session.registry.id("minecraft:sound_event", key.as_str()) else {
                    return Ok(());
                };
                session
                    .world
                    .effects
                    .sound_at(origin, id, sound::PLAYERS, 1., 1., None);
            }
            Sound::Direct { range, .. } => {
                let mut payload = event.encode(session.registry).map_err(io::Error::other)?;
                payload.push(sound::PLAYERS);
                for coordinate in origin {
                    payload.extend(((coordinate * 8.) as i32).to_be_bytes());
                }
                payload.extend(1f32.to_be_bytes());
                payload.extend(1f32.to_be_bytes());
                let seed = crate::random::RandomSource::next_long(&mut self.random);
                payload.extend(seed.to_be_bytes());
                let players = session.slot.roster.entities_for(session.slot.dimension());
                let packet = Packet {
                    id: sound::SOUND,
                    payload,
                };
                players.broadcast(origin, f64::from(range.unwrap_or(16.)), packet);
            }
        }
        session.flush_effects(true)
    }

    pub(in crate::play::game) fn plugin_equip_sound(
        &mut self,
        session: &mut Session<'_>,
        slot: usize,
        item: &Item,
        silent: bool,
    ) -> io::Result<()> {
        if silent || self.abilities.mode == GameMode::Spectator {
            return Ok(());
        }
        if let Some(gear) = item.equippable(session.registry)
            && let Some(ordinal) = menu::metadata(session.registry, item)?.equipment_slot
            && self.equipment_indices()[usize::from(ordinal)] == slot
        {
            self.play_equip_sound(session, gear.equip_sound)?;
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
        next[index] = Some(request.worn().clone());
        if session
            .armor
            .is_some_and(|table| table.stats(&next, session.registry).is_err())
        {
            return Ok(());
        }
        let sound = request
            .worn()
            .equippable(session.registry)
            .filter(|gear| gear.slot == crate::armor::EQUIPMENT_SLOTS[request.ordinal])
            .map(|gear| gear.equip_sound);
        if !request.replaced()
            && !request
                .item
                .player_equipment(session.registry)
                .is_some_and(|gear| {
                    gear.dispensable && gear.slot == crate::armor::EQUIPMENT_SLOTS[request.ordinal]
                })
        {
            return Ok(());
        }
        if !session
            .world
            .dispenser_equip(&session.view, session.slot, request)?
        {
            return Ok(());
        }
        self.inventory = next;
        if let Some(sound) = sound {
            self.play_equip_sound(session, sound)?;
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
        let Some((ordinal, sound)) = destination(held, session.registry) else {
            return Ok(false);
        };
        let armor = self.equipment_indices()[ordinal];
        let worn = self.equipped_stacks()[ordinal];
        let creative = self.abilities.mode == GameMode::Creative;
        let Some(swap) = swapped(held, worn, creative) else {
            return Ok(true);
        };
        let mut next = self.inventory.clone();
        next[hand] = swap.hand;
        if armor < next.len() {
            next[armor] = Some(swap.equipped.clone());
        }
        let mut overflow = swap.displaced;
        if let Some(item) = &mut overflow {
            item.count = crate::drops::give(item, &mut next, self.selected, session.registry)?;
        }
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
                    equipped: worn.cloned(),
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
        let stacked = held.count > 1;
        self.inventory = next;
        if armor >= 41 {
            self.hidden_equipment[armor - 41] = Some(swap.equipped);
        }
        if let Some(item) = overflow.filter(|item| item.count != 0) {
            self.drop_container_result(session, item)?;
        }
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        self.complete_item_action(session, hand, &original, None)?;
        self.play_equip_sound(session, sound)?;
        if armor >= 41 {
            self.send_slot_value(
                session.conn,
                session.registry,
                armor,
                self.hidden_equipment[armor - 41].as_ref(),
            )?;
        }
        if stacked {
            // The previous equipment can land anywhere in storage.
            self.sync_contents(session)?;
        } else if (36..=39).contains(&armor) {
            self.sync_inventory_slot(session, 44 - armor, None)?;
        } else if armor < 41 {
            self.sync_inventory_hand(session, armor, false)?;
        }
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
    let mut inventory: menu::Inventory = std::array::from_fn(|_| None);
    let mut counts = [0; 4];
    for name in registry.entries("minecraft:item").unwrap() {
        let Ok(item) = Item::new(name, 1) else {
            continue;
        };
        let Some((ordinal, _)) = destination(&item, registry) else {
            continue;
        };
        let armor = ordinal + 34;
        counts[armor - 36] += 1;
        let worn = swapped(&item, None, false).unwrap();
        inventory[armor] = Some(worn.equipped);
        table.stats(&inventory, registry)?;
        assert_eq!(inventory[armor].as_ref(), Some(&item));
        assert!(worn.hand.is_none());
        let creative = swapped(&item, None, true).unwrap();
        assert_eq!(Some(creative.equipped), creative.hand);
        assert!(swapped(&item, Some(&item), true).is_none());
    }
    // ArmorMaterials plus the turtle helmet and elytra.
    assert_eq!(counts, [7, 7, 8, 8]);
    let mut boots = Item::new("diamond_boots", 1)?;
    let fresh = boots.clone();
    boots.set_damage(17)?;
    let repaired = swapped(&fresh, Some(&boots), false).unwrap();
    assert_eq!(repaired.hand.as_ref(), Some(&boots));
    assert_eq!(repaired.equipped, fresh);
    boots.set_enchantment("binding_curse", 1, registry)?;
    assert!(swapped(&fresh, Some(&boots), false).is_none());
    let overridden = swapped(&fresh, Some(&boots), true).unwrap();
    assert_eq!(overridden.hand, Some(boots));
    assert_eq!(overridden.equipped, fresh);
    Ok(())
}

#[test]
fn custom_equipment_routes_from_saved_and_wire_components_and_splits_stacks() -> io::Result<()> {
    use crate::nbt::Compound;
    let registry = crate::registry::component_test_registry();
    let mut sound = Compound::new();
    sound.insert("sound_id", Tag::String("test:boots".into()));
    let mut fields = Compound::new();
    fields.insert("slot", Tag::String("feet".into()));
    fields.insert("equip_sound", Tag::Compound(sound.clone()));
    fields.insert("shearing_sound", Tag::Compound(sound));
    let mut held = Item::new("stone", 3)?;
    held.insert_patch_component(Item::EQUIPPABLE, Tag::Compound(fields.clone()));
    let expected = Sound::Direct {
        sound_id: Identifier::parse("test:boots").unwrap(),
        range: None,
    };
    assert_eq!(destination(&held, &registry), Some((2, expected.clone())));
    let mut bytes = Vec::new();
    menu::write_patch(&mut bytes, &registry, &held)?;
    let payload = held.equippable(&registry).unwrap().encode(&registry).unwrap();
    assert!(bytes.ends_with(&payload));
    let component = registry.id("minecraft:data_component_type", Item::EQUIPPABLE).unwrap();
    let mut patch = vec![1, 0];
    crate::protocol::put_varint(&mut patch, component as usize);
    crate::protocol::put_varint(&mut patch, payload.len());
    patch.extend(payload);
    held = Item::new("stone", 3)?;
    assert!(menu::read_patch(&patch, &registry, &mut held)?);
    assert_eq!(destination(&held, &registry), Some((2, expected)));
    let old = Item::new("leather_boots", 1)?;
    for (creative, count) in [(true, 3), (false, 2)] {
        let swap = swapped(&held, Some(&old), creative).unwrap();
        assert_eq!(swap.equipped.count, 1);
        assert_eq!(swap.hand.unwrap().count, count);
        assert_eq!(swap.displaced.as_ref(), Some(&old));
    }
    fields.insert("swappable", Tag::Byte(0));
    held.insert_patch_component(Item::EQUIPPABLE, Tag::Compound(fields.clone()));
    assert!(destination(&held, &registry).is_none());
    fields.insert("swappable", Tag::Byte(1));
    fields.insert("allowed_entities", Tag::String("minecraft:horse".into()));
    held.insert_patch_component(Item::EQUIPPABLE, Tag::Compound(fields));
    assert!(held.player_equipment(&registry).is_none());
    Ok(())
}
