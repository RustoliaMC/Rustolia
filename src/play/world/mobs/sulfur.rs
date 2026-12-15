//! Gas reaches living eyes above source water. The upward plume also
//! moves vehicles, falling blocks and primed TNT. Passengers travel
//! with their vehicle.
use super::super::circuit::sulfur::Exposure;
use super::*;
use crate::play::{HitMob, PlateEntity};

impl Simulation {
    pub(in crate::play::world) fn sulfur(
        &self,
        live: &TickWorld,
        chunks: &Chunks,
        vent: &Exposure<'_>,
    ) -> io::Result<()> {
        for cell in vent.cells(live, chunks, 2.) {
            let snapshot = self.state.lock().unwrap().by_chunk.get(&cell).cloned();
            let Some(group) = snapshot else { continue };
            let mut changes = Vec::new();
            for (index, mob) in group.iter().enumerate() {
                if mob.health <= 0. || !mob.body(mob.pose.pos).intersects_entity(&vent.bounds) {
                    continue;
                }
                let boost = if let Some(max) = vent.limit {
                    let boost = mob.brain.cart.is_none()
                        && mob.brain.mob_mount.is_none()
                        && mob.pose.motion[1] < max;
                    if boost {
                        vent.launch(|| {
                            PlateEntity::Mob(
                                mob.id,
                                HitMob {
                                    uuid: mob.uuid,
                                    kind: mob.kind.id(),
                                    pose: mob.pose,
                                    health: mob.health,
                                },
                            )
                        });
                    } else if mob.fall_distance <= 1. || mob.pose.motion[1] <= -0.5 {
                        continue;
                    }
                    boost
                } else {
                    if !(vent.affected)(mob.eyes()) {
                        continue;
                    }
                    false
                };
                changes.push((index, boost));
            }
            if changes.is_empty() {
                continue;
            }
            let mut state = self.state.lock().unwrap();
            let Some(current) = state
                .by_chunk
                .get_mut(&cell)
                .filter(|v| Arc::ptr_eq(v, &group))
            else {
                continue;
            };
            drop(group);
            let members = Arc::make_mut(current);
            for (index, boost) in changes {
                let mob = &mut members[index];
                if vent.limit.is_none() {
                    mob.effects.give(
                        crate::effects::Kind::Nausea,
                        crate::effects::Details {
                            duration: 80,
                            amplifier: 0,
                            ambient: true,
                            visible: true,
                            icon: true,
                        },
                    )?;
                } else {
                    if mob.pose.motion[1] > -0.5 {
                        mob.fall_distance = mob.fall_distance.min(1.);
                    }
                    if boost {
                        mob.pose.motion[1] += f64::from(0.2f32);
                    }
                }
            }
        }
        let Some(max) = vent.limit else { return Ok(()) };
        for cell in vent.cells(live, chunks, 0.7) {
            self.launch_blocks(cell, vent, max);
            let stands = self
                .stands
                .lock()
                .unwrap()
                .get(&cell)
                .into_iter()
                .flatten()
                .filter(|s| {
                    !s.appearance.marker()
                        && s.pose.motion[1] < max
                        && s.body().intersects_entity(&vent.bounds)
                })
                .cloned()
                .collect::<Vec<_>>();
            for stand in stands {
                vent.launch(|| stand.contact_actor());
                if let Some(active) = self
                    .stands
                    .lock()
                    .unwrap()
                    .get_mut(&cell)
                    .and_then(|group| {
                        group
                            .iter_mut()
                            .find(|s| s.id == stand.id && s.uuid == stand.uuid)
                    })
                {
                    active.pose.motion[1] += f64::from(0.2f32);
                }
            }
            let hits = {
                let boats = self.boats.lock().unwrap();
                let Some(group) = boats.get(&cell) else {
                    continue;
                };
                group
                    .iter()
                    .filter(|b| b.pose.motion[1] < max && b.body().intersects_entity(&vent.bounds))
                    .map(|b| b.snapshot())
                    .collect::<Vec<_>>()
            };
            for hit in hits {
                let id = hit.id;
                vent.launch(|| PlateEntity::Vehicle(hit));
                if let Some(boat) = self
                    .boats
                    .lock()
                    .unwrap()
                    .get_mut(&cell)
                    .and_then(|group| group.iter_mut().find(|b| b.id == id))
                {
                    boat.pose.motion[1] += f64::from(0.2f32);
                }
            }
        }
        Ok(())
    }

    fn launch_blocks(&self, cell: ChunkPos, vent: &Exposure<'_>, max: f64) {
        let force = f64::from(0.2_f32);
        // A launch is observable before velocity changes. Do not keep
        // entity table locks over a plugin callback.
        let hits = self
            .tnt
            .lock()
            .unwrap()
            .get(&cell)
            .into_iter()
            .flatten()
            .filter(|t| t.pose.motion[1] < max && t.body().intersects_entity(&vent.bounds))
            .copied()
            .collect::<Vec<_>>();
        for t in hits {
            vent.launch(|| t.contact_actor());
            if let Some(active) = self
                .tnt
                .lock()
                .unwrap()
                .get_mut(&cell)
                .and_then(|group| group.iter_mut().find(|a| a.id == t.id && a.uuid == t.uuid))
            {
                active.pose.motion[1] += force;
            }
        }
        let Some(group) = self.falls.lock().unwrap().get(&cell).cloned() else {
            return;
        };
        let mut hits = Vec::new();
        for (i, fall) in group.iter().enumerate() {
            if !fall.body().intersects_entity(&vent.bounds) {
                continue;
            }
            let velocity = fall.pose.motion[1];
            let launch = velocity < max;
            if launch && let Some(actor) = fall.contact_actor(&self.registry) {
                vent.launch(|| actor);
            }
            if launch || (velocity > -0.5 && fall.distance > 1.) {
                hits.push((i, launch));
            }
        }
        if hits.is_empty() {
            return;
        }
        let mut falls = self.falls.lock().unwrap();
        let Some(current) = falls.get_mut(&cell).filter(|v| Arc::ptr_eq(v, &group)) else {
            return;
        };
        drop(group);
        let members = Arc::make_mut(current);
        for (i, launch) in hits {
            let fall = &mut members[i];
            if fall.pose.motion[1] > -0.5 {
                fall.distance = fall.distance.min(1.);
            }
            if launch {
                fall.pose.motion[1] += force;
            }
        }
    }
}
