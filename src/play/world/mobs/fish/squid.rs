use super::*;
use crate::protocol::{Packet, put_varint};

impl Schools<'_> {
    pub(super) fn squid(&self, mob: &mut Mob, select: bool) {
        let water = mob.immersion(&self.sim.registry, self.block)[0] > 0.;
        let flee = mob
            .squid
            .as_ref()
            .and_then(|s| s.attacker)
            .filter(|_| water)
            .and_then(|id| {
                self.players
                    .iter()
                    .find(|p| p.id == id && self.local_player(p))
                    .map(|p| p.pos)
                    .or_else(|| {
                        self.nearby(mob.pose.chunk())
                            .find(|m| m.id == id)
                            .map(|m| m.pose.pos)
                    })
            })
            .filter(|&source| distance(mob.pose.pos, source) < 100.)
            .and_then(|source| {
                let away = std::array::from_fn(|i| mob.pose.pos[i] - source[i]);
                let [x, y, z] = cell(std::array::from_fn(|i| mob.pose.pos[i] + away[i]));
                let state = self.sim.registry.block_metadata((self.block)(x, y, z)?)?;
                (state.is_air
                    || matches!(
                        self.sim.registry.fluid_properties(state),
                        Ok(Some(("water", _)))
                    ))
                .then_some((away, state.is_air))
            });
        mob.swim_squid(select, water, flee);
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn squirt(&self, mob: &mut Mob) {
        self.voice(mob, "squirt");
        let Some(squid) = mob.squid.as_deref() else {
            return;
        };
        let name = if mob.kind == Kind::GlowSquid {
            "minecraft:glow_squid_ink"
        } else {
            "minecraft:squid_ink"
        };
        let Some(kind) = self.registry.id("minecraft:particle_type", name) else {
            return;
        };
        let offset = squid.rotate([0., -1., 0.]);
        let mut origin: Point = std::array::from_fn(|i| mob.pose.pos[i] + offset[i]);
        origin[1] += 0.5;
        let mut rng = mob.brain.rng();
        let base = if mob.baby() { 0.1f32 } else { 0.3f32 };
        for _ in 0..30 {
            let direction = squid.rotate([
                f64::from(rng.next_float()) * 0.6 - 0.3,
                -1.,
                f64::from(rng.next_float()) * 0.6 - 0.3,
            ]);
            let scale = f64::from(base + rng.next_float() * 2.);
            let mut payload = Vec::with_capacity(56);
            put_varint(&mut payload, kind as usize);
            payload.extend([0, 0]);
            for v in origin {
                payload.extend(v.to_be_bytes());
            }
            for v in direction {
                payload.extend(((v * scale) as f32).to_be_bytes());
            }
            for _ in 0..3 {
                payload.extend(0.1f32.to_be_bytes());
            }
            payload.extend([0, 0]); // zero count selects a single directional particle
            self.players.broadcast(
                origin,
                32.,
                Packet {
                    id: PlayerEntities::LEVEL_PARTICLES,
                    payload,
                },
            );
        }
        mob.brain.random = rng.state().seed;
    }
}
