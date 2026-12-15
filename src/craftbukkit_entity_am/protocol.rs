use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use super::{EntityType, ViewKind, contracts};

/// Stable identity. Zero is reserved, and the host must prevent reuse of stale
/// identities, including when an entity moves between regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityHandle(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorldId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntityUuid(pub u128);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    pub world: Option<WorldId>,
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentSlot {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockFace {
    SelfFace,
    Down,
    Up,
    North,
    South,
    West,
    East,
    Other,
}

/// Owned data exchanged with the adapter. Records represent Bukkit values such as
/// item components and block states. Live objects use entity handles or host-issued
/// resource IDs whose lifetimes the adapter checks when used.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Unit,
    Bool(bool),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Text(String),
    Entity(EntityHandle),
    EntityType(EntityType),
    Uuid(EntityUuid),
    World(WorldId),
    Location(Location),
    Vector(Vec3),
    Slot(EquipmentSlot),
    Face(BlockFace),
    Resource(u64),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Record(BTreeMap<String, Value>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityError {
    InvalidHandle(EntityHandle),
    WrongRegion(EntityHandle),
    WrongView {
        actual: ViewKind,
        requested: ViewKind,
    },
    IllegalArgument(&'static str),
    IllegalState(&'static str),
    Unsupported(&'static str),
    InvalidResponse(Operation),
    InvalidSnapshot(String),
    Host(String),
}

impl fmt::Display for EntityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHandle(handle) => write!(f, "invalid entity handle {}", handle.0),
            Self::WrongRegion(handle) => {
                write!(f, "entity {} is off its owning region thread", handle.0)
            }
            Self::WrongView { actual, requested } => {
                write!(f, "{actual:?} cannot be viewed as {requested:?}")
            }
            Self::IllegalArgument(message)
            | Self::IllegalState(message)
            | Self::Unsupported(message) => f.write_str(message),
            Self::InvalidResponse(operation) => write!(f, "invalid result for {operation:?}"),
            Self::InvalidSnapshot(message) | Self::Host(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for EntityError {}

pub type EntityResult<T> = Result<T, EntityError>;

/// Declaring class and Rust method name. Overloads have distinct method names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Operation {
    pub owner: ViewKind,
    pub method: &'static str,
}

impl Operation {
    pub(crate) const fn new(owner: ViewKind, method: &'static str) -> Self {
        Self { owner, method }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityIdentity {
    pub entity_type: EntityType,
    pub view: ViewKind,
    pub world: WorldId,
    pub generation: bool,
}

/// Borrow of an entity and its owning execution context. The adapter handles
/// game logic, events, registry resolution and resource lookups for each operation.
///
/// Related fields are updated by the host in the same operation. For example,
/// living health zero discards during generation and otherwise runs death logic.
/// Remaining-air changes honor Paper's air-change event. Minecart command writes
/// synchronize the displayed command and chested-horse changes resize inventory.
/// Inventory-backed drops recover the split stack when a drop event fails.
///
/// The declarations in the view API define positional arguments and results. Some
/// methods use these additional adapter operations:
///
/// - Armor stand disabled slot masks use signed 32-bit getters and setters.
/// - Allay jukebox checks query the block material key at a supplied location.
/// - Human slot validation reads the inventory size. Living active-item validation
///   reads its use duration. Both return signed 32-bit counts.
/// - Fireball direction sends a velocity and acceleration pair to be applied together.
/// - Snapshot capture requests passenger serialization with all three Paper flags off.
pub trait EntityAccess {
    fn identity(&self) -> EntityIdentity;
    fn invoke(&mut self, operation: Operation, arguments: &[Value]) -> EntityResult<Value>;

    /// Check another entity when a method dereferences its handle in this context.
    fn related(&mut self, handle: EntityHandle) -> EntityResult<EntityIdentity>;

    /// Execute against a related entity while retaining the current region guard.
    /// The host rejects stale handles and entities belonging to a different region.
    fn with_related(
        &mut self,
        handle: EntityHandle,
        action: &mut dyn FnMut(&mut dyn EntityAccess) -> EntityResult<Value>,
    ) -> EntityResult<Value>;
}

/// Resolves the live generation and verifies current thread ownership for every
/// access. The host keeps ownership valid through the callback and calls it once.
pub trait EntityHost {
    fn with_entity<R>(
        &mut self,
        handle: EntityHandle,
        access: impl FnOnce(&mut dyn EntityAccess) -> EntityResult<R>,
    ) -> EntityResult<R>;
}

pub trait ViewClass {
    const KIND: ViewKind;
}

/// A typed projection. Project to a superclass to access its API.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct EntityView<C> {
    handle: EntityHandle,
    class: PhantomData<fn() -> C>,
}

impl<C> Copy for EntityView<C> {}
impl<C> Clone for EntityView<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C: ViewClass> EntityView<C> {
    pub fn attach(host: &mut impl EntityHost, handle: EntityHandle) -> EntityResult<Self> {
        with_view(host, handle, C::KIND, |_| {
            Ok(Self {
                handle,
                class: PhantomData,
            })
        })
    }

    pub const fn handle(self) -> EntityHandle {
        self.handle
    }

    pub fn identity(self, host: &mut impl EntityHost) -> EntityResult<EntityIdentity> {
        with_view(host, self.handle, C::KIND, |entity| Ok(entity.identity()))
    }

    pub fn project<P: ViewClass>(self, host: &mut impl EntityHost) -> EntityResult<EntityView<P>> {
        with_view(host, self.handle, C::KIND, |entity| {
            require_view(entity.identity().view, P::KIND)?;
            Ok(EntityView {
                handle: self.handle,
                class: PhantomData,
            })
        })
    }

    pub(crate) fn call<T: Wire>(
        self,
        host: &mut impl EntityHost,
        method: &'static str,
        arguments: &mut [Value],
    ) -> EntityResult<T> {
        let op = Operation::new(C::KIND, method);
        with_view(host, self.handle, C::KIND, |entity| {
            T::decode(contracts::dispatch(entity, op, arguments)?, op)
        })
    }
}

pub(crate) fn with_view<R>(
    host: &mut impl EntityHost,
    handle: EntityHandle,
    kind: ViewKind,
    access: impl FnOnce(&mut dyn EntityAccess) -> EntityResult<R>,
) -> EntityResult<R> {
    if handle.0 == 0 {
        return Err(EntityError::InvalidHandle(handle));
    }
    host.with_entity(handle, |entity| {
        require_view(entity.identity().view, kind)?;
        access(entity)
    })
}

pub(crate) fn require_view(actual: ViewKind, requested: ViewKind) -> EntityResult<()> {
    if actual.is_a(requested) {
        Ok(())
    } else {
        Err(EntityError::WrongView { actual, requested })
    }
}

pub(crate) trait Wire: Sized {
    fn encode(self) -> Value;
    fn decode(value: Value, op: Operation) -> EntityResult<Self>;
}

macro_rules! wire {
    ($($ty:ty => $variant:ident),* $(,)?) => {
        $(impl Wire for $ty {
            fn encode(self) -> Value { Value::$variant(self) }
            fn decode(value: Value, op: Operation) -> EntityResult<Self> {
                match value {
                    Value::$variant(value) => Ok(value),
                    _ => Err(EntityError::InvalidResponse(op)),
                }
            }
        })*
    };
}

wire! {
    bool => Bool, i32 => Int, i64 => Long, f32 => Float, f64 => Double, String => Text,
    u64 => Resource, EntityType => EntityType, EntityUuid => Uuid, WorldId => World,
    Location => Location, Vec3 => Vector, EquipmentSlot => Slot, BlockFace => Face,
}

impl Wire for () {
    fn encode(self) -> Value {
        Value::Unit
    }
    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        match value {
            Value::Unit => Ok(()),
            _ => Err(EntityError::InvalidResponse(op)),
        }
    }
}

impl Wire for Value {
    fn encode(self) -> Value {
        self
    }
    fn decode(value: Value, _: Operation) -> EntityResult<Self> {
        Ok(value)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn encode(self) -> Value {
        self.map_or(Value::Null, Wire::encode)
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        match value {
            Value::Null => Ok(None),
            value => T::decode(value, op).map(Some),
        }
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn encode(self) -> Value {
        Value::List(self.into_iter().map(Wire::encode).collect())
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        match value {
            Value::List(values) => values
                .into_iter()
                .map(|value| T::decode(value, op))
                .collect(),
            _ => Err(EntityError::InvalidResponse(op)),
        }
    }
}

macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),* }

        impl Wire for $name {
            fn encode(self) -> Value {
                Value::Text(match self { $(Self::$variant => $text),* }.into())
            }

            fn decode(value: Value, op: Operation) -> EntityResult<Self> {
                match String::decode(value, op)?.as_str() {
                    $($text => Ok(Self::$variant),)*
                    _ => Err(EntityError::InvalidResponse(op)),
                }
            }
        }
    };
}

text_enum!(Pose {
    Standing => "standing", FallFlying => "fall_flying", Sleeping => "sleeping",
    Swimming => "swimming", SpinAttack => "spin_attack", Sneaking => "sneaking",
    LongJumping => "long_jumping", Dying => "dying", Croaking => "croaking",
    UsingTongue => "using_tongue", Sitting => "sitting", Roaring => "roaring",
    Sniffing => "sniffing", Emerging => "emerging", Digging => "digging",
    Sliding => "sliding", Shooting => "shooting", Inhaling => "inhaling"
});
text_enum!(TriState { True => "true", False => "false", NotSet => "not_set" });
text_enum!(Billboard { Fixed => "fixed", Vertical => "vertical", Horizontal => "horizontal", Center => "center" });
text_enum!(GameMode { Survival => "survival", Creative => "creative", Adventure => "adventure", Spectator => "spectator" });
text_enum!(MainHand { Left => "left", Right => "right" });
text_enum!(EquipmentLock { AddingOrChanging => "adding_or_changing", RemovingOrChanging => "removing_or_changing", Adding => "adding" });
text_enum!(DragonPhase {
    Circling => "circling", Strafing => "strafing", FlyToPortal => "fly_to_portal",
    LandOnPortal => "land_on_portal", LeavePortal => "leave_portal",
    BreathAttack => "breath_attack", SearchForBreathAttackTarget => "search_for_breath_attack_target",
    RoarBeforeAttack => "roar_before_attack", ChargePlayer => "charge_player",
    Dying => "dying", Hover => "hover"
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brightness {
    block: u8,
    sky: u8,
}

impl Brightness {
    pub fn new(block: u8, sky: u8) -> EntityResult<Self> {
        if block <= 15 && sky <= 15 {
            Ok(Self { block, sky })
        } else {
            Err(EntityError::IllegalArgument(
                "light levels must be in 0..=15",
            ))
        }
    }

    pub const fn block(self) -> u8 {
        self.block
    }
    pub const fn sky(self) -> u8 {
        self.sky
    }
}

impl Wire for Brightness {
    fn encode(self) -> Value {
        Value::List(vec![
            Value::Int(self.block.into()),
            Value::Int(self.sky.into()),
        ])
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        if let Value::List(levels) = value
            && let [Value::Int(block @ 0..=15), Value::Int(sky @ 0..=15)] = levels.as_slice()
        {
            return Ok(Self {
                block: *block as u8,
                sky: *sky as u8,
            });
        }
        Err(EntityError::InvalidResponse(op))
    }
}

pub type Matrix4 = [f32; 16];

/// Display affine transformation. Quaternions use x, y, z, w component order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transformation {
    pub translation: [f32; 3],
    pub left_rotation: [f32; 4],
    pub scale: [f32; 3],
    pub right_rotation: [f32; 4],
}

impl<const N: usize> Wire for [f32; N] {
    fn encode(self) -> Value {
        Value::List(self.into_iter().map(Value::Float).collect())
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        Vec::<f32>::decode(value, op)?
            .try_into()
            .map_err(|_| EntityError::InvalidResponse(op))
    }
}

impl Wire for Transformation {
    fn encode(self) -> Value {
        Value::List(vec![
            self.translation.encode(),
            self.left_rotation.encode(),
            self.scale.encode(),
            self.right_rotation.encode(),
        ])
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        match value {
            Value::List(values) => match <[Value; 4]>::try_from(values) {
                Ok([translation, left_rotation, scale, right_rotation]) => Ok(Self {
                    translation: Wire::decode(translation, op)?,
                    left_rotation: Wire::decode(left_rotation, op)?,
                    scale: Wire::decode(scale, op)?,
                    right_rotation: Wire::decode(right_rotation, op)?,
                }),
                Err(_) => Err(EntityError::InvalidResponse(op)),
            },
            _ => Err(EntityError::InvalidResponse(op)),
        }
    }
}

text_enum!(HorseVariant {
    Horse => "horse", Donkey => "donkey", Mule => "mule", UndeadHorse => "undead_horse",
    SkeletonHorse => "skeleton_horse", Llama => "llama", Camel => "camel"
});
text_enum!(AxolotlVariant { Lucy => "lucy", Wild => "wild", Gold => "gold", Cyan => "cyan", Blue => "blue" });
text_enum!(FoxType { Red => "red", Snow => "snow" });
text_enum!(ArmadilloState { Idle => "idle", Rolling => "rolling", Scared => "scared", Unrolling => "unrolling" });
text_enum!(FishingState { Unhooked => "unhooked", HookedEntity => "hooked_entity", Bobbing => "bobbing" });
text_enum!(CopperWeathering { Unaffected => "unaffected", Exposed => "exposed", Weathered => "weathered", Oxidized => "oxidized" });
text_enum!(CopperGolemState {
    Idle => "idle", GettingItem => "getting_item", GettingNoItem => "getting_no_item",
    DroppingItem => "dropping_item", DroppingNoItem => "dropping_no_item"
});
text_enum!(ItemDisplayTransform {
    None => "none", ThirdPersonLeftHand => "thirdperson_lefthand", ThirdPersonRightHand => "thirdperson_righthand",
    FirstPersonLeftHand => "firstperson_lefthand", FirstPersonRightHand => "firstperson_righthand",
    Head => "head", Gui => "gui", Ground => "ground", Fixed => "fixed"
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Oxidizing {
    Waxed,
    Unset,
    AtTime(u64),
}

impl Wire for Oxidizing {
    fn encode(self) -> Value {
        Value::Long(match self {
            Self::Waxed => -2,
            Self::Unset => -1,
            Self::AtTime(tick) => tick.min(i64::MAX as u64) as i64,
        })
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        Ok(match i64::decode(value, op)? {
            -2 => Self::Waxed,
            -1 => Self::Unset,
            tick => Self::AtTime(tick.max(0) as u64),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviousInteraction {
    pub player: EntityUuid,
    pub timestamp: i64,
}

impl Wire for PreviousInteraction {
    fn encode(self) -> Value {
        Value::List(vec![self.player.encode(), self.timestamp.encode()])
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        if let Value::List(fields) = value
            && let [Value::Uuid(player), Value::Long(timestamp)] = fields.as_slice()
        {
            return Ok(Self {
                player: *player,
                timestamp: *timestamp,
            });
        }
        Err(EntityError::InvalidResponse(op))
    }
}

impl Wire for EntityHandle {
    fn encode(self) -> Value {
        Value::Entity(self)
    }

    fn decode(value: Value, op: Operation) -> EntityResult<Self> {
        match value {
            Value::Entity(handle) if handle.0 != 0 => Ok(handle),
            Value::Entity(handle) => Err(EntityError::InvalidHandle(handle)),
            _ => Err(EntityError::InvalidResponse(op)),
        }
    }
}
