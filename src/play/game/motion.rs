use super::*;
use crate::physics::{EPSILON, move_with_step};
use crate::play::{FailMove, FailMoveDecision, FailMoveReason};
use crate::registry::CollisionBox;

mod boots;
mod flight;
mod glide;
mod riptide;
mod steps;
mod teleport;
mod validation;
pub(super) use validation::{Floating, no_blocks_around};

pub(super) fn obstacles(
    view: &View,
    registry: &RegistrySnapshot,
    bounds: CollisionBox,
) -> io::Result<Vec<CollisionBox>> {
    let mut boxes = block_obstacles(view, registry, bounds, None);
    view.lid_obstacles(bounds, &mut boxes);
    Ok(boxes)
}

fn collision_obstacles(
    session: &Session<'_>,
    origin: [f64; 3],
    bounds: CollisionBox,
    context: MovementContext,
    vehicle: Option<i32>,
) -> Vec<CollisionBox> {
    let view = &session.view;
    let world = session.world;
    let mut boxes = block_obstacles(view, session.registry, bounds, Some(context));
    view.lid_obstacles(bounds, &mut boxes);
    world.hull_obstacles_except(view.center, bounds, vehicle, &mut boxes);
    world.shulker_obstacles_except(view.center, bounds, vehicle, &mut boxes);
    world.border_obstacles(origin, bounds, &mut boxes);
    boxes
}

#[derive(Clone, Copy, Default)]
struct MovementContext {
    feet: f64,
    descending: bool,
    leather_boots: bool,
    fall_distance: f64,
    allow_unloaded: bool,
}

impl MovementContext {
    fn above(self, y: i32, top: f64) -> bool {
        // EntityCollisionContext.isAbove compares the pre-move feet with a float epsilon.
        self.feet > f64::from(y) + top - f64::from(1.0e-5_f32)
    }

    fn powder_boxes(self, y: i32) -> &'static [CollisionBox] {
        const FALLING: [CollisionBox; 1] = [CollisionBox {
            min: [0.; 3],
            max: [1., 0.9_f32 as f64, 1.],
        }];
        const FULL: [CollisionBox; 1] = [CollisionBox {
            min: [0.; 3],
            max: [1.; 3],
        }];
        if self.fall_distance > 2.5 {
            &FALLING
        } else if self.leather_boots && !self.descending && self.above(y, 1.) {
            &FULL
        } else {
            &[]
        }
    }

    fn scaffold_boxes<'a>(
        self,
        state: &BlockState,
        y: i32,
        stable: &'a [CollisionBox],
    ) -> &'a [CollisionBox] {
        const BOTTOM: [CollisionBox; 1] = [CollisionBox {
            min: [0.; 3],
            max: [1., 2. / 16., 1.],
        }];
        if self.above(y, 1.) && !self.descending {
            stable
        } else if self.above(y, 0.)
            && state.property("distance").is_some_and(|v| *v != "0")
            && state.property("bottom").is_some_and(|v| *v == "true")
        {
            &BOTTOM
        } else {
            &[]
        }
    }
}

fn block_obstacles(
    view: &View,
    registry: &RegistrySnapshot,
    bounds: CollisionBox,
    context: Option<MovementContext>,
) -> Vec<CollisionBox> {
    // Account for blocks whose shape extends past their own cell. Keep the
    // immutable chunk snapshots alive for the whole query.
    let min = bounds.min.map(|c| c.floor() as i32 - 1);
    let max = bounds.max.map(|c| c.floor() as i32 + 1);
    let mut boxes = Vec::new();
    for cz in min[2] >> 4..=max[2] >> 4 {
        for cx in min[0] >> 4..=max[0] >> 4 {
            let Some(chunk) = view.chunk(ChunkPos::new(cx, cz)) else {
                if context.is_some_and(|context| context.allow_unloaded) {
                    continue;
                }
                let x = f64::from(cx) * 16.;
                let z = f64::from(cz) * 16.;
                let column = CollisionBox {
                    min: [x, -64., z],
                    max: [x + 16., 320., z + 16.],
                };
                // The padded block scan can reach chunks outside the query.
                if column.intersects(&bounds) {
                    boxes.push(CollisionBox {
                        min: std::array::from_fn(|i| column.min[i].max(bounds.min[i])),
                        max: std::array::from_fn(|i| column.max[i].min(bounds.max[i])),
                    });
                }
                continue;
            };
            for y in min[1].max(-64)..=max[1].min(319) {
                for z in min[2].max(cz * 16)..=max[2].min(cz * 16 + 15) {
                    for x in min[0].max(cx * 16)..=max[0].min(cx * 16 + 15) {
                        let Some(state) = chunk.block(x, y, z) else {
                            continue;
                        };
                        let Some(metadata) = registry.chunk_metadata(state) else {
                            continue;
                        };
                        let mut collision = &*metadata.collision;
                        if let Some(context) = context {
                            if *state.name() == world::farming::scaffold::ID {
                                collision = context.scaffold_boxes(state, y, collision);
                            } else if *state.name() == "minecraft:powder_snow" {
                                collision = context.powder_boxes(y);
                            }
                        }
                        for local in collision {
                            let target = local.translated([x as f64, y as f64, z as f64]);
                            if target.intersects(&bounds) {
                                boxes.push(target);
                            }
                        }
                    }
                }
            }
        }
    }
    boxes
}

