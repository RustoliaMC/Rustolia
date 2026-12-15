//! LivingEntity.checkFallDamage sends block dust before applying fall damage.
use super::super::farming::trample;
use super::{Kind, Mob, Simulation};
use crate::protocol::{Packet, put_varint};

const LEVEL_PARTICLES: u32 = 48;

impl Simulation {
    /// Particles use the prior fall distance. FarmlandBlock.fallOn gets
    /// the final descent too, even for harmless falls without any particles.
    pub(super) fn landing(
        &self,
        mob: &mut Mob,
        from: &Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<[i32; 3]> {
        if mob.kind.horse_family() {
            self.horse_steps(mob, from, block);
        }
        if !mob.pose.grounded || from.brain.climbing {
            return None;
        }
        let drop = f64::from((from.pose.pos[1] - mob.pose.pos[1]).max(0.) as f32);
        let body = mob.body(mob.pose.pos);
        // Travel has already cleared pre-existing fall distance for Slow Falling.
        let prior = mob.fall_distance;
        let can_trample = prior + drop > 0.5
            && !self
                .reload
                .get(self.farming.disable_farmland_trampling, |s| {
                    s.farming.disable_farmland_trampling
                })
            && trample::large_enough(body);
        let dust = !self
            .reload
            .get(self.visuals.particles.disable_fall_particles, |s| {
                s.visuals.particles.disable_fall_particles
            })
            && !(self.reload.get(self.mc30391, |s| s.mc30391) && mob.kind == Kind::Chicken)
            && prior + 1e-6 >= mob.safe_fall_distance() + 1.;
        if !dust && !can_trample {
            return None;
        }
        let [water, lava] = from.immersion(&self.registry, block);
        if water > 0. || mob.immersion(&self.registry, block)[0] > 0. {
            return None;
        }
        // Entity.baseTick halves the distance for a mob starting in lava.
        let distance = if lava > 0. { prior * 0.5 } else { prior };
        let [x, y, z] = mob.pose.pos;
        let [ex, _, ez] = mob.pose.pos.map(|v| v.floor() as i32);
        let legacy_y = (y - f64::from(0.2f32)).floor() as i32;
        let [sx, sy, sz] =
            trample::support(&self.registry, body, mob.pose.pos, from.pose.pos, block)
                .unwrap_or([ex, legacy_y, ez]);
        let tall = block(sx, sy, sz)
            .and_then(|id| self.registry.block_state(id))
            .is_some_and(|state| {
                let name = &state.name;
                name.ends_with("_fence") || name.ends_with("_wall") || name.ends_with("_fence_gate")
            });
        let y_block = if tall { sy } else { legacy_y };
        let state = block(sx, y_block, sz)?;
        let farmland = (can_trample
            && self.registry.block_state(state)?.name == "minecraft:farmland"
            && self.clock.rules().mob_griefing
            && trample::roll(distance + drop))
        .then_some([sx, y_block, sz]);
        let power = (distance + 1e-6 - mob.safe_fall_distance()).floor();
        if !dust
            || power <= 0.
            || self
                .registry
                .block_metadata(state)
                .is_none_or(|meta| meta.is_air)
        {
            return farmland;
        }
        let Some(id) = self
            .registry
            .id("minecraft:particle_type", "minecraft:block")
        else {
            return farmland;
        };
        let mut origin = mob.pose.pos;
        if sx != ex || sz != ez {
            let dx = x - f64::from(sx) - 0.5;
            let dz = z - f64::from(sz) - 0.5;
            let extent = dx.abs().max(dz.abs());
            origin[0] = f64::from(sx) + 0.5 + dx / extent * 0.5;
            origin[2] = f64::from(sz) + 0.5 + dz / extent * 0.5;
        }
        let scale = (f64::from(0.2f32) + power / 15.).min(2.5);
        let mut payload = Vec::with_capacity(64);
        put_varint(&mut payload, id as usize);
        put_varint(&mut payload, state as usize); // BlockParticleOption
        payload.extend([0, 0]); // overrideLimiter, alwaysShow
        for value in origin {
            payload.extend(value.to_be_bytes());
        }
        for value in [0f32, 0., 0., 0.15, 0.15, 0.15] {
            payload.extend(value.to_be_bytes());
        }
        put_varint(&mut payload, (150. * scale) as usize);
        payload.push(0); // RandomizationType.DEFAULT
        self.players.broadcast(
            origin,
            32.,
            Packet {
                id: LEVEL_PARTICLES,
                payload,
            },
        );
        farmland
    }
}
