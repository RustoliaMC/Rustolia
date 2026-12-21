//! Block behaviors that need the player: light cycling, ore ignition,
//! the dragon egg's hop and compass binding at a lodestone.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::random::{LegacyRandomSource, RandomSource};

const COMPASS: &str = "minecraft:compass";
const LODESTONE: &str = "minecraft:lodestone";
const LIGHT: &str = "minecraft:light";
const DRAGON_EGG: &str = "minecraft:dragon_egg";

const TRACKER: &str = "minecraft:lodestone_tracker";

fn invalidate_tracker(
    compass: &mut Item,
    dimension: &str,
    block: impl FnOnce([i32; 3]) -> Option<BlockState>,
) -> io::Result<bool> {
    let Some(Tag::Compound(tracker)) = compass.components().get(TRACKER) else {
        return Ok(false);
    };
    if !matches!(tracker.get("tracked"), None | Some(Tag::Byte(1))) {
        return Ok(false);
    }
    let Some(Tag::Compound(target)) = tracker.get("target") else {
        return Ok(false);
    };
    let (Some(Tag::String(level)), Some(Tag::IntArray(pos))) =
        (target.get("dimension"), target.get("pos"))
    else {
        return Ok(false);
    };
    let Ok(pos) = <[i32; 3]>::try_from(pos.as_slice()) else {
        return Ok(false);
    };
    if *level != dimension || block(pos).is_none_or(|state| *state.name() == LODESTONE) {
        return Ok(false);
    }
    let mut tracker = tracker.clone();
    tracker.remove("target");
    tracker.insert("tracked", Tag::Byte(1));
    let mut components = compass.components().clone();
    components.insert(TRACKER, Tag::Compound(tracker));
    let Tag::Compound(mut fields) = compass.compound(None) else {
        return Err(invalid("invalid compass stack"));
    };
    fields.insert("components", Tag::Compound(components));
    *compass = Item::parse(&fields)?;
    Ok(true)
}

const DRAGON_EGG_TELEPORT: i32 = 2015;

// BlockUtil.packDifferenceInPosition with the dragon egg's search radii.
fn egg_teleport_offset(from: [i32; 3], to: [i32; 3]) -> u32 {
    let [x, y, z] = std::array::from_fn(|i| to[i] - from[i]);
    ((x + 16) as u32) << 16 | ((y + 8) as u32) << 8 | (z + 16) as u32
}

/// A copy of the compass that tracks `pos` in `dimension`.
fn tracking(compass: &Item, dimension: &str, pos: [i32; 3]) -> io::Result<Item> {
    let Tag::Compound(mut fields) = compass.compound(None) else {
        return Err(invalid("invalid compass stack"));
    };
    let mut components = match fields.get("components") {
        Some(Tag::Compound(components)) => components.clone(),
        _ => Compound::new(),
    };
    let mut target = Compound::new();
    target.insert("pos", Tag::IntArray(pos.to_vec()));
    target.insert("dimension", Tag::String(dimension.into()));
    let mut tracker = Compound::new();
    tracker.insert("target", Tag::Compound(target));
    tracker.insert("tracked", Tag::Byte(1));
    components.insert(TRACKER, Tag::Compound(tracker));
    fields.insert("components", Tag::Compound(components));
    let mut bound = Item::parse(&fields)?;
    bound.count = 1;
    Ok(bound)
}

impl Player {
    fn editable_world(session: &Session<'_>) -> bool {
        !session.world.copied() || session.world.in_place_java()
    }

    pub(in crate::play::game) fn tick_lodestone_compasses(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let mut changed = Vec::new();
        for (index, slot) in self.inventory.iter_mut().enumerate() {
            if let Some(stack) = slot
                && stack.id == COMPASS
                && invalidate_tracker(stack, session.world.dimension().id(), |pos| {
                    session.world.loaded_block(pos)
                })?
            {
                changed.push(index);
            }
        }
        if !changed.is_empty() {
            session.publish(self);
            for index in changed {
                self.send_slot(session.conn, session.registry, index)?;
            }
        }
        Ok(())
    }

    /// Stack `item` into the main inventory. Whatever does not fit is returned.
    fn stash(&mut self, registry: &RegistrySnapshot, mut item: Item) -> io::Result<Option<Item>> {
        let limit = crate::drops::stack_limit(&item, registry)?;
        for slot in self.inventory[..36].iter_mut().flatten() {
            if slot.id == item.id && slot.components() == item.components() && slot.count < limit {
                let moved = item.count.min(limit - slot.count);
                slot.count += moved;
                item.count -= moved;
                if item.count == 0 {
                    return Ok(None);
                }
            }
        }
        if let Some(empty) = self.inventory[..36].iter_mut().find(|slot| slot.is_none()) {
            *empty = Some(item);
            return Ok(None);
        }
        Ok(Some(item))
    }