fn has_new_collision(
    old: CollisionBox,
    destination: CollisionBox,
    shapes: &[CollisionBox],
) -> bool {
    let deflate = |body: CollisionBox| CollisionBox {
        min: body.min.map(|v| v + f64::from(1e-5_f32)),
        max: body.max.map(|v| v - f64::from(1e-5_f32)),
    };
    let old = deflate(old);
    let destination = deflate(destination);
    shapes
        .iter()
        .any(|shape| destination.intersects(shape) && !old.intersects(shape))
}

impl Player {
    fn movement_context(&self, feet: f64) -> MovementContext {
        MovementContext {
            feet,
            descending: self.motion.shift,
            leather_boots: self.inventory[36]
                .as_ref()
                .is_some_and(|item| item.id == "minecraft:leather_boots"),
            fall_distance: self.life.state.fall_distance,
            allow_unloaded: false,
        }
    }

    fn movement_obstacles(
        &self,
        view: &View,
        registry: &RegistrySnapshot,
        bounds: CollisionBox,
        feet: f64,
    ) -> Vec<CollisionBox> {
        let mut boxes = block_obstacles(view, registry, bounds, Some(self.movement_context(feet)));
        view.lid_obstacles(bounds, &mut boxes);
        boxes
    }

    fn step_height(&self) -> f32 {
        self.command_value(crate::attributes::Key::Step, f64::from(0.6f32)) as f32
    }

    pub(super) fn push_lids(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        // Service the pending position before applying any external movement.
        self.retry_teleport(session)?;
        let step = self.step_height();
        let mut changed = false;
        for (strip, delta) in session.slot.effects.shulker_pushes()? {
            if self.waiting
                || self.dead()
                || self.ride.is_some()
                || !self.client_load.ready()
                || self.life.controls.no_physics
                || self.abilities.mode == GameMode::Spectator
            {
                continue;
            }
            let body = self.geometry().body(self.pose.pos);
            if !body.intersects_entity(&strip) {
                continue;
            }
            let mut query = body.swept(delta);
            query.max[1] += f64::from(step);
            let mut shapes =
                self.movement_obstacles(&session.view, session.registry, query, body.min[1]);
            session
                .world
                .hull_obstacles(session.view.center, query, &mut shapes);
            session
                .world
                .shulker_obstacles(session.view.center, query, &mut shapes);
            session
                .world
                .border_obstacles(self.pose.pos, query, &mut shapes);
            let shift = move_with_step(body, delta, &shapes, self.pose.grounded, step);
            let next = std::array::from_fn(|i| self.pose.pos[i] + shift[i]);
            if next != self.pose.pos && allowed(next) {
                self.pose.pos = next;
                changed = true;
            }
        }
        let slot = session.slot;
        let mut bounce = None;
        slot.effects.piston_pushes(|sweep, budget| {
            if self.waiting
                || self.dead()
                || self.ride.is_some()
                || !self.client_load.ready()
                || self.life.controls.no_physics
                || self.abilities.mode == GameMode::Spectator
            {
                return Ok(());
            }
            let body = self.geometry().body(self.pose.pos);
            let mut velocity = bounce.unwrap_or([0.; 3]);
            if sweep.bounce(body, &mut velocity) {
                bounce = Some(velocity);
            }
            sweep.displace(body, self.pose.grounded, budget, |bounds, delta| {
                let mut query = bounds.swept(delta);
                query.max[1] += f64::from(step);
                let mut shapes = block_obstacles(
                    &session.view,
                    session.registry,
                    query,
                    Some(self.movement_context(bounds.min[1])),
                );
                session
                    .view
                    .piston_lid_obstacles(query, &mut shapes, sweep.movement);
                session
                    .world
                    .hull_obstacles(session.view.center, query, &mut shapes);
                session
                    .world
                    .shulker_obstacles(session.view.center, query, &mut shapes);
                session
                    .world
                    .border_obstacles(self.pose.pos, query, &mut shapes);
                let shift = move_with_step(bounds, delta, &shapes, self.pose.grounded, step);
                let next = std::array::from_fn(|i| self.pose.pos[i] + shift[i]);
                if !allowed(next) {
                    return Ok(bounds);
                }
                if let Some(v) = &mut bounce {
                    for axis in 0..3 {
                        if delta[axis] != 0. && (shift[axis] - delta[axis]).abs() > EPSILON {
                            v[axis] = 0.;
                        }
                    }
                }
                changed |= next != self.pose.pos;
                self.pose.pos = next;
                if delta[1] != 0. {
                    self.pose.grounded = delta[1] < 0. && (shift[1] - delta[1]).abs() > EPSILON;
                }
                Ok(bounds.translated(shift))
            })
        })?;
        if let Some(velocity) = bounce {
            // Slime changes the tracked velocity. Both logical sides run
            // piston movement, so no forced velocity packet to self.
            self.set_flight_motion(velocity);
            session.tracked_motion(velocity, false)?;
        }
        if changed {
            // The client simulates MoverType.SHULKER_BOX and PISTON too. Publishing
            // the same displacement needs no teleport or velocity packet.
            self.resolve_stance(session)?;
            session.refresh(self)?;
            self.confirm_pose(session.world);
        }
        Ok(())
    }

