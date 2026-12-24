//! BrushableBlockEntity runs on the block owner. The first accepted
//! stroke converts the stored table into a durable item. A later player
//! can finish the find even after the dust has retracted.
use super::*;
use crate::chunk::brush::{self, GRAVEL, SAND};
use crate::chunk_wire::ChunkIds;
use crate::play::{EntityChangeBlockEvent, EntityChangeSource};
use crate::targeting::Hit as BrushHit;

type Pos = [i32; 3];
type ResultOfStroke = (bool, Option<&'static str>);
const NO_REWARD: ResultOfStroke = (false, None);

#[derive(Clone, Copy)]
pub(super) struct Progress {
    face: u8,
    count: u8,
    ready: i64,
    retract: i64,
}

impl Progress {
    fn stage(self) -> u8 {
        match self.count {
            0 => 0,
            1..=2 => 1,
            3..=5 => 2,
            _ => 3,
        }
    }
    fn state(self, old: &BlockState) -> BlockState {
        BlockState::new(old.name().clone()).with_property("dusted", self.stage().to_string())
    }
}

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn available(loaded: &Loaded, ground: &ground::Ground) -> bool {
    (!loaded.copied || ground.in_place_java)
        && loaded.editable
        && loaded.writing.strong_count() == 0
}

fn sound(loaded: &Loaded, registry: &RegistrySnapshot, pos: Pos, actor: i32, state: &BlockState) {
    let kind = if *state.name() == SAND {
        "minecraft:item.brush.brushing.sand"
    } else if *state.name() == GRAVEL {
        "minecraft:item.brush.brushing.gravel"
    } else {
        "minecraft:item.brush.brushing.generic"
    };
    if let Some(id) = registry.id("minecraft:sound_event", kind) {
        // BrushItem uses Level.playSound with the brushing player excluded.
        loaded.effects.block_sound(pos, id, 1., 1., Some(actor));
    }
}

impl World {
    pub(in crate::play) fn brush_stroke(
        &self,
        view: &View,
        slot: &roster::Slot,
        hit: BrushHit,
    ) -> io::Result<ResultOfStroke> {
        let pos @ [x, y, z] = hit.pos;
        let key = cell(pos);
        let center = view.center;
        let (player, uuid) = (slot.id, slot.profile_id);
        if (self.copied() && !self.in_place_java())
            || hit.face >= 6
            || !visible(center, key)
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || self.ground.get().is_none()
            || self.circuit.get().is_none()
            || self.mobs.get().is_none()
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, uuid))
        {
            return Ok(NO_REWARD);
        }
        let owner = self.live.clone();
        let simulation = self.mobs.clone();
        let power = self.circuit.clone();
        let flow = self.liquid.clone();
        let treasure = self.treasure.clone();
        let block_drop = self.block_drop_events.clone();
        let name = slot.name.clone();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let power = power.get().unwrap();
            let Some(loaded) = chunks
                .get_mut(&key)
                .filter(|c| owner.owns(key) && available(c, ground))
            else {
                return claim.respond(NO_REWARD);
            };
            if sim
                .players
                .block_user(player, Some(center), pos, 0.)
                .is_none()
            {
                return claim.respond(NO_REWARD);
            }
            let base = loaded.chunk.read().unwrap().clone();
            let Some(old) = base
                .block(x, y, z)
                .filter(|s| sim.registry.block_id(s) == Some(hit.state))
            else {
                return claim.respond(NO_REWARD);
            };
            sound(loaded, &sim.registry, pos, player, old);
            if !brush::is_brushable(old) {
                return claim.respond(NO_REWARD);
            }
            let Ok(brush) = base.brushable(pos) else {
                return claim.respond(NO_REWARD);
            };
            let now = sim.clock.game_time();
            let progress = loaded.brushing.entry(pos).or_insert(Progress {
                face: hit.face as u8,
                count: 0,
                ready: 0,
                retract: 0,
            });
            // Even a cooldown miss refreshes the reset timer. A cancelled
            // EntityChangeBlockEvent keeps the cooldown but rolls back count.
            progress.retract = now.saturating_add(40);
            if now < progress.ready {
                return claim.respond(NO_REWARD);
            }
            progress.ready = now.saturating_add(10);
            let previous = progress.stage();
            let mut next = *progress;
            next.count += 1;
            let finished = next.count >= 10;
            let changed = finished || previous != next.stage();
            let replacement = if finished {
                BlockState::new(if *old.name() == SAND {
                    "minecraft:sand"
                } else {
                    "minecraft:gravel"
                })
            } else if changed {
                next.state(old)
            } else {
                old.clone()
            };
            if changed
                && let Some(change) = &sim.entity_change_block_events
                && !change(EntityChangeBlockEvent {
                    source: EntityChangeSource::Player(uuid),
                    default_cancelled: false,
                    pos,
                    old: old.clone(),
                    new: replacement.clone(),
                    chunk: base.clone(),
                    owner: owner.clone(),
                })
            {
                return claim.respond(NO_REWARD);
            }
            let mut drops = Vec::new();
            if finished && let Some(item) = brush.item {
                let mut dest = pos;
                let axis = [1, 1, 2, 2, 0, 0][next.face as usize];
                dest[axis] += if next.face & 1 == 0 { -1 } else { 1 };
                if !owner.owns(cell(dest)) || !chunks.contains_key(&cell(dest)) {
                    return claim.respond(NO_REWARD);
                }
                let mut at = dest.map(|v| f64::from(v) + 0.5);
                at[1] += 0.125;
                drops = ground.prepare(chunks, ground::Source::Mob(at), vec![item])?;
                drops[0].dispensed([0.; 3]);
                if let Some(listener) = block_drop {
                    listener(
                        BlockEvent {
                            player: name,
                            uuid,
                            pos,
                            old: old.clone(),
                            new: replacement.clone(),
                            place: None,
                            chunk: base.clone(),
                            owner: owner.clone(),
                        },
                        &drops,
                    )
                    .apply(&mut drops, &sim.registry);
                }
            }
            let Some(loaded) = chunks
                .get_mut(&key)
                .filter(|c| available(c, ground) && Arc::ptr_eq(&base, &c.chunk.read().unwrap()))
            else {
                return claim.respond(NO_REWARD);
            };
            let mut published = false;
            let checkpoint = finished.then(|| sim.rewards.read().unwrap());
            claim.commit(|| {
                if !changed {
                    loaded.brushing.insert(pos, next);
                    loaded.schedule(pos, &old.name().to_string_lossy(), 2, 0, power)?;
                    return Ok(NO_REWARD);
                }
                let mut data = (*base).clone();
                let mut generated = None;
                if let Some((table, seed)) = brush.loot {
                    let result = treasure.archaeology(table, seed, &sim.registry)?;
                    data.reveal_brushable(pos, &result)?;
                    generated = Some(table);
                }
                if finished {
                    data.remove_brushable(pos)?;
                }
                data.set_block(x, y, z, replacement.clone())
                    .map_err(io::Error::other)?;
                // Withhold both the conversion and wear if a concurrent
                // checkpoint has paused ground inventory transfers.
                if !drops.is_empty() && !ground.dispense(drops) {
                    return Ok(NO_REWARD);
                }
                if !finished {
                    loaded.brushing.insert(pos, next);
                    data.set_brush_face(pos, Some(next.face));
                }
                loaded.replace(Arc::new(data));
                sim.dirty.mark(key, loaded);
                if !finished {
                    loaded.schedule(pos, &old.name().to_string_lossy(), 2, 0, power)?;
                }
                published = true;
                Ok((finished, generated))
            })?;
            drop(checkpoint);
            if published {
                if finished {
                    loaded.effects.level_event_data(pos, 3008, hit.state);
                }
                loaded.publish(pos, old, &replacement);
                power.notify(chunks, ground, pos, Some(hit.state))?;
                if finished && let Some(flow) = flow.get() {
                    flow.notify(chunks, ground, pos)?;
                }
            }
            Ok(())
        })
    }
}

