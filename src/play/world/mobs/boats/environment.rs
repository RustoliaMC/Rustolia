//! VehicleEntity.hurtServer during Entity.baseTick and inside-block effects.
//! Keep removed hulls, dismounts and spilled cargo in the same publication.
use super::*;
use crate::drops::contact::{self, Effect};
use crate::play::{BoatDamageEvent, BoatHazard as Cause, VehicleAction, VehicleSnapshot};
use crate::random::RandomSource;

type Pos = [i32; 3];

#[derive(Default)]
pub(super) struct Contacts {
    splashes: Vec<([f64; 3], i32)>,
    lilies: Vec<(Pos, VehicleSnapshot)>,
}

impl Contacts {
    pub(super) fn apply(
        self,
        sim: &Simulation,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        for (pos, driver) in self.splashes {
            sim.vehicle_event(chunks, pos, "minecraft:splash", driver);
        }
        farming::lily::struck(sim, chunks, ground, flow, self.lilies)
    }
}

pub(super) struct Exposure<'a> {
    sim: &'a Simulation,
    chunks: &'a Chunks,
    terrain: &'a Terrain,
    ground: &'a ground::Ground,
    drops: Vec<crate::drops::GroundItem>,
    cauldrons: cauldrons::Batch,
    feedback: Vec<damage::Feedback>,
    contacts: Contacts,
}

