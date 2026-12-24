//! AbstractBoat status, buoyancy and paddle controls. Simulate the local
//! input on the owner against the same loaded shapes as other movers.
use super::*;
use crate::physics::{collide, sin_cos_degrees};
use crate::random::RandomSource;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Status {
    Air,
    Land(f32),
    Surface(f64),
    Under,
    Flowing,
}

struct Water<'a> {
    registry: &'a RegistrySnapshot,
    terrain: &'a Terrain,
}

impl Water<'_> {
    fn at(&self, x: i32, y: i32, z: i32) -> io::Result<Option<(f32, bool)>> {
        let mut blocks = blocks(self.registry, self.terrain);
        let Some((_, meta)) = blocks.at([x, y, z])? else {
            return Ok(None);
        };
        let Some(("water", height)) = self.registry.fluid_properties(meta)? else {
            return Ok(None);
        };
        let source = self
            .registry
            .fluid_state(meta.fluid_state)
            .is_some_and(|f| f.name == "minecraft:water");
        let full = matches!(blocks.fluid([x, y + 1, z])?, Some(("water", _)));
        Ok(Some((if full { 1. } else { height }, source)))
    }

    fn status(&self, body: CollisionBox) -> io::Result<Status> {
        let [x0, _, z0] = body.min.map(|v| v.floor() as i32);
        let [x1, _, z1] = body.max.map(|v| v.ceil() as i32);
        let mut submerged = false;
        let mut level = f64::NEG_INFINITY;
        for x in x0..x1 {
            for z in z0..z1 {
                for y in body.max[1].floor() as i32..(body.max[1] + 0.001).ceil() as i32 {
                    if let Some((height, source)) = self.at(x, y, z)?
                        && body.max[1] + 0.001 < f64::from(y as f32 + height)
                    {
                        if !source {
                            return Ok(Status::Flowing);
                        }
                        submerged = true;
                    }
                }
                for y in body.min[1].floor() as i32..(body.min[1] + 0.001).ceil() as i32 {
                    if let Some((height, _)) = self.at(x, y, z)? {
                        level = level.max(f64::from(y as f32 + height));
                    }
                }
            }
        }
        if submerged {
            return Ok(Status::Under);
        }
        if level > body.min[1] {
            return Ok(Status::Surface(level));
        }

        let mut slab = body;
        slab.max[1] = body.min[1];
        slab.min[1] -= 0.001;
        let y0 = slab.min[1].floor() as i32 - 1;
        let y1 = slab.max[1].ceil() as i32;
        let mut blocks = blocks(self.registry, self.terrain);
        let mut total = 0f32;
        let mut count = 0;
        for x in (x0 - 1)..=x1 {
            for z in (z0 - 1)..=z1 {
                let edges = i32::from(x < x0 || x == x1) + i32::from(z < z0 || z == z1);
                if edges == 2 {
                    continue;
                }
                for y in y0..=y1 {
                    if edges > 0 && (y == y0 || y == y1) {
                        continue;
                    }
                    let Some((state, meta)) = blocks.at([x, y, z])? else {
                        continue;
                    };
                    if state.name != "minecraft:lily_pad"
                        && meta.collision.iter().any(|shape| {
                            shape.translated([x, y, z].map(f64::from)).intersects(&slab)
                        })
                    {
                        total += meta.friction;
                        count += 1;
                    }
                }
            }
        }
        if count > 0 && total > 0. {
            Ok(Status::Land((total / count as f32).min(1.)))
        } else {
            Ok(Status::Air)
        }
    }

    fn above(&self, body: CollisionBox, last_y: f64) -> io::Result<f64> {
        let [x0, _, z0] = body.min.map(|v| v.floor() as i32);
        let [x1, _, z1] = body.max.map(|v| v.ceil() as i32);
        let end = (body.max[1] - last_y).ceil() as i32;
        for y in body.max[1].floor() as i32..end {
            let mut level = 0f32;
            for x in x0..x1 {
                for z in z0..z1 {
                    if let Some((height, _)) = self.at(x, y, z)? {
                        level = level.max(height);
                    }
                }
            }
            if level < 1. {
                return Ok(f64::from(y as f32 + level));
            }
        }
        Ok(f64::from(end + 1))
    }
}

impl Boat {
    fn row(&mut self, input: u8) {
        let [up, down, left, right] = [1, 2, 4, 8].map(|mask| input & mask != 0);
        if left {
            self.turn -= 1.;
        }
        if right {
            self.turn += 1.;
        }
        self.turn = self.turn.clamp(-180., 180.);
        self.pose.rotation[0] += self.turn;
        let mut acceleration = 0f32;
        if right != left && !up && !down {
            acceleration += 0.005;
        }
        if up {
            acceleration += 0.04;
        }
        if down {
            acceleration -= 0.005;
        }
        let (sin, cos) = sin_cos_degrees(self.pose.rotation[0]);
        self.pose.motion[0] -= f64::from(sin * acceleration);
        self.pose.motion[2] += f64::from(cos * acceleration);
    }

