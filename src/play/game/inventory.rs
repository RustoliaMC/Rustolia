use super::*;
use crate::item_components_crafting::{
    Identifier,
    component::{GlobalPos, LodestoneTracker},
    wire::StreamCodec,
};
use crate::menu::Menu;
use crate::menu::inventory_index as menu_index;
use crate::menu::write_hand_stack;
use crate::nbt::Tag;
use crate::play::roster::Equipment;

mod equip;
mod wear;

impl Player {
    pub(super) fn creative_slot(
        &mut self,
        mut data: &[u8],
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let raw = i16::from_be_bytes(read(&mut data)?);
        let drop = raw < 0;
        let grid = (1..=4).contains(&raw);
        let index = menu_index(raw);
        if !drop && index.is_none() && !grid {
            return Ok(());
        }
        let Ok(count) = varint(&mut data, 5) else {
            return self.reject_creative(session, raw);
        };
        let proposal = if (count as i32) <= 0 {
            if !data.is_empty() {
                return self.reject_creative(session, raw);
            }
            None
        } else {
            let Ok(id) = varint(&mut data, 5) else {
                return self.reject_creative(session, raw);
            };
            let Some(stack) = Menu::creative_stack(session.registry, id, count, data) else {
                return self.reject_creative(session, raw);
            };
            Some(stack)
        };
        let old = if grid {
            self.menus.personal_input(raw as usize - 1)
        } else {
            index.and_then(|i| self.inventory[i].clone())
        };
        if !drop && old == proposal {
            return Ok(());
        }
        if session.player_details {
            session.publish(self);
        }
        let slot = if drop { crate::menu::OUTSIDE } else { raw };
        let Some(stack) = session.inventory_proposal(
            ContainerAction::Creative,
            [i32::from(slot), 0],
            old,
            proposal.clone(),
            Vec::new(),
        )?
        else {
            return self.reject_creative(session, raw);
        };
        if drop {
            if self.menus.allow_creative_drop(session.time.global_tick())
                && let Some(item) = stack
            {
                session.world.drop_player_item(
                    &session.view,
                    session.slot,
                    self.thrower(session),
                    item,
                    session.controls,
                    true,
                )?;
            }
            return Ok(());
        }
        let replaced = stack != proposal;
        if let Some(index) = index {
            if (36..=39).contains(&index)
                && let Some(tables) = session.armor
            {
                let mut equipment = self.inventory.clone();
                equipment[index] = stack.clone();
                if tables.stats(&equipment, session.registry).is_err() {
                    return self.reject_creative(session, raw);
                }
            }
            self.inventory[index] = stack;
        } else if let Some(preview) = self.menus.edit_personal(|menu| {
            menu.replace_transient(
                499 + raw as u16,
                stack,
                &self.inventory,
                session.world.recipes.as_deref(),
                session.registry,
            )
        })? {
            session.conn.send(crate::menu::SET_SLOT, &preview)?;
        }
        if replaced {
            self.sync_inventory_slot(session, raw as usize, self.blocking_sword())?;
        }
        if session.player_details {
            session.publish(self);
        }
        Ok(())
    }

    fn reject_creative(&mut self, session: &mut Session<'_>, raw: i16) -> io::Result<()> {
        if raw >= 0 {
            self.sync_inventory_slot(session, raw as usize, self.blocking_sword())?;
            session.conn.send(crate::menu::SET_CURSOR_ITEM, &[0])?;
        }
        Ok(())
    }

    pub(super) fn equipment(&self) -> Equipment {
        [self.selected, 40, 36, 37, 38, 39].map(|i| self.inventory[i].clone())
    }

    pub(super) fn send_slot(
        &self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
        slot: usize,
    ) -> io::Result<()> {
        self.send_slot_value(conn, registry, slot, self.inventory[slot].as_ref())
    }

    pub(super) fn send_slot_value(
        &self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
        slot: usize,
        value: Option<&Item>,
    ) -> io::Result<()> {
        let mut payload = vec![slot as u8];
        if let Some(item) = value
            && item.id == "minecraft:compass"
            && let Some(Tag::Compound(tracker)) =
                item.components().get("minecraft:lodestone_tracker")
        {
            write_lodestone_slot(&mut payload, registry, item, tracker)?;
        } else {
            write_hand_stack(
                &mut payload,
                registry,
                value,
                self.blocking_sword() == Some(slot),
            )?;
        }
        conn.send(110, &payload)
    }

    pub(super) fn send_inventory(
        &self,
        conn: &mut Socket,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        for (index, slot) in self.inventory.iter().enumerate() {
            if slot.is_some() {
                self.send_slot(conn, registry, index)?;
            }
        }
        Ok(())
    }
}

