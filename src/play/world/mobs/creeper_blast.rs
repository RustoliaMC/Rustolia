//! Complete Creeper.explodeCreeper only after publishing this owner's
//! movement pass. Neither event holds a mob, terrain or checkpoint lock.
use super::*;
use crate::play::world::farming::blast::{self, BlastSource};

// The resident owner view extends two columns of chunks from the source.
// A modified blast can reach twice its power when applying damage.
const MAX_RADIUS: f32 = 16.;

fn ready(mob: &Mob, source: &Mob) -> bool {
    mob.id == source.id
        && mob.uuid == source.uuid
        && mob.kind == Kind::Creeper
        && mob.health > 0.
        && mob.swell >= mob.fuse
}

impl Simulation {
    pub(super) fn detonate_creeper(
        &self,
        source: &Mob,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<bool> {
        let pos = source.pose.chunk();
        let Some(loaded) = chunks
            .get(&pos)
            .filter(|c| c.editable && !c.copied && live.owns(pos))
        else {
            return Ok(false);
        };
        let Some(owner) = self.owner.upgrade() else {
            return Ok(false);
        };
        // A prior blast on this tick may already have killed or moved it.
        let mob = {
            let state = self.state.lock().unwrap();
            let Some(mob) = state
                .by_chunk
                .get(&pos)
                .and_then(|group| group.iter().find(|m| ready(m, source)))
            else {
                return Ok(false);
            };
            mob.clone()
        };
        let power = mob.explosion_radius as f32 * if mob.powered { 2. } else { 1. };
        let proposed = if let Some(prime) = &self.creeper_prime_events {
            let chunk = loaded.chunk.read().unwrap().clone();
            prime(crate::play::CreeperPrimeEvent {
                id: mob.id,
                uuid: mob.uuid,
                pose: mob.pose,
                health: mob.health,
                powered: mob.powered,
                radius: power,
                chunk,
                owner,
            })
        } else {
            Some((power, false))
        };
        let (radius, fire) = {
            let mut state = self.state.lock().unwrap();
            let Some(group) = state.by_chunk.get_mut(&pos) else {
                return Ok(false);
            };
            let Some(index) = group.iter().position(|m| ready(m, &mob)) else {
                return Ok(false);
            };
            let residents = Arc::make_mut(group);
            let Some((radius, fire)) = proposed.filter(|(r, _)| (0.0..=MAX_RADIUS).contains(r))
            else {
                residents[index].swell = 0;
                residents[index].ignited = false;
                return Ok(false);
            };
            // Exclude the initiating entity before snapshotting victims.
            // A detonated Creeper never enters the regular loot/death path.
            residents.remove(index);
            if residents.is_empty() {
                state.by_chunk.remove(&pos);
            }
            (radius, fire)
        };
        let source = BlastSource::Creeper {
            entity: mob.id,
            uuid: mob.uuid,
            pose: mob.pose,
            health: mob.health,
            powered: mob.powered,
            radius,
            fire,
            terrain: self.clock.rules().mob_griefing,
            visual: true,
        };
        blast::explode(self, chunks, ground, flow, mob.pose.pos, source)?;
        Ok(true)
    }
}