    pub(super) fn near_ground(&self, view: &View, registry: &RegistrySnapshot) -> io::Result<bool> {
        let body = self.geometry().body(self.pose.pos);
        let boxes = self.movement_obstacles(view, registry, body.swept([0., -1., 0.]), body.min[1]);
        Ok(!boxes.is_empty() && !boxes.iter().any(|shape| shape.intersects(&body)))
    }

    fn fail_move_allowed(
        &self,
        session: &Session<'_>,
        from: Pose,
        to: Pose,
        reason: FailMoveReason,
    ) -> io::Result<bool> {
        let log_warning = matches!(
            reason,
            FailMoveReason::MovedTooQuickly | FailMoveReason::MovedWrongly
        );
        let event = FailMove {
            player: session.slot.actor(),
            reason,
            from: self.last_move.unwrap_or_else(|| from.into()),
            to: to.into(),
            log_warning,
        };
        let mut decision = FailMoveDecision {
            allowed: false,
            log_warning,
        };
        if let Some(handler) = session.world.paper_events.fail_move.clone()
            && let Some(reply) = session.slot.on_owner(&session.world.live, move || handler(event))?
        {
            decision = reply;
        }
        if !decision.allowed && decision.log_warning {
            eprintln!(
                "Player {} failed movement ({reason:?}) from {:?} to {:?}",
                event.player.id, event.from.pos, event.to.pos
            );
        }
        Ok(decision.allowed)
    }

    fn moved_wrongly(&self, residual: [f64; 3], threshold: f64) -> bool {
        residual[0].powi(2) + residual[2].powi(2) > threshold
            && !matches!(
                self.abilities.mode,
                GameMode::Creative | GameMode::Spectator
            )
            && self.life.sleeping.is_none()
            && !self.life.changing_dimension
            && !self.attack.impulse.in_grace()
    }

    pub(super) fn checked_movement(
        &mut self,
        id: u32,
        requested: Pose,
        session: &Session<'_>,
    ) -> io::Result<bool> {
        let view = &session.view;
        let old = self.pose;
        self.motion.landing_collision = None;
        if !self.prepare_movement(id, requested) {
            self.motion.collision_below = false;
            return Ok(false);
        }
        let spectator = self.abilities.mode == GameMode::Spectator;
        let allow_unloaded = !spectator
            && requested.pos != old.pos
            && view.chunk(requested.chunk()).is_none();
        if allow_unloaded
            && !self.fail_move_allowed(session, old, requested, FailMoveReason::MovedIntoUnloadedChunk)?
        {
            self.begin_teleport(old.pos);
            return Ok(true);
        }
        let multiplier =
            self.speed_multiplier(session.level_time.rules(), session.movement_multiplier);
        if self.moved_too_quickly(requested, multiplier)
            && !self.fail_move_allowed(session, old, requested, FailMoveReason::MovedTooQuickly)?
        {
            self.begin_teleport(old.pos);
            return Ok(true);
        }
        self.motion.collision_below = false;
        if requested.pos == old.pos || spectator || self.life.controls.no_physics {
            self.pose = requested;
            return Ok(false);
        }
        let body = self.geometry().body(old.pos);
        let delta = std::array::from_fn(|i| requested.pos[i] - old.pos[i]);
        let mut query = body.swept(delta);
        let step = self.step_height();
        query.max[1] += f64::from(step);
        let mut context = self.movement_context(old.pos[1]);
        context.allow_unloaded = allow_unloaded;
        let shapes = collision_obstacles(session, old.pos, query, context, None);
        let moved = move_with_step(body, delta, &shapes, old.grounded, step);
        self.motion.collision_below = delta[1] < 0. && moved[1] > delta[1] + EPSILON;
        let residual = std::array::from_fn(|i| delta[i] - moved[i]);
        let wrong_rejected = self.moved_wrongly(residual, session.moved_wrongly_threshold)
            && !self.fail_move_allowed(session, old, requested, FailMoveReason::MovedWrongly)?;
        if (wrong_rejected || has_new_collision(body, body.translated(delta), &shapes))
            && !self.fail_move_allowed(session, old, requested, FailMoveReason::ClippedIntoBlock)?
        {
            self.begin_teleport(old.pos);
            return Ok(true);
        }
        if self.motion.collision_below {
            self.motion.landing_collision = Some((
                moved,
                [residual[0].abs() > EPSILON, residual[2].abs() > EPSILON],
            ));
        }
        self.pose = requested;
        Ok(false)
    }
}

