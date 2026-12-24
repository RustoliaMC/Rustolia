//! Minecart placement and movement under legacy and experimental rules.
//! The owner's ordinary vehicle groups also carry the rail vehicles so
//! riding, inventory checkpoints, damage and entity IDs share one lifetime.
use super::*;
use crate::physics::{collide, sin_cos_degrees};
use crate::redstone::rail::{self, Shape};
use std::sync::atomic::Ordering;

use crate::entity_combat_vehicles::{
    BlockPos, Vec3,
    vehicle::minecart::{
        Minecart, MinecartInterpolation, MinecartSettings, MinecartWorld, NewMinecartBehavior,
        Rail, RailKind, RailShape,
    },
};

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
        let mounted = self.in_place_java();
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

    pub(in crate::play::world) fn rail_signal(&self, chunks: &Chunks, pos: Pos) -> u8 {
        if let Some(cart) = self.detector_cart(pos, |cart| cart.kind == Boat::COMMAND_CART) {
            return cart.command_success();
        }
        self.detector_cart(pos, |cart| cart.chest.is_some())
            .and_then(|mut cart| {
                if self.unpack_cart(chunks, &mut cart).ok()? {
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

pub(super) struct Track {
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
                return Ok(Some(Self::from_state(pos, state)));
            }
        }
        Ok(None)
    }

    fn from_state(pos: Pos, state: &crate::registry::BlockState) -> Self {
        let mut track = Self::plain(pos, rail::shape(state));
        let powered = crate::redstone::powered(state);
        track.accelerator = (state.name == "minecraft:powered_rail").then_some(powered);
        track.activator = (state.name == "minecraft:activator_rail").then_some(powered);
        track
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

    pub(super) fn along_track(&mut self, track: &Track, wet: bool, limit: f64) -> [f64; 3] {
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
            if speed > 1e-7 {
                let change = (speed + (old_y - y) * 0.05) / speed;
                if change.is_finite() {
                    v[0] *= change;
                    v[2] *= change;
                }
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
        self.activate_rail(track.activator);
        Ok(())
    }

    fn activate_rail(&mut self, activator: Option<bool>) {
        if let Some(powered) = activator
            && self.kind == Self::HOPPER_CART
        {
            self.enabled = !powered;
        }
        if activator == Some(true) && self.kind == Self::CART {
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
        if activator == Some(true)
            && let Some(charge) = &mut self.charge
        {
            charge.activate = true;
        }
    }

    fn cart_descent(&mut self, dy: f64, rail: bool, wet: bool) {
        if self.kind != Self::CART {
            return;
        }
        if rail || wet {
            self.cart_fall_distance = 0.;
        } else if dy < 0. {
            // Entity.checkFallDamage includes the clipped landing step.
            self.cart_fall_distance -= f64::from(dy as f32);
        }
    }

    pub(super) fn publish_cart_landing(
        &mut self,
        registry: &RegistrySnapshot,
        terrain: &Terrain,
        riders: &mut passengers::Riders,
    ) {
        if !self.pose.grounded || self.cart_fall_distance <= 0. {
            return;
        }
        let distance = std::mem::take(&mut self.cart_fall_distance);
        let [x, y, z] = self.pose.pos;
        let [x, y, z] = [x, y - f64::from(0.2_f32), z].map(|v| v.floor() as i32);
        let support = (blocks(registry, terrain).block)(x, y, z);
        for seat in self.driver_seats() {
            seat.land_on(distance, support.and_then(|id| registry.block_state(id)));
        }
        riders.cart_landing(self, distance, support);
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
        if let Some(rules) = improved_rules(sim) {
            return self.roll_improved(sim, terrain, hulls, wet, rules);
        }
        if !self.no_gravity {
            self.pose.motion[1] -= if wet { 0.005 } else { 0.04 };
        }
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
        self.cart_descent(actual[1], track.is_some(), wet);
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

// After startup only the global owner publishes rules. A weak identity keeps a
// reopened world independent even if it reuses a dimension or save name.
#[derive(Clone)]
struct CartRules {
    world: Weak<Dirty>,
    minecart_max_speed: i32,
    frames: Option<mpsc::SyncSender<(i32, MinecartInterpolation)>>,
}

static IMPROVED: RwLock<Vec<CartRules>> = RwLock::new(Vec::new());

impl crate::play::WorldAccess {
    pub fn minecart_rules(&self) -> (bool, i32) {
        IMPROVED
            .read()
            .unwrap()
            .iter()
            .find(|r| r.world.ptr_eq(&self.dirty))
            .map_or((false, MinecartSettings::default().speed_rule), |r| {
                (true, r.minecart_max_speed)
            })
    }

    pub fn set_minecart_max_speed(&self, speed: i32) -> bool {
        if !self.live.owns_global()
            || self.live.is_stopped()
            || !self.is_mounted()
            || !(1..=1000).contains(&speed)
        {
            return false;
        }
        let mut rules = IMPROVED.write().unwrap();
        let Some(rule) = rules.iter_mut().find(|r| r.world.ptr_eq(&self.dirty)) else {
            return false;
        };
        rule.minecart_max_speed = speed;
        true
    }

    /// Set the runtime experiment and speed in blocks per second. An optional
    /// bounded observer gets detached interpolation batches without blocking a tick.
    pub fn set_minecart_rules(
        &self,
        minecart_improvements: bool,
        minecart_max_speed: i32,
        frames: Option<mpsc::SyncSender<(i32, MinecartInterpolation)>>,
    ) -> bool {
        if !self.live.owns_global()
            || self.live.is_stopped()
            || !self.is_mounted()
            || !(1..=1000).contains(&minecart_max_speed)
        {
            return false;
        }
        publish_rules(
            self.dirty.clone(),
            minecart_improvements,
            minecart_max_speed,
            frames,
        );
        true
    }
}

impl World {
    /// Dimensions share the primary feature set, but have independent runtime rules.
    pub(in crate::play) fn install_minecart_rules(&self, enabled: bool) {
        publish_rules(
            Arc::downgrade(&self.dirty),
            enabled,
            MinecartSettings::default().speed_rule,
            None,
        );
    }
}

fn publish_rules(
    world: Weak<Dirty>,
    enabled: bool,
    minecart_max_speed: i32,
    frames: Option<mpsc::SyncSender<(i32, MinecartInterpolation)>>,
) {
    let mut rules = IMPROVED.write().unwrap();
    rules.retain(|r| r.world.strong_count() != 0 && !r.world.ptr_eq(&world));
    if enabled {
        rules.push(CartRules {
            world,
            minecart_max_speed,
            frames,
        });
    }
}

fn improved_rules(sim: &Simulation) -> Option<CartRules> {
    IMPROVED
        .read()
        .unwrap()
        .iter()
        .find(|r| std::ptr::eq(r.world.as_ptr(), Arc::as_ptr(&sim.dirty)))
        .cloned()
}

fn vector([x, y, z]: [f64; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}
fn coordinates(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

impl Track {
    pub(super) fn plain(pos: Pos, shape: Shape) -> Self {
        Self {
            pos,
            shape,
            accelerator: None,
            activator: None,
        }
    }

    pub(super) fn model(&self) -> Rail {
        use Shape::*;
        let shape = match self.shape {
            NorthSouth => RailShape::NorthSouth,
            EastWest => RailShape::EastWest,
            AscendingEast => RailShape::AscendingEast,
            AscendingWest => RailShape::AscendingWest,
            AscendingNorth => RailShape::AscendingNorth,
            AscendingSouth => RailShape::AscendingSouth,
            SouthEast => RailShape::SouthEast,
            SouthWest => RailShape::SouthWest,
            NorthWest => RailShape::NorthWest,
            NorthEast => RailShape::NorthEast,
        };
        let kind = match (self.accelerator, self.activator) {
            (Some(powered), _) => RailKind::Powered { powered },
            (_, Some(powered)) => RailKind::Activator { powered },
            _ => RailKind::Normal,
        };
        Rail { shape, kind }
    }
}

// The model applies powered-rail acceleration after its natural speed cap.
// Bound the whole tick's horizontal path, including boosts on later rails.
pub(super) struct Travel {
    left: f64,
    limit: f64,
}

impl Travel {
    pub(super) fn new(limit: f64) -> Self {
        Self { left: limit, limit }
    }
    pub(super) fn take(&mut self, delta: Vec3) -> Vec3 {
        let length = delta.horizontal().length();
        let allowed = length.min(self.left);
        self.left -= allowed;
        if length > allowed {
            delta * (allowed / length)
        } else {
            delta
        }
    }
    pub(super) fn clamp(&self, v: Vec3) -> Vec3 {
        let speed = v.horizontal().length();
        if speed > self.limit {
            v * (self.limit / speed)
        } else {
            v
        }
    }
}

struct LiveRails<'a, 'b> {
    vehicle: &'a mut Boat,
    sim: &'a Simulation,
    terrain: &'a Terrain,
    hulls: &'a moving::Hulls<'b>,
    travel: Travel,
    error: std::cell::Cell<Option<io::Error>>,
}

impl LiveRails<'_, '_> {
    fn advance(&mut self, cart: &mut Minecart, delta: Vec3) -> io::Result<()> {
        let movement = coordinates(self.travel.take(delta));
        let vehicle = &mut self.vehicle;
        vehicle.pose.pos = coordinates(cart.position);
        let body = vehicle.body();
        let sweep = body.swept(movement);
        if !loaded(self.terrain, sweep) {
            cart.alive = false;
            return Ok(());
        }
        let mut blocks = blocks(&self.sim.registry, self.terrain);
        let mut obstacles = blocks.obstacles(sweep)?;
        // The cart straddles the support at the high end of a slope. Treat
        // only that block as floor, keeping walls, ceilings and hulls solid.
        if cart.on_rails
            && movement[1] != 0.
            && let Some(track) = Track::at(self.terrain, &self.sim.registry, vehicle.pose.pos)?
            && slope(track.shape)
            && let Some(exit) = track.exits().into_iter().find(|exit| exit[1] == 0)
        {
            let support: [f64; 3] = std::array::from_fn(|i| f64::from(track.pos[i] + exit[i]));
            obstacles.retain(|obstacle| {
                !(0..3).all(|i| obstacle.min[i] >= support[i] && obstacle.max[i] <= support[i] + 1.)
            });
        }
        self.hulls.extend(vehicle, sweep, &mut obstacles);
        let actual = collide(body, movement, &obstacles);
        cart.position = cart.position + vector(actual);
        cart.horizontal_collision = actual[0] != movement[0] || actual[2] != movement[2];
        cart.vertical_collision = actual[1] != movement[1];
        if movement[1] != 0. {
            cart.on_ground = movement[1] < 0. && cart.vertical_collision;
        }
        vehicle.cart_descent(actual[1], cart.on_rails, cart.in_water);
        if let Some(charge) = &mut vehicle.charge {
            charge.moved(
                movement,
                actual,
                cart.on_rails,
                cart.on_ground,
                cart.in_water,
            );
        }
        // Stop the remaining iterations at a wall. The model otherwise
        // restores the incoming tangent after a partial collision.
        if cart.horizontal_collision {
            cart.alive = false;
        }
        if cart.vertical_collision {
            cart.velocity.y = 0.;
        }
        Ok(())
    }
}

impl MinecartWorld for LiveRails<'_, '_> {
    fn rail_at(&self, BlockPos(x, y, z): BlockPos) -> Option<Rail> {
        let mut blocks = blocks(&self.sim.registry, self.terrain);
        let (state, _) = blocks.at([x, y, z]).unwrap_or_else(|e| {
            self.error.set(Some(e));
            None
        })?;
        if !rail::rail(&state.name) {
            return None;
        }
        Some(Track::from_state([x, y, z], state).model())
    }

    fn is_redstone_conductor(&self, BlockPos(x, y, z): BlockPos) -> bool {
        blocks(&self.sim.registry, self.terrain)
            .at([x, y, z])
            .unwrap_or_else(|e| {
                self.error.set(Some(e));
                None
            })
            .is_some_and(|(_, meta)| meta.redstone_conductor)
    }

    fn move_cart(&mut self, cart: &mut Minecart, delta: Vec3) {
        if let Err(e) = self.advance(cart, delta) {
            cart.alive = false;
            self.error.set(Some(e));
        }
    }

    fn activate(&mut self, cart: &mut Minecart, _: BlockPos, powered: bool) {
        self.vehicle.pose.pos = coordinates(cart.position);
        self.vehicle.activate_rail(Some(powered));
        if powered {
            self.vehicle.activate_command(self.sim);
        }
    }

    fn before_natural_slowdown(&mut self, cart: &Minecart, movement: Vec3) -> Vec3 {
        let mut v = coordinates(movement);
        if let Some(engine) = &mut self.vehicle.engine {
            engine.propel(&mut v, cart.in_water);
        }
        if let Some(cargo) = &self.vehicle.chest {
            let mut keep = 0.98_f32;
            if self.vehicle.loot.is_none() {
                let Some(fullness) =
                    crate::redstone::comparator::fullness(&self.sim.registry, cargo)
                else {
                    self.error.set(Some(invalid("invalid minecart cargo")));
                    return Vec3::ZERO;
                };
                keep += f32::from(15 - fullness) * 0.001;
            }
            // The model applies its own empty/ridden drag immediately after this hook.
            return vector(v) * (f64::from(keep) / if cart.occupied { 0.997 } else { 0.975 });
        }
        vector(v)
    }

    fn cap_track_speed(&self, _: &Minecart, _: f64) -> f64 {
        self.travel.limit
    }

    fn apply_block_effects(&mut self, cart: &mut Minecart) {
        if !cart.alive {
            return;
        }
        let vehicle = &mut self.vehicle;
        vehicle.pose.pos = coordinates(cart.position);
        vehicle.pose.motion = coordinates(self.travel.clamp(cart.velocity));
        let mut blocks = blocks(&self.sim.registry, self.terrain);
        if let Err(e) = vehicle.bubble_contacts(self.sim, self.terrain, &mut blocks, |_| {}) {
            self.error.set(Some(e));
            cart.alive = false;
        }
        cart.velocity = vector(vehicle.pose.motion);
    }
}

impl Boat {
    pub(super) fn improved(&mut self, wet: bool, minecart_max_speed: i32) -> NewMinecartBehavior {
        let pose = self.pose;
        let intent = self
            .rider_push()
            .then(|| vector(self.pose.motion) - vector(pose.motion));
        self.pose = pose;
        NewMinecartBehavior::new(Minecart {
            position: vector(pose.pos),
            velocity: vector(pose.motion),
            yaw: pose.rotation[0],
            pitch: pose.rotation[1],
            in_water: wet,
            no_gravity: self.no_gravity,
            on_ground: pose.grounded,
            occupied: self.occupied(),
            rideable: self.kind == Self::CART,
            flipped: self.flipped,
            rider_move_intent: intent,
            settings: MinecartSettings {
                speed_rule: minecart_max_speed.clamp(1, 1000),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    fn roll_improved(
        &mut self,
        sim: &Simulation,
        terrain: &Terrain,
        hulls: &moving::Hulls<'_>,
        wet: bool,
        rules: CartRules,
    ) -> io::Result<()> {
        let old = self.pose;
        let mut behavior = self.improved(wet, rules.minecart_max_speed);
        let start = behavior.cart.step(0.);
        // A restored cart may be facing either way on a slope. Compute its
        // height from the two fixed exits, independently of travel direction.
        if let Some(track) = Track::at(terrain, &sim.registry, self.pose.pos)? {
            self.cart_fall_distance = 0.;
            let mut aligned = track.project(self.pose.pos);
            aligned[1] += NewMinecartBehavior::ON_RAIL_Y_OFFSET - 0.0625;
            if slope(track.shape) {
                behavior.cart.position = vector(aligned);
                behavior.cart.first_tick = false;
                behavior.cart.on_rails = true;
            } else if self.ticks > 1 && (vector(aligned) - behavior.cart.position).length() < 1e-4 {
                // Keep the previous tangent and rotation between ticks on a curve.
                behavior.cart.first_tick = false;
                behavior.cart.on_rails = true;
            }
        }
        let mut limit = behavior.max_speed();
        if self.engine.is_some() {
            limit *= if wet { 0.75 } else { 0.5 };
        }
        let mut world = LiveRails {
            vehicle: self,
            sim,
            terrain,
            hulls,
            travel: Travel::new(limit),
            error: std::cell::Cell::new(None),
        };
        behavior.tick_server(&mut world);
        if let Some(e) = world.error.take() {
            return Err(e);
        }
        let cart = behavior.cart;
        let travel = world.travel;
        self.pose.pos = coordinates(cart.position);
        if !loaded(terrain, self.body()) {
            self.pose = old;
            self.pose.motion = [0.; 3];
            return Ok(());
        }
        self.pose.motion = if cart.alive {
            coordinates(travel.clamp(cart.velocity))
        } else {
            [0.; 3]
        };
        self.pose.rotation = [cart.yaw, cart.pitch];
        self.pose.grounded = cart.on_ground;
        self.flipped = cart.flipped;
        self.pose.validate()?;
        if let Some(frames) = rules.frames {
            let mut interpolation = MinecartInterpolation::default();
            interpolation.enqueue(behavior.lerp_steps.into_iter().map(|mut step| {
                step.movement = travel.clamp(step.movement);
                step
            }));
            if interpolation.tick(start).is_some() {
                let _ = frames.try_send((self.id, interpolation));
            }
        }
        Ok(())
    }
}

#[test]
fn plain_cart_counts_clipped_landing_once_and_discards_rail_and_water_falls() {
    let registry = crate::registry::terrain_registry(&[]);
    let terrain = Terrain::new();
    let mut cart = Boat::new(1, [1; 16], Boat::CART, EntityPose::default());
    let seat = Arc::new(Seat::new(1, 2, [2; 16]));
    cart.attach_saved(&seat);
    let mut riders = passengers::Riders::default();
    for (distance, expected) in [(3.99, 0.), (4., 1.), (8., 5.)] {
        cart.pose.grounded = false;
        cart.cart_descent(-7., false, false);
        cart.cart_descent(-0.1, true, false);
        cart.cart_descent(-7., false, false);
        cart.cart_descent(-0.1, false, true);
        cart.cart_descent(-distance + 0.25, false, false);
        cart.publish_cart_landing(&registry, &terrain, &mut riders);
        assert!(seat.landing.lock().unwrap().is_none());
        cart.cart_descent(-0.25, false, false);
        cart.pose.grounded = true;
        cart.publish_cart_landing(&registry, &terrain, &mut riders);
        let landing = seat.landing.lock().unwrap().take().unwrap();
        assert_eq!(landing.damage(3.), expected);
        assert_eq!(landing.damage(4.), (expected - 1.).max(0.));
        cart.publish_cart_landing(&registry, &terrain, &mut riders);
        assert!(seat.landing.lock().unwrap().is_none());
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn minecart_world_startup_and_off_rail_landing_use_both_motion_models() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    for enabled in [false, true] {
        if enabled {
            let pack = root.path().join("datapacks/rails");
            std::fs::create_dir_all(&pack)?;
            std::fs::write(
                pack.join("pack.mcmeta"),
                r#"{"pack":{"description":"rails","min_format":[121,0],"max_format":[121,1]},"features":{"enabled":["minecraft:minecart_improvements"]}}"#,
            )?;
        }
        let host = crate::play::LocalServer::start(root.path(), 0, registry.clone())?;
        let sim = host.world.mobs.get().unwrap();
        assert_eq!(host.world.access().minecart_rules(), (enabled, 8));
        assert_eq!(improved_rules(sim).is_some(), enabled);
        let key = ChunkPos::new(2, 2);
        let (view, _) = host.world.watch(key)?;
        let terrain = Terrain::from([(key, view.chunk(key).unwrap())]);
        let hulls = moving::Hulls {
            groups: &HashMap::new(),
            shapes: &[],
        };
        let seat = Arc::new(Seat::new(1, 2, [2; 16]));
        let mut cart = Boat::new(
            1,
            [1; 16],
            Boat::CART,
            EntityPose {
                pos: [40.5, 71., 40.5],
                grounded: false,
                ..Default::default()
            },
        );
        cart.attach_saved(&seat);
        let mut riders = passengers::Riders::default();
        for _ in 0..60 {
            cart.roll(sim, &terrain, &hulls)?;
            cart.publish_cart_landing(&registry, &terrain, &mut riders);
            if cart.pose.grounded {
                break;
            }
        }
        assert!(cart.pose.grounded);
        let landing = seat.landing.lock().unwrap().take().unwrap();
        assert_eq!(landing.damage(3.), 4.);
        assert_eq!(landing.cause, "minecraft:fall");
        drop(view);
        host.shutdown()?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn minecart_mob_passenger_takes_the_landing_during_rider_publication() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let host = crate::play::LocalServer::start(root.path(), 0, registry)?;
    let key = ChunkPos::new(2, 2);
    let (view, _) = host.world.watch(key)?;
    let terrain = Terrain::from([(key, view.chunk(key).unwrap())]);
    let simulation = host.world.mobs.clone();
    let live = host.world.live.clone();
    let health = host.world.call(key, move |_| {
        let sim = simulation.get().unwrap();
        let pose = EntityPose {
            pos: [40.5, 64., 40.5],
            grounded: true,
            ..Default::default()
        };
        let mut cart = Boat::new(1, [1; 16], Boat::CART, pose);
        let mut mob = Mob::new(2, Kind::Cow, pose, false).unwrap();
        let uuid = mob.uuid;
        cart.seat_mob(&mut mob);
        sim.state.lock().unwrap().insert(mob);
        let mut riders =
            passengers::Riders::nearby(sim, &terrain, std::slice::from_ref(&cart), &live);
        cart.cart_descent(-7., false, false);
        riders.position(&mut cart);
        cart.publish_cart_landing(&sim.registry, &terrain, &mut riders);
        riders.publish(sim);
        let mut state = sim.state.lock().unwrap();
        let group = Arc::make_mut(state.by_chunk.get_mut(&key).unwrap());
        let index = group.iter().position(|m| m.uuid == uuid).unwrap();
        group.remove(index).health
    })?;
    assert_eq!(health, Kind::Cow.max_health() - 4.);
    drop(view);
    host.shutdown()
}
