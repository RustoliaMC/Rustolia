//! AgeableMob.aiStep uses ordinary server particles, independent of pairing.
use super::{Mob, PlayerEntities, Simulation};
use crate::protocol::{Packet, invalid, put_varint};
use crate::random::RandomSource;
use std::io;

impl Simulation {
    /// Called just after age_tick. Before the decrement, happy particles
    /// occur at 40, 36, ... 4 and lock particles at 40, 38, ... 2.
    pub(super) fn growth_particles(&self, mob: &mut Mob) -> io::Result<()> {
        let happy = mob.brain.forced_age_timer % 4 == 3;
        let toggle = mob.brain.age_lock_timer % 2 == 1;
        if !happy && !toggle {
            return Ok(());
        }
        let [width, height] = mob.dimensions();
        let [x, y, z] = mob.pose.pos;
        let mut random = mob.brain.rng();
        if happy {
            let origin = [
                x + width * (2. * random.next_double() - 1.),
                y + height * random.next_double() + 0.5,
                z + width * (2. * random.next_double() - 1.),
            ];
            self.growth_particle("minecraft:happy_villager", origin)?;
        }
        if toggle {
            let (name, offset) = if mob.age_locked {
                ("minecraft:pause_mob_growth", f64::from(0.2f32))
            } else {
                ("minecraft:reset_mob_growth", 0.)
            };
            let origin = [
                x + width * (2. * random.next_double() - 1.),
                y + height * ((2. * random.next_double() - 1.) * 0.2) + height + offset,
                z + width * (2. * random.next_double() - 1.),
            ];
            self.growth_particle(name, origin)?;
        }
        mob.brain.random = random.state().seed;
        Ok(())
    }

    fn growth_particle(&self, name: &str, origin: [f64; 3]) -> io::Result<()> {
        let kind = self
            .registry
            .id("minecraft:particle_type", name)
            .ok_or_else(|| invalid("missing mob growth particle"))?;
        let mut payload = Vec::with_capacity(56);
        put_varint(&mut payload, kind as usize);
        payload.extend([0, 0]); // overrideLimiter, alwaysShow
        for coord in origin {
            payload.extend(coord.to_be_bytes());
        }
        payload.extend([0; 24]); // zero spread and speed on all axes
        payload.extend([1, 0]); // one particle, DEFAULT randomization
        self.players.broadcast(
            origin,
            32.,
            Packet {
                id: PlayerEntities::LEVEL_PARTICLES,
                payload,
            },
        );
        Ok(())
    }
}
