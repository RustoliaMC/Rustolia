//! Item entities for region-owned simulation. The owner supplies a read-only
//! block view for each tick, coordinates cross-region transfers and publishes
//! snapshots. All interactions with live state require exclusive access.
pub(crate) mod contact;
pub(crate) mod hazard;
mod merge;
pub use merge::merge_neighbors;
pub(crate) use merge::merge_tracking_removals;
pub(crate) mod motion;
mod save;
pub(crate) mod wire;

pub use wire::{
    ADD_ENTITY, ENTITY_POSITION_SYNC, REMOVE_ENTITIES, SET_ENTITY_DATA, SET_ENTITY_MOTION,
    TAKE_ITEM_ENTITY,
};

use crate::auxiliary::EntityPose;
use crate::menu::{self, Inventory};
use crate::nbt::Compound;
use crate::physics::PickupArea;
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::region::ChunkPos;
use crate::registry::{CollisionBox, RegistrySnapshot};
use std::io;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropSettings {
    pub despawn_rate: i32,
    pub merge_radius: f64,
    pub only_merge_horizontally: bool,
    pub fix_items_merging_through_walls: bool,
    /// Canvas's itemEntitiesWaitTwoSecondsForMergeCheckAlways.
    pub always_wait_for_merge: bool,
    /// Canvas's itemEntityVelocityOnDeathFactor.
    pub death_velocity_factor: f64,
    pub explosion_immune: bool,
    pub lightning_immune: bool,
    pub mc206922: bool,
    pub min_y: i32,
}