    fn float(&mut self, status: Status) {
        let gravity = if self.no_gravity { 0. } else { 0.04 };
        let (drag, buoyancy, vertical) = match status {
            Status::Air => (0.9f32, 0., -gravity),
            Status::Land(friction) => (friction, 0., -gravity),
            Status::Surface(level) => (0.9, (level - self.pose.pos[1]) / HEIGHT, -gravity),
            Status::Under => (0.45, f64::from(0.01f32), -gravity),
            Status::Flowing => (0.9, 0., -0.0007),
        };
        self.turn *= drag;
        self.pose.motion[0] *= f64::from(drag);
        self.pose.motion[2] *= f64::from(drag);
        self.pose.motion[1] += vertical;
        if buoyancy > 0. {
            self.pose.motion[1] = (self.pose.motion[1] + buoyancy * (0.04 / 0.65)) * 0.75;
        }
    }

    pub(super) fn strokes(&mut self, sim: &Simulation) {
        let Some(status) = self.status else { return };
        use std::f32::consts::{FRAC_PI_4, FRAC_PI_8, TAU};
        for i in 0..2 {
            if !self.paddles[i] {
                self.stroke[i] = 0.;
                continue;
            }
            let old = self.stroke[i];
            self.stroke[i] += FRAC_PI_8;
            if old % TAU <= FRAC_PI_4 && self.stroke[i] % TAU >= FRAC_PI_4 {
                let sound = match status {
                    Status::Land(_) => "minecraft:entity.boat.paddle_land",
                    Status::Air => continue,
                    _ => "minecraft:entity.boat.paddle_water",
                };
                let (sin, cos) = sin_cos_degrees(self.pose.rotation[0]);
                let [x, y, z] = self.pose.pos;
                let scale = if i == 0 { 1. } else { -1. };
                let pitch = 0.8 + 0.4 * sim.sound_seed.lock().unwrap().next_float();
                sim.play_sound(
                    sound,
                    6,
                    [x + scale * f64::from(cos), y, z + scale * f64::from(sin)],
                    1.,
                    pitch,
                );
            }
        }
    }

    pub(super) fn step(
        &mut self,
        sim: &Simulation,
        live: &TickWorld,
        terrain: &Terrain,
        hulls: &moving::Hulls<'_>,
    ) -> io::Result<()> {
        let body = self.body();
        if !loaded(terrain, body) {
            return Ok(());
        }
        let water = Water {
            registry: &sim.registry,
            terrain,
        };
        let status = water.status(body)?;
        self.ticks = self.ticks.saturating_add(1);
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        if self.damage > 0. {
            self.damage -= 1.;
        }
        self.seats.retain(|seat| seat.strong_count() > 0);
        self.submerged = if matches!(status, Status::Under | Status::Flowing) {
            self.submerged.saturating_add(1)
        } else {
            0
        };
        // Connected passengers process ejection on their session loop,
        // including cancellable VehicleExit and EntityDismount events.
        let mut blocks = blocks(&sim.registry, terrain);
        if let Some(fluids) = sim.fluids.as_deref() {
            let current = blocks.contact(fluids, body, body.max[1])?;
            self.pose.motion = current.push(self.pose.motion, false, fluids.fast_lava());
        }
        let water_entry = if self.status == Some(Status::Air)
            && matches!(status, Status::Surface(_) | Status::Under | Status::Flowing)
        {
            let y = water.above(body, self.last_y)? - HEIGHT + 0.101;
            self.status = Some(Status::Surface(y));
            Some(y)
        } else {
            self.float(status);
            self.status = Some(status);
            None
        };
        let driver = self.driver_seats().next();
        if let Some(seat) = &driver {
            self.row(seat.input.load(Ordering::Relaxed));
            let bits = seat.paddles.load(Ordering::Relaxed);
            self.paddles = [bits & 1 != 0, bits & 2 != 0];
        } else {
            self.paddles = [false; 2];
        }
        self.pose.motion = crate::drops::motion::bounded_motion(self.pose.motion);
        if move_guard::reset(sim.guard_velocity(), &mut self.pose, |min, max| {
            live.owns_area(min, max)
        }) {
            return Ok(());
        }
        if let Some(driver) = driver {
            let mut pose = self.pose;
            let pose_origin = pose.pos;
            if driver
                .vehicle_move
                .lock()
                .unwrap()
                .apply(&mut pose, body, |sweep| {
                    let [x0, _, z0] = sweep.min.map(|n| n.floor() as i32 >> 4);
                    let [x1, _, z1] = sweep.max.map(|n| (n.ceil() as i32 - 1) >> 4);
                    if !loaded(terrain, sweep)
                        || !live.owns_area(ChunkPos::new(x0, z0), ChunkPos::new(x1, z1))
                    {
                        return Ok(None);
                    }
                    let mut obstacles = blocks.obstacles(sweep)?;
                    hulls.extend(self, sweep, &mut obstacles);
                    let border = sim.border.at(sim.clock.game_time()).edges(sim.border.limit);
                    obstacles.extend(crate::mobs::border_obstacles(
                        Some(border),
                        pose_origin,
                        sweep,
                    ));
                    Ok(Some(obstacles))
                })?
            {
                self.last_y = pose.motion[1];
                self.pose = pose;
                return Ok(());
            }
        }
        if let Some(y) = water_entry {
            let change = [0., y - self.pose.pos[1], 0.];
            let moved = body.translated(change);
            let sweep = body.swept(change);
            let mut obstacles = blocks.obstacles(sweep)?;
            hulls.extend(self, sweep, &mut obstacles);
            if !obstacles.iter().any(|shape| shape.intersects(&moved)) {
                let delta = collide(body, change, &obstacles);
                self.pose.pos[1] += delta[1];
                self.pose.motion[1] = 0.;
                self.last_y = 0.;
            }
        }
        let body = self.body();
        let movement = self.pose.motion;
        let sweep = body.swept(movement);
        if !loaded(terrain, sweep) {
            // Do not sail into a region this tick cannot inspect.
            self.pose.motion = [0.; 3];
            return Ok(());
        }
        let mut obstacles = blocks.obstacles(sweep)?;
        hulls.extend(self, sweep, &mut obstacles);
        let actual = collide(body, movement, &obstacles);
        self.last_y = movement[1];
        for axis in 0..3 {
            self.pose.pos[axis] += actual[axis];
            if movement[axis] != actual[axis] {
                self.pose.motion[axis] = 0.;
            }
        }
        self.pose.grounded = movement[1] < 0. && actual[1] != movement[1];
        self.pose.validate()?;
        Ok(())
    }
}

