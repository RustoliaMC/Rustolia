use super::super::super::math::rot_lerp;
use super::{BlockPos, MinecartBehavior, MinecartInterpolation, MinecartStep, Vec3};

const EPSILON: f64 = 1.0e-5_f32 as f64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RailShape {
    NorthSouth,
    EastWest,
    AscendingEast,
    AscendingWest,
    AscendingNorth,
    AscendingSouth,
    SouthEast,
    SouthWest,
    NorthWest,
    NorthEast,
}

impl RailShape {
    pub fn exits(self) -> (Vec3, Vec3) {
        let north = Vec3::new(0., 0., -0.5);
        let south = Vec3::new(0., 0., 0.5);
        let west = Vec3::new(-0.5, 0., 0.);
        let east = Vec3::new(0.5, 0., 0.);
        let down = Vec3::new(0., -0.5, 0.);
        match self {
            Self::NorthSouth => (north, south),
            Self::EastWest => (west, east),
            Self::AscendingEast => (west + down, east),
            Self::AscendingWest => (west, east + down),
            Self::AscendingNorth => (north, south + down),
            Self::AscendingSouth => (north + down, south),
            Self::SouthEast => (south, east),
            Self::SouthWest => (south, west),
            Self::NorthWest => (north, west),
            Self::NorthEast => (north, east),
        }
    }

    fn downhill(self) -> Vec3 {
        match self {
            Self::AscendingEast => Vec3::new(-1., 0., 0.),
            Self::AscendingWest => Vec3::new(1., 0., 0.),
            Self::AscendingNorth => Vec3::new(0., 0., 1.),
            Self::AscendingSouth => Vec3::new(0., 0., -1.),
            _ => Vec3::ZERO,
        }
    }

    pub fn is_slope(self) -> bool {
        self.downhill() != Vec3::ZERO
    }

