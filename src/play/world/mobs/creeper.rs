//! Creeper.tick, thunderHit and the two vanilla creeper igniters.
use super::*;
use crate::play::events::{CreeperAction, CreeperEvent};
use crate::protocol::{Packet, sound};
use crate::random::RandomSource;

pub(super) struct Cats(nearby::Cells<([f64; 3], (i32, i32, usize))>);

impl Cats {
    pub(super) fn collect(groups: &[(ChunkPos, Arc<Vec<Mob>>)]) -> Self {
        let mut cats = nearby::Cells::default();
        for (key, group) in groups {
            for (index, cat) in group.iter().enumerate() {
                if matches!(cat.kind, Kind::Cat | Kind::Ocelot) && cat.health > 0. {
                    cats.insert(cat.pose.pos, (cat.pose.pos, (key.x, key.z, index)));
                }
            }
        }
        Self(cats)
    }

    pub(super) fn nearby(&self, mob: &Mob) -> Option<[f64; 3]> {
        let [x, y, z] = mob.pose.pos;
        self.0
            .around(mob.pose.pos, 6.)
            .filter_map(|&(pos @ [cx, cy, cz], order)| {
                let d = (x - cx).powi(2) + (y - cy).powi(2) + (z - cz).powi(2);
                (d < 36.).then_some((d, order, pos))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, _, pos)| pos)
    }
}

impl Simulation {
    pub(super) fn creeper_fuse(&self, mob: &mut Mob) -> bool {
        if mob.ignited {
            mob.swell_dir = 1;
        }
        if mob.swell_dir > 0 && mob.swell == 0 {
            self.play_sound("minecraft:entity.creeper.primed", 5, mob.pose.pos, 1., 0.5);
            self.mob_event(mob, "minecraft:prime_fuse");
        }
        mob.swell = (mob.swell + mob.swell_dir).clamp(0, mob.fuse);
        mob.swell == mob.fuse
    }

    fn creeper_event(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        player: i32,
        bolt: Option<(i32, [u8; 16], EntityPose)>,
    ) -> io::Result<bool> {
        let Some(listener) = &self.creeper_events else {
            return Ok(true);
        };
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| invalid("creeper owner closed"))?;
        let center = mob.pose.chunk();
        if !owner.owns(center) {
            return Ok(false);
        }
        let Some(loaded) = chunks.get(&center) else {
            return Ok(false);
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let action = if bolt.is_some() {
            CreeperAction::Power
        } else {
            CreeperAction::Ignite
        };
        Ok(listener(CreeperEvent {
            id: mob.id,
            uuid: mob.uuid,
            pose: mob.pose,
            health: mob.health,
            powered: mob.powered,
            ignited: mob.ignited,
            player,
            action,
            bolt,
            chunk,
            owner,
        })
        .unwrap_or(false))
    }

    /// Called after Entity.thunderHit has applied the ordinary lightning hit.
    pub(in crate::play::world) fn creeper_power(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
        bolt: (i32, [u8; 16], EntityPose),
    ) -> io::Result<()> {
        if mob.kind == Kind::Creeper && self.creeper_event(chunks, mob, 0, Some(bolt))? {
            mob.powered = true;
        }
        Ok(())
    }

    pub(super) fn ignite_creeper(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
        actor: i32,
        charge: bool,
    ) -> io::Result<()> {
        let cue = if charge {
            "minecraft:item.firecharge.use"
        } else {
            "minecraft:item.flintandsteel.use"
        };
        let mut random = mob.brain.rng();
        let pitch = random.next_float() * 0.4 + 0.8;
        mob.brain.random = random.state().seed;
        if let Some(id) = self.registry.id("minecraft:sound_event", cue) {
            let pos = mob.pose.pos;
            let seed = self.sound_seed.lock().unwrap().next_long();
            self.players.broadcast_except(
                pos,
                16.,
                Packet {
                    id: sound::SOUND,
                    payload: sound::packet(id, 5, pos, 1., pitch, seed),
                },
                Some(actor),
            );
        }
        if !mob.ignited && self.creeper_event(chunks, mob, actor, None)? {
            mob.ignited = true;
        }
        Ok(())
    }
}