use crate::play::roster::{PlayerGeometry, Stance};

impl Stance {
    pub(in crate::play) fn eye(self) -> f64 {
        f64::from(match self {
            Self::Sleeping => 0.2,
            Self::Crouching => 1.27,
            Self::Swimming | Self::SpinAttack | Self::FallFlying => 0.4,
            _ => 1.62_f32,
        })
    }

    #[cfg(test)]
    pub(in crate::play) fn body(self, [x, y, z]: [f64; 3]) -> CollisionBox {
        self.scaled(1.).body([x, y, z])
    }
}

impl Player {
    pub(super) fn geometry(&self) -> PlayerGeometry {
        self.motion.fixed_pose.unwrap_or(self.motion.stance).scaled(self.scale())
    }
}

impl PlayerGeometry {
    pub(in crate::play) fn eye(self) -> f64 {
        f64::from(self.stance.eye() as f32 * self.scale)
    }

    pub(in crate::play) fn dimensions(self) -> [f64; 2] {
        // LivingEntity.SLEEPING_DIMENSIONS changes width as well as height.
        let (width, height) = match self.stance {
            Stance::Dying => (0.2_f32, 0.2_f32),
            Stance::Sleeping => (0.2, 0.2),
            Stance::Crouching => (0.6, 1.5),
            Stance::Swimming | Stance::SpinAttack | Stance::FallFlying => (0.6, 0.6),
            _ => (0.6, 1.8),
        };
        [width, height].map(|value| f64::from(value * self.scale))
    }

    pub(in crate::play) fn body(self, [x, y, z]: [f64; 3]) -> CollisionBox {
        let [width, height] = self.dimensions();
        let radius = width * 0.5;
        CollisionBox {
            min: [x - radius, y, z - radius],
            max: [x + radius, y + height, z + radius],
        }
    }
}

#[derive(Default)]
pub(super) struct Movement {
    speed: validation::Speed,
    floating: Floating,
    pub collision_below: bool,
    pub landing_collision: Option<([f64; 3], [bool; 2])>,
    pub input: u8,
    pub shift: bool,
    pub sprint: bool,
    pub swimming: bool,
    // Entity.wasEyeInWater preserves the preceding eye-water sample; hazards
    // refresh it after the swim predicates run so entry never uses the
    // current tick's eye immersion.
    pub eye_in_water_previous: bool,
    pub stance: Stance,
    pub fixed_pose: Option<Stance>,
    pending_position: Option<(u32, i64)>,
    boots: boots::SoulSpeed,
    steps: steps::Steps,
    glide: glide::Glide,
    spin: Option<riptide::Spin>,
    pub liquid: Option<Liquid>,
}

#[derive(Clone, Copy)]
pub(super) enum Liquid {
    Water,
    Lava(f64),
}

impl Movement {
    pub(super) fn reset_flying_ticks(&mut self) {
        self.floating = Floating::default();
    }

    pub(super) fn flags(&self, burning: bool) -> u8 {
        u8::from(burning)
            | (u8::from(self.shift) << 1)
            | (u8::from(self.sprint) << 3)
            | (u8::from(self.swimming) << 4)
            | (u8::from(self.glide.active) << 7)
    }
    fn choose(&self, flying: bool, spinning: bool, free: impl Fn(Stance) -> bool) -> Stance {
        use Stance::*;
        if !free(Swimming) {
            return self.stance;
        }
        let desired = if self.swimming {
            Swimming
        } else if self.glide.active {
            FallFlying
        } else if spinning {
            SpinAttack
        } else if self.shift && !flying {
            Crouching
        } else {
            Standing
        };
        if free(desired) {
            desired
        } else if free(Crouching) {
            Crouching
        } else {
            // Forced crawling uses the prone pose without changing swimming.
            Swimming
        }
    }
}