impl Default for DropSettings {
    fn default() -> Self {
        Self {
            despawn_rate: 6000,
            merge_radius: 0.5,
            only_merge_horizontally: false,
            fix_items_merging_through_walls: false,
            always_wait_for_merge: false,
            death_velocity_factor: 1.0,
            explosion_immune: false,
            lightning_immune: false,
            mc206922: false,
            min_y: -64,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropTick {
    pub moved: bool,
    pub merge_due: bool,
    pub needs_sync: bool,
    pub removed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thrower {
    pub uuid: [u8; 16],
    pub pos: [f64; 3],
    /// Yaw and pitch in degrees.
    pub rotation: [f32; 2],
    pub eye_height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroundItem {
    /// Runtime-only insertion rank in the current Moonrise section.
    pub(crate) event_data: crate::auxiliary::EventData,
    pub(crate) pickup_order: u64,
    id: i32,
    uuid: [u8; 16],
    item: Option<Item>,
    resistance: Option<Arc<[String]>>,
    pose: EntityPose,
    pub(crate) portal_cooldown: i32,
    ticks: i32,
    hints: wire::MotionHints,
    ticks_lived: i32,
    age: i32,
    pub(crate) health: i16,
    fire_ticks: i32,
    fire_override: Option<bool>,
    silent: bool,
    pub(crate) on_fire: bool,
    pub(crate) hits: u32,
    pickup_delay: i16,
    can_mob_pickup: bool,
    event_dimension: Option<crate::level::BuiltinDimension>,
    thrower: Option<[u8; 16]>,
    target: Option<[u8; 16]>,
    invulnerable: bool,
    invulnerable_time: i32,
    no_gravity: bool,
    friction: Option<bool>,
    source: Option<Arc<Compound>>,
}

/// Explicit plugin changes to the pickup state of a dropped item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PickupEdits {
    pub delay: Option<i16>,
    pub owner: Option<Option<[u8; 16]>>,
    pub thrower: Option<Option<[u8; 16]>>,
    pub mobs: Option<bool>,
}

pub(crate) fn stack_limit(item: &Item, registry: &RegistrySnapshot) -> io::Result<u8> {
    let metadata = item
        .metadata(registry)
        .ok_or_else(|| invalid("unknown dropped item"))?;
    if !metadata.enabled
        || item.id == "minecraft:air"
        || !(1..=metadata.max_stack_size).contains(&item.count)
        || !menu::supported_with_registry(item, registry)
        || (item.components().get("minecraft:damage").is_some()
            && (metadata.max_damage == 0 || item.damage() > metadata.max_damage))
    {
        return Err(invalid(
            "unsupported dropped item count, features or components",
        ));
    }
    Ok(metadata.max_stack_size)
}

fn same_stack(a: &Item, b: &Item) -> bool {
    a.id == b.id && a.components() == b.components()
}

impl GroundItem {
    pub fn new(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        pos: [f64; 3],
        motion: [f64; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let pose = EntityPose {
            pos,
            motion,
            ..Default::default()
        };
        pose.validate()?;
        stack_limit(&item, registry)?;
        Ok(Self {
            pickup_order: id as u64,
            event_data: crate::auxiliary::EventData::new(id, uuid),
            id,
            uuid,
            resistance: item.resolved_resistance(registry)?,
            item: Some(item),
            pose,
            portal_cooldown: 0,
            ticks: 0,
            hints: Default::default(),
            ticks_lived: 0,
            age: 0,
            health: 5,
            fire_ticks: 0,
            fire_override: None,
            silent: false,
            on_fire: false,
            hits: 0,
            pickup_delay: 0,
            can_mob_pickup: true,
            event_dimension: None,
            thrower: None,
            target: None,
            invulnerable: false,
            invulnerable_time: 0,
            no_gravity: false,
            friction: None,
            source: None,
        })
    }

    /// A deliberate, forward throw. The thrower receives credit but does
    /// not gain exclusive pickup rights.
    pub fn player_throw(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        player: Thrower,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        if !player.rotation.into_iter().all(f32::is_finite) {
            return Err(invalid("non-finite throw angle"));
        }
        let (sy, cy) = crate::physics::sin_cos_degrees(player.rotation[0]);
        let (sx, cx) = crate::physics::sin_cos_degrees(player.rotation[1]);
        let dir = f64::from(random.next_float() * std::f32::consts::TAU);
        let power = f64::from(0.02 * random.next_float());
        let motion = [
            f64::from(-sy * cx * 0.3) + dir.cos() * power,
            f64::from(-sx * 0.3 + 0.1 + (random.next_float() - random.next_float()) * 0.1),
            f64::from(cy * cx * 0.3) + dir.sin() * power,
        ];
        let mut drop = Self::player_drop(id, uuid, item, player, motion, random, registry)?;
        drop.thrower = Some(player.uuid);
        Ok(drop)
    }

    pub(crate) fn player_scatter(&mut self, random: &mut impl RandomSource) {
        let speed = random.next_float() * 0.5;
        let angle = random.next_float() * std::f32::consts::TAU;
        self.pose.motion = [
            f64::from(-crate::terrain::trig::sin(angle) * speed),
            0.2,
            f64::from(crate::terrain::trig::cos(angle) * speed),
        ];
    }

    pub(crate) fn set_drop_motion(&mut self, motion: [f64; 3]) -> io::Result<()> {
        if motion.iter().any(|v| !v.is_finite() || v.abs() > self::motion::MAX_COMPONENT) {
            return Err(invalid("invalid drop motion"));
        }
        self.pose.motion = motion;
        Ok(())
    }

    /// LivingEntity.createItemStackToDrop replaces the random scatter on
    /// death. Both inventory drops and event replacements pass through it.
    pub fn player_death(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        player: Thrower,
        factor: f64,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        use crate::terrain::trig;
        // Consume the original random throw before Canvas redraws both
        // floats. Multiplication by the double factor follows float math.
        random.next_float();
        random.next_float();
        let power = random.next_float() * 0.5;
        let direction = random.next_float() * std::f32::consts::TAU;
        let motion = [
            -trig::sin(direction) * power,
            0.2,
            trig::cos(direction) * power,
        ]
        .map(|v| f64::from(v) * factor);
        let mut drop = Self::player_drop(id, uuid, item, player, motion, random, registry)?;
        // A very high configured factor can exceed the region's bounded
        // collision sweep. Keep a death from stopping subsequent item ticks.
        drop.pose.motion = motion.map(|v| v.clamp(-motion::MAX_COMPONENT, motion::MAX_COMPONENT));
        Ok(drop)
    }

    fn player_drop(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        player: Thrower,
        motion: [f64; 3],
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let [x, y, z] = player.pos;
        let pos = [x, y + player.eye_height - f64::from(0.3f32), z];
        let mut drop = Self::new(id, uuid, item, pos, motion, registry)?;
        drop.pose.rotation[0] = random.next_float() * 360.;
        drop.pickup_delay = 40;
        Ok(drop)
    }

    /// Captured death loot is replayed through Entity.spawnAtLocation.
    pub fn mob_death(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        pos: [f64; 3],
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        Self::mob_drop(id, uuid, item, pos, random, registry)
    }

    /// Entity.spawnAtLocation with zero offset, shared by living mob gifts
    /// and death loot. ItemEntity draws its bob offset and yaw before velocity.
    pub(crate) fn mob_drop(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        pos: [f64; 3],
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        random.next_float();
        let yaw = random.next_float() * 360.;
        let mut drop = Self::new(id, uuid, item, pos, Self::default_motion(random), registry)?;
        drop.pose.rotation[0] = yaw;
        drop.pickup_delay = 10;
        Ok(drop)
    }

    /// DefaultDispenseItemBehavior.prepareItem replaces the constructor
    /// velocity and keeps the default zero pickup delay.
    pub(crate) fn dispensed(&mut self, velocity: [f64; 3]) {
        self.pose.motion = velocity;
        self.pickup_delay = 0;
    }

    /// Containers.dropItemStack replaces the default constructor motion and
    /// leaves the pickup delay at zero.
    pub(crate) fn scatter_container(&mut self, random: &mut impl RandomSource) {
        self.pose.motion = [0., 0.2, 0.].map(|mean| random.triangle(mean, 0.11485000171139836));
        self.pickup_delay = 0;
    }

    /// Sheep.shear adds a small random impulse to each single wool drop.
    pub(crate) fn scatter_wool(&mut self, random: &mut impl RandomSource) {
        self.pose.motion[0] += f64::from((random.next_float() - random.next_float()) * 0.1);
        self.pose.motion[1] += f64::from(random.next_float() * 0.05);
        self.pose.motion[2] += f64::from((random.next_float() - random.next_float()) * 0.1);
    }

    fn default_motion(random: &mut impl RandomSource) -> [f64; 3] {
        [
            random.next_double() * 0.2 - 0.1,
            0.2,
            random.next_double() * 0.2 - 0.1,
        ]
    }

    /// Block.popResource and ItemEntity's default initial velocity. Draw the
    /// position, then velocity, then yaw from the supplied random stream.
    pub fn block_break(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        block: [i32; 3],
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let mut pos = block.map(|n| f64::from(n) + 0.5 + (random.next_double() * 0.5 - 0.25));
        pos[1] -= 0.125;
        let mut drop = Self::new(id, uuid, item, pos, Self::default_motion(random), registry)?;
        drop.pose.rotation[0] = random.next_float() * 360.;
        drop.pickup_delay = 10;
        Ok(drop)
    }

    /// Block.popResourceFromFace. Position the item flush against the
    /// clicked face and randomize only the two tangential axes.
    pub(crate) fn block_face(
        id: i32,
        uuid: [u8; 16],
        item: Item,
        block: [i32; 3],
        face: usize,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let step = crate::redstone::DIRECTIONS
            .get(face)
            .ok_or_else(|| invalid("invalid drop face"))?;
        let mut pos = std::array::from_fn(|axis| {
            let offset = if step[axis] == 0 {
                random.next_double() * 0.5 - 0.25
            } else {
                f64::from(step[axis]) * 0.625
            };
            f64::from(block[axis]) + 0.5 + offset
        });
        pos[1] -= 0.125; // ItemEntity's position is at the bottom of its box.
        let motion = std::array::from_fn(|axis| match (axis, step[axis]) {
            (1, 0) => random.next_double() * 0.1,
            (1, dy) => f64::from(dy) * 0.1 + 0.1,
            (_, 0) => random.next_double() * 0.2 - 0.1,
            (_, d) => f64::from(d) * 0.1,
        });
        let mut drop = Self::new(id, uuid, item, pos, motion, registry)?;
        random.next_float(); // ItemEntity.bobOffs
        drop.pose.rotation[0] = random.next_float() * 360.;
        drop.pickup_delay = 10;
        Ok(drop)
    }

    pub fn id(&self) -> i32 {
        self.id
    }
    pub fn uuid(&self) -> [u8; 16] {
        self.uuid
    }
    pub fn item(&self) -> Option<&Item> {
        self.item.as_ref()
    }
    /// Edit a stack without changing its entity identity or pose.
    pub(crate) fn replace_stack(
        &mut self,
        stack: Option<Item>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if let Some(item) = &stack {
            stack_limit(item, registry)?;
        }
        self.resistance = stack
            .as_ref()
            .map(|item| item.resolved_resistance(registry))
            .transpose()?
            .flatten();
        self.item = stack;
        Ok(())
    }
    pub fn is_removed(&self) -> bool {
        self.item.is_none()
    }

    // ItemUtils.onContainerDestroyed sees the terminating entity at the
    // point of contact, with the contents already removed from the stack.
    pub(crate) fn destroyed_container(&self, emptied: Item) -> Self {
        let mut current = self.clone();
        current.item = Some(emptied);
        current
    }
    pub fn pos(&self) -> [f64; 3] {
        self.pose.pos
    }
    pub(crate) fn rotate_command(&mut self, turn: crate::commands::view::Turn) {
        self.pose.rotation = turn.rotation(self.pose.pos, self.pose.rotation);
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn moved_by_piston(&mut self, pose: EntityPose) {
        self.pose = pose;
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn raise_to(&mut self, height: f64) {
        self.pose.pos[1] = height;
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn protect_from_lightning(&mut self) {
        self.invulnerable_time = 20;
    }

    fn damageable(&self, cause: &str) -> bool {
        use crate::armor::tags;
        if !tags::bypasses_invulnerability(cause)
            && (self.invulnerable || self.invulnerable_time > 0)
        {
            return false;
        }
        let Some(stack) = self.item() else {
            return false;
        };
        if let Some(keys) = &self.resistance {
            if keys
                .iter()
                .any(|key| key == cause || key.strip_prefix("minecraft:") == Some(cause))
            {
                return false;
            }
        } else if tags::is_explosion(cause) && stack.id == "minecraft:nether_star" {
            return false;
        }
        !tags::is_fire(cause) || !self.fire_immune()
    }

    pub(crate) fn command_hurt(&mut self, cause: &str, damage: f32) -> bool {
        if !self.damageable(cause) {
            return false;
        }
        self.hits = self.hits.wrapping_add(1);
        self.health = (f32::from(self.health) - damage) as i16;
        if self.health <= 0 {
            self.item = None;
        }
        true
    }

    pub(crate) fn can_be_struck(&self, settings: &DropSettings) -> bool {
        // MC-206922 checks Entity.tickCount, not age or Spigot.ticksLived.
        self.damageable("minecraft:lightning_bolt")
            && !settings.lightning_immune
            && (!settings.mc206922 || self.ticks > 8)
    }

    pub(crate) fn lightning(&mut self) {
        self.hits = self.hits.wrapping_add(1);
        self.health = self.health.saturating_sub(5);
        if self.health <= 0 {
            self.item = None;
        }
    }
    pub(crate) fn explosion(&mut self, cause: &str, damage: f32, impulse: [f64; 3], immune: bool) {
        if damage > 0. && !immune && self.command_hurt(cause, damage) && self.is_removed() {
            return;
        }
        self.pull(impulse);
    }
    pub(crate) fn pull(&mut self, impulse: [f64; 3]) {
        crate::drops::motion::push(&mut self.pose.motion, impulse);
        self.hints.syncs = self.hints.syncs.wrapping_add(1);
    }
    pub(crate) fn reel_to(&mut self, target: [f64; 3]) {
        let delta: [f64; 3] = std::array::from_fn(|i| target[i] - self.pose.pos[i]);
        self.pose.motion = delta.map(|n| n * 0.1);
        self.pose.motion[1] += delta.into_iter().map(|n| n * n).sum::<f64>().sqrt().sqrt() * 0.08;
    }
    pub fn motion(&self) -> [f64; 3] {
        self.pose.motion
    }
    pub(crate) fn tracking_pose(&self) -> wire::GroundPose {
        wire::GroundPose {
            pose: self.pose,
            ticks: self.ticks,
            hints: self.hints,
        }
    }

    pub fn grounded(&self) -> bool {
        self.pose.grounded
    }
    pub fn chunk(&self) -> ChunkPos {
        self.pose.chunk()
    }
    pub(crate) fn arrive_portal(&mut self, pose: EntityPose) {
        self.pose = pose;
        self.portal_cooldown = 300;
    }
    pub fn age(&self) -> i32 {
        self.age
    }
    pub fn set_age(&mut self, age: i32) {
        self.age = age;
    }
    pub fn pickup_delay(&self) -> i16 {
        self.pickup_delay
    }
    pub fn set_pickup_delay(&mut self, delay: i16) {
        self.pickup_delay = delay;
    }
    pub fn can_mob_pickup(&self) -> bool {
        self.can_mob_pickup
    }
    pub fn event_dimension(&self) -> Option<crate::level::BuiltinDimension> {
        self.event_dimension
    }
    pub(crate) fn for_event(&self, dimension: crate::level::BuiltinDimension) -> Self {
        let mut copy = self.clone();
        copy.event_dimension = Some(dimension);
        copy
    }
    pub(crate) fn apply_pickup_edits(&mut self, edits: PickupEdits) {
        if let Some(delay) = edits.delay {
            self.set_pickup_delay(delay);
        }
        if let Some(owner) = edits.owner {
            self.set_target(owner);
        }
        if let Some(thrower) = edits.thrower {
            self.thrower = thrower;
        }
        if let Some(mobs) = edits.mobs {
            self.can_mob_pickup = mobs;
        }
    }
    pub fn thrower(&self) -> Option<[u8; 16]> {
        self.thrower
    }
    pub(crate) fn fox_spit(&mut self, fox: [u8; 16]) {
        self.thrower = Some(fox);
        self.pickup_delay = 40;
    }
    pub(crate) fn villager_throw(&mut self, from: [u8; 16], pos: [f64; 3], target: [f64; 3]) {
        self.throw_from(from, pos, target, [0.3; 3]);
    }

    fn throw_from(&mut self, from: [u8; 16], pos: [f64; 3], target: [f64; 3], velocity: [f32; 3]) {
        let diff: [f64; 3] = std::array::from_fn(|i| target[i] - pos[i]);
        let distance = diff.into_iter().map(|d| d * d).sum::<f64>().sqrt();
        self.pose.motion = if distance < 1e-4 {
            [0.; 3]
        } else {
            std::array::from_fn(|i| diff[i] / distance * f64::from(velocity[i]))
        };
        self.thrower = Some(from);
        self.pickup_delay = 10;
    }
    /// AllayAi.throwItem aims a block above the deposit point and uses
    /// different vertical and horizontal velocities.
    pub(crate) fn allay_throw(&mut self, from: [u8; 16], pos: [f64; 3], mut target: [f64; 3]) {
        target[1] += 1.;
        self.throw_from(from, pos, target, [0.2, 0.3, 0.2]);
    }

    /// Dolphin.ItemGoal.drop. The new item cannot be collected again
    /// during its first two seconds, including by the original dolphin.
    pub(crate) fn dolphin_toss(
        &mut self,
        from: [u8; 16],
        [yaw, pitch]: [f32; 2],
        random: &mut impl RandomSource,
    ) {
        let (sin, cos) = crate::physics::sin_cos_degrees(yaw);
        let (up, horizontal) = crate::physics::sin_cos_degrees(pitch);
        let (dz, dx) = crate::physics::sin_cos_radians(random.next_float() * std::f32::consts::TAU);
        let scatter = 0.02 * random.next_float();
        self.pose.motion = [
            -0.3 * sin * horizontal + dx * scatter,
            0.3 * up * 1.5,
            0.3 * cos * horizontal + dz * scatter,
        ]
        .map(f64::from);
        self.thrower = Some(from);
        self.pickup_delay = 40;
    }

    pub(crate) fn in_water(
        &self,
        registry: &RegistrySnapshot,
        fluids: &crate::fluids::Fluids,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> bool {
        motion::Blocks { registry, block }
            .contact(
                fluids,
                self.bounds(),
                self.pose.pos[1] + f64::from(0.2125_f32),
            )
            .is_ok_and(|contact| contact.depth(crate::fluids::FluidKind::Water) > 0.)
    }

    pub(crate) fn clear_thrower(&mut self) {
        self.thrower = None;
    }
    pub fn target(&self) -> Option<[u8; 16]> {
        self.target
    }
    pub fn set_target(&mut self, target: Option<[u8; 16]>) {
        self.target = target;
    }

    pub fn bounds(&self) -> CollisionBox {
        let [x, y, z] = self.pos();
        CollisionBox {
            min: [x - 0.125, y, z - 0.125],
            max: [x + 0.125, y + 0.25, z + 0.125],
        }
    }

    fn can_merge(&self, settings: &DropSettings, limit: u8) -> bool {
        self.pickup_delay != i16::MAX
            && self.age != i32::from(i16::MIN)
            && self.age < settings.despawn_rate
            && self.item().is_some_and(|it| it.count < limit)
    }

    /// Try this item's neighbour merge. A tie keeps the neighbour. Check
    /// both entities after success, as either one can become the survivor.
    pub fn try_merge(
        &mut self,
        other: &mut Self,
        settings: &DropSettings,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        self.try_merge_with(other, settings, registry, |_| None)
    }

    /// With the wall check enabled both positions must be joined by a clear
    /// collision ray through loaded cells. An unavailable cell prevents merging.
    pub fn try_merge_with(
        &mut self,
        other: &mut Self,
        settings: &DropSettings,
        registry: &RegistrySnapshot,
        block: impl FnMut([i32; 3]) -> Option<u32>,
    ) -> io::Result<bool> {
        let (Some(a), Some(b)) = (self.item(), other.item()) else {
            return Ok(false);
        };
        if self.id == other.id
            || self.uuid == other.uuid
            || self.target != other.target
            || !same_stack(a, b)
        {
            return Ok(false);
        }
        let radius = settings.merge_radius;
        if !radius.is_finite() || radius < 0. {
            return Err(invalid("invalid item merge radius"));
        }
        let height = if settings.only_merge_horizontally {
            0.
        } else {
            radius - 0.5
        };
        let mut area = self.bounds();
        for (axis, n) in [radius, height, radius].into_iter().enumerate() {
            let min = area.min[axis] - n;
            let max = area.max[axis] + n;
            area.min[axis] = min.min(max);
            area.max[axis] = min.max(max);
        }
        if !area.intersects_entity(&other.bounds()) {
            return Ok(false);
        }
        let limit = stack_limit(a, registry)?;
        if !self.can_merge(settings, limit)
            || !other.can_merge(settings, limit)
            || u16::from(a.count) + u16::from(b.count) > u16::from(limit)
        {
            return Ok(false);
        }
        if settings.fix_items_merging_through_walls
            && crate::targeting::clear_path(registry, self.pos(), other.pos(), block) != Some(true)
        {
            return Ok(false);
        }
        let (to, from) = if a.count > b.count {
            (self, other)
        } else {
            (other, self)
        };
        let destination = to.item.as_mut().unwrap();
        let source = from.item.as_mut().unwrap();
        let moved = 64u8.saturating_sub(destination.count).min(source.count);
        if moved == 0 {
            return Ok(false);
        }
        destination.count += moved;
        source.count -= moved;
        to.pickup_delay = to.pickup_delay.max(from.pickup_delay);
        to.age = to.age.min(from.age);
        if source.count == 0 {
            from.item = None;
        }
        Ok(true)
    }

    /// Player.pickup uses the standing player's bounding box expanded by
    /// one block horizontally and half a block vertically.
    pub fn pickup(
        &mut self,
        player_uuid: [u8; 16],
        player_pos: [f64; 3],
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
    ) -> io::Result<u8> {
        if !player_pos.into_iter().all(f64::is_finite) {
            return Err(invalid("invalid item collector"));
        }
        self.pickup_in(
            player_uuid,
            PickupArea::new(CollisionBox::standing(player_pos)),
            inventory,
            selected,
            registry,
        )
    }

    pub fn pickup_in(
        &mut self,
        player_uuid: [u8; 16],
        area: PickupArea,
        inventory: &mut Inventory,
        selected: usize,
        registry: &RegistrySnapshot,
    ) -> io::Result<u8> {
        if selected >= 9 {
            return Err(invalid("invalid item collector"));
        }
        let Some(item) = self.item() else {
            return Ok(0);
        };
        if self.pickup_delay > 0 || self.target.is_some_and(|id| id != player_uuid) {
            return Ok(0);
        }
        if !area.touches(&self.bounds()) {
            return Ok(0);
        }
        let remaining = give(item, inventory, selected, registry)?;
        let taken = item.count - remaining;
        if taken == 0 {
            self.pickup_delay = -1;
        } else {
            self.pickup_delay = 0;
            if remaining == 0 {
                self.item = None;
            } else {
                self.item.as_mut().unwrap().count = remaining;
            }
        }
        Ok(taken)
    }
}

/// Inventory.canHold before a pickup attempt. Any empty storage slot can
/// accept the whole stack. An empty offhand is not a destination.
pub(crate) fn pickup_capacity(
    item: &Item,
    inventory: &Inventory,
    registry: &RegistrySnapshot,
) -> io::Result<u8> {
    let limit = stack_limit(item, registry)?;
    let mut remaining = item.count;
    for slot in (0..36).chain([40]) {
        match &inventory[slot] {
            None if slot < 36 => return Ok(item.count),
            Some(existing) if same_stack(existing, item) => {
                remaining = remaining.saturating_sub(limit.saturating_sub(existing.count));
                if remaining == 0 {
                    break;
                }
            }
            _ => (),
        }
    }
    Ok(item.count - remaining)
}

/// Return the count still held by the caller after the inventory accepts a stack.
/// Player pickups and container remainders use the same slot order.
pub(crate) fn give(
    item: &Item,
    inventory: &mut Inventory,
    selected: usize,
    registry: &RegistrySnapshot,
) -> io::Result<u8> {
    if selected >= 9 {
        return Err(invalid("bad selected slot"));
    }
    give_in_order(
        item,
        inventory,
        [selected, 40].into_iter().chain(0..36),
        registry,
    )
}

/// CraftInventory.addItem scans storage slots in index order and ignores
/// equipment slots, including the offhand.
pub(crate) fn give_to_storage(
    item: &Item,
    inventory: &mut Inventory,
    registry: &RegistrySnapshot,
) -> io::Result<u8> {
    give_in_order(item, inventory, 0..36, registry)
}

fn give_in_order(
    item: &Item,
    inventory: &mut Inventory,
    slots: impl Iterator<Item = usize>,
    registry: &RegistrySnapshot,
) -> io::Result<u8> {
    let limit = stack_limit(item, registry)?;
    let mut remaining = item.count;
    for slot in slots {
        if let Some(existing) = &mut inventory[slot]
            && same_stack(existing, item)
        {
            let moved = limit.saturating_sub(existing.count).min(remaining);
            existing.count += moved;
            remaining -= moved;
            if remaining == 0 {
                break;
            }
        }
    }
    if remaining > 0
        && let Some(empty) = inventory[..36].iter_mut().find(|slot| slot.is_none())
    {
        let mut added = item.clone();
        added.count = remaining;
        *empty = Some(added);
        remaining = 0;
    }
    Ok(remaining)
}