/// Append the tracker to a personal inventory slot's component patch.
fn write_lodestone_slot(
    payload: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
    tracker: &crate::nbt::Compound,
) -> io::Result<()> {
    const TRACKER: &str = "minecraft:lodestone_tracker";
    let target = match tracker.get("target") {
        None => None,
        Some(Tag::Compound(target)) => {
            let (Some(Tag::String(dimension)), Some(Tag::IntArray(pos))) =
                (target.get("dimension"), target.get("pos"))
            else {
                return Err(invalid("invalid lodestone target"));
            };
            Some(GlobalPos {
                dimension: Identifier::parse(&dimension.to_string_lossy())
                    .map_err(io::Error::other)?,
                pos: pos
                    .as_slice()
                    .try_into()
                    .map_err(|_| invalid("invalid lodestone position"))?,
            })
        }
        _ => return Err(invalid("invalid lodestone target")),
    };
    let tracked = match tracker.get("tracked") {
        None | Some(Tag::Byte(1)) => true,
        Some(Tag::Byte(0)) => false,
        _ => return Err(invalid("invalid lodestone tracking flag")),
    };
    let encoded = LodestoneTracker { target, tracked }
        .encode(&())
        .map_err(io::Error::other)?;
    let component = |name: &str| {
        registry
            .id("minecraft:data_component_type", name)
            .ok_or_else(|| invalid("missing item component"))
    };
    let Tag::Compound(mut fields) = item.compound(None) else {
        return Err(invalid("invalid compass stack"));
    };
    let mut components = item.components().clone();
    components.remove(TRACKER);
    fields.insert("components", Tag::Compound(components));
    let base = Item::parse(&fields)?;
    crate::menu::metadata(registry, &base)?;
    let mut wire = Vec::new();
    crate::menu::write_patch(&mut wire, registry, &base)?;
    let mut patch = wire.as_slice();
    let added = varint(&mut patch, 5)?;
    let removed = varint(&mut patch, 5)?;
    let mut removals = Vec::new();
    for (key, _) in base.components().iter() {
        let key = key.to_string_lossy();
        if let Some(name) = key.strip_prefix('!') {
            put_varint(&mut removals, component(name)? as usize);
        }
    }
    // The shared codec may group removals by component family. Their
    // encoded length is the same regardless of the order.
    let split = patch
        .len()
        .checked_sub(removals.len())
        .ok_or_else(|| invalid("invalid compass component patch"))?;
    let (positive, removed_ids) = patch.split_at(split);
    put_varint(payload, usize::from(base.count));
    put_varint(
        payload,
        registry.id("minecraft:item", &base.id).unwrap() as usize,
    );
    put_varint(payload, added as usize + 1);
    put_varint(payload, removed as usize);
    payload.extend(positive);
    put_varint(payload, component(TRACKER)? as usize);
    payload.extend(encoded);
    payload.extend_from_slice(removed_ids);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_and_player_slots_have_separate_ordering() {
        let mut indices = (5..=45).map(|i| menu_index(i).unwrap()).collect::<Vec<_>>();
        assert_eq!(&indices[..4], &[39, 38, 37, 36]);
        assert_eq!(&indices[31..], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 40]);
        indices.sort_unstable();
        assert_eq!(indices, (0..=40).collect::<Vec<_>>());
        for i in [-1, 0, 1, 4, 46, i16::MAX] {
            assert!(menu_index(i).is_none());
        }
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn live_creative_packet_accepts_component_removal_and_corrects_invalid_count() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let profile = Profile {
        name: "Builder".into(),
        id: [6; 16],
        properties: Vec::new(),
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (view, _) = world.watch(world.spawn().chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let settings = PlaySettings::default();
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    let mut player = Player::default();
    player.abilities.mode = GameMode::Creative;
    player.waiting = false;

    let packet = |count| {
        let mut payload = vec![0, 36, count];
        put_varint(
            &mut payload,
            registry.id("minecraft:item", "minecraft:stone").unwrap() as usize,
        );
        payload.extend([1, 1]);
        put_varint(
            &mut payload,
            registry
                .id("minecraft:data_component_type", "minecraft:glider")
                .unwrap() as usize,
        );
        payload.push(0);
        put_varint(
            &mut payload,
            registry
                .id("minecraft:data_component_type", Item::MAX_STACK_SIZE)
                .unwrap() as usize,
        );
        Packet { id: 57, payload }
    };
    player.handle(packet(1), &mut session)?;
    let stack = player.inventory[0].clone().unwrap();
    assert_eq!(stack.count, 1);
    assert!(stack.components().get("minecraft:glider").is_some());
    assert!(
        stack
            .components()
            .get("!minecraft:max_stack_size")
            .is_some()
    );

    player.handle(packet(2), &mut session)?;
    assert_eq!(player.inventory[0].as_ref(), Some(&stack));
    session.conn.flush_packets()?;
    let transport::Transport::Memory(stream) = session.conn.stream() else {
        unreachable!()
    };
    let mut client = Connection::new(io::Cursor::new(stream.get_ref().clone()));
    assert_eq!(client.receive()?.id, crate::menu::SET_SLOT);
    assert_eq!(client.receive()?.id, crate::menu::SET_CURSOR_ITEM);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn creative_grid_preserves_the_open_container_and_reconciles_denials() -> io::Result<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        container_events: Some(Arc::new(move |event| {
            if event.action != ContainerAction::Creative {
                return true;
            }
            event.edit_inventory(|old, next, _| {
                tx.send((event.aux1, old.cloned(), next.cloned())).unwrap();
                match next?.count {
                    2 => Some(Some(Item::new("diamond", 3).unwrap())),
                    5 => None,
                    _ => Some(next.cloned()),
                }
            })
        })),
        ..Default::default()
    };
    super::containers::with_menu_session(&settings, |player, session| {
        player.abilities.mode = GameMode::Creative;
        let id = session
            .registry
            .id("minecraft:item", "minecraft:stone")
            .unwrap();
        let edit = |raw: i16, count: u8| {
            let mut payload = raw.to_be_bytes().to_vec();
            payload.push(count);
            put_varint(&mut payload, id as usize);
            payload.extend([0, 0]);
            Packet { id: 57, payload }
        };
        player.menus.active = Menu::chest(7, 1, vec![Some(Item::new("apple", 1)?)])?;
        player.handle(edit(1, 2), session)?;
        player.handle(edit(1, 5), session)?;
        let diamond = Item::new("diamond", 3)?;
        assert_eq!(
            rx.try_recv().unwrap(),
            (1, None, Some(Item::new("stone", 2)?))
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            (1, Some(diamond.clone()), Some(Item::new("stone", 5)?))
        );
        assert_eq!(
            player.menus.active.container()[0],
            Some(Item::new("apple", 1)?)
        );
        assert_eq!(
            player.settled_inventory(session.registry)?[0],
            Some(diamond.clone())
        );
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!()
        };
        let mut client = Connection::new(io::Cursor::new(stream.get_ref().clone()));
        for (state, slot) in [(1, 0), (2, 1), (3, 1)] {
            let packet = client.receive()?;
            assert_eq!(packet.id, crate::menu::SET_SLOT);
            assert_eq!(&packet.payload[..4], &[0, state, 0, slot]);
            if slot == 1 {
                let mut expected = Vec::new();
                crate::menu::write_stack(&mut expected, session.registry, Some(&diamond))?;
                assert_eq!(&packet.payload[4..], expected);
            }
        }
        let cursor = client.receive()?;
        assert_eq!(
            (cursor.id, cursor.payload),
            (crate::menu::SET_CURSOR_ITEM, vec![0])
        );
        player.handle_close(session, &[7])?;
        assert_eq!(player.menus.active.crafting()[0], Some(diamond));
        for raw in 1..=4 {
            player.handle(edit(raw, 1), session)?;
            player.handle(edit(raw, 1), session)?;
            assert_eq!(rx.try_recv().unwrap().0, i32::from(raw));
            assert!(rx.try_recv().is_err());
        }
        for raw in [0, 46] {
            player.handle(edit(raw, 1), session)?;
        }
        assert!(rx.try_recv().is_err());
        assert!(player.inventory.iter().all(Option::is_none));
        Ok(())
    })
}

