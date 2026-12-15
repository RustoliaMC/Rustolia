//! InfestedBlock.spawnAfterBreak and the stone hosts in Blocks.
use super::*;
use crate::play::CreatureSpawnReason;

use crate::mobs::INFESTATION_HOSTS as HOSTS;

mod friends;

pub(super) use friends::Goals;

fn host(block: &BlockState) -> Option<&'static str> {
    HOSTS
        .iter()
        .find_map(|&(host, infested)| (*block.name() == infested).then_some(host))
}

impl Simulation {
    pub(super) fn approve_silverfish(
        &self,
        mob: &Mob,
        reason: CreatureSpawnReason,
        chunk: impl FnOnce() -> Arc<ChunkData>,
    ) -> bool {
        mob.kind != Kind::Silverfish || self.approve_creature(mob, reason, chunk)
    }

    pub(super) fn approve_creature(
        &self,
        mob: &Mob,
        reason: CreatureSpawnReason,
        chunk: impl FnOnce() -> Arc<ChunkData>,
    ) -> bool {
        let Some(handler) = &self.creature_spawn_events else {
            return true;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let center = mob.pose.chunk();
        if !owner.owns(center) {
            return false;
        }
        let chunk = chunk();
        chunk.pos() == center
            && handler(events::CreatureSpawnEvent {
                id: mob.id,
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
                reason,
                chunk,
                owner,
            })
    }

    pub(in crate::play::world) fn stage_infestation(
        &self,
        [x, y, z]: [i32; 3],
        state: &BlockState,
    ) -> io::Result<Option<Mob>> {
        if host(state).is_none()
            || !self.clock.rules().block_drops
            || !self.allowed(Kind::Silverfish)
        {
            return Ok(None);
        }
        let pos = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        let mut mob = self.spawn(Kind::Silverfish, pos, false)?;
        mob.brain.spawn_animation = true;
        Ok(Some(mob))
    }

    /// Never publish a resident for a staged block edit that did not commit.
    pub(in crate::play::world) fn release_silverfish(&self, chunks: &Chunks, mob: Mob) {
        let Some(loaded) = chunks.get(&mob.pose.chunk()) else {
            return;
        };
        if loaded.editable
            && !loaded.copied
            && self.allowed(mob.kind)
            && self.approve_silverfish(&mob, CreatureSpawnReason::SilverfishBlock, || {
                loaded.chunk.read().unwrap().clone()
            })
        {
            self.state.lock().unwrap().insert(mob);
        }
    }
}
