//! Attack, stun and roar counters advance after travel. Resolve the roar
//! against the staged tick so later movement cannot undo an earlier push.
use super::*;
use crate::mobs::{Strike, Target, roar_area};
use crate::random::RandomSource;

#[derive(Default)]
pub(super) struct Batch {
    roars: Vec<Strike>,
    collisions: Vec<(i32, crate::play::HitMob, crate::registry::CollisionBox)>,
}

impl Batch {
    pub(super) fn tick(&mut self, sim: &Simulation, mob: &mut Mob) {
        if mob.kind != Kind::Ravager {
            return;
        }
        let dimensions = mob.dimensions();
        let Some(r) = &mut mob.ravager else { return };
        if r.immobile() {
            r.speed = 0.;
        } else {
            let goal = if mob.brain.prey.is_some() { 0.35 } else { 0.3 };
            r.speed += (goal - r.speed) * 0.1;
        }
        if r.roar > 0 {
            r.roar -= 1;
            if r.roar == 10 {
                r.events[2] = r.events[2].wrapping_add(1);
                self.roars.push(Strike {
                    dimensions,
                    kind: Kind::Ravager,
                    source: mob.id,
                    uuid: mob.uuid,
                    target: 0,
                    pose: mob.pose,
                    health: mob.health,
                    damage: 6.,
                    burning: false,
                    armed: false,
                    trial_knockback: false,
                    baby_zombie: false,
                });
            }
        }
        r.attack = r.attack.saturating_sub(1);
        if r.stun > 0 {
            r.stun -= 1;
            // The client handles the visible stun particles. Consume the
            // same server RNG draws for its otherwise discarded particles.
            let mut random = mob.brain.rng();
            if random.next_bounded(6) == 0 {
                random.next_double();
                random.next_double();
            }
            mob.brain.random = random.state().seed;
            if r.stun == 0 {
                r.roar = 20;
                sim.play_sound("minecraft:entity.ravager.roar", 5, mob.pose.pos, 1., 1.);
            }
        }
        if std::mem::take(&mut r.collided) && sim.clock.rules().mob_griefing {
            self.collisions.push((
                mob.id,
                crate::play::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                mob.body(mob.pose.pos),
            ));
        }
    }

