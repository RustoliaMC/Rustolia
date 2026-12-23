//! VehicleEntity.hurtServer. Prepare on the owning region, but wait until
//! the blast has visited the old ground population before dropping cargo.
use super::*;
use crate::play::world::farming::blast::BlastSource;

pub(in crate::play::world::mobs) struct VehicleHit {
    vehicle: Boat,
    activations: u32,
    damage: Option<f32>,
    impulse: [f64; 3],
    removal: Option<Removal>,
    feedback: Option<Feedback>,
}

impl Simulation {
    pub(in crate::play::world::mobs) fn blast_vehicles(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        gust: &Gust<'_>,
        source: BlastSource,
    ) -> io::Result<Vec<VehicleHit>> {
        // VehicleEntity.ignoreExplosion protects the entire vehicle,
        // including passengers' storage, when a mob cannot grief.
        if source.keeps_blocks() {
            return Ok(Vec::new());
        }
        let center = gust.center.map(|p| p.floor() as i32);
        let origin = ChunkPos::new(center[0] >> 4, center[2] >> 4);
        let candidates = {
            let groups = self.boats.lock().unwrap();
            if groups.is_empty() {
                return Ok(Vec::new());
            }
            let columns = if gust.radius > farming::blast::MAX_RADIUS {
                gust.loaded_columns()
            } else {
                grid(origin).collect()
            };
            columns
                .into_iter()
                .filter(|key| {
                    gust.loaded(*key)
                        && live.owns(*key)
                        && chunks.get(key).is_some_and(|c| {
                            self.gameplay_editable(c) && c.writing.strong_count() == 0
                        })
                })
                .filter_map(|key| groups.get(&key))
                .flatten()
                .filter(|b| gust.affects(b.id, b.uuid))
                .filter(|b| !matches!(source, BlastSource::Tnt {source: t, ..} if t.id == b.id))
                .cloned()
                .collect::<Vec<_>>()
        };
        let mut results = Vec::new();
        if candidates.is_empty() {
            return Ok(results);
        }
        let player = match source {
            BlastSource::Tnt { source, .. } => source.player,
            BlastSource::Crystal { attacker, .. } => attacker,
            BlastSource::Fireball { shot, .. } if shot.player() => shot.owner,
            _ => -1,
        };
        let uuid = (player > 0)
            .then(|| self.players.shot_player(player, live))
            .flatten();
        let creative = uuid
            .and_then(|u| self.players.chest_viewer(player, u))
            .is_some_and(|(_, creative)| creative);
        let igniter = match source {
            BlastSource::Crystal { .. } => uuid,
            _ => source.prime_source(gust.center).1,
        };
        for mut vehicle in candidates {
            let [x, y, z] = vehicle.pose.pos;
            let height = if vehicle.is_cart() {
                0.7f32
            } else {
                HEIGHT as f32
            };
            let eye = [x, y + f64::from(height * 0.85), z];
            let Some((amount, impulse)) = gust.impact(vehicle.pose.pos, eye, vehicle.body(), 1.)
            else {
                continue;
            };
            let Some(loaded) = chunks.get(&vehicle.pose.chunk()) else {
                continue;
            };
            let event = |boat: &Boat, damage: f32, destroy: bool| {
                let Some(listener) = &self.boat_damage_events else {
                    return Some(damage);
                };
                let prior = if let BlastSource::Block { prior, .. } = source {
                    Some(prior)
                } else {
                    None
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                listener(crate::play::BoatDamageEvent {
                    hazard: None,
                    blast: Some(crate::play::BoatBlast {
                        source: source.prime_source(gust.center).0,
                        prior,
                        attributed: igniter.is_some() || player > 0,
                    }),
                    entity: boat.id,
                    uuid: boat.uuid,
                    kind: boat.kind,
                    pose: boat.pose,
                    passengers: boat.passengers(),
                    occupant: boat.occupant_snapshot(),
                    attacker: player,
                    damage,
                    pre: false,
                    destroy,
                    owner: self.owner.upgrade()?,
                    chunk,
                })
            };
            let activations = vehicle.activations;
            let mut damage = event(&vehicle, amount, false)
                .map(|value| vehicle.damage + value * 10.)
                .filter(|value| value.is_finite());
            let mut removal = None;
            if let Some(value) = damage
                && (creative || value > 40. || vehicle.charge.is_some())
            {
                if event(&vehicle, value, true).is_none() {
                    damage = Some(40.);
                } else if vehicle.charge.is_some() {
                    // MinecartTNT.shouldSourceDestroy applies even below
                    // the normal accumulated damage threshold.
                    let data = loaded.chunk.read().unwrap().clone();
                    vehicle.ignite_on_destroy(self, &data, igniter)?;
                } else {
                    let hull = !creative && self.clock.rules().entity_drops;
                    removal = vehicle.prepare_removal(self, chunks, live, ground, hull)?;
                    if removal.is_none() {
                        continue;
                    }
                }
            }
            results.push(VehicleHit {
                feedback: damage
                    .map(|_| Feedback::hit(&vehicle, player, !creative && removal.is_some())),
                vehicle,
                activations,
                damage,
                impulse,
                removal,
            });
        }
        Ok(results)
    }
}

impl VehicleHit {
    pub(in crate::play::world::mobs) fn publish(
        self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        impacts: &mut [Impact],
    ) -> Option<Feedback> {
        let Self {
            vehicle,
            activations,
            damage,
            impulse,
            removal,
            feedback,
        } = self;
        let key = vehicle.pose.chunk();
        let mut groups = sim.boats.lock().unwrap();
        let group = groups.get_mut(&key)?;
        let index = group
            .iter()
            .position(|b| b.activations == activations && vehicle.matches_damage_target(b))?;
        if let Some(removal) = removal {
            group.remove(index);
            if group.is_empty() {
                groups.remove(&key);
            }
            drop(groups);
            // The later resident publication also holds a pre-hit clone.
            // Preserve its damage and impulse while clearing the lost seat.
            for (id, rider) in vehicle.mob_seats() {
                if let Some(impact) = impacts.iter_mut().find(|i| {
                    i.mob.id == *id
                        && i.mob.uuid == rider.uuid
                        && i.mob.brain.cart == Some(vehicle.id)
                }) {
                    impact.mob.brain.cart = None;
                    impact.mob.brain.boarding_cooldown = 60;
                    impact.mob.brain.path.clear();
                    impact.mob.fall_distance = 0.;
                }
            }
            removal.publish(sim, ground);
            return feedback;
        }
        let hull = &mut group[index];
        if let Some(damage) = damage {
            hull.hurt_dir = hull.hurt_dir.wrapping_neg();
            hull.hurt_time = 10;
            hull.damage = damage;
        }
        // VehicleDamageEvent cancellation returns false without setting
        // Entity.lastDamageCancelled. ServerExplosion still applies motion.
        crate::drops::motion::push(&mut hull.pose.motion, impulse);
        if activations != vehicle.activations {
            hull.activations = vehicle.activations;
            hull.charge = vehicle.charge;
            drop(groups);
            sim.play_tnt(chunks, vehicle.pose.pos);
        }
        feedback
    }
}