impl Player {
    pub(super) fn input(&mut self, session: &mut Session<'_>, mut data: &[u8]) -> io::Result<()> {
        let [raw] = read(&mut data)?;
        end(data)?;
        let bits = raw & 0x7f;
        let changed = self.motion.input ^ bits;
        if changed != 0 {
            session.control(PlayerControl::Input(bits))?;
            if changed & 32 != 0 {
                let shift = bits & 32 != 0;
                if !session
                    .control(PlayerControl::ToggleSneak(shift))?
                    .cancelled
                    && self.client_load.ready()
                {
                    self.motion.shift = shift;
                }
            }
            self.motion.input = bits;
            self.resolve_stance(session)?;
        }
        if bits & 32 != 0 && session.world.parrots_stay() {
            self.release_shoulders(session)?;
        }
        Ok(())
    }

    pub(super) fn player_command(
        &mut self,
        session: &mut Session<'_>,
        mut data: &[u8],
    ) -> io::Result<()> {
        let id = varint(&mut data, 5)? as i32;
        let action = varint(&mut data, 5)?;
        let value = varint(&mut data, 5)? as i32;
        end(data)?;
        if id != session.slot.id || !self.client_load.ready() {
            return Ok(());
        }
        match action {
            1 | 2 if self.life.sleeping.is_some() => (),
            1 | 2 => {
                let sprinting = action == 1;
                if !session
                    .control(PlayerControl::ToggleSprint(sprinting))?
                    .cancelled
                {
                    self.motion.sprint = sprinting;
                }
            }
            0 => self.leave_bed(session, beds::Wake::Normal)?,
            3 => {
                if let Some(ride) = &self.ride {
                    ride.jump(session, value)?;
                }
            }
            4 => (), // AbstractHorse.handleStopJump
            5 => {
                if let Some(entity) = self.ride.as_ref().and_then(|ride| ride.equine_id()) {
                    self.open_horse(session, entity, true)?;
                } else {
                    self.open_ridden_boat(session)?;
                }
            }
            6 => self.try_glide(session)?,
            _ => return Err(invalid("unknown player command action")),
        }
        Ok(())
    }

    pub(super) fn review_swimming(
        &mut self,
        session: &Session<'_>,
        previous: bool,
    ) -> io::Result<()> {
        let swimming = self.motion.swimming;
        if swimming != previous
            && let Some(handler) = session.world.toggle_swim_events.clone()
        {
            let actor = session.slot.actor();
            if !session
                .slot
                .on_owner(&session.world.live, move || handler(actor, swimming))?
            {
                self.motion.swimming = previous;
            }
        }
        Ok(())
    }

    pub(super) fn resolve_stance(&mut self, session: &Session<'_>) -> io::Result<()> {
        if self.sleeping_pos().is_some() {
            self.motion.stance = Stance::Sleeping;
            return Ok(());
        }
        let pos = self.pose.pos;
        let scale = self.scale();
        let obstacles =
            if self.life.controls.no_physics || self.abilities.mode == GameMode::Spectator {
                Vec::new()
            } else {
                collision_obstacles(
                    session,
                    pos,
                    Stance::Standing.scaled(scale).body(pos),
                    self.movement_context(pos[1]),
                    self.ride.as_ref().map(|ride| ride.vehicle_id()),
                )
            };
        self.motion.stance = self.motion.choose(self.abilities.flying, self.life.flags & 4 != 0, |stance| {
            // Player.updatePlayerPose retains the swimming clearance gate,
            // then accepts a passenger's desired pose directly.
            if self.ride.is_some() && stance != Stance::Swimming {
                return true;
            }
            // Player.canPlayerFitWithinBlocksAndEntitiesWhen deflates the
            // pose bounds before checking clearance.
            let mut body = stance.scaled(scale).body(pos);
            body.min = body.min.map(|min| min + 1.0e-7);
            body.max = body.max.map(|max| max - 1.0e-7);
            !obstacles.iter().any(|shape| shape.intersects(&body))
        });
        Ok(())
    }

