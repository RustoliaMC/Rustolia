use std::collections::{BTreeMap, HashSet};
use std::ops::{Add, BitOr, Sub};

use super::player::PlayerModelPart;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn scale(self, scale: f64) -> Self {
        Self::new(self.x * scale, self.y * scale, self.z * scale)
    }

    pub fn length_squared(self) -> f64 {
        self.x * self.x + self.y * self.y + self.z * self.z
    }

    pub fn normalize(self) -> Self {
        let length = self.length_squared().sqrt();
        if length < f64::from(1.0e-5_f32) {
            Self::ZERO
        } else {
            Self::new(self.x / length, self.y / length, self.z / length)
        }
    }

    pub fn lerp(self, end: Self, alpha: f64) -> Self {
        self + (end - self).scale(alpha)
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn centered_at_feet(position: Vec3, width: f32, height: f32) -> Self {
        let w = f64::from(width / 2.0);
        let a = position + Vec3::new(-w, 0.0, -w);
        let b = position + Vec3::new(w, f64::from(height), w);
        Self {
            min: Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            max: Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        }
    }

    pub fn translated(self, offset: Vec3) -> Self {
        Self {
            min: self.min + offset,
            max: self.max + offset,
        }
    }
}

named_enum! {
    pub enum Pose {
        Standing = 0 => "standing", FallFlying = 1 => "fall_flying", Sleeping = 2 => "sleeping",
        Swimming = 3 => "swimming", SpinAttack = 4 => "spin_attack", Crouching = 5 => "crouching",
        LongJumping = 6 => "long_jumping", Dying = 7 => "dying", Croaking = 8 => "croaking",
        UsingTongue = 9 => "using_tongue", Sitting = 10 => "sitting", Roaring = 11 => "roaring",
        Sniffing = 12 => "sniffing", Emerging = 13 => "emerging", Digging = 14 => "digging",
        Sliding = 15 => "sliding", Shooting = 16 => "shooting", Inhaling = 17 => "inhaling",
    }
}

impl Pose {
    pub fn from_id(id: i32) -> Self {
        Self::by_id(id).unwrap_or(Self::Standing)
    }
}

