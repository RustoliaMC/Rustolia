//! Transfer the resident to the player's shoulder through the same attached
//! owner transaction as bucket pickup. No owner callback runs under state.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::CollisionBox;

fn available(mob: &Mob, owner: [u8; 16], body: CollisionBox) -> bool {
    mob.kind == Kind::Parrot
        && mob.wolf.owner == Some(owner)
        && mob.health > 0.
        && !mob.no_ai
        && mob.brain.shoulder_ticks > 100
        && !mob.wolf.sitting
        && !mob.wolf.seated
        && !mob.has_leash()
        && mob.body(mob.pose.pos).intersects_entity(&body)
}

impl World {
    pub(in crate::play) fn parrots_stay(&self) -> bool {
        self.mobs
            .get()
            .is_some_and(|sim| sim.parrots_are_unaffected_by_player_movement)
    }

    /// Lookup is only a fast negative. Admission and removal happen together on the owner.
    pub(in crate::play) fn nearby_parrot(
        &self,
        owner: [u8; 16],
        body: CollisionBox,
    ) -> Option<ChunkPos> {
        let sim = self.mobs.get()?;
        if (self.copied() && !self.in_place_java()) || self.ground.get().is_none() {
            return None;
        }
        let state = sim.state.lock().unwrap();
        let range = |i: usize| {
            (((body.min[i] - 0.25).floor() as i32) >> 4)
                ..=(((body.max[i] + 0.25).floor() as i32) >> 4)
        };
        for z in range(2) {
            for x in range(0) {
                let key = ChunkPos::new(x, z);
                if state
                    .by_chunk
                    .get(&key)
                    .is_some_and(|group| group.iter().any(|m| available(m, owner, body)))
                {
                    return Some(key);
                }
            }
        }
        None
    }

    pub(in crate::play) fn perch_parrot(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: ChunkPos,
        body: CollisionBox,
    ) -> io::Result<Option<Tag>> {
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let owner = slot.profile_id;
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(None);
            };
            if !live.owns(pos) || chunks.get(&pos).is_none_or(|c| !sim.gameplay_editable(c)) {
                return claim.respond(None);
            }
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&pos) else {
                    return Ok(None);
                };
                let Some(index) = group.iter().position(|m| available(m, owner, body)) else {
                    return Ok(None);
                };
                let record = group[index].save();
                Arc::make_mut(group).remove(index);
                Ok(Some(Tag::Compound(record)))
            })
        })
    }

    pub(in crate::play) fn release_parrot(
        &self,
        view: &View,
        slot: &roster::Slot,
        location: [f64; 3],
        tag: &Compound,
    ) -> io::Result<bool> {
        let Some(sim) = self.mobs.get() else {
            return Ok(false);
        };
        if (self.copied() && !self.in_place_java()) || self.ground.get().is_none() {
            return Ok(false);
        }
        // Leave unsupported or foreign shoulder records intact. A stale save
        // after a crash must never create a second active copy of the UUID.
        let Ok(mut mob) = Mob::load(FIRST_ID, tag) else {
            return Ok(false);
        };
        if mob.kind != Kind::Parrot || mob.health <= 0. {
            return Ok(false);
        }
        mob.id = sim.allocate()?;
        mob.pose.pos = location;
        mob.pose.pos[1] += f64::from(0.7f32);
        mob.wolf.owner = Some(slot.profile_id);
        mob.from_spawner = false;
        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::ShoulderEntity);
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let pos = mob.pose.chunk();
        self.ground_call(view, Some(slot), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(false);
            };
            let Some(loaded) = chunks
                .get(&pos)
                .filter(|c| sim.gameplay_editable(c) && live.owns(pos))
            else {
                return claim.respond(false);
            };
            if !sim.approve_creature(&mob, events::CreatureSpawnReason::ShoulderEntity, || {
                loaded.chunk.read().unwrap().clone()
            }) {
                return claim.respond(false);
            }
            let _checkpoint = sim.rewards.read().unwrap();
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                if state
                    .by_chunk
                    .values()
                    .any(|g| g.iter().any(|m| m.uuid == mob.uuid))
                {
                    return Ok(false);
                }
                state.insert(mob);
                Ok(true)
            })
        })
    }

    pub(in crate::play) fn shoulder_voice(
        &self,
        location: [f64; 3],
        body: CollisionBox,
        center: ChunkPos,
        random: &mut impl crate::random::RandomSource,
    ) -> io::Result<()> {
        let Some(sim) = self.mobs.get() else {
            return Ok(());
        };
        let nearby = sim.mob_snapshot(center);
        if !sim.imitate(location, body, 7, nearby.iter().flat_map(|g| g.iter()))? {
            sim.parrot_ambient(location, 7, random);
        }
        Ok(())
    }
}
