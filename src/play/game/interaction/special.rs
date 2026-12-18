//! Block behaviors that need the player: light cycling, ore ignition,
//! the dragon egg's hop and compass binding at a lodestone.
use super::*;
use crate::nbt::{Compound, Tag};

const COMPASS: &str = "minecraft:compass";
const LODESTONE: &str = "minecraft:lodestone";
const LIGHT: &str = "minecraft:light";
const DRAGON_EGG: &str = "minecraft:dragon_egg";

fn roll(bound: u64) -> io::Result<i32> {
    Ok((getrandom::u64().map_err(io::Error::other)? % bound) as i32)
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
    components.insert("minecraft:lodestone_tracker", Tag::Compound(tracker));
    fields.insert("components", Tag::Compound(components));
    let mut bound = Item::parse(&fields)?;
    bound.count = 1;
    Ok(bound)
}

impl Player {
    fn editable_world(session: &Session<'_>) -> bool {
        !session.world.copied() || session.world.in_place_java()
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
        for _ in 0..1000 {
            let target = [
                pos[0] + roll(16)? - roll(16)?,
                pos[1] + roll(8)? - roll(8)?,
                pos[2] + roll(16)? - roll(16)?,
            ];
            let Some(old) = session.view.block(target) else {
                continue;
            };
            if !session.registry.is_air(&old) {
                continue;
            }
            if session
                .world
                .set_block(&session.view, target, state.clone())?
            {
                session
                    .world
                    .set_block(&session.view, pos, BlockState::new("minecraft:air"))?;
                session.flush()?;
                return Ok(true);
            }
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
