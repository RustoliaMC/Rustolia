//! SonicBoom.tick targets eyes from the Warden's chest without a block raycast.
use super::*;
use crate::mobs::{Strike, Target};
use crate::protocol::{Packet, put_varint};

fn in_range([x, y, z]: [f64; 3], [tx, ty, tz]: [f64; 3]) -> bool {
    (tx - x).powi(2) + (tz - z).powi(2) < 225. && (ty - y).abs() < 20.
}

impl Simulation {
    pub(super) fn sonic_boom(&self, mob: &Mob, target: Target, pending: &mut Vec<Strike>) {
        let Some(live) = self.owner.upgrade() else {
            return;
        };
        if !target.vulnerable || !in_range(mob.pose.pos, target.pos) || !live.owns(mob.pose.chunk())
        {
            return;
        }
        let hit = Strike {
            dimensions: mob.dimensions(),
            kind: Kind::Warden,
            source: mob.id,
            uuid: mob.uuid,
            target: target.id,
            pose: mob.pose,
            health: mob.health,
            damage: 10.,
            burning: false,
            armed: false,
            trial_knockback: false,
            baby_zombie: false,
        };
        if (FIRST_ID..END_ID).contains(&target.id) {
            pending.push(hit);
        } else if self.players.shot_player(target.id, &live).is_some() {
            let eye = [target.pos[0], target.eye, target.pos[2]];
            let push = self.sonic_beam(mob.pose.pos, eye);
            self.players
                .mob_contact(roster::MobContact::SonicBoom(push), hit);
        }
    }

    // Send the extra six steps past the target as in SonicBoom.tick. The
    // release sound plays even on an immune hit, but the push requires damage.
    fn sonic_beam(&self, at: [f64; 3], eye: [f64; 3]) -> [f64; 3] {
        let source = [at[0], at[1] + f64::from(1.6f32), at[2]];
        let delta: [f64; 3] = std::array::from_fn(|i| eye[i] - source[i]);
        let length = delta.iter().map(|d| d * d).sum::<f64>().sqrt();
        let direction = if length < 1.0e-4 {
            [0.; 3]
        } else {
            delta.map(|d| d / length)
        };
        if let Some(kind) = self
            .registry
            .id("minecraft:particle_type", "minecraft:sonic_boom")
        {
            for i in 1..(length.floor() as i32 + 7) {
                let pos: [f64; 3] =
                    std::array::from_fn(|a| source[a] + direction[a] * f64::from(i));
                let mut payload = Vec::with_capacity(56);
                put_varint(&mut payload, kind as usize);
                payload.extend([0, 0]);
                for coord in pos {
                    payload.extend(coord.to_be_bytes());
                }
                payload.extend([0; 24]); // zero scatter and velocity
                put_varint(&mut payload, 1);
                payload.push(0);
                self.players.broadcast(
                    pos,
                    32.,
                    Packet {
                        id: PlayerEntities::LEVEL_PARTICLES,
                        payload,
                    },
                );
            }
        }
        self.play_sound("minecraft:entity.warden.sonic_boom", 5, at, 3., 1.);
        [direction[0] * 2.5, direction[1] * 0.5, direction[2] * 2.5]
    }

    // Resolve resident hits against this owner's staged copies; editing
    // published state during steering would lose the hit on the next swap.
    pub(super) fn sonic_impacts(
        &self,
        chunks: &Chunks,
        pending: Vec<Strike>,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        for hit in pending {
            let Some(victim) = next
                .values_mut()
                .flatten()
                .find(|mob| mob.id == hit.target && mob.health > 0. && mob.kind != Kind::Warden)
            else {
                continue;
            };
            if !in_range(hit.pose.pos, victim.pose.pos) {
                continue;
            }
            let push = self.sonic_beam(hit.pose.pos, victim.eyes());
            let [x, _, z] = victim.pose.pos;
            let prior = victim.damage_sequence;
            if !victim.hurt_sonic_boom(&self.registry, hit.source, |m| {
                sweep::push(m, [x - hit.pose.pos[0], z - hit.pose.pos[2]])
            }) {
                continue;
            }
            if victim.kind == Kind::Villager {
                victim.villager.hurt_by(hit.uuid);
            }
            let scale = victim.knockback_scale();
            if scale > 0. {
                for (v, d) in victim.pose.motion.iter_mut().zip(push) {
                    *v += d * scale;
                }
                victim.brain.impulse_revision = victim.brain.impulse_revision.wrapping_add(1);
            }
            self.hurt_effects(chunks, victim, prior, silverfish)?;
            if victim.health <= 0. {
                deaths.push(victim.clone());
            }
        }
        Ok(())
    }
}