    /// ServerPlayerGameMode.handleBlockBreakAction calls BlockState.attack
    /// for a survival player starting to mine. Returns true when the block
    /// moved away and there is nothing left to dig.
    pub(in crate::play::game) fn attack_block(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &mut BlockState,
    ) -> io::Result<bool> {
        if !Self::editable_world(session) {
            return Ok(false);
        }
        if let Some(lit) = world::farming::light_ore(state) {
            if session.world.set_block(&session.view, pos, lit.clone())? {
                *state = lit;
            }
            return Ok(false);
        }
        if *state.name() == DRAGON_EGG {
            return self.teleport_egg(session, pos, state);
        }
        Ok(false)
    }

    fn teleport_egg(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        state: &BlockState,
    ) -> io::Result<bool> {
        let mut random =
            LegacyRandomSource::new(getrandom::u64().map_err(io::Error::other)? as i64);
        for _ in 0..1000 {
            let target = std::array::from_fn(|i| {
                let bound = if i == 1 { 8 } else { 16 };
                pos[i] + random.next_bounded(bound) - random.next_bounded(bound)
            });
            let [x, y, z] = target;
            if !session
                .view
                .block(target)
                .is_some_and(|old| session.registry.is_air(&old))
                || session
                    .view
                    .block([x, y - 1, z])
                    .is_none_or(|below| session.registry.is_air(&below))
                || !session
                    .world
                    .move_dragon_egg(&session.view, pos, target, state)?
            {
                continue;
            }
            // The Java client expands this level event into 128 portal particles.
            let offset = egg_teleport_offset(pos, target);
            let effects = &session.world.effects;
            if effects.recipients.get().is_some() {
                effects.level_event_except(pos, DRAGON_EGG_TELEPORT, offset, None);
            } else {
                let mut payload = DRAGON_EGG_TELEPORT.to_be_bytes().to_vec();
                payload.extend(pack_position(pos).to_be_bytes());
                payload.extend(offset.to_be_bytes());
                payload.push(0);
                session.conn.send(47, &payload)?;
            }
            session.flush()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Block use for the blocks above, after the generic container and
    /// switch handlers have passed. Returns true when the click was consumed.
    pub(super) fn use_special(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        clicked: &BlockState,
        hand: u32,
        allowed: bool,
    ) -> io::Result<bool> {
        let name = clicked.name().to_string_lossy();
        let relevant = name == LIGHT
            || name == LODESTONE
            || name == DRAGON_EGG
            || world::farming::redstone_ore(&name);
        if !relevant
            || !allowed
            || !Self::editable_world(session)
            || self.dead()
            || self.has_transient_items()
        {
            return Ok(false);
        }
        let index = if hand == 0 { self.selected } else { 40 };
        let held = self.inventory[index].clone();
        if name == DRAGON_EGG {
            if !self.teleport_egg(session, pos, clicked)? {
                return Ok(false);
            }
            self.swing_interaction(session, hand == 1, true)?;
            return Ok(true);
        }
        if let Some(lit) = world::farming::light_ore(clicked) {
            session.world.set_block(&session.view, pos, lit)?;
            // A held block item still gets to place against the ore.
            let block_item = held.as_ref().is_some_and(|item| {
                session
                    .registry
                    .id("minecraft:item", &item.id)
                    .and_then(|id| session.registry.placement_state(id))
                    .is_some()
            });
            if block_item {
                return Ok(false);
            }
            self.swing_interaction(session, hand == 1, true)?;
            return Ok(true);
        }
        if world::farming::redstone_ore(&name) {
            return Ok(false);
        }
        let Some(held) = held else {
            return Ok(false);
        };
        if name == LIGHT && held.id == LIGHT {
            let level = clicked
                .property("level")
                .and_then(|v| v.to_string_lossy().parse::<u8>().ok())
                .unwrap_or(15);
            let next = clicked
                .clone()
                .with_property("level", ((level + 1) % 16).to_string());
            if !session.world.set_block(&session.view, pos, next)? {
                return Ok(false);
            }
            self.swing_interaction(session, hand == 1, true)?;
            return Ok(true);
        }
        if name == LODESTONE && held.id == COMPASS {
            return self.bind_compass(session, pos, hand, index, &held);
        }
        Ok(false)
    }

    fn bind_compass(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        hand: u32,
        index: usize,
        compass: &Item,
    ) -> io::Result<bool> {
        let bound = tracking(compass, session.world.dimension().id(), pos)?;
        if let Some(sound) = session.registry.id(
            "minecraft:sound_event",
            "minecraft:item.lodestone_compass.lock",
        ) {
            session.world.effects.block_sound(pos, sound, 1., 1., None);
        }
        let before = self.inventory.clone();
        let creative = self.abilities.mode == GameMode::Creative;
        let overflow = if !creative && compass.count == 1 {
            self.inventory[index] = Some(bound);
            None
        } else {
            if !creative && let Some(stack) = self.inventory[index].as_mut() {
                stack.count -= 1;
            }
            self.stash(session.registry, bound)?
        };
        session.publish(self);
        self.sync_container(session, &before, overflow)?;
        self.swing_interaction(session, hand == 1, true)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_lodestone_break_clears_target_and_syncs_inventory() -> io::Result<()> {
        super::super::super::containers::with_menu_session(
            &PlaySettings::default(),
            |player, session| {
                let pos = [40, 67, 40];
                let compass = Item::new(COMPASS, 3)?;
                let mut bound = tracking(&compass, session.world.dimension().id(), pos)?;
                bound.count = 3;
                assert!(!invalidate_tracker(
                    &mut bound,
                    "minecraft:the_nether",
                    |_| { panic!("a different dimension must not be queried") }
                )?);
                assert!(!invalidate_tracker(
                    &mut bound,
                    session.world.dimension().id(),
                    |_| None
                )?);
                player.inventory[40] = Some(bound.clone());
                let world = session.world;
                assert!(world.set_block(&session.view, pos, BlockState::new(LODESTONE))?);
                player.tick_lodestone_compasses(session)?;
                assert_eq!(player.inventory[40].as_ref(), Some(&bound));
                assert!(world.set_block(&session.view, pos, BlockState::new("minecraft:air"))?);
                player.tick_lodestone_compasses(session)?;
                let stack = player.inventory[40].as_ref().unwrap();
                let Some(Tag::Compound(tracker)) = stack.components().get(TRACKER) else {
                    panic!("missing tracker");
                };
                assert_eq!(stack.count, 3);
                assert_eq!(tracker.get("tracked"), Some(&Tag::Byte(1)));
                assert!(tracker.get("target").is_none());
                let packets = sent_packets(session)?;
                assert_eq!(packets.len(), 1);
                assert_eq!(packets[0].id, 110);
                let mut data = packets[0].payload.as_slice();
                assert_eq!(read::<1>(&mut data)?, [40]);
                assert_eq!(varint(&mut data, 5)?, 3);
                assert_eq!(
                    Some(varint(&mut data, 5)?),
                    session.registry.id("minecraft:item", COMPASS)
                );
                assert_eq!(varint(&mut data, 5)?, 1);
                assert_eq!(varint(&mut data, 5)?, 0);
                assert_eq!(
                    Some(varint(&mut data, 5)?),
                    session
                        .registry
                        .id("minecraft:data_component_type", TRACKER)
                );
                assert_eq!(data, [0, 1]); // absent target, tracked
                Ok(())
            },
        )
    }

    fn sent_packets(session: &mut Session<'_>) -> io::Result<Vec<Packet>> {
        session.conn.flush_packets()?;
        let transport::Transport::Memory(stream) = session.conn.stream() else {
            unreachable!();
        };
        let mut client = Connection::new(std::io::Cursor::new(stream.get_ref().clone()));
        let mut packets = Vec::new();
        while client.stream().position() < stream.get_ref().len() as u64 {
            packets.push(client.receive()?);
        }
        Ok(packets)
    }

    #[test]
    fn special_dragon_egg_teleports_atomically_and_sends_portal_trail() -> io::Result<()> {
        super::super::super::containers::with_menu_session(
            &PlaySettings::default(),
            |player, session| {
                let from = [40, 64, 40];
                let blocked = [41, 64, 40];
                let egg = BlockState::new(DRAGON_EGG);
                let stone = BlockState::new("minecraft:stone");
                let world = session.world;
                assert!(world.set_block(&session.view, from, egg.clone())?);
                assert!(world.set_block(&session.view, blocked, stone.clone())?);
                assert!(!world.move_dragon_egg(&session.view, from, blocked, &egg)?);
                assert_eq!(session.view.block(from), Some(egg.clone()));
                assert_eq!(session.view.block(blocked), Some(stone));
                let across = [48, 64, 40];
                assert!(world.move_dragon_egg(&session.view, from, across, &egg)?);
                assert_eq!(session.view.block(across), Some(egg.clone()));
                assert!(world.move_dragon_egg(&session.view, across, from, &egg)?);
                assert!(player.teleport_egg(session, from, &egg)?);
                let mut eggs = Vec::new();
                for x in 25..=55 {
                    for y in 63..=77 {
                        for z in 25..=55 {
                            if session.view.block([x, y, z]).as_ref() == Some(&egg) {
                                eggs.push([x, y, z]);
                            }
                        }
                    }
                }
                assert_eq!(eggs.len(), 1);
                let to = eggs[0];
                assert_ne!(to, from);
                assert_eq!(
                    session.view.block(from),
                    Some(BlockState::new("minecraft:air"))
                );
                let events: Vec<_> = sent_packets(session)?
                    .into_iter()
                    .filter(|packet| {
                        packet.id == 47
                            && packet
                                .payload
                                .starts_with(&DRAGON_EGG_TELEPORT.to_be_bytes())
                    })
                    .collect();
                assert_eq!(events.len(), 1);
                let payload = &events[0].payload;
                assert_eq!(
                    crate::protocol::unpack_position(i64::from_be_bytes(
                        payload[4..12].try_into().unwrap()
                    )),
                    from
                );
                let [_, x, y, z] = <[u8; 4]>::try_from(&payload[12..16]).unwrap();
                assert_eq!(
                    to,
                    [
                        from[0] + i32::from(x) - 16,
                        from[1] + i32::from(y) - 8,
                        from[2] + i32::from(z) - 16
                    ]
                );
                assert_eq!(payload[16], 0);
                Ok(())
            },
        )
    }
}