    /// ServerPlayer rounds to the nearest centimetre after narrowing to a float.
    pub(super) fn travel_exhaustion(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
        contact: &hazards::Contact,
    ) -> io::Result<()> {
        let [dx, dy, dz] = std::array::from_fn(|i| self.pose.pos[i] - old.pos[i]);
        if self.ride.is_some() || (dx == 0. && dy == 0. && dz == 0.) {
            return Ok(());
        }
        if !self.life.controls.silent {
            self.step_sounds(session, [dx, dy, dz], contact.water);
        }
        if self.pose.grounded
            && self.abilities.mode != GameMode::Spectator
            && let Some(velocity) = slime_step([dx, dy, dz], self.motion.shift)
        {
            let [x, y, z] = self.pose.pos;
            let below = [x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32];
            if session
                .view
                .block(below)
                .is_some_and(|s| *s.name() == "minecraft:slime_block")
            {
                // The client also runs stepOn. A fresh landing's vertical
                // reflection is handled separately by fall_on.
                self.set_flight_motion(velocity);
                session.tracked_motion(velocity, false)?;
            }
        }
        let (distance, scale, reason) = if contact.underwater || self.motion.swimming {
            (
                dx * dx + dy * dy + dz * dz,
                0.01f32,
                if self.motion.swimming {
                    "SWIM"
                } else {
                    "WALK_UNDERWATER"
                },
            )
        } else if contact.water {
            (dx * dx + dz * dz, 0.01, "WALK_ON_WATER")
        } else if attack::climbable(&session.view, self.pose.pos.map(|v| v.floor() as i32)) {
            if dy > 0. {
                self.stats.custom(
                    session,
                    "minecraft:climb_one_cm",
                    (dy * 100.).round() as i32,
                );
            }
            return Ok(());
        } else if self.motion.sprint && self.pose.grounded {
            (dx * dx + dz * dz, 0.1, "SPRINT")
        } else if self.pose.grounded {
            (
                dx * dx + dz * dz,
                0.,
                if self.motion.shift { "CROUCH" } else { "WALK" },
            )
        } else {
            if self.gliding() {
                let cm = ((dx * dx + dy * dy + dz * dz).sqrt() as f32 * 100.).round() as i32;
                self.stats.custom(session, "minecraft:aviate_one_cm", cm);
            } else {
                let cm = ((dx * dx + dz * dz).sqrt() as f32 * 100.).round() as i32;
                if cm > 25 {
                    self.stats.custom(session, "minecraft:fly_one_cm", cm);
                }
            }
            return Ok(());
        };
        let cm = (distance.sqrt() as f32 * 100.).round();
        if cm > 0. {
            let key = match reason {
                "SWIM" => "minecraft:swim_one_cm",
                "WALK_UNDERWATER" => "minecraft:walk_under_water_one_cm",
                "WALK_ON_WATER" => "minecraft:walk_on_water_one_cm",
                "SPRINT" => "minecraft:sprint_one_cm",
                "CROUCH" => "minecraft:crouch_one_cm",
                _ => "minecraft:walk_one_cm",
            };
            self.stats.custom(session, key, cm as i32);
            if self.vulnerable() && (scale > 0. || session.controls.is_some()) {
                self.exhaust(session, reason, scale * cm * 0.01)?;
            }
        }
        Ok(())
    }
}

