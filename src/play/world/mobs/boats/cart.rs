//! MinecartItem and the default (non-experimental) Minecart behavior.
//! The owner's ordinary vehicle groups also carry the rail vehicles so
//! riding, inventory checkpoints, damage and entity IDs share one lifetime.
use super::*;
use crate::physics::{collide, sin_cos_degrees};
use crate::redstone::rail::{self, Shape};
use std::sync::atomic::Ordering;

type Pos = [i32; 3];

impl World {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::play) fn place_cart(
        &self,
        view: &View,
        actor: &roster::Slot,
        pos @ [x, y, z]: Pos,
        expected: crate::chunk::BlockState,
        item: &Item,
        hand: u32,
        face: usize,
    ) -> io::Result<bool> {
        let (Some(kind), Ok(name)) = (Boat::cart_item(&item.id), Boat::item_name(item)) else {
            return Ok(false);
        };
        let key = ChunkPos::new(x >> 4, z >> 4);
        let mounted = self.in_place_java() && Boat::special_cart(kind);
        if self.copied() && !mounted
            || !visible(view.center, key)
            || !self.dimension().build_range().contains(&y)
            || !item
                .stack_size(1)
                .is_some_and(|max| (1..=max).contains(&item.count))
            || self.ground.get().is_none()
        {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(false);
        };
        let Some(state) = sim
            .registry
            .block_id(&expected)
            .and_then(|id| sim.registry.block_state(id))
            .filter(|state| rail::rail(&state.name))
        else {
            return Ok(false);
        };
        let border = self.border_at(sim.clock.game_time());
        let [cx, cz] = [f64::from(x) + 0.5, f64::from(z) + 0.5];
        if (cx - border.center_x).abs() >= border.size * 0.5
            || (cz - border.center_z).abs() >= border.size * 0.5
        {
            return Ok(false);
        }
        let extra = if slope(rail::shape(state)) { 0.5 } else { 0. };
        let pose = EntityPose {
            pos: [cx, f64::from(y) + 0.0625 + extra, cz],
            ..Default::default()
        };
        let owner = self.live.clone();
        let player = actor.profile_id;
        let rider = actor.id;
        let hook = self.boat_place_events.clone();
        let protection = self.spawn_protection.clone();
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let Some(loaded) = chunks.get(&key) else {
                return claim.respond(false);
            };
            let sim = simulation.get().unwrap();
            if !owner.owns(key)
                || !loaded.editable
                || loaded.copied && !mounted
                || mounted && !ground.writable_entities(key)
                || sim.players.shot_player(rider, &owner) != Some(player)
                || protection.as_ref().is_some_and(|p| p.applies(pos, player))
                || sim.registry.id("minecraft:entity_type", kind).is_none()
            {
                return claim.respond(false);
            }
            let chunk = loaded.chunk.read().unwrap().clone();
            if chunk.block(x, y, z) != Some(&expected) {
                return claim.respond(false);
            }
            if mounted {
                ground.activate_java_entities(sim)?;
            }
            // MinecartItem tests other carts only under the experimental flag.
            let id = sim.allocate()?;
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 15) | 64;
            uuid[8] = (uuid[8] & 63) | 128;
            if let Some(hook) = hook
                && !hook(crate::play::BoatPlaceEvent {
                    entity: id,
                    uuid,
                    kind,
                    pose,
                    player,
                    hand,
                    face: face as u32,
                    pos,
                    chunk: chunk.clone(),
                    owner: owner.clone(),
                })
            {
                return claim.respond(false);
            }
            if sim.players.shot_player(rider, &owner) != Some(player)
                || !Arc::ptr_eq(&chunk, &loaded.chunk.read().unwrap())
            {
                return claim.respond(false);
            }
            claim.commit(|| {
                let mut cart = Boat::new(id, uuid, kind, pose);
                cart.set_placement_name(name);
                sim.boats.lock().unwrap().entry(key).or_default().push(cart);
                Ok(true)
            })?;
            sim.vehicle_event(
                chunks,
                pos.map(|n| f64::from(n) + 0.5),
                "minecraft:entity_place",
                rider,
            );
            Ok(())
        })
    }
}