    pub fn descending(self, movement: Vec3) -> bool {
        movement.dot(self.downhill()) > 0.
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RailKind {
    Normal,
    Powered { powered: bool },
    Activator { powered: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rail {
    pub shape: RailShape,
    pub kind: RailKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinecartSettings {
    pub speed_rule: i32,
    pub max_speed_override: Option<f64>,
    pub slow_when_empty: bool,
    pub friction_disabled: bool,
    pub derailed_multiplier: Vec3,
    pub flying_multiplier: Vec3,
}

impl Default for MinecartSettings {
    fn default() -> Self {
        let air_drag = f64::from(0.95_f32);
        Self {
            speed_rule: 8,
            max_speed_override: None,
            slow_when_empty: true,
            friction_disabled: false,
            derailed_multiplier: Vec3::new(0.5, 0.5, 0.5),
            flying_multiplier: Vec3::new(air_drag, air_drag, air_drag),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minecart {
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub first_tick: bool,
    pub alive: bool,
    pub on_rails: bool,
    pub on_ground: bool,
    pub in_water: bool,
    pub no_gravity: bool,
    pub flipped: bool,
    pub occupied: bool,
    pub rideable: bool,
    pub horizontal_collision: bool,
    pub vertical_collision: bool,
    pub fall_distance: f64,
    pub rider_move_intent: Option<Vec3>,
    pub settings: MinecartSettings,
}

impl Default for Minecart {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            first_tick: true,
            alive: true,
            on_rails: false,
            on_ground: false,
            in_water: false,
            no_gravity: false,
            flipped: false,
            occupied: false,
            rideable: true,
            horizontal_collision: false,
            vertical_collision: false,
            fall_distance: 0.,
            rider_move_intent: None,
            settings: MinecartSettings::default(),
        }
    }
}

impl Minecart {
    pub fn step(self, weight: f32) -> MinecartStep {
        MinecartStep {
            position: self.position,
            movement: self.velocity,
            yaw: self.yaw,
            pitch: self.pitch,
            weight,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollisionKind {
    Player,
    IronGolem,
    Minecart,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollisionEntity {
    pub id: u128,
    pub kind: CollisionKind,
    pub passenger: bool,
    pub passenger_of_cart: bool,
    pub same_vehicle: bool,
    pub pushable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollisionAction {
    Pickup,
    Push,
}

pub trait MinecartWorld {
    fn rail_at(&self, position: BlockPos) -> Option<Rail>;

    /// Applies base entity movement and updates position, ground, and collision flags.
    fn move_cart(&mut self, cart: &mut Minecart, delta: Vec3);

    fn is_redstone_conductor(&self, _position: BlockPos) -> bool {
        false
    }

    fn activate(&mut self, _cart: &mut Minecart, _position: BlockPos, _powered: bool) {}

    fn apply_block_effects(&mut self, _cart: &mut Minecart) {}

    /// Variant-specific carts may adjust the input before the common slowdown.
    fn before_natural_slowdown(&mut self, _cart: &Minecart, movement: Vec3) -> Vec3 {
        movement
    }

    /// Gives variant-specific carts a chance to modify the common speed cap.
    fn cap_track_speed(&self, _cart: &Minecart, capability: f64) -> f64 {
        capability
    }

    /// Query entities intersecting the cart bounding box, inflated per axis.
    /// With `pushable_by_cart`, the world also applies team and spectator filters.
    fn collision_entities(
        &mut self,
        _cart: &Minecart,
        _inflate: Vec3,
        _pushable_by_cart: bool,
    ) -> Vec<CollisionEntity> {
        Vec::new()
    }

    fn allow_collision(
        &mut self,
        _cart: &Minecart,
        _entity: CollisionEntity,
        _action: CollisionAction,
    ) -> bool {
        true
    }

    fn pickup(&mut self, _cart: &mut Minecart, _entity: CollisionEntity) -> bool {
        false
    }

    fn push(&mut self, _cart: &mut Minecart, _entity: CollisionEntity) {}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackIteration {
    pub movement_left: f64,
    pub first_iteration: bool,
    pub has_gained_slope_speed: bool,
    pub has_halted: bool,
    pub has_boosted: bool,
}

impl Default for TrackIteration {
    fn default() -> Self {
        Self {
            movement_left: 0.,
            first_iteration: true,
            has_gained_slope_speed: false,
            has_halted: false,
            has_boosted: false,
        }
    }
}

impl TrackIteration {
    pub fn should_iterate(self) -> bool {
        self.first_iteration || self.movement_left.is_finite() && self.movement_left > EPSILON
    }
}

#[derive(Clone, Debug, Default)]
pub struct NewMinecartBehavior {
    pub cart: Minecart,
    pub lerp_steps: Vec<MinecartStep>,
    pub interpolation: MinecartInterpolation,
}

impl NewMinecartBehavior {
    pub const POS_ROT_LERP_TICKS: i32 = MinecartInterpolation::TICKS;
    pub const ON_RAIL_Y_OFFSET: f64 = 0.1;
    pub const OPPOSING_SLOPES_REST_AT_SPEED_THRESHOLD: f64 = 0.005;
    // A legal 1000 blocks/second cap needs fewer than 100 steps per tick.
    pub const MAX_TRACK_ITERATIONS: usize = 256;

    pub fn new(cart: Minecart) -> Self {
        Self {
            cart,
            ..Self::default()
        }
    }

    pub fn max_speed(&self) -> f64 {
        let settings = self.cart.settings;
        let water_factor = if self.cart.in_water { 0.5 } else { 1. };
        let speed = settings.max_speed_override.map_or_else(
            || f64::from(settings.speed_rule) * water_factor / 20.,
            |speed| speed * water_factor,
        );
        if speed.is_finite() { speed.max(0.) } else { 0. }
    }

    pub fn slowdown_factor(&self) -> f64 {
        if self.cart.settings.friction_disabled {
            1.
        } else if self.cart.occupied || !self.cart.settings.slow_when_empty {
            0.997
        } else {
            0.975
        }
    }

    pub fn rail_position(&self, world: &impl MinecartWorld) -> BlockPos {
        let current = BlockPos::containing(self.cart.position);
        let below = BlockPos::containing(Vec3::new(
            self.cart.position.x,
            self.cart.position.y - Self::ON_RAIL_Y_OFFSET - EPSILON,
            self.cart.position.z,
        ));
        if world.rail_at(below).is_some() {
            below
        } else {
            current
        }
    }

    fn guard_velocity(&mut self) {
        if !self.cart.velocity.length_squared().is_finite() {
            self.cart.velocity = Vec3::ZERO;
        }
    }

    pub fn tick_server(&mut self, world: &mut impl MinecartWorld) {
        if !self.cart.position.is_finite() {
            self.cart.velocity = Vec3::ZERO;
            return;
        }
        self.guard_velocity();
        if self.cart.first_tick {
            let pos = self.rail_position(world);
            let rail = world.rail_at(pos);
            self.cart.on_rails = rail.is_some();
            if let Some(rail) = rail {
                self.adjust_to_rails(pos, rail.shape, true);
            }
            self.cart.first_tick = false;
        }
        if !self.cart.no_gravity {
            self.cart.velocity.y -= if self.cart.in_water { 0.005 } else { 0.04 };
        }
        self.move_along_track(world);
    }

    pub fn tick_client(&mut self, world: &impl MinecartWorld) {
        if let Some(step) = self.interpolation.tick(self.cart.step(0.)) {
            self.cart.position = step.position;
            self.cart.velocity = step.movement;
            self.cart.pitch = step.pitch;
            self.cart.yaw = step.yaw;
        }
        self.cart.on_rails = world.rail_at(self.rail_position(world)).is_some();
    }

    pub fn adjust_to_rails(&mut self, pos: BlockPos, shape: RailShape, instant: bool) {
        let (exit0, exit1) = shape.exits();
        let mut outward = exit0.horizontal();
        let mut inward = exit1.horizontal();
        let velocity = self.cart.velocity;
        if velocity.length() > EPSILON && velocity.dot(outward) < velocity.dot(inward)
            || shape.descending(inward)
        {
            std::mem::swap(&mut outward, &mut inward);
        }
        let old = self.cart.position;
        let center = pos.bottom_center();
        let mut yaw = yaw_along(outward);
        let difference = exit1 - exit0;
        let mut projected = if difference.x != 0. && difference.z != 0. {
            let from_exit = old - center - exit0;
            let travel = difference * (difference.dot(from_exit) / difference.length_squared());
            yaw = yaw_along(travel);
            center + exit0 + travel
        } else {
            Vec3::new(
                if difference.z != 0. { center.x } else { old.x },
                center.y,
                if difference.x != 0. { center.z } else { old.z },
            )
        };
        let pitch = if shape.is_slope() {
            projected.y += (center + inward - projected).length() + Self::ON_RAIL_Y_OFFSET;
            if self.cart.flipped { 45. } else { -45. }
        } else {
            projected.y += Self::ON_RAIL_Y_OFFSET;
            0.
        };
        self.cart.position = projected;
        self.set_rotation(yaw + if self.cart.flipped { 180. } else { 0. }, pitch);
        let distance = (projected - old).length();
        if distance > 0. {
            self.lerp_steps
                .push(self.cart.step(if instant { 0. } else { distance as f32 }));
        }
    }

    fn set_rotation(&mut self, mut yaw: f32, mut pitch: f32) {
        if (175. ..=185.).contains(&(yaw - self.cart.yaw).abs()) {
            self.cart.flipped = !self.cart.flipped;
            yaw -= 180.;
            pitch *= -1.;
        }
        self.cart.pitch = pitch.clamp(-45., 45.) % 360.;
        self.cart.yaw = yaw % 360.;
    }

    pub fn move_along_track(&mut self, world: &mut impl MinecartWorld) {
        if !self.cart.position.is_finite() {
            self.cart.velocity = Vec3::ZERO;
            return;
        }
        let mut iteration = TrackIteration::default();
        let mut old_position = self.cart.position;
        for _ in 0..Self::MAX_TRACK_ITERATIONS {
            if !iteration.should_iterate() || !self.cart.alive {
                return;
            }
            self.guard_velocity();
            let initial = self.cart.velocity;
            let pos = self.rail_position(world);
            let rail = world.rail_at(pos);
            if self.cart.on_rails != rail.is_some() {
                self.cart.on_rails = rail.is_some();
                if let Some(rail) = rail {
                    self.adjust_to_rails(pos, rail.shape, false);
                }
            }
            if let Some(rail) = rail {
                self.cart.fall_distance = 0.;
                old_position = self.cart.position;
                if let RailKind::Activator { powered } = rail.kind {
                    world.activate(&mut self.cart, pos, powered);
                }
                let next = self.calculate_track_speed(
                    world,
                    initial.horizontal(),
                    &mut iteration,
                    pos,
                    rail,
                );
                let speed = next.horizontal().length();
                if iteration.first_iteration {
                    iteration.movement_left = speed;
                } else {
                    iteration.movement_left += speed - initial.horizontal().length();
                }
                self.cart.velocity = next;
                iteration.movement_left =
                    self.step_along_track(world, pos, rail.shape, iteration.movement_left);
            } else {
                self.come_off_track(world);
                iteration.movement_left = 0.;
            }
            let delta = self.cart.position - old_position;
            let length = delta.length();
            if length > EPSILON {
                self.update_rotation(delta);
                self.lerp_steps
                    .push(self.cart.step(length.min(self.max_speed()) as f32));
            } else if initial.horizontal().length_squared() > 0. {
                self.lerp_steps.push(self.cart.step(1.));
            }
            if length > EPSILON || iteration.first_iteration {
                world.apply_block_effects(&mut self.cart);
                world.apply_block_effects(&mut self.cart);
                self.guard_velocity();
            }
            iteration.first_iteration = false;
        }
        if iteration.should_iterate() {
            self.cart.velocity = Vec3::ZERO;
        }
    }

    fn update_rotation(&mut self, delta: Vec3) {
        if delta.horizontal().length_squared() <= EPSILON {
            if !self.cart.on_rails {
                self.cart.pitch = if self.cart.on_ground {
                    0.
                } else {
                    rot_lerp(0.2, self.cart.pitch, 0.)
                };
            }
            return;
        }
        let mut yaw = yaw_along(delta);
        let mut pitch = if self.cart.on_ground && !self.cart.on_rails {
            0.
        } else {
            90. - (delta.horizontal().length().atan2(delta.y) * 180. / std::f64::consts::PI) as f32
        };
        if self.cart.flipped {
            yaw += 180.;
            pitch *= -1.;
        }
        self.set_rotation(yaw, pitch);
    }

    pub fn calculate_slope_speed(&self, movement: Vec3, shape: RailShape) -> Vec3 {
        let mut slide = 0.0078125_f64.max(movement.horizontal().length() * 0.02);
        if self.cart.in_water {
            slide *= 0.2;
        }
        movement + shape.downhill() * slide
    }

    fn calculate_track_speed(
        &self,
        world: &mut impl MinecartWorld,
        mut movement: Vec3,
        iteration: &mut TrackIteration,
        pos: BlockPos,
        rail: Rail,
    ) -> Vec3 {
        if !iteration.has_gained_slope_speed {
            let sloped = self.calculate_slope_speed(movement, rail.shape);
            if horizontal_speed_changed(movement, sloped) {
                iteration.has_gained_slope_speed = true;
                movement = sloped;
            }
        }
        if iteration.first_iteration
            && let Some(intent) = self.cart.rider_move_intent
        {
            let rider = intent.normalized();
            if rider.length_squared() > 0. && movement.horizontal().length_squared() < 0.01 {
                let moved = movement + rider.horizontal().normalized() * 0.001;
                if horizontal_speed_changed(movement, moved) {
                    iteration.has_halted = true;
                    movement = moved;
                }
            }
        }
        if !iteration.has_halted && rail.kind == (RailKind::Powered { powered: false }) {
            let halted = if movement.length() < 0.03 {
                Vec3::ZERO
            } else {
                movement * 0.5
            };
            if horizontal_speed_changed(movement, halted) {
                iteration.has_halted = true;
                movement = halted;
            }
        }
        if iteration.first_iteration {
            movement = world
                .before_natural_slowdown(&self.cart, movement)
                .horizontal()
                * self.slowdown_factor();
            if self.cart.in_water {
                movement = movement * f64::from(0.95_f32);
            }
            let length = movement.length();
            if length > 0. {
                let cap = world.cap_track_speed(&self.cart, self.max_speed());
                movement = movement.normalized()
                    * length.min(if cap.is_finite() { cap.max(0.) } else { 0. });
            }
        }
        if !iteration.has_boosted && rail.kind == (RailKind::Powered { powered: true }) {
            let speed = movement.length();
            let boosted = if speed > 0.01 {
                movement.normalized() * (speed + 0.06)
            } else {
                let direction = Self::redstone_direction(world, pos, rail.shape);
                if direction.length_squared() > 0. {
                    direction * (speed + 0.2)
                } else {
                    movement
                }
            };
            if horizontal_speed_changed(movement, boosted) {
                iteration.has_boosted = true;
                movement = boosted;
            }
        }
        if movement.length_squared().is_finite() {
            movement
        } else {
            Vec3::ZERO
        }
    }

    fn redstone_direction(world: &impl MinecartWorld, pos: BlockPos, shape: RailShape) -> Vec3 {
        let axis = match shape {
            RailShape::EastWest => BlockPos(1, 0, 0),
            RailShape::NorthSouth => BlockPos(0, 0, 1),
            _ => return Vec3::ZERO,
        };
        let unit = Vec3::new(f64::from(axis.0), 0., f64::from(axis.2));
        if world.is_redstone_conductor(pos.offset(-axis.0, 0, -axis.2)) {
            unit
        } else if world.is_redstone_conductor(pos.offset(axis.0, 0, axis.2)) {
            unit * -1.
        } else {
            Vec3::ZERO
        }
    }

    pub fn step_along_track(
        &mut self,
        world: &mut impl MinecartWorld,
        pos: BlockPos,
        shape: RailShape,
        mut movement_left: f64,
    ) -> f64 {
        if !movement_left.is_finite() || movement_left < EPSILON {
            return 0.;
        }
        self.guard_velocity();
        let old = self.cart.position;
        let mut movement = self.cart.velocity.horizontal();
        let speed = movement.length();
        if speed < EPSILON {
            self.cart.velocity = Vec3::ZERO;
            return 0.;
        }

        let (exit0, exit1) = shape.exits();
        let mut outward = exit0.horizontal();
        let inward = exit1.horizontal();
        if movement.dot(outward) < movement.dot(inward) {
            outward = inward;
        }
        let hill = shape.is_slope();
        let mut end = pos.bottom_center()
            + outward
            + Vec3::new(0., Self::ON_RAIL_Y_OFFSET, 0.)
            + outward.normalized() * EPSILON;
        if hill && !shape.descending(movement) {
            end.y += 1.;
        }
        let toward_end = (end - old).normalized();
        let horizontal = toward_end.horizontal().length();
        if horizontal == 0. || !horizontal.is_finite() {
            self.cart.velocity = Vec3::ZERO;
            return 0.;
        }
        movement = toward_end * (speed / horizontal);
        if !movement.length_squared().is_finite() {
            self.cart.velocity = Vec3::ZERO;
            return 0.;
        }
        let length_factor = if hill {
            f64::from(std::f32::consts::SQRT_2)
        } else {
            1.
        };
        let intended = old + movement.normalized() * (movement_left * length_factor);
        if !intended.is_finite() {
            self.cart.velocity = Vec3::ZERO;
            return 0.;
        }
        let next = if (end - old).length_squared() <= (intended - old).length_squared() {
            movement_left = (end - intended).horizontal().length();
            end
        } else {
            movement_left = 0.;
            intended
        };
        self.move_with_collisions(world, next - old);
        if hill {
            if let Some(new_rail) = world.rail_at(BlockPos::containing(next))
                && self.cart.velocity.length_squared()
                    < Self::OPPOSING_SLOPES_REST_AT_SPEED_THRESHOLD
                && new_rail.shape.is_slope()
                && shape.descending(self.cart.velocity)
                && !new_rail.shape.descending(self.cart.velocity)
            {
                self.cart.velocity = Vec3::ZERO;
                return 0.;
            }
            let distance = (end - self.cart.position).horizontal().length();
            let projected_y = end.y
                + if shape.descending(movement) {
                    distance
                } else {
                    -distance
                };
            if self.cart.position.y < projected_y {
                self.cart.position.y = projected_y;
            }
        }
        if (self.cart.position - old).length() < EPSILON && (next - old).length() > EPSILON {
            self.cart.velocity = Vec3::ZERO;
            0.
        } else {
            self.cart.velocity = movement;
            movement_left
        }
    }

    fn come_off_track(&mut self, world: &mut impl MinecartWorld) {
        let cap = world.cap_track_speed(&self.cart, self.max_speed());
        let cap = if cap.is_finite() { cap.max(0.) } else { 0. };
        self.cart.velocity.x = self.cart.velocity.x.clamp(-cap, cap);
        self.cart.velocity.z = self.cart.velocity.z.clamp(-cap, cap);
        if self.cart.on_ground {
            self.cart.velocity = self
                .cart
                .velocity
                .multiply(self.cart.settings.derailed_multiplier);
        }
        self.guard_velocity();
        self.move_with_collisions(world, self.cart.velocity);
        if !self.cart.on_ground {
            self.cart.velocity = self
                .cart
                .velocity
                .multiply(self.cart.settings.flying_multiplier);
            self.guard_velocity();
        }
    }

    fn move_with_collisions(&mut self, world: &mut impl MinecartWorld, delta: Vec3) {
        let target = self.cart.position + delta;
        world.move_cart(&mut self.cart, delta);
        if self.push_and_pickup_entities(world) {
            let remaining = target - self.cart.position;
            world.move_cart(&mut self.cart, remaining);
        }
    }

    pub fn pickup_entities(&mut self, world: &mut impl MinecartWorld) -> bool {
        if !self.cart.rideable || self.cart.occupied {
            return false;
        }
        let entities = world.collision_entities(&self.cart, Vec3::new(0.2, 0., 0.2), true);
        for entity in entities {
            if !self.cart.occupied
                && entity.kind == CollisionKind::Other
                && !entity.passenger
                && world.allow_collision(&self.cart, entity, CollisionAction::Pickup)
                && world.pickup(&mut self.cart, entity)
            {
                return true;
            }
        }
        false
    }

    pub fn push_entities(&mut self, world: &mut impl MinecartWorld) -> bool {
        let entities = world.collision_entities(
            &self.cart,
            Vec3::new(1.0e-7, 1.0e-7, 1.0e-7),
            self.cart.rideable,
        );
        let mut pushed = false;
        for entity in entities {
            let eligible = if self.cart.rideable {
                entity.kind != CollisionKind::Other || self.cart.occupied || entity.passenger
            } else {
                !entity.passenger_of_cart
                    && entity.pushable
                    && entity.kind == CollisionKind::Minecart
            };
            let bypass_event = self.cart.rideable && entity.same_vehicle;
            if eligible
                && (bypass_event
                    || world.allow_collision(&self.cart, entity, CollisionAction::Push))
            {
                world.push(&mut self.cart, entity);
                pushed = true;
            }
        }
        pushed
    }

    pub fn push_and_pickup_entities(&mut self, world: &mut impl MinecartWorld) -> bool {
        let picked_up = self.pickup_entities(world);
        if !self.cart.horizontal_collision && !self.cart.vertical_collision {
            return false;
        }
        let pushed = self.push_entities(world);
        picked_up && !pushed
    }
}

impl<W: MinecartWorld> MinecartBehavior<W> for NewMinecartBehavior {
    fn cart(&self) -> &Minecart {
        &self.cart
    }

    fn cart_mut(&mut self) -> &mut Minecart {
        &mut self.cart
    }

    fn tick(&mut self, world: &mut W) {
        self.tick_server(world);
    }

    fn move_along_track(&mut self, world: &mut W) {
        Self::move_along_track(self, world);
    }

    fn step_along_track(
        &mut self,
        world: &mut W,
        pos: BlockPos,
        shape: RailShape,
        movement_left: f64,
    ) -> f64 {
        Self::step_along_track(self, world, pos, shape, movement_left)
    }

    fn push_and_pickup_entities(&mut self, world: &mut W) -> bool {
        Self::push_and_pickup_entities(self, world)
    }

    fn max_speed(&self) -> f64 {
        Self::max_speed(self)
    }

    fn slowdown_factor(&self) -> f64 {
        Self::slowdown_factor(self)
    }
}

fn horizontal_speed_changed(previous: Vec3, next: Vec3) -> bool {
    previous.horizontal().length_squared() != next.horizontal().length_squared()
}

fn yaw_along(direction: Vec3) -> f32 {
    180. - (direction.z.atan2(direction.x) * 180. / std::f64::consts::PI) as f32
}