fn slime_step([x, y, z]: [f64; 3], careful: bool) -> Option<[f64; 3]> {
    if careful || y.abs() >= 0.1 || (x == 0. && z == 0.) {
        return None;
    }
    let factor = 0.4 + y.abs() * 0.2;
    Some([x * factor, y, z * factor])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_clearance_checks_shulkers_and_the_world_border() -> io::Result<()> {
        use crate::commands::{Command, CommandSet};
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let server = crate::play::LocalServer::start(root.path(), 0, registry.clone())?;
        let world = &server.world;
        let profile = Profile {
            name: "Clearance".into(),
            id: [6; 16],
            properties: Vec::new(),
        };
        let slot = server.roster.reserve(world, &profile)?.unwrap();
        let (view, _) = world.watch(crate::play::CENTER)?;
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        let settings = PlaySettings::default();
        let session = Session::new(
            &mut conn,
            &registry,
            world,
            &slot,
            &server.time,
            &settings,
            view,
        );
        let mut player = Player::default();
        player.pose.pos = [40.5, 100., 40.5];
        player.abilities.mode = GameMode::Survival;
        player.resolve_stance(&session)?;
        assert_eq!(player.motion.stance, Stance::Standing);

        server.world_command("setblock 40 102 40 stone strict")?;
        let Command::Summon { entity, pos } = CommandSet::all()
            .parse(
                "summon shulker 40.5 101 40.5 {NoAI:1b,AttachFace:1b,Peek:0b}",
                player.pose.pos,
                &registry,
            )
            .unwrap()
        else {
            panic!("expected summon");
        };
        world.summon_command(&session.view, &entity, pos)?;
        player.resolve_stance(&session)?;
        assert_eq!(player.motion.stance, Stance::Swimming);

        server.world_command("worldborder center 40.5 40.5")?;
        server.world_command("worldborder set 4")?;
        player.pose.pos[0] = 42.8;
        player.resolve_stance(&session)?;
        assert_eq!(player.motion.stance, Stance::Swimming);
        player.pose.pos[0] = 42.6;
        player.resolve_stance(&session)?;
        assert_eq!(player.motion.stance, Stance::Standing);

        player.pose.pos[0] = 42.8;
        player.motion.stance = Stance::Swimming;
        player.abilities.mode = GameMode::Spectator;
        player.resolve_stance(&session)?;
        assert_eq!(player.motion.stance, Stance::Standing);
        drop(session);
        drop(slot);
        server.shutdown()
    }

    #[test]
    fn powder_snow_support_depends_on_boot_slot_previous_feet_and_fall() -> io::Result<()> {
        let mut player = Player::default();
        player.inventory[37] = Some(Item::new("leather_leggings", 1)?);
        assert!(player.movement_context(65.).powder_boxes(64).is_empty());
        player.inventory[36] = Some(Item::new("leather_boots", 1)?);
        player.life.state.fall_distance = 2.5;
        assert_eq!(
            player.movement_context(65.).powder_boxes(64)[0].max,
            [1.; 3]
        );
        assert!(player.movement_context(64.99).powder_boxes(64).is_empty());
        player.motion.shift = true;
        assert!(player.movement_context(65.).powder_boxes(64).is_empty());
        player.life.state.fall_distance = 2.5001;
        for boots in [player.inventory[36].take(), None] {
            player.inventory[36] = boots;
            let shape = player.movement_context(65.).powder_boxes(64)[0];
            assert_eq!(shape.max, [1., f64::from(0.9f32), 1.]);
        }
        Ok(())
    }

    #[test]
    fn scaffold_collision_uses_previous_feet_shift_and_lower_support() {
        use world::farming::scaffold;
        let stable = [CollisionBox {
            min: [0., 0.875, 0.],
            max: [1.; 3],
        }];
        let boxes = |feet, descending, distance, bottom| {
            MovementContext {
                feet,
                descending,
                ..Default::default()
            }
            .scaffold_boxes(&scaffold::state(distance, bottom, false), 64, &stable)
        };
        assert_eq!(boxes(65., false, 0, false), stable);
        assert_eq!(boxes(65. - 0.000001, false, 3, true), stable);
        assert!(boxes(64.9, false, 0, false).is_empty());
        assert!(boxes(65., true, 0, false).is_empty());
        assert!(boxes(65., true, 3, false).is_empty());
        assert!(boxes(65., true, 0, true).is_empty());
        assert!(boxes(63.99, false, 3, true).is_empty());
        let lower = [CollisionBox {
            min: [0.; 3],
            max: [1., 0.125, 1.],
        }];
        assert_eq!(boxes(65., true, 3, true), lower);
        assert_eq!(boxes(64.5, false, 7, true), lower);
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn movement_stops_at_the_unsubscribed_chunk_edge() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let (view, _) = world.watch(ChunkPos::new(0, 0))?;
        assert!(view.chunk(ChunkPos::new(2, 0)).is_some());
        assert!(view.chunk(ChunkPos::new(3, 0)).is_none());

        let body = CollisionBox::standing([47.5, 300., 8.]);
        assert!(obstacles(&view, &registry, body)?.is_empty());

        let movement = [1., 0., 0.];
        let mut swept = body.swept(movement);
        swept.max[1] += 0.6;
        let boxes = obstacles(&view, &registry, swept)?;
        assert_eq!(
            move_with_step(body, movement, &boxes, true, 0.6),
            [48. - body.max[0], 0., 0.]
        );

        drop(view);
        executor.shutdown().expect("world executor panicked");
        Ok(())
    }

    #[test]
    fn posture_fits_under_ceilings_and_swimming_does_not_require_a_sneak_key() {
        use Stance::*;
        let mut input = Movement::default();
        let free = |gap: f64| move |stance: Stance| stance.body([0.; 3]).max[1] <= gap;
        assert_eq!(input.choose(false, false, free(2.)), Standing);
        assert_eq!(input.choose(false, false, free(1.5)), Crouching);
        assert_eq!(input.choose(false, false, free(1.)), Swimming);
        assert_eq!(input.flags(false) & 0x10, 0);
        assert_eq!(input.choose(false, false, free(0.)), Standing);
        input.shift = true;
        assert_eq!(input.choose(false, false, free(2.)), Crouching);
        assert_eq!(input.choose(true, false, free(2.)), Standing);
        input.swimming = true;
        input.sprint = true;
        assert_eq!(input.choose(false, false, free(2.)), Swimming);
        assert_eq!(input.flags(true), 27);
    }
    #[test]
    fn slime_step_preserves_vertical_motion_and_respects_crouch() {
        assert_eq!(slime_step([1., 0., -2.], false), Some([0.4, 0., -0.8]));
        for y in [-0.05, 0.05] {
            let [x, vy, z] = slime_step([1., y, -1.], false).unwrap();
            assert!((x - 0.41).abs() < 1e-12 && z == -x && vy == y);
        }
        assert!(slime_step([1., -0.1, 0.], false).is_none());
        assert!(slime_step([1., 0., 0.], true).is_none());
    }
}