impl Simulation {
    pub(in crate::play::world) fn rail_cart(&self, pos: Pos) -> bool {
        self.detector_cart(pos, |_| true).is_some()
    }

    pub(in crate::play::world) fn rail_signal(&self, pos: Pos) -> u8 {
        if let Some(cart) = self.detector_cart(pos, |cart| cart.kind == Boat::COMMAND_CART) {
            return cart.command_success();
        }
        self.detector_cart(pos, |cart| cart.chest.is_some())
            .and_then(|mut cart| {
                if self.unpack_cart(&mut cart).ok()? {
                    cart.chest
                } else {
                    None
                }
            })
            .and_then(|slots| crate::redstone::comparator::fullness(&self.registry, &slots))
            .unwrap_or_default()
    }

    fn detector_cart(&self, [x, y, z]: Pos, eligible: impl Fn(&Boat) -> bool) -> Option<Boat> {
        let search = rail::detector_bounds([x, y, z]);
        let groups = self.boats.lock().unwrap();
        let center = ChunkPos::new(x >> 4, z >> 4);
        grid(center)
            .filter(|key| (key.x - center.x).abs() <= 1 && (key.z - center.z).abs() <= 1)
            .filter_map(|key| groups.get(&key))
            .flatten()
            .find(|cart| cart.is_cart() && eligible(cart) && cart.body().intersects_entity(&search))
            .cloned()
    }
}

pub(super) fn slope(shape: Shape) -> bool {
    use Shape::*;
    matches!(
        shape,
        AscendingEast | AscendingWest | AscendingNorth | AscendingSouth
    )
}

struct Track {
    pos: Pos,
    shape: Shape,
    accelerator: Option<bool>,
    activator: Option<bool>,
}

impl Track {
    fn at(
        terrain: &Terrain,
        registry: &RegistrySnapshot,
        position: [f64; 3],
    ) -> io::Result<Option<Self>> {
        let [x, y, z] = position.map(|n| n.floor() as i32);
        let mut blocks = blocks(registry, terrain);
        for pos in [[x, y - 1, z], [x, y, z]] {
            if let Some((state, _)) = blocks.at(pos)?
                && rail::rail(&state.name)
            {
                let powered = crate::redstone::powered(state);
                return Ok(Some(Self {
                    pos,
                    shape: rail::shape(state),
                    accelerator: (state.name == "minecraft:powered_rail").then_some(powered),
                    activator: (state.name == "minecraft:activator_rail").then_some(powered),
                }));
            }
        }
        Ok(None)
    }

    fn exits(&self) -> [Pos; 2] {
        use Shape::*;
        const N: Pos = [0, 0, -1];
        const S: Pos = [0, 0, 1];
        const W: Pos = [-1, 0, 0];
        const E: Pos = [1, 0, 0];
        match self.shape {
            NorthSouth => [N, S],
            EastWest => [W, E],
            AscendingEast => [[-1, -1, 0], E],
            AscendingWest => [W, [1, -1, 0]],
            AscendingNorth => [N, [0, -1, 1]],
            AscendingSouth => [[0, -1, -1], S],
            SouthEast => [S, E],
            SouthWest => [S, W],
            NorthWest => [N, W],
            NorthEast => [N, E],
        }
    }

    // The legacy projection uses the half-block tangent for corners, but
    // applies a whole block of vertical rise between the two slope exits.
    fn project(&self, [x, _, z]: [f64; 3]) -> [f64; 3] {
        let [p, q] = self.exits().map(|e| e.map(f64::from));
        let [bx, by, bz] = self.pos.map(f64::from);
        let x0 = bx + 0.5 + p[0] * 0.5;
        let z0 = bz + 0.5 + p[2] * 0.5;
        let dx = (q[0] - p[0]) * 0.5;
        let dz = (q[2] - p[2]) * 0.5;
        let dy = q[1] - p[1];
        let t = if dx == 0. {
            z - bz
        } else if dz == 0. {
            x - bx
        } else {
            ((x - x0) * dx + (z - z0) * dz) * 2.
        };
        let y0 = by + 0.0625 + p[1] * 0.5;
        let offset = if dy < 0. {
            1.
        } else if dy > 0. {
            0.5
        } else {
            0.
        };
        [x0 + t * dx, y0 + t * dy + offset, z0 + t * dz]
    }

