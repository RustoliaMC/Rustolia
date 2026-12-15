//! EndermanTakeBlockGoal and EndermanLeaveBlockGoal. Choose the cell at
//! goal time, then commit against live terrain after other staged mob edits.
use super::*;
use crate::mobs::carried::holdable;
use crate::play::{EntityChangeSource, HitMob};
use crate::random::RandomSource;
use crate::registry::CollisionBox;

type Pos = [i32; 3];

pub(super) struct Intent {
    id: i32,
    from: Pos,
    pos: Pos,
    placing: bool,
}

pub(super) fn select(mob: &mut Mob, griefing: bool) -> Option<Intent> {
    // Mob.serverAiStep only runs the full selector on alternate ticks.
    if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
        return None;
    }
    if !griefing {
        mob.brain.block_goal = false;
        return None;
    }
    let placing = mob.carried_block.is_some();
    let (delay, radius, height) = if placing {
        (1000, 1., 2.)
    } else {
        (10, 2., 3.)
    };
    let mut random = mob.brain.rng();
    // A still-running goal first tries canContinueToUse (canUse), then
    // competes for activation again if that roll stopped it.
    mob.brain.block_goal = (mob.brain.block_goal && random.next_bounded(delay) == 0)
        || random.next_bounded(delay) == 0;
    let intent = mob.brain.block_goal.then(|| {
        let [x, y, z] = mob.pose.pos;
        let pos = [
            x - radius + random.next_double() * (2. * radius),
            y + random.next_double() * height,
            z - radius + random.next_double() * (2. * radius),
        ]
        .map(|v| v.floor() as i32);
        Intent {
            id: mob.id,
            from: [x.floor() as i32, pos[1], z.floor() as i32],
            pos,
            placing,
        }
    });
    mob.brain.random = random.state().seed;
    intent
}

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl Simulation {
    fn placement_occupied(&self, ground: &ground::Ground, pos: Pos, id: i32) -> bool {
        let key = cell(pos);
        let min = pos.map(f64::from);
        let area = CollisionBox {
            min,
            max: min.map(|x| x + 1.),
        };
        if ground.intersects_crystal(key, area)
            || self.occupied(key, area, Some(id))
            || self
                .dragon
                .upgrade()
                .and_then(|d| d.active_dragon())
                .is_some_and(|d| d.intersects(area))
        {
            return true;
        }
        if self
            .frames
            .lock()
            .unwrap()
            .range((pos, 0)..=(pos, 5))
            .any(|(_, f)| f.is_some())
        {
            return true;
        }
        if self
            .placed_crystals
            .lock()
            .unwrap()
            .entities()
            .any(|c| area.intersects_entity(&c.bounds()))
        {
            return true;
        }
        {
            let boats = self.boats.lock().unwrap();
            if grid(key)
                .filter_map(|k| boats.get(&k))
                .flatten()
                .any(|b| area.intersects_entity(&b.body()))
            {
                return true;
            }
        }
        {
            let bullets = self.bullets.lock().unwrap();
            if grid(key)
                .filter_map(|k| bullets.get(&k))
                .flatten()
                .any(|b| area.intersects_entity(&b.body()))
            {
                return true;
            }
        }
        let eyes = self.eyes.lock().unwrap();
        grid(key)
            .filter_map(|k| eyes.get(&k))
            .flat_map(|group| group.iter())
            .any(|eye| {
                let [x, y, z] = eye.pose.pos;
                area.intersects_entity(&CollisionBox {
                    min: [x - 0.125, y, z - 0.125],
                    max: [x + 0.125, y + 0.25, z + 0.125],
                })
            })
    }

    pub(super) fn enderman_block(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        Intent {
            id,
            from,
            pos,
            placing,
        }: Intent,
    ) -> io::Result<()> {
        let [x, y, z] = pos;
        let key = cell(pos);
        let Some(loaded) = chunks.get(&key) else {
            return Ok(());
        };
        if !live.owns(key)
            || !loaded.editable
            || loaded.copied
            || loaded.writing.strong_count() != 0
        {
            return Ok(());
        }
        let chunk = loaded.chunk.read().unwrap().clone();
        let Some(old) = chunk.block(x, y, z) else {
            return Ok(());
        };
        if !chunk.bed_space(pos) || !self.clock.rules().mob_griefing {
            return Ok(());
        }
        if placing {
            if !self.registry.is_air(old) {
                return Ok(());
            }
        } else {
            let Some(targets) = self.targeting.as_ref() else {
                return Ok(());
            };
            if !holdable(&old.name().to_string_lossy())
                || !targets.outline_reaches(from, pos, |p @ [a, b, c]| {
                    let at = cell(p);
                    if !live.owns(at) {
                        return None;
                    }
                    let loaded = chunks.get(&at).filter(|l| l.editable && !l.copied)?;
                    self.registry
                        .block_id(loaded.chunk.read().unwrap().block(a, b, c)?)
                })
            {
                return Ok(());
            }
        }
        let Some(mob) = self
            .mob_snapshot(cell(from))
            .iter()
            .flat_map(|group| group.iter())
            .find(|m| m.id == id && m.health > 0. && m.carried_block.is_some() == placing)
            .cloned()
        else {
            return Ok(());
        };
        let resident = mob.pose.chunk();
        if !live.owns(resident) || !chunks.contains_key(&resident) {
            return Ok(());
        }
        let new = if let Some(block) = &mob.carried_block {
            let Some(below) = chunk.block(x, y - 1, z) else {
                return Ok(());
            };
            let Some(state) = farming::enderman_placement(self, chunks, ground, pos, block, below)?
            else {
                return Ok(());
            };
            if self.placement_occupied(ground, pos, id) {
                return Ok(());
            }
            state
        } else {
            // No block in the pinned holdable tag contains fluid.
            BlockState::new("minecraft:air")
        };
        let Some(before) = self.registry.block_id(old) else {
            return Ok(());
        };
        if self.registry.block_id(&new).is_none() {
            return Ok(());
        }
        if let Some(handler) = &self.entity_change_block_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(());
            };
            if !handler(EntityChangeBlockEvent {
                default_cancelled: false,
                source: EntityChangeSource::Mob(
                    id,
                    HitMob {
                        uuid: mob.uuid,
                        kind: mob.kind.id(),
                        pose: mob.pose,
                        health: mob.health,
                    },
                ),
                pos,
                old: old.clone(),
                new: new.clone(),
                chunk: chunk.clone(),
                owner,
            }) {
                return Ok(());
            }
        }
        let loaded = chunks.get_mut(&key).unwrap();
        if loaded.writing.strong_count() != 0 {
            return Ok(());
        }
        // Validate and stage before holding either publication lock. A
        // cancelled or stale attempt must leave both sides unchanged.
        let changed = old != &new;
        let mut updated = chunk.clone();
        if changed {
            Arc::make_mut(&mut updated)
                .set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?;
        }
        {
            let _checkpoint = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            let Some(group) = state.by_chunk.get_mut(&resident) else {
                return Ok(());
            };
            let Some(index) = group.iter().position(|m| {
                m.id == id
                    && m.uuid == mob.uuid
                    && m.health > 0.
                    && m.carried_block == mob.carried_block
            }) else {
                return Ok(());
            };
            let mut published = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&chunk, &published) {
                return Ok(());
            }
            let current = &mut Arc::make_mut(group)[index];
            current.carried_block = (!placing).then(|| BlockState::new(old.name().clone()));
            current.brain.block_goal = false;
            *published = updated;
        }
        if changed {
            self.dirty.mark(key, loaded);
            loaded.broadcast(pos, old, &new, false);
            if let Some(circuit) = self.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                power.notify(chunks, ground, pos, Some(before))?;
            }
            if let Some(flow) = flow {
                flow.notify(chunks, ground, pos)?;
            }
        }
        Ok(())
    }
}