#[test]
fn fail_move_override_accepts_the_requested_pose_without_a_correction() -> io::Result<()> {
    use std::sync::{Arc, Mutex};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let settings = PlaySettings {
        paper_events: crate::play::PaperEvents {
            fail_move: Some(Arc::new({
                let seen = seen.clone();
                move |event: FailMove| {
                    let mut seen = seen.lock().unwrap();
                    seen.push(event);
                    Some(FailMoveDecision { allowed: seen.len() == 2, log_warning: false })
                }
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    super::containers::with_menu_session(&settings, |player, session| {
        let old = Pose { pos: [42.5, 100., 42.5], ..player.pose };
        let to = Pose { pos: [42.5, 124., 42.5], rotation: [30., 15.], ..old };
        player.pose = old;
        session.slot.stage(old, Default::default(), GameMode::Survival, Default::default());
        assert!(player.checked_movement(0, to, session)?);
        assert_eq!(player.pose.pos, old.pos);
        assert!(player.waiting);
        let correction = player.teleport;
        player.confirm_teleport();
        assert!(!player.checked_movement(0, to, session)?);
        assert_eq!(player.pose.pos, to.pos);
        assert_eq!(player.pose.rotation, to.rotation);
        assert_eq!(player.teleport, correction);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        for event in seen.iter() {
            assert_eq!(event.player.id, session.slot.id);
            assert_eq!(event.reason, FailMoveReason::MovedTooQuickly);
            assert!(event.log_warning);
            assert_eq!(event.from, PlayerLocation::from(old));
            assert_eq!(event.to, PlayerLocation::from(to));
        }
        Ok(())
    })
}

#[test]
fn movement_tolerates_small_horizontal_residuals_and_checks_new_collisions_independently() {
    let mut player = Player::default();
    player.abilities.mode = GameMode::Survival;
    let threshold = 0.0625;
    assert!(!player.moved_wrongly([0.25, 90., 0.], threshold));
    assert!(player.moved_wrongly([0.2, 0., 0.2], threshold));
    assert!(!player.moved_wrongly([0.2, 0., 0.2], 0.125));
    for mode in [GameMode::Creative, GameMode::Spectator] {
        player.abilities.mode = mode;
        assert!(!player.moved_wrongly([1., 0., 0.], threshold));
    }
    player.abilities.mode = GameMode::Survival;
    player.life.changing_dimension = true;
    assert!(!player.moved_wrongly([1., 0., 0.], threshold));
    player.life.changing_dimension = false;
    player.attack.impulse.explosion(Some([0.; 3]));
    assert!(!player.moved_wrongly([1., 0., 0.], threshold));
    player.attack.impulse.advance(40);
    assert!(player.moved_wrongly([1., 0., 0.], threshold));
    player.attack.impulse.clear();
    player.attack.impulse.grant(10);
    assert!(!player.moved_wrongly([1., 0., 0.], threshold));
    player.attack.impulse.advance(10);
    assert!(player.moved_wrongly([1., 0., 0.], threshold));

    let body = CollisionBox {
        min: [0.; 3],
        max: [0.6, 1.8, 0.6],
    };
    let wall = CollisionBox {
        min: [0.9, 0., 0.],
        max: [1., 2., 1.],
    };
    let moved = move_with_step(body, [0.5, 0., 0.], &[wall], false, 0.);
    assert!(!player.moved_wrongly([0.5 - moved[0], 0., 0.], threshold));
    assert!(has_new_collision(
        body,
        body.translated([0.5, 0., 0.]),
        &[wall]
    ));
    assert!(!has_new_collision(
        body,
        body.translated([1.1, 0., 0.]),
        &[wall]
    ));
    let overlapping = body.translated([0.5, 0., 0.]);
    assert!(!has_new_collision(
        overlapping,
        overlapping.translated([0.1, 0., 0.]),
        &[wall]
    ));
}
