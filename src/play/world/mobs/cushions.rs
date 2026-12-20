//! Cushion is a block-attached entity. Its item, location and tint are
//! durable. A passenger holds the same short-lived lease as other mounts.
use super::*;
use crate::mobs::Seat;
use crate::player_data::{DYE_COLORS, Item};
use crate::protocol::{Packet, put_varint};
use crate::registry::CollisionBox;
use std::collections::BTreeMap;

mod placement;
mod saved;

type Pos = [i32; 3];
pub(super) type Cushions = BTreeMap<i32, Cushion>;

pub(in crate::play) struct CushionPlacement {
    pub clicked: Pos,
    pub face: u8,
    pub hit: [f64; 3],
    pub eye: [f64; 3],
    pub yaw: f32,
    pub hand: u8,
    pub stack: Item,
}

#[derive(Clone)]
pub(in crate::play) struct Cushion {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub stack: Item,
    rider: Weak<Seat>,
    checks: Option<u32>,
}

impl Cushion {
    pub(in crate::play) const KIND: &'static str = "minecraft:cushion";

    pub(in crate::play) fn color(id: &str) -> Option<u8> {
        let dye = id.strip_prefix("minecraft:")?.strip_suffix("_cushion")?;
        DYE_COLORS
            .iter()
            .position(|&color| color == dye)
            .map(|n| n as u8)
    }

    pub(in crate::play) fn passenger(&self) -> Option<i32> {
        self.rider.upgrade().map(|s| s.player)
    }

    pub(in crate::play) fn carries(&self, seat: &Arc<Seat>) -> bool {
        self.rider.as_ptr() == Arc::as_ptr(seat)
    }

    pub(in crate::play) fn body(&self) -> CollisionBox {
        let [x, y, z] = self.pose.pos;
        CollisionBox {
            min: [x - 0.5, y, z - 0.5],
            max: [x + 0.5, y + 0.25, z + 0.5],
        }
    }

    fn at(&self) -> Pos {
        self.pose.pos.map(|v| v.floor() as i32)
    }

    fn event(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        action: u8,
        player: i32,
        cancellable: bool,
        placement: Option<&CushionPlacement>,
    ) -> bool {
        let Some(hook) = &sim.cushion_events else {
            return true;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        let Some(loaded) = chunks.get(&self.pose.chunk()) else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let accepted = hook(crate::play::CushionEvent {
            entity: self.id,
            uuid: self.uuid,
            pose: self.pose,
            stack: placement.map_or(&self.stack, |p| &p.stack).clone(),
            passenger: self.passenger(),
            player,
            action,
            cancellable,
            hand: placement.map_or(0, |p| p.hand),
            clicked: placement.map_or_else(|| self.at(), |p| p.clicked),
            face: placement.map_or(1, |p| p.face),
            owner,
            chunk,
        });
        accepted || !cancellable
    }

    fn vibrate(
        &self,
        sim: &Simulation,
        chunks: &mut Chunks,
        event: &'static str,
        player: Option<i32>,
    ) {
        if let Some(power) = sim.circuit.upgrade()
            && let Some(power) = power.get()
        {
            power.game_event(chunks, self.pose.pos, event, player);
        }
    }

    fn breaking(&self, sim: &Simulation) {
        sim.play_sound("minecraft:entity.cushion.break", 6, self.pose.pos, 1., 1.);
        let Some(dye) = Self::color(&self.stack.id) else {
            return;
        };
        let wool = format!("minecraft:{}_wool", DYE_COLORS[dye as usize]);
        let Some(particle) = sim
            .registry
            .id("minecraft:particle_type", "minecraft:block")
        else {
            return;
        };
        let Some(wool) = sim.registry.default_block_state(&wool) else {
            return;
        };
        let mut payload = Vec::with_capacity(60);
        put_varint(&mut payload, particle as usize);
        put_varint(&mut payload, wool as usize);
        payload.extend([0, 0]);
        let mut origin = self.pose.pos;
        origin[1] += 1. / 6.;
        for v in origin {
            payload.extend(v.to_be_bytes())
        }
        for v in [0.25f32, 0.0625, 0.25, 0.05, 0.05, 0.05] {
            payload.extend(v.to_be_bytes())
        }
        payload.extend([10, 0]);
        sim.players.broadcast(
            origin,
            32.,
            Packet {
                id: roster::PlayerEntities::LEVEL_PARTICLES,
                payload,
            },
        );
    }

    fn drops(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        creative: bool,
    ) -> io::Result<Vec<crate::drops::GroundItem>> {
        if !creative && sim.clock.rules().entity_drops {
            ground.prepare(
                chunks,
                ground::Source::Mob(self.pose.pos),
                vec![self.stack.clone()],
            )
        } else {
            Ok(Vec::new())
        }
    }

    fn remove(
        &self,
        sim: &Simulation,
        ground: &ground::Ground,
        drops: Vec<crate::drops::GroundItem>,
    ) -> bool {
        // No user code under either lock. The checkpoint sees the resident
        // or its dropped item, never both.
        {
            let _commit = sim.rewards.read().unwrap();
            if sim.cushions.lock().unwrap().remove(&self.id).is_none() {
                return false;
            }
            if !drops.is_empty() {
                ground.publish(drops);
            }
        }
        true
    }

    pub(super) fn removed(&self, sim: &Simulation, chunks: &mut Chunks, action: u8, player: i32) {
        if let Some(passenger) = self.passenger() {
            self.event(sim, chunks, 2, passenger, false, None);
            self.vibrate(sim, chunks, "minecraft:entity_dismount", Some(passenger));
        }
        if matches!(action, 3 | 6) {
            self.vibrate(
                sim,
                chunks,
                "minecraft:entity_die",
                (player >= 0).then_some(player),
            );
        }
        self.breaking(sim);
    }
}

impl World {
    pub(in crate::play) fn cushions(&self, view: TrackingView<'_>) -> Vec<Cushion> {
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        sim.cushions
            .lock()
            .unwrap()
            .values()
            .filter(|c| view.visible(c.pose.chunk()))
            .cloned()
            .collect()
    }