    pub(super) fn roar(
        &self,
        chunks: &Chunks,
        sim: &Simulation,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        for hit in &self.roars {
            let area = roar_area(hit.pose.pos);
            for cell in grid(hit.pose.chunk()) {
                let Some(victims) = next.get_mut(&cell) else {
                    continue;
                };
                for mob in victims {
                    if mob.kind == Kind::Ravager
                        || mob.health <= 0.
                        || !area.intersects_entity(&mob.body(mob.pose.pos))
                    {
                        continue;
                    }
                    if !matches!(mob.kind, Kind::Evoker | Kind::Vindicator | Kind::Pillager) {
                        let [x, _, z] = mob.pose.pos;
                        let push = sweep::push(mob, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
                        let prior = mob.damage_sequence;
                        if mob.hurt_by_mob(6., push, hit.source) {
                            if mob.kind == Kind::Villager {
                                mob.villager.hurt_by(hit.uuid);
                            }
                            sim.hurt_effects(chunks, mob, prior, silverfish)?;
                            if mob.health <= 0. {
                                deaths.push(mob.clone());
                            }
                        }
                    }
                    if mob.kind != Kind::Shulker {
                        let push = strong(hit.pose.pos, mob.pose.pos);
                        for (v, d) in mob.pose.motion.iter_mut().zip(push) {
                            *v += d;
                        }
                        mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn publish(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        players: &[Target],
    ) -> io::Result<()> {
        for hit in self.roars {
            let area = roar_area(hit.pose.pos);
            for target in players {
                if target.vulnerable
                    && area.intersects_entity(&target.body)
                    && live.owns(ChunkPos::new(
                        (target.pos[0].floor() as i32) >> 4,
                        (target.pos[2].floor() as i32) >> 4,
                    ))
                {
                    sim.players.mob_contact(
                        roster::MobContact::RavagerRoar,
                        Strike {
                            target: target.id,
                            ..hit
                        },
                    );
                }
            }
        }
        for (id, source, body) in self.collisions {
            let pos = source.pose.chunk();
            if !live.owns(pos) || !sim.clock.rules().mob_griefing {
                continue;
            }
            let uuid = source.uuid;
            if !farming::ravager_leaves(sim, chunks, ground, flow, id, source, body)? {
                let mut state = sim.state.lock().unwrap();
                if let Some(group) = state.by_chunk.get_mut(&pos)
                    && let Some(i) = group.iter().position(|m| {
                        m.id == id && m.uuid == uuid && m.health > 0. && m.pose.grounded
                    })
                {
                    let mob = &mut Arc::make_mut(group)[i];
                    let power = mob.jump_power(1.);
                    mob.pose.motion[1] = mob.pose.motion[1].max(f64::from(power));
                    mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                }
            }
        }
        Ok(())
    }
}

fn strong(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    let dd = (dx * dx + dz * dz).max(0.001);
    [dx / dd * 4., 0.2, dz / dd * 4.]
}

pub(super) fn bite_impulse(victim: &mut Mob, yaw: f32, strength: f64) {
    let power = strength * victim.knockback_scale();
    if power == 0. {
        return;
    }
    let (s, c) = crate::physics::sin_cos_degrees(yaw);
    let [x, y, z] = victim.pose.motion;
    let scale = power / f64::from(s).hypot(f64::from(c));
    victim.pose.motion = [
        x * 0.5 - f64::from(s) * scale,
        if victim.pose.grounded {
            (y * 0.5 + power).min(0.4)
        } else {
            y
        },
        z * 0.5 + f64::from(c) * scale,
    ];
    victim.brain.impulse_revision = victim.brain.impulse_revision.wrapping_add(1);
}

impl World {
    /// The connection resolves the actual block (including plugin vetoes).
    /// Recheck the same live attacker on its owner before consuming its RNG.
    pub(in crate::play) fn block_ravager(
        &self,
        view: &View,
        hit: &Strike,
        defender: [f64; 3],
    ) -> io::Result<Option<[f64; 3]>> {
        let simulation = self.mobs.clone();
        let center = view.center;
        let live = self.live.clone();
        let (id, uuid) = (hit.source, hit.uuid);
        self.call(center, move |chunks| {
            let sim = simulation.get()?;
            let mut state = sim.state.lock().unwrap();
            for key in grid(center) {
                if !live.owns(key)
                    || !chunks
                        .get(&key)
                        .is_some_and(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
                {
                    continue;
                }
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let Some(i) = group.iter().position(|mob| {
                    mob.id == id && mob.uuid == uuid && mob.health > 0. && mob.kind == Kind::Ravager
                }) else {
                    continue;
                };
                let mob = &mut Arc::make_mut(group)[i];
                let r = mob.ravager.as_mut()?;
                if r.roar != 0 {
                    return None;
                }
                let pos = mob.pose.pos;
                let mut random = mob.brain.rng();
                let stun = random.next_double() < 0.5;
                mob.brain.random = random.state().seed;
                if !stun {
                    return Some(strong(pos, defender));
                }
                r.stun = 40;
                r.events[1] = r.events[1].wrapping_add(1);
                let mut push = [0.; 3];
                let dx = defender[0] - pos[0];
                let dz = defender[2] - pos[2];
                let distance = dx.abs().max(dz.abs());
                if distance >= f64::from(0.01f32) {
                    let root = distance.sqrt();
                    for (axis, d) in [(0, dx), (2, dz)] {
                        push[axis] = d / root * (1. / root).min(1.) * f64::from(0.05f32);
                        mob.pose.motion[axis] -= push[axis];
                    }
                    mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                }
                drop(state);
                sim.play_sound("minecraft:entity.ravager.stunned", 5, pos, 1., 1.);
                return Some(push);
            }
            None
        })
    }
}

/// Reconcile against the live groups, never a copy of the rider kept by
/// the vehicle. Dead or absent partners release their seat this tick.
pub(super) fn position_riders(next: &mut HashMap<ChunkPos, Vec<Mob>>) {
    let mut riders = std::collections::BTreeMap::new();
    for group in next.values_mut() {
        for mut rider in group.extract_if(.., |m| m.brain.mob_mount.is_some()) {
            let expected = rider.brain.mob_mount.take();
            let previous = rider.brain.previous_rider_id.take().unwrap_or(rider.id);
            riders.insert(previous, (expected, rider));
        }
    }
    for group in next.values_mut() {
        for mount in group {
            if mount.kind == Kind::CamelHusk {
                // Promote a surviving rear archer if the driver has died,
                // converted, dismounted, or left this owner.
                let seats = [mount.mob_passenger(), mount.camel.rear_mob.take()];
                mount.set_mob_passenger(None);
                for old in seats.into_iter().flatten() {
                    let Some((_, rider)) = riders.get_mut(&old).filter(|(expected, p)| {
                        mount.health > 0. && p.health > 0. && *expected == Some(mount.id)
                    }) else {
                        continue;
                    };
                    if mount.mob_passenger().is_none() {
                        mount.set_mob_passenger(Some(rider.id));
                    } else {
                        mount.camel.rear_mob = Some(rider.id);
                    }
                    rider.brain.mob_mount = Some(mount.id);
                    rider.ride_jockey(mount);
                }
                continue;
            }
            let Some(id) = mount.mob_passenger() else {
                if mount.health <= 0. {
                    mount.set_mob_passenger(None);
                }
                continue;
            };
            let Some((_, rider)) = riders.get_mut(&id).filter(|(expected, p)| {
                mount.health > 0. && p.health > 0. && *expected == Some(mount.id)
            }) else {
                mount.set_mob_passenger(None);
                continue;
            };
            rider.brain.mob_mount = Some(mount.id);
            mount.set_mob_passenger(Some(rider.id));
            rider.ride_jockey(mount);
        }
    }
    for (_, mut rider) in riders.into_values() {
        if rider.brain.mob_mount.is_none() {
            rider.brain.boarding_cooldown = 60;
        }
        next.entry(rider.pose.chunk()).or_default().push(rider);
    }
}