named_enum! { pub enum HumanoidArm { Left = 0 => "left", Right = 1 => "right" } }
impl HumanoidArm {
    pub fn from_id(id: i32) -> Self {
        Self::by_id(id).unwrap_or(Self::Left)
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub const fn caption(self) -> &'static str {
        match self {
            Self::Left => "options.mainHand.left",
            Self::Right => "options.mainHand.right",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Relative(u32);

impl Relative {
    pub const X: Self = Self(1);
    pub const Y: Self = Self(1 << 1);
    pub const Z: Self = Self(1 << 2);
    pub const Y_ROT: Self = Self(1 << 3);
    pub const X_ROT: Self = Self(1 << 4);
    pub const DELTA_X: Self = Self(1 << 5);
    pub const DELTA_Y: Self = Self(1 << 6);
    pub const DELTA_Z: Self = Self(1 << 7);
    pub const ROTATE_DELTA: Self = Self(1 << 8);
    pub const ALL: Self = Self(0x1ff);
    pub const ROTATION: Self = Self(0x18);
    pub const DELTA: Self = Self(0x1e0);

    pub const fn unpack(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }
    pub const fn pack(self) -> u32 {
        self.0
    }
    pub const fn to_wire(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }
    pub const fn from_wire(bytes: [u8; 4]) -> Self {
        Self::unpack(u32::from_be_bytes(bytes))
    }
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
    pub const fn rotation(y: bool, x: bool) -> Self {
        Self((y as u32) << 3 | (x as u32) << 4)
    }
    pub const fn position(x: bool, y: bool, z: bool) -> Self {
        Self(x as u32 | (y as u32) << 1 | (z as u32) << 2)
    }
    pub const fn direction(x: bool, y: bool, z: bool) -> Self {
        Self(Self::position(x, y, z).0 << 5)
    }
}
impl BitOr for Relative {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrackinessLevel {
    None,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy)]
pub struct Crackiness {
    low: f32,
    medium: f32,
    high: f32,
}
impl Crackiness {
    pub const GOLEM: Self = Self {
        low: 0.75,
        medium: 0.5,
        high: 0.25,
    };
    pub const WOLF_ARMOR: Self = Self {
        low: 0.95,
        medium: 0.69,
        high: 0.32,
    };

    pub fn by_fraction(self, fraction: f32) -> CrackinessLevel {
        if fraction < self.high {
            CrackinessLevel::High
        } else if fraction < self.medium {
            CrackinessLevel::Medium
        } else if fraction < self.low {
            CrackinessLevel::Low
        } else {
            CrackinessLevel::None
        }
    }

    pub fn by_damage(self, damage: i32, max_damage: i32) -> CrackinessLevel {
        self.by_fraction(max_damage.wrapping_sub(damage) as f32 / max_damage as f32)
    }

    pub fn by_item_damage(self, damage: Option<(i32, i32)>) -> CrackinessLevel {
        damage.map_or(CrackinessLevel::None, |(damage, max)| {
            self.by_damage(damage, max)
        })
    }
}

named_enum! {
    pub enum EquipmentSlot {
        MainHand = 0 => "mainhand", OffHand = 5 => "offhand", Feet = 1 => "feet",
        Legs = 2 => "legs", Chest = 3 => "chest", Head = 4 => "head",
        Body = 6 => "body", Saddle = 7 => "saddle",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InvalidDropChance(pub f32);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DropChances(BTreeMap<u8, f32>);
impl DropChances {
    pub const DEFAULT_EQUIPMENT_DROP_CHANCE: f32 = 0.085;
    pub const PRESERVE_ITEM_DROP_CHANCE_THRESHOLD: f32 = 1.0;
    pub const PRESERVE_ITEM_DROP_CHANCE: f32 = 2.0;

    pub fn from_overrides(
        overrides: impl IntoIterator<Item = (EquipmentSlot, f32)>,
    ) -> Result<Self, InvalidDropChance> {
        overrides
            .into_iter()
            .try_fold(Self::default(), |chances, (slot, chance)| {
                chances.with_equipment_chance(slot, chance)
            })
    }

    pub fn by_equipment(&self, slot: EquipmentSlot) -> f32 {
        self.0
            .get(&slot.id())
            .copied()
            .unwrap_or(Self::DEFAULT_EQUIPMENT_DROP_CHANCE)
    }

    pub fn with_equipment_chance(
        mut self,
        slot: EquipmentSlot,
        chance: f32,
    ) -> Result<Self, InvalidDropChance> {
        if chance.is_nan() || chance < 0.0 {
            return Err(InvalidDropChance(chance));
        }
        if chance == Self::DEFAULT_EQUIPMENT_DROP_CHANCE {
            self.0.remove(&slot.id());
        } else {
            self.0.insert(slot.id(), chance);
        }
        Ok(self)
    }

    pub fn with_guaranteed_drop(mut self, slot: EquipmentSlot) -> Self {
        self.0.insert(slot.id(), Self::PRESERVE_ITEM_DROP_CHANCE);
        self
    }

    pub fn is_preserved(&self, slot: EquipmentSlot) -> bool {
        self.by_equipment(slot) > Self::PRESERVE_ITEM_DROP_CHANCE_THRESHOLD
    }

    pub fn overrides(&self) -> impl Iterator<Item = (EquipmentSlot, f32)> + '_ {
        EquipmentSlot::ALL
            .iter()
            .copied()
            .filter_map(|slot| self.0.get(&slot.id()).map(|&chance| (slot, chance)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EquipmentTable<K> {
    pub loot_table: K,
    pub slot_drop_chances: Vec<(EquipmentSlot, f32)>,
}
impl<K> EquipmentTable<K> {
    pub fn uniform(loot_table: K, chance: f32) -> Self {
        Self {
            loot_table,
            slot_drop_chances: EquipmentSlot::ALL
                .iter()
                .map(|&slot| (slot, chance))
                .collect(),
        }
    }

    pub fn uniform_chance(&self) -> Option<f32> {
        let first = self.slot_drop_chances.first()?.1;
        let bits = |value: f32| {
            if value.is_nan() {
                f32::NAN.to_bits()
            } else {
                value.to_bits()
            }
        };
        (self
            .slot_drop_chances
            .iter()
            .all(|&(_, value)| bits(value) == bits(first))
            && EquipmentSlot::ALL.iter().all(|slot| {
                self.slot_drop_chances
                    .iter()
                    .any(|(entry, _)| entry == slot)
            }))
        .then_some(first)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityAttachment {
    Passenger,
    Vehicle,
    NameTag,
    WardenChest,
}

#[derive(Debug, Default, Clone)]
pub struct AttachmentBuilder([Vec<Vec3>; 4]);
impl AttachmentBuilder {
    pub fn attach(mut self, attachment: EntityAttachment, point: Vec3) -> Self {
        self.0[attachment as usize].push(point);
        self
    }

    pub fn build(mut self, _width: f32, height: f32) -> EntityAttachments {
        for (points, y) in self.0.iter_mut().zip([height, 0.0, height, height / 2.0]) {
            if points.is_empty() {
                points.push(Vec3::new(0.0, f64::from(y), 0.0));
            }
        }
        EntityAttachments(self.0)
    }
}

#[derive(Debug, Clone)]
pub struct EntityAttachments([Vec<Vec3>; 4]);
impl EntityAttachments {
    pub fn builder() -> AttachmentBuilder {
        AttachmentBuilder::default()
    }
    pub fn create_default(width: f32, height: f32) -> Self {
        Self::builder().build(width, height)
    }

    pub fn scale(&self, x: f32, y: f32, z: f32) -> Self {
        Self(self.0.each_ref().map(|points| {
            points
                .iter()
                .map(|p| Vec3::new(p.x * f64::from(x), p.y * f64::from(y), p.z * f64::from(z)))
                .collect()
        }))
    }

    pub fn get(&self, attachment: EntityAttachment, index: i32, yaw: f32) -> Option<Vec3> {
        let point = self.0[attachment as usize].get(usize::try_from(index).ok()?)?;
        Some(rotate_attachment(*point, yaw))
    }

    pub fn get_clamped(&self, attachment: EntityAttachment, index: i32, yaw: f32) -> Vec3 {
        let points = &self.0[attachment as usize];
        let index = usize::try_from(index).unwrap_or(0).min(points.len() - 1);
        rotate_attachment(points[index], yaw)
    }

    pub fn average(&self, attachment: EntityAttachment) -> Vec3 {
        let points = &self.0[attachment as usize];
        points
            .iter()
            .copied()
            .fold(Vec3::ZERO, Add::add)
            .scale(f64::from(1.0 / points.len() as f32))
    }
}

fn rotate_attachment(point: Vec3, yaw: f32) -> Vec3 {
    // Minecraft's trigonometric lookup truncates to 16 bits of angular phase.
    let phase = -yaw * (std::f32::consts::PI / 180.0) * 10_430.378;
    let sample = |index: i32| {
        f64::from((f64::from(index & 65535) * std::f64::consts::TAU / 65536.0).sin() as f32)
    };
    let sin = sample(phase as i32);
    let cos = sample((phase + 16_384.0) as i32);
    Vec3::new(
        point.x * cos + point.z * sin,
        point.y,
        point.z * cos - point.x * sin,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AvatarDimensions {
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    pub fixed: bool,
    pub vehicle_attachment: Vec3,
}

#[derive(Debug, Clone)]
pub struct Avatar<P> {
    pub profile: P,
    pub main_arm: HumanoidArm,
    pub model_parts: u8,
}

impl<P> Avatar<P> {
    pub fn new(profile: P) -> Self {
        Self {
            profile,
            main_arm: HumanoidArm::Right,
            model_parts: 0,
        }
    }

    pub fn is_model_part_shown(&self, part: PlayerModelPart) -> bool {
        self.model_parts & part.mask() != 0
    }

    pub fn dimensions(pose: Pose) -> AvatarDimensions {
        let (width, height, eye_height, fixed, vehicle_y) = match pose {
            Pose::Sleeping => (0.2, 0.2, 0.2, true, 0.0),
            Pose::Dying => (0.2, 0.2, 1.62, true, 0.0),
            Pose::FallFlying | Pose::Swimming | Pose::SpinAttack => (0.6, 0.6, 0.4, false, 0.0),
            Pose::Crouching => (0.6, 1.5, 1.27, false, 0.6),
            _ => (0.6, 1.8, 1.62, false, 0.6),
        };
        AvatarDimensions {
            width,
            height,
            eye_height,
            fixed,
            vehicle_attachment: Vec3::new(0.0, vehicle_y, 0.0),
        }
    }
}

pub type EntityUuid = [u8; 16];

pub trait Attackable {
    type Attacker;
    fn last_attacker(&self) -> Option<Self::Attacker>;
}

pub trait ContainerUser {
    type Container;
    type Living;
    fn has_container_open(&self, container: &Self::Container, position: super::BlockPos) -> bool;
    fn container_interaction_range(&self) -> f64;
    fn living_entity(&self) -> &Self::Living;
}

pub trait HasCustomInventoryScreen<P> {
    fn open_custom_inventory_screen(&mut self, player: &mut P);
}
pub trait ItemSteerable {
    fn boost(&mut self) -> bool;
}
pub trait PlayerRideable {}
pub trait SpawnGroupData {}
pub trait TraceableEntity {
    type Owner;
    fn owner(&self) -> Option<Self::Owner>;
}

pub trait ItemOwner {
    type Level;
    type Living;
    fn level(&self) -> &Self::Level;
    fn position(&self) -> Vec3;
    fn visual_rotation_y_degrees(&self) -> f32;
    fn as_living_entity(&self) -> Option<&Self::Living> {
        None
    }
    fn offset_from_owner(&self, offset: Vec3) -> OffsetFromOwner<'_, Self>
    where
        Self: Sized,
    {
        OffsetFromOwner {
            owner: self,
            offset,
        }
    }
}

pub struct OffsetFromOwner<'a, T> {
    pub owner: &'a T,
    pub offset: Vec3,
}
impl<T: ItemOwner> ItemOwner for OffsetFromOwner<'_, T> {
    type Level = T::Level;
    type Living = T::Living;

    fn level(&self) -> &Self::Level {
        self.owner.level()
    }
    fn position(&self) -> Vec3 {
        self.owner.position() + self.offset
    }
    fn visual_rotation_y_degrees(&self) -> f32 {
        self.owner.visual_rotation_y_degrees()
    }
    fn as_living_entity(&self) -> Option<&Self::Living> {
        self.owner.as_living_entity()
    }
}

pub trait OwnableEntity {
    type Level;
    fn level(&self) -> &Self::Level;
    fn entity_uuid(&self) -> EntityUuid;
    fn owner_reference(&self) -> Option<EntityUuid>;

    fn owner<T>(&self, resolve: impl FnOnce(&Self::Level, EntityUuid) -> Option<T>) -> Option<T> {
        resolve(self.level(), self.owner_reference()?)
    }

    /// The resolver returns the owner's own owner reference, if any.
    fn root_owner(
        &self,
        mut resolve: impl FnMut(&Self::Level, EntityUuid) -> Option<Option<EntityUuid>>,
    ) -> Option<EntityUuid> {
        let mut seen = HashSet::from([self.entity_uuid()]);
        let mut owner = self.owner_reference()?;
        while seen.insert(owner) {
            match resolve(self.level(), owner)? {
                None => return Some(owner),
                Some(next) => owner = next,
            }
        }
        None
    }
}

pub trait ReputationEventHandler<Kind, Source> {
    fn on_reputation_event_from(&mut self, kind: Kind, source: &Source);
}

pub trait Shearable {
    type Level;
    type SoundSource;
    type Item;
    fn level(&self) -> &Self::Level;
    fn shear(&mut self, level: &Self::Level, source: Self::SoundSource, tool: &Self::Item);
    fn ready_for_shearing(&self) -> bool;
    fn shear_with_drops(
        &mut self,
        level: &Self::Level,
        source: Self::SoundSource,
        tool: &Self::Item,
        _drops: Vec<Self::Item>,
    ) {
        self.shear(level, source, tool);
    }
    fn generate_default_drops(&self, _level: &Self::Level, _tool: &Self::Item) -> Vec<Self::Item> {
        Vec::new()
    }
}

pub trait SlotAccess<T> {
    fn get(&self) -> T;
    fn set(&mut self, value: T) -> bool;
}

impl<T, Get: Fn() -> T, Set: FnMut(T) -> bool> SlotAccess<T> for (Get, Set) {
    fn get(&self) -> T {
        (self.0)()
    }
    fn set(&mut self, value: T) -> bool {
        (self.1)(value)
    }
}

pub struct Slot<'a, T, V = fn(&T) -> bool> {
    value: &'a mut T,
    validator: V,
}

impl<'a, T> Slot<'a, T> {
    pub fn new(value: &'a mut T) -> Self {
        Self {
            value,
            validator: |_| true,
        }
    }
    pub fn for_list_element(values: &'a mut [T], index: usize) -> Option<Self> {
        values.get_mut(index).map(Self::new)
    }
}

impl<'a, T, V: Fn(&T) -> bool> Slot<'a, T, V> {
    pub fn validated(value: &'a mut T, validator: V) -> Self {
        Self { value, validator }
    }
}

impl<T: Clone, V: Fn(&T) -> bool> SlotAccess<T> for Slot<'_, T, V> {
    fn get(&self) -> T {
        self.value.clone()
    }
    fn set(&mut self, value: T) -> bool {
        if !(self.validator)(&value) {
            return false;
        }
        *self.value = value;
        true
    }
}

pub trait SlotProvider<T> {
    fn slot(&self, slot: i32) -> Option<&T>;
    fn slot_mut(&mut self, slot: i32) -> Option<&mut T>;
    fn slots_from_range(&self, slots: impl IntoIterator<Item = i32>) -> Vec<&T> {
        slots
            .into_iter()
            .filter_map(|slot| self.slot(slot))
            .collect()
    }

    fn slot_access(&mut self, slot: i32) -> Option<Slot<'_, T>> {
        self.slot_mut(slot).map(Slot::new)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerAction {
    pub player: EntityUuid,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionResult {
    Success,
    Consume,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interaction {
    pub width: f32,
    pub height: f32,
    pub response: bool,
    pub attack: Option<PlayerAction>,
    pub interaction: Option<PlayerAction>,
}

impl Default for Interaction {
    fn default() -> Self {
        Self {
            width: 1.0,
            height: 1.0,
            response: false,
            attack: None,
            interaction: None,
        }
    }
}

impl Attackable for Interaction {
    type Attacker = EntityUuid;
    fn last_attacker(&self) -> Option<Self::Attacker> {
        self.attack.map(|action| action.player)
    }
}

impl Interaction {
    pub const NO_PHYSICS: bool = true;
    pub const PICKABLE: bool = true;
    pub const PROJECTILE_HITTABLE: bool = false;
    pub const IGNORES_BLOCK_TRIGGERS: bool = true;
    pub const IGNORES_PISTONS: bool = true;
    pub const HURT_SERVER: bool = false;

    pub fn bounding_box(&self, position: Vec3) -> Aabb {
        Aabb::centered_at_feet(position, self.width, self.height)
    }

    pub fn skip_attack_interaction(
        &mut self,
        player: Option<EntityUuid>,
        timestamp: i64,
        damage_event_cancelled: bool,
        trigger_hurt_entity: impl FnOnce(PlayerAction),
    ) -> bool {
        let Some(player) = player else { return false };
        if damage_event_cancelled {
            return true;
        }
        let action = PlayerAction { player, timestamp };
        self.attack = Some(action);
        trigger_hurt_entity(action);
        !self.response
    }

    pub fn interact(
        &mut self,
        player: EntityUuid,
        timestamp: i64,
        client_side: bool,
    ) -> InteractionResult {
        if client_side && self.response {
            return InteractionResult::Success;
        }
        if !client_side {
            self.interaction = Some(PlayerAction { player, timestamp });
        }
        InteractionResult::Consume
    }

    pub fn target(&self) -> Option<EntityUuid> {
        self.interaction.map(|action| action.player)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Marker;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerError {
    CannotBeSent,
    CannotAddPassenger,
}

impl Marker {
    pub const NO_PHYSICS: bool = true;
    pub const IGNORES_BLOCK_TRIGGERS: bool = true;
    pub const IGNORES_PISTONS: bool = true;
    pub const HURT_SERVER: bool = false;
    pub const fn can_add_passenger(self) -> bool {
        false
    }
    pub const fn add_entity_packet(self) -> Result<(), MarkerError> {
        Err(MarkerError::CannotBeSent)
    }
    pub const fn add_passenger(self) -> Result<(), MarkerError> {
        Err(MarkerError::CannotAddPassenger)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveSimulationType {
    ServerAndClient,
    AuthoritativeSide,
    AuthoritativeSideAndServer,
}