    pub(in crate::play) fn cushion(&self, center: ChunkPos, id: i32) -> Option<Cushion> {
        self.mobs
            .get()?
            .cushions
            .lock()
            .unwrap()
            .get(&id)
            .filter(|c| visible(center, c.pose.chunk()))
            .cloned()
    }

    pub(in crate::play) fn attack_cushion(
        &self,
        view: &View,
        slot: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        mode: GameMode,
    ) -> io::Result<bool> {
        let Some(cushion) = self.cushion(view.center, entity) else {
            return Ok(false);
        };
        if self.copied() && !self.in_place_java()
            || !mode.may_build()
            || !roster::combat::reachable(eye, &cushion.body(), reach)
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|g| g.applies(cushion.at(), slot.profile_id))
        {
            return Ok(true);
        }
        let residents = self.mobs.clone();
        let player = slot.id;
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = residents.get() else {
                return claim.respond(true);
            };
            // Someone may have mounted or left between the session's
            // hit test and this owner callback. Snapshot the current rider.
            let Some(current) = sim.cushions.lock().unwrap().get(&entity).cloned() else {
                return claim.respond(true);
            };
            if current.uuid != cushion.uuid
                || !sim.cushion_live(chunks, &current)
                || !current.event(sim, chunks, 3, player, true, None)
            {
                return claim.respond(true);
            }
            let drops = current.drops(sim, chunks, ground, mode == GameMode::Creative)?;
            let mut changed = false;
            claim.commit(|| {
                changed = current.remove(sim, ground, drops);
                Ok(true)
            })?;
            if changed {
                current.removed(sim, chunks, 3, player)
            }
            Ok(())
        })
    }

    pub(in crate::play) fn sit_cushion(
        &self,
        center: ChunkPos,
        seat: &Arc<Seat>,
        eye: [f64; 3],
        reach: f64,
    ) -> io::Result<Option<Cushion>> {
        if self.copied() && !self.in_place_java() {
            return Ok(None);
        }
        let residents = self.mobs.clone();
        let seat = seat.clone();
        self.call(center, move |chunks| {
            let sim = residents.get()?;
            let mut c = sim.cushions.lock().unwrap().get(&seat.entity)?.clone();
            if !sim.cushion_live(chunks, &c)
                || c.passenger().is_some()
                || sim.players.chest_viewer(seat.player, seat.uuid).is_none()
                || !roster::combat::reachable(eye, &c.body(), reach)
                || !c.event(sim, chunks, 1, seat.player, true, None)
            {
                return None;
            }
            c.rider = Arc::downgrade(&seat);
            sim.cushions
                .lock()
                .unwrap()
                .insert(c.id, c.pose.chunk(), c.clone());
            c.vibrate(sim, chunks, "minecraft:entity_mount", Some(seat.player));
            sim.play_sound("minecraft:entity.cushion.sit", 6, c.pose.pos, 1., 1.);
            Some(c)
        })
    }

    pub(in crate::play) fn leave_cushion(
        &self,
        center: ChunkPos,
        seat: &Arc<Seat>,
        cancellable: bool,
    ) -> io::Result<bool> {
        let residents = self.mobs.clone();
        let seat = seat.clone();
        self.call(center, move |chunks| {
            let Some(sim) = residents.get() else {
                return true;
            };
            let Some(mut c) = sim.cushions.lock().unwrap().get(&seat.entity).cloned() else {
                return true;
            };
            if !c.carries(&seat) || !sim.cushion_live(chunks, &c) {
                return true;
            }
            if !c.event(sim, chunks, 2, seat.player, cancellable, None) && cancellable {
                return false;
            }
            c.rider = Weak::new();
            sim.cushions
                .lock()
                .unwrap()
                .insert(c.id, c.pose.chunk(), c.clone());
            c.vibrate(sim, chunks, "minecraft:entity_dismount", Some(seat.player));
            sim.play_sound("minecraft:entity.cushion.get_up", 6, c.pose.pos, 1., 1.);
            true
        })
    }
}

impl Simulation {
    fn cushion_live(&self, chunks: &Chunks, cushion: &Cushion) -> bool {
        let key = cushion.pose.chunk();
        chunks.get(&key).is_some_and(|c| self.gameplay_editable(c))
            && self.owner.upgrade().is_some_and(|owner| owner.owns(key))
    }
}