    fn boost(
        &self,
        motion: &mut [f64; 3],
        terrain: &Terrain,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let speed = horizontal(*motion);
        if speed > 0.01 {
            for i in [0, 2] {
                motion[i] += motion[i] / speed * 0.06;
            }
        } else if matches!(self.shape, Shape::EastWest | Shape::NorthSouth) {
            let axis = if self.shape == Shape::EastWest { 0 } else { 2 };
            let mut blocks = blocks(registry, terrain);
            for side in [-1, 1] {
                let mut at = self.pos;
                at[axis] += side;
                if blocks
                    .at(at)?
                    .is_some_and(|(_, meta)| meta.redstone_conductor)
                {
                    motion[axis] = -f64::from(side) * 0.02;
                    break;
                }
            }
        }
        Ok(())
    }
}

fn horizontal([x, _, z]: [f64; 3]) -> f64 {
    (x * x + z * z).sqrt()
}

impl Boat {
    pub(in crate::play) const CART: &'static str = "minecraft:minecart";

    pub(in crate::play) const CHEST_CART: &'static str = "minecraft:chest_minecart";
    pub(in crate::play) const HOPPER_CART: &'static str = "minecraft:hopper_minecart";

    pub(in crate::play) fn cart_item(id: &str) -> Option<&'static str> {
        match id {
            Self::CART => Some(Self::CART),
            Self::FURNACE_CART => Some(Self::FURNACE_CART),
            Self::TNT_CART => Some(Self::TNT_CART),
            Self::CHEST_CART => Some(Self::CHEST_CART),
            Self::HOPPER_CART => Some(Self::HOPPER_CART),
            Self::COMMAND_CART => Some(Self::COMMAND_CART),
            Self::SPAWNER_CART => Some(Self::SPAWNER_CART),
            _ => None,
        }
    }

    fn special_cart(kind: &str) -> bool {
        matches!(kind, Self::COMMAND_CART | Self::SPAWNER_CART)
    }

    pub(super) fn is_special_cart(&self) -> bool {
        Self::special_cart(self.kind)
    }

    pub(in crate::play) fn is_cart(&self) -> bool {
        Self::cart_item(self.kind).is_some()
    }

    fn rider_push(&mut self) -> bool {
        if horizontal(self.pose.motion) >= 0.1 {
            return false;
        }
        let Some(seat) = self.sole_rider() else {
            return false;
        };
        let bits = seat.input.load(Ordering::Relaxed);
        let [forward, backward, left, right] = [1, 2, 4, 8].map(|mask| i32::from(bits & mask != 0));
        let side = f64::from(left - right);
        let ahead = f64::from(forward - backward);
        let len = (side * side + ahead * ahead).sqrt();
        if len == 0. {
            return false;
        }
        let Some([yaw, _]) = *seat.steering.lock().unwrap() else {
            return false;
        };
        let (sin, cos) = sin_cos_degrees(yaw);
        self.pose.motion[0] += (side * f64::from(cos) - ahead * f64::from(sin)) / len * 0.001;
        self.pose.motion[2] += (ahead * f64::from(cos) + side * f64::from(sin)) / len * 0.001;
        true
    }

    fn along_track(&mut self, track: &Track, wet: bool, limit: f64) -> [f64; 3] {
        let [p, q] = track.exits();
        let [mut dx, mut dz] = [q[0] - p[0], q[2] - p[2]].map(f64::from);
        let len = (dx * dx + dz * dz).sqrt();
        let v = &mut self.pose.motion;
        let downhill = if p[1] != 0 { p } else { q };
        if downhill[1] != 0 {
            let slide = 0.0078125 * if wet { 0.2 } else { 1. };
            for i in [0, 2] {
                v[i] += f64::from(downhill[i]) * slide;
            }
        }
        if v[0] * dx + v[2] * dz < 0. {
            dx = -dx;
            dz = -dz;
        }
        let speed = horizontal(*v).min(2.);
        v[0] = speed * dx / len;
        v[2] = speed * dz / len;
        if !self.rider_push() && track.accelerator == Some(false) {
            let [vx, _, vz] = self.pose.motion;
            self.pose.motion = if speed < 0.03 {
                [0.; 3]
            } else {
                [vx * 0.5, 0., vz * 0.5]
            };
        }

        // Entity.move is horizontal from rail block height (the top block
        // on a slope). The final track projection supplies vertical motion.
        let [x, _, z] = track.project(self.pose.pos);
        let height = track.pos[1] + i32::from(slope(track.shape));
        self.pose.pos = [x, f64::from(height), z];
        let factor = if !self.occupied() { 1. } else { 0.75 };
        let [x, _, z] = self.pose.motion;
        [
            (x * factor).clamp(-limit, limit),
            0.,
            (z * factor).clamp(-limit, limit),
        ]
    }

    fn finish_track(
        &mut self,
        track: &Track,
        old_y: f64,
        wet: bool,
        terrain: &Terrain,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let [x, _, z] = self.pose.pos.map(|n| n.floor() as i32);
        let dx = x - track.pos[0];
        let dz = z - track.pos[2];
        for [ex, ey, ez] in track.exits() {
            if ey != 0 && ex == dx && ez == dz {
                self.pose.pos[1] += f64::from(ey);
                break;
            }
        }
        // AbstractMinecartContainer derives drag from comparator fullness
        // and evaluates its water multiplier before widening to double.
        if let Some(engine) = self.engine.as_mut() {
            engine.propel(&mut self.pose.motion, wet);
        }
        let slowdown = if let Some(cargo) = &self.chest {
            let mut keep = 0.98f32;
            if self.loot.is_none() {
                let fullness = crate::redstone::comparator::fullness(registry, cargo)
                    .ok_or_else(|| invalid("invalid minecart cargo"))?;
                keep += f32::from(15 - fullness) * 0.001;
            }
            if wet {
                keep *= 0.95;
            }
            f64::from(keep)
        } else if !self.occupied() {
            0.96
        } else {
            0.997
        };
        let v = &mut self.pose.motion;
        v[1] = 0.;
        for i in [0, 2] {
            v[i] *= slowdown;
            if wet && self.chest.is_none() {
                v[i] *= f64::from(0.95f32);
            }
        }
        if let Some(next) = Track::at(terrain, registry, self.pose.pos)? {
            let y = next.project(self.pose.pos)[1];
            let speed = horizontal(*v);
            if speed > 0. {
                let change = (speed + (old_y - y) * 0.05) / speed;
                v[0] *= change;
                v[2] *= change;
            }
            self.pose.pos[1] = y;
        }
        if dx != 0 || dz != 0 {
            let speed = horizontal(*v);
            v[0] = speed * f64::from(dx);
            v[2] = speed * f64::from(dz);
        }
        if track.accelerator == Some(true) {
            track.boost(v, terrain, registry)?;
        }
        if let Some(powered) = track.activator
            && self.kind == Self::HOPPER_CART
        {
            self.enabled = !powered;
        }
        if track.activator == Some(true) && self.kind == Self::CART {
            if self.occupied() {
                // The session will request a cancellable dismount, even if
                // the cart leaves the activator before the next rider poll.
                self.activations = self.activations.wrapping_add(1);
            }
            if self.hurt_time == 0 {
                self.hurt_dir = -self.hurt_dir;
                self.hurt_time = 10;
                self.damage = 50.;
            }
        }
        if track.activator == Some(true)
            && let Some(charge) = &mut self.charge
        {
            charge.activate = true;
        }
        Ok(())
    }

    pub(super) fn roll(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        hulls: &moving::Hulls<'_>,
    ) -> io::Result<()> {
        self.portal_cooldown = super::super::portal::cart_portal_cooldown(self.portal_cooldown);
        let old = self.pose;
        let mut blocks = blocks(&sim.registry, terrain);
        if !loaded(terrain, self.body()) {
            return Ok(());
        }
        self.ticks = self.ticks.saturating_add(1);
        if let Some(ticked) = &mut self.java_has_ticked {
            *ticked = true;
        }
        self.hurt_time = (self.hurt_time - 1).max(0);
        if self.damage > 0. {
            self.damage -= 1.;
        }
        self.seats.retain(|seat| seat.strong_count() > 0);
        let wet = if let Some(table) = sim.fluids.as_deref() {
            let body = self.body();
            let contact = blocks.contact(table, body, body.max[1])?;
            self.pose.motion = contact.push(self.pose.motion, false, table.fast_lava());
            contact.depth(crate::fluids::FluidKind::Water) > 0.
        } else {
            false
        };
        self.pose.motion[1] -= if wet { 0.005 } else { 0.04 };
        let mut limit = if wet { 0.2 } else { 0.4 };
        if self.engine.is_some() {
            limit *= if wet { 0.75 } else { 0.5 };
        }
        let track = Track::at(terrain, &sim.registry, self.pose.pos)?;
        let movement = if let Some(rail) = &track {
            self.along_track(rail, wet, limit)
        } else {
            for axis in [0, 2] {
                self.pose.motion[axis] = self.pose.motion[axis].clamp(-limit, limit);
            }
            if self.pose.grounded {
                self.pose.motion = self.pose.motion.map(|v| v * 0.5);
            }
            self.pose.motion
        };
        let body = self.body();
        let sweep = body.swept(movement);
        if !loaded(terrain, sweep) {
            self.pose = old;
            self.pose.motion = [0.; 3];
            return Ok(());
        }
        let mut obstacles = blocks.obstacles(sweep)?;
        hulls.extend(self, sweep, &mut obstacles);
        let actual = collide(body, movement, &obstacles);
        for i in 0..3 {
            self.pose.pos[i] += actual[i];
            if actual[i] != movement[i] {
                self.pose.motion[i] = 0.;
            }
        }
        if movement[1] != 0. {
            self.pose.grounded = movement[1] < 0. && actual[1] != movement[1];
        }
        if let Some(charge) = &mut self.charge {
            charge.moved(movement, actual, track.is_some(), self.pose.grounded, wet);
        }
        // The legacy minecart checks block contacts during move, then
        // checks again after drag and projection in OldMinecartBehavior.
        self.bubble_contacts(sim, terrain, &mut blocks, |_| {})?;
        if let Some(track) = &track {
            self.finish_track(
                track,
                track.project(old.pos)[1],
                wet,
                terrain,
                &sim.registry,
            )?;
            if track.activator == Some(true) {
                self.activate_command(sim);
            }
        } else if !self.pose.grounded {
            self.pose.motion = self.pose.motion.map(|v| v * f64::from(0.95f32));
        }
        self.bubble_contacts(sim, terrain, &mut blocks, |_| {})?;
        let dx = old.pos[0] - self.pose.pos[0];
        let dz = old.pos[2] - self.pose.pos[2];
        let mut yaw = old.rotation[0];
        if dx * dx + dz * dz > 0.001 {
            yaw = dz.atan2(dx).to_degrees() as f32;
            if self.flipped {
                yaw += 180.;
            }
        }
        let delta = (yaw - old.rotation[0] + 180.).rem_euclid(360.) - 180.;
        if !(-170.0..170.0).contains(&delta) {
            yaw += 180.;
            self.flipped = !self.flipped;
        }
        self.pose.rotation = [yaw % 360., 0.];
        self.pose.validate()
    }
}