/// BrushableBlock.tick runs a reset and then tests the floor. The timer
/// shares the SavedTick queue with sand, so randomTickSpeed does not matter.
pub(super) fn tick(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    power: &circuit::Simulation,
    flow: Option<&liquid::Simulation>,
    pos @ [x, y, z]: Pos,
    expected: &str,
) -> io::Result<()> {
    let key = cell(pos);
    let Some(loaded) = chunks.get_mut(&key).filter(|c| available(c, ground)) else {
        return Ok(());
    };
    let base = loaded.chunk.read().unwrap().clone();
    let Some(old) = base.block(x, y, z).filter(|s| *s.name() == expected) else {
        return Ok(());
    };
    if base.brushable(pos).is_err() {
        return Ok(());
    }
    let now = sim.clock.game_time();
    let mut state = old.clone();
    let mut pending = false;
    if let Some(progress) = loaded.brushing.get_mut(&pos) {
        if progress.count > 0 && now >= progress.retract {
            let previous = progress.stage();
            progress.count = progress.count.saturating_sub(2);
            if previous != progress.stage() {
                state = progress.state(old);
            }
            progress.retract = now.saturating_add(4);
        }
        pending = progress.count != 0;
        if !pending {
            loaded.brushing.remove(&pos);
        }
    }
    let below = base.block(x, y - 1, z);
    let free = y == sim.dimension.build_range().start
        || below.is_some_and(|s| farming::gravity::free(&sim.registry, s));
    let mut fall = None;
    if free {
        let entity = sim.falling(pos, old.clone(), 0.)?;
        let air = BlockState::new("minecraft:air");
        if entity.approved(sim, &base, pos, &state, &air) {
            fall = Some(entity);
            state = air;
            pending = false;
        }
    }
    if !available(loaded, ground) || !Arc::ptr_eq(&base, &loaded.chunk.read().unwrap()) {
        return Ok(());
    }
    if state != *old || !pending && base.brush_face(pos).is_some() {
        let mut data = (*base).clone();
        if !pending {
            data.set_brush_face(pos, None);
        }
        if fall.is_some() {
            data.remove_brushable(pos)?;
        }
        data.set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        let _checkpoint = sim.rewards.read().unwrap();
        loaded.replace(Arc::new(data));
        sim.dirty.mark(key, loaded);
        loaded.publish(pos, old, &state);
        if let Some(entity) = fall {
            sim.publish_falls(vec![entity]);
        }
    }
    if pending {
        loaded.schedule(pos, expected, 2, 0, power)?;
    }
    if state != *old {
        power.notify(chunks, ground, pos, sim.registry.block_id(old))?;
        if let Some(flow) = flow {
            flow.notify(chunks, ground, pos)?;
        }
    }
    Ok(())
}