#[test]
fn creative_negative_slots_fire_outside_before_drop_throttling() -> io::Result<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        container_events: Some(Arc::new(move |event| {
            if event.action != ContainerAction::Creative {
                return true;
            }
            event.edit_inventory(|old, next, _| {
                assert!(old.is_none());
                tx.send(event.aux1).unwrap();
                (next?.count != 1).then(|| Some(Item::new("diamond", 3).unwrap()))
            })
        })),
        ..Default::default()
    };
    super::containers::with_menu_session(&settings, |player, session| {
        player.abilities.mode = GameMode::Creative;
        for (raw, count) in [(-1i16, 1), (i16::MIN, 2), (-99, 2)] {
            if raw == -99 {
                for _ in 0..74 {
                    player
                        .menus
                        .allow_creative_drop(session.time.global_tick() + 100);
                }
            }
            let mut payload = raw.to_be_bytes().to_vec();
            payload.push(count);
            put_varint(
                &mut payload,
                session
                    .registry
                    .id("minecraft:item", "minecraft:stone")
                    .unwrap() as usize,
            );
            payload.extend([0, 0]);
            player.handle(Packet { id: 57, payload }, session)?;
            assert_eq!(rx.try_recv().unwrap(), i32::from(crate::menu::OUTSIDE));
        }
        let drops = session.world.drops(player.pose.chunk(), 0);
        assert_eq!(drops.items.len(), 1);
        assert_eq!(
            drops.items.values().next().unwrap().item(),
            Some(&Item::new("diamond", 3)?)
        );
        let mut menus = super::containers::Containers::default();
        for _ in 0..74 {
            assert!(menus.allow_creative_drop(20));
        }
        assert!(!menus.allow_creative_drop(20));
        assert!(menus.allow_creative_drop(21));
        assert!(!menus.allow_creative_drop(21));
        Ok(())
    })
}