#[test]
fn boat_owner_applies_driver_prediction_once_and_rejects_unloaded_sweep() -> io::Result<()> {
    use crate::mobs::{Seat, VehicleMoveOutcome};
    use crate::play::CENTER;

    let root = tempfile::tempdir()?;
    let (world, executor, _) =
        super::super::live_loot_tests::world(root.path(), &[], PlaySettings::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let residents = world.mobs.clone();
    let live = world.live.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let mut terrain = terrain(sim, chunks, &live);
        terrain.retain(|key, _| *key == CENTER);
        let hulls = moving::Hulls {
            groups: &HashMap::new(),
            shapes: &[],
        };
        let start = EntityPose {
            pos: [40.5, 200., 40.5],
            ..Default::default()
        };
        let mut boat = Boat::new(sim.allocate()?, [1; 16], "minecraft:oak_boat", start);
        let seat = Arc::new(Seat::new(boat.id, 123, [2; 16]));
        boat.attach_saved(&seat);
        let request = EntityPose {
            pos: [42.5, 200., 40.5],
            rotation: [50., -10.],
            grounded: true,
            ..Default::default()
        };
        seat.vehicle_move.lock().unwrap().requested = Some(request);
        boat.step(sim, &live, &terrain, &hulls)?;
        assert_eq!(boat.pose.pos, request.pos);
        assert_eq!(boat.pose.rotation, request.rotation);
        assert!(!boat.pose.grounded);
        assert!(matches!(
            seat.vehicle_move.lock().unwrap().outcome.take(),
            Some(VehicleMoveOutcome::Accepted { .. })
        ));

        seat.vehicle_move.lock().unwrap().requested = Some(EntityPose {
            pos: [48.5, 200., 40.5],
            ..request
        });
        boat.step(sim, &live, &terrain, &hulls)?;
        assert_eq!(boat.pose.pos[0], 42.5);
        assert!(matches!(
            seat.vehicle_move.lock().unwrap().outcome.take(),
            Some(VehicleMoveOutcome::Rejected)
        ));
        let before = boat.pose;
        boat.step(sim, &live, &terrain, &hulls)?;
        assert!(boat.pose.pos[1] < before.pos[1]);
        assert!(seat.vehicle_move.lock().unwrap().outcome.is_none());
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn boat_no_gravity_roundtrips_and_keeps_surface_buoyancy() -> io::Result<()> {
    let mut uuid = [0; 16];
    uuid[6] = 0x40;
    uuid[8] = 0x80;
    let mut boat = Boat::new(1, uuid, "minecraft:oak_boat", Default::default());
    boat.no_gravity = true;
    let mut boat = Boat::from_record(2, &boat.saved_vehicle()?, false)?;
    assert!(boat.no_gravity);
    boat.float(Status::Air);
    assert_eq!(boat.pose.motion[1], 0.);
    boat.float(Status::Flowing);
    assert_eq!(boat.pose.motion[1], -0.0007);
    boat.float(Status::Surface(0.25));
    assert!(boat.pose.motion[1] > 0.);
    Ok(())
}
