//! Finalize repair stations on their block owner. Claim the transfer
//! before publishing XP or wear, so a timed-out click cannot repeat it.
use super::*;
use crate::chunk_wire::ChunkIds;

impl World {
    pub(in crate::play) fn grindstone_award(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos @ [x, y, z]: [i32; 3],
        award: crate::grindstone::Award,
    ) -> io::Result<bool> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !visible(view.center, key) || self.ground.get().is_none() {
            return Ok(false);
        }
        let owner = self.live.clone();
        let trigger = slot.profile_id;
        let hook = self.mobs.get().and_then(|m| m.grindstone_events.clone());
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| c.editable && c.writing.strong_count() == 0)
            else {
                return claim.respond(false);
            };
            let chunk = loaded.chunk.read().unwrap().clone();
            if !owner.owns(key)
                || chunk
                    .block(x, y, z)
                    .is_none_or(|s| *s.name() != "minecraft:grindstone")
            {
                return claim.respond(false);
            }
            // GrindstoneMenu fires BlockExpEvent on every take, including
            // damage-only repairs and items carrying only curses.
            let mut xp = if award.maximum() > 0 {
                award.sample(&mut reward_random()?)
            } else {
                0
            };
            if let Some(handler) = hook {
                xp = handler(GrindstoneEvent {
                    pos,
                    xp,
                    chunk,
                    owner,
                });
            }
            claim.commit(|| {
                if xp > 0 {
                    ground.award(
                        chunks,
                        pos.map(|v| f64::from(v) + 0.5),
                        &[xp],
                        crate::experience::OrbOrigin::Grindstone(trigger),
                    )?;
                }
                Ok(true)
            })?;
            loaded.effects.level_event(pos, 1042);
            Ok(())
        })
    }

    pub(in crate::play) fn wear_anvil(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos @ [x, y, z]: [i32; 3],
        damage: bool,
        anvil: crate::anvil::AnvilUse,
        inventory: Box<crate::menu::Inventory>,
        cursor: Option<crate::player_data::Item>,
        selected: usize,
    ) -> io::Result<Option<crate::menu::AnvilDamageReply>> {
        let key = ChunkPos::new(x >> 4, z >> 4);
        if !visible(view.center, key) || self.ground.get().is_none() {
            return Ok(None);
        }
        let player = slot.id;
        let owner = self.live.clone();
        let dirty = self.dirty.clone();
        let circuit = self.circuit.clone();
        let flow = self.liquid.clone();
        let hook = self.mobs.get().and_then(|m| m.anvil_damage_events.clone());
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| c.editable && c.writing.strong_count() == 0)
            else {
                return claim.respond(None);
            };
            let mut chunk = loaded.chunk.read().unwrap().clone();
            let Some(old) = chunk.block(x, y, z).cloned() else {
                return claim.respond(None);
            };
            let proposed = match old.name().to_string_lossy().as_str() {
                "minecraft:anvil" => 1,
                "minecraft:chipped_anvil" => 2,
                "minecraft:damaged_anvil" => 3,
                _ => return claim.respond(None),
            };
            if !owner.owns(key) || !chunk.bed_space(pos) {
                return claim.respond(None);
            }
            if !damage {
                claim.respond(Some(Default::default()))?;
                loaded.effects.level_event(pos, 1030);
                return Ok(());
            }
            let reply = if let Some(handler) = hook {
                handler(AnvilDamageEvent {
                    player,
                    pos,
                    proposed,
                    slots: anvil.slots,
                    name: anvil.name,
                    repair_items: anvil.repair_items,
                    cost: anvil.cost,
                    maximum_cost: anvil.maximum_cost,
                    bypass_levels: anvil.bypass_levels,
                    inventory,
                    cursor,
                    selected,
                    owner,
                    chunk: chunk.clone(),
                }).unwrap_or_default()
            } else {
                crate::menu::AnvilDamageReply { damage: Some(proposed), ..Default::default() }
            };
            let Some(wear @ 0..=3) = reply.damage else {
                // A damage veto does not undo the paid repair or other listener edits.
                return claim.respond(Some(reply));
            };
            let state = match wear {
                0..=2 => {
                    let kind = [
                        "minecraft:anvil",
                        "minecraft:chipped_anvil",
                        "minecraft:damaged_anvil",
                    ][wear as usize];
                    let facing = old
                        .property("facing")
                        .map(|v| v.to_string_lossy())
                        .unwrap_or_else(|| "north".to_owned());
                    BlockState::new(kind).with_property("facing", facing)
                }
                3 => BlockState::new("minecraft:air"),
                _ => unreachable!("checked anvil damage"),
            };
            if state != old {
                Arc::make_mut(&mut chunk)
                    .set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
                let loaded = chunks.get_mut(&key).unwrap();
                claim.commit(|| {
                    *loaded.chunk.write().unwrap() = chunk;
                    dirty.mark(key, loaded);
                    Ok(Some(reply))
                })?;
                loaded.publish(pos, &old, &state);
                if let Some(power) = circuit.get() {
                    if wear == 3 {
                        power.notify(chunks, ground, pos, ground.registry.block_id(&old))?;
                    } else {
                        // Chipping uses UPDATE_CLIENTS. Removal notifies
                        // direct redstone neighbors as well.
                        power.scheduled_shapes(chunks, ground, std::iter::once(pos))?;
                    }
                }
                if wear == 3
                    && let Some(flow) = flow.get()
                {
                    flow.notify(chunks, ground, pos)?;
                }
            } else {
                claim.respond(Some(reply))?;
            }
            chunks[&key]
                .effects
                .level_event(pos, if wear == 3 { 1029 } else { 1030 });
            Ok(())
        })
    }
}