impl<'a> Exposure<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        chunks: &'a Chunks,
        terrain: &'a Terrain,
        ground: &'a ground::Ground,
    ) -> Self {
        Self {
            sim,
            chunks,
            terrain,
            ground,
            drops: Vec::new(),
            cauldrons: Default::default(),
            feedback: Vec::new(),
            contacts: Contacts::default(),
        }
    }

    pub(super) fn publish(self) -> (cauldrons::Batch, Vec<damage::Feedback>, Contacts) {
        if !self.drops.is_empty() {
            self.ground.publish(self.drops);
        }
        (self.cauldrons, self.feedback, self.contacts)
    }

    fn event(
        &self,
        boat: &Boat,
        cause: Cause,
        pos: Pos,
        damage: f32,
        destroy: bool,
    ) -> Option<f32> {
        let Some(listener) = &self.sim.boat_damage_events else {
            return Some(damage);
        };
        let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        let snapshot = |key| {
            self.cauldrons
                .current(key)
                .or_else(|| self.terrain.get(&key))
                .cloned()
        };
        listener(BoatDamageEvent {
            blast: None,
            hazard: Some((cause, pos, snapshot(key)?, boat.fire_ticks)),
            entity: boat.id,
            uuid: boat.uuid,
            kind: boat.kind,
            pose: boat.pose,
            passengers: boat.passengers(),
            occupant: boat.occupant_snapshot(),
            attacker: -1,
            damage,
            pre: false,
            destroy,
            owner: self.sim.owner.upgrade()?,
            chunk: snapshot(boat.pose.chunk())?,
        })
        .filter(|n| n.is_finite())
    }

    fn hurt(&mut self, boat: &mut Boat, cause: Cause, pos: Pos, amount: f32) -> io::Result<bool> {
        let Some(damage) = self.event(boat, cause, pos, amount, false) else {
            return Ok(false);
        };
        boat.hurt_time = 10;
        boat.hurt_dir = -boat.hurt_dir;
        boat.damage = (boat.damage + damage * 10.).min(f32::MAX);
        let ignites = boat.charge.is_some() && cause != Cause::Cactus;
        let mut broken = false;
        if boat.damage > 40. || ignites {
            if self.event(boat, cause, pos, boat.damage, true).is_none() {
                boat.damage = 40.;
            } else if ignites || boat.charge.is_some() && boat.speed_squared() >= f64::from(0.01f32)
            {
                let chunk = &self.terrain[&boat.pose.chunk()];
                if boat.ignite_on_destroy(self.sim, chunk, None)? {
                    self.sim.play_tnt(self.chunks, boat.pose.pos);
                }
            } else if self.sim.prepare_cargo_drop(self.chunks, boat)? {
                self.drops.extend(boat.destruction_drops(
                    self.ground,
                    self.chunks,
                    self.sim.clock.rules().entity_drops,
                )?);
                broken = true;
            }
        }
        if cause == Cause::Lava {
            let pitch = 2. + self.sim.sound_seed.lock().unwrap().next_float() * 0.4;
            self.sim.play_sound(
                "minecraft:entity.generic.burn",
                6,
                boat.pose.pos,
                0.4,
                pitch,
            );
        }
        self.feedback.push(damage::Feedback::hit(boat, -1, broken));
        Ok(broken)
    }

    pub(super) fn removed(
        &mut self,
        boat: &mut Boat,
        start: [f64; 3],
        riders: &mut passengers::Riders,
    ) -> io::Result<bool> {
        let key = boat.pose.chunk();
        if !self.terrain.contains_key(&key)
            || self
                .chunks
                .get(&key)
                .is_none_or(|l| l.writing.strong_count() != 0)
            || !loaded(self.terrain, boat.body())
        {
            return Ok(false);
        }
        let cart = boat.is_cart();
        // OldMinecartBehavior checks the final position on both move and
        // the post-rail pass. AbstractMinecart.tick has its own lava check
        // and does not delegate its countdown to Entity.baseTick.
        let delta = if cart {
            [0.; 3]
        } else {
            std::array::from_fn(|i| boat.pose.pos[i] - start[i])
        };
        let mut blocks = blocks(&self.sim.registry, self.terrain);
        if !cart {
            boat.boat_bubbles(
                self.sim,
                self.terrain,
                &mut blocks,
                &mut self.contacts.splashes,
            )?;
        }
        let mut touched = Vec::new();
        let exposure = contact::scan_with_lilies(
            &mut blocks,
            boat.body().translated(delta.map(|n| -n)),
            delta,
            delta[0].abs() < delta[2].abs(),
            None,
            |pos| {
                if !cart && !touched.contains(&pos) {
                    touched.push(pos);
                }
            },
        )?;
        for pos @ [x, _, z] in touched {
            let at = ChunkPos::new(x >> 4, z >> 4);
            if self.terrain.contains_key(&at)
                && self
                    .chunks
                    .get(&at)
                    .is_some_and(|c| c.writing.strong_count() == 0)
                && !self.contacts.lilies.iter().any(|(p, _)| *p == pos)
                && self
                    .sim
                    .cart_event(self.terrain, boat, || VehicleAction::LilyPad(pos))
            {
                self.contacts.lilies.push((pos, boat.snapshot()));
            }
        }
        let here = boat.pose.pos.map(|v| v.floor() as i32);
        if !cart && boat.fire_ticks > 0 {
            if boat.fire_ticks % 20 == 0
                && (boat.ticks == 1 || !exposure.in_lava)
                && self.hurt(boat, Cause::OnFire, here, 1.)?
            {
                riders.release(self.sim, self.terrain, boat, true)?;
                return Ok(true);
            }
            boat.fire_ticks -= 1;
        }
        if boat.fire_ticks <= 0 && exposure.cells.iter().all(|c| c.effect == Effect::Wet) {
            return Ok(false);
        }
        for _ in 0..if cart { 2 } else { 1 } {
            if self.apply(boat, here, &exposure.cells)? {
                riders.release(self.sim, self.terrain, boat, true)?;
                return Ok(true);
            }
        }
        if cart && boat.ticks > 1 && exposure.in_lava {
            let pos = exposure
                .cells
                .iter()
                .find(|c| c.effect == Effect::Lava)
                .map_or(here, |c| c.pos);
            boat.fire_ticks = boat.fire_ticks.max(300);
            if self.hurt(boat, Cause::Lava, pos, 4.)? {
                riders.release(self.sim, self.terrain, boat, true)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn apply(
        &mut self,
        boat: &mut Boat,
        here: Pos,
        contacts: &[contact::Contact],
    ) -> io::Result<bool> {
        let burning = boat.fire_ticks > 0;
        let mut active = Vec::new();
        for cell in contacts {
            match cell.effect {
                Effect::Wet | Effect::Lava => {}
                _ => {
                    if self
                        .event(boat, Cause::Inside, cell.pos, 0., false)
                        .is_none()
                    {
                        continue;
                    }
                    if cell.effect == Effect::Cactus {
                        if self.hurt(boat, Cause::Cactus, cell.pos, 1.)? {
                            return Ok(true);
                        }
                        continue;
                    }
                }
            }
            active.push(*cell);
        }
        for step in active.chunk_by(|a, b| a.step == b.step) {
            let mut first = true;
            for cell in step {
                let Effect::Fire(power) = cell.effect else {
                    continue;
                };
                if first {
                    first = false;
                    if boat.fire_ticks < 0 {
                        boat.fire_ticks += 1;
                    }
                    if boat.fire_ticks >= 0 {
                        if let Some(seconds) = self.event(boat, Cause::Combust, cell.pos, 8., false)
                        {
                            boat.fire_ticks = boat.fire_ticks.max((seconds * 20.).floor() as i16);
                        } else {
                            boat.fire_ticks -= 1;
                        }
                    }
                }
                if self.hurt(boat, Cause::Fire, cell.pos, f32::from(power))? {
                    return Ok(true);
                }
            }
            for cell in step {
                if matches!(cell.effect, Effect::Lava | Effect::LavaCauldron) {
                    boat.fire_ticks = boat.fire_ticks.max(300);
                    if self.hurt(boat, Cause::Lava, cell.pos, 4.)? {
                        return Ok(true);
                    }
                }
            }
            for cell in step {
                if boat.fire_ticks > 0
                    && let Effect::LayeredCauldron { sweep, .. } = cell.effect
                    && self
                        .cauldrons
                        .lower(self.sim, self.chunks, cell.pos, sweep, || {
                            crate::play::CauldronSource::Vehicle(
                                Box::new(boat.snapshot()),
                                boat.fire_ticks,
                            )
                        })?
                {
                    boat.fire_ticks = 0;
                }
            }
            if step.iter().any(|c| c.effect == Effect::Wet) {
                boat.fire_ticks = 0;
            }
        }
        if boat.fire_ticks > 0 && self.sim.raining_at(self.terrain, here) {
            boat.fire_ticks = 0;
        }
        if burning && boat.fire_ticks <= 0 {
            let pitch = {
                let mut rng = self.sim.sound_seed.lock().unwrap();
                1.6 + (rng.next_float() - rng.next_float()) * 0.4
            };
            self.sim.play_sound(
                "minecraft:entity.generic.extinguish_fire",
                6,
                boat.pose.pos,
                0.7,
                pitch,
            );
        }
        boat.fire_ticks = boat.fire_ticks.max(0);
        Ok(false)
    }
}
