use super::{Key, TriState};

pub trait Bucketable {
    type Item;
    type Sound;
    fn is_from_bucket(&self) -> bool;
    fn set_from_bucket(&mut self, from_bucket: bool);
    fn base_bucket_item(&self) -> Self::Item;
    fn pickup_sound(&self) -> Self::Sound;
}

pub trait CollarColorable {
    type DyeColor;
    fn collar_color(&self) -> Self::DyeColor;
    fn set_collar_color(&mut self, color: Self::DyeColor);
}

pub trait Damageable {
    type DamageSource;
    type RegainReason;
    type Error;
    fn health(&self) -> f64;
    fn set_health(&mut self, health: f64) -> Result<(), Self::Error>;
    fn max_health(&self) -> f64;
    fn set_max_health(&mut self, health: f64) -> Result<(), Self::Error>;
    fn reset_max_health(&mut self);
    fn absorption_amount(&self) -> f64;
    fn set_absorption_amount(&mut self, amount: f64) -> Result<(), Self::Error>;
    fn damage(&mut self, amount: f64, source: Option<&Self::DamageSource>);
    fn heal(&mut self, amount: f64, reason: Option<Self::RegainReason>);
    fn kill(&mut self, source: Option<&Self::DamageSource>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntitySerializationFlag {
    Force,
    Misc,
    Passengers,
    Player,
}

pub trait Frictional {
    fn friction_state(&self) -> TriState;
    fn set_friction_state(&mut self, state: TriState);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotLeashed;

pub trait Leashable {
    type Entity;
    fn is_leashed(&self) -> bool;
    fn leash_holder(&self) -> Result<&Self::Entity, NotLeashed>;
    fn set_leash_holder(&mut self, holder: Option<Self::Entity>) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookAnchor {
    Feet,
    Eyes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerGiveResult<I, D> {
    pub leftovers: Vec<I>,
    pub drops: Vec<D>,
}

pub trait PlayerPostEffects {
    fn values(&self) -> &[Key];
    fn set(&mut self, effects: Vec<Key>) -> bool;
    fn add(&mut self, effect: Key) -> bool;
    fn remove(&mut self, effect: &Key) -> bool;
    fn clear(&mut self) -> bool;
    fn update(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalReason {
    Killed,
    Discarded,
    UnloadedToChunk,
    UnloadedWithPlayer,
    ChangedDimension,
}
impl RemovalReason {
    pub const fn should_destroy(self) -> bool {
        matches!(self, Self::Killed | Self::Discarded)
    }
    pub const fn should_save(self) -> bool {
        matches!(self, Self::UnloadedToChunk)
    }
}

pub trait SchoolableFish {
    type Fish;
    fn start_following(&mut self, leader: Self::Fish);
    fn stop_following(&mut self);
    fn school_size(&self) -> i32;
    fn max_school_size(&self) -> i32;
    fn school_leader(&self) -> Option<&Self::Fish>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundSource {
    Master,
    Music,
    Record,
    Weather,
    Block,
    Hostile,
    Neutral,
    Player,
    Ambient,
    Voice,
    Ui,
}

pub trait Shearable {
    fn shear(&mut self) {
        self.shear_with_source(SoundSource::Player);
    }
    fn shear_with_source(&mut self, source: SoundSource);
    fn ready_to_be_sheared(&self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relative {
    VelocityX,
    VelocityY,
    VelocityZ,
    VelocityRotation,
}
impl Relative {
    pub const X: Self = Self::VelocityX;
    pub const Y: Self = Self::VelocityY;
    pub const Z: Self = Self::VelocityZ;
    pub const YAW: Self = Self::VelocityRotation;
    pub const PITCH: Self = Self::VelocityRotation;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityState {
    RetainPassengers,
    RetainVehicle,
    RetainOpenInventory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeleportFlag {
    Relative(Relative),
    EntityState(EntityState),
}

/// Vanilla relative mask carried by an absolute Paper teleport.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TeleportFlags(u16);
impl TeleportFlags {
    pub const DELTA_X: u16 = 1 << 5;
    pub const DELTA_Y: u16 = 1 << 6;
    pub const DELTA_Z: u16 = 1 << 7;
    pub const ROTATE_DELTA: u16 = 1 << 8;

    pub fn from_flags(flags: impl IntoIterator<Item = TeleportFlag>) -> Self {
        let mut bits = 0;
        for flag in flags {
            bits |= match flag {
                TeleportFlag::Relative(Relative::VelocityX) => Self::DELTA_X,
                TeleportFlag::Relative(Relative::VelocityY) => Self::DELTA_Y,
                TeleportFlag::Relative(Relative::VelocityZ) => Self::DELTA_Z,
                TeleportFlag::Relative(Relative::VelocityRotation) => Self::ROTATE_DELTA,
                TeleportFlag::EntityState(_) => 0,
            };
        }
        Self(bits)
    }
    /// Canvas's asynchronous entity path loads the target and carries passengers.
    /// Its public API currently discards the Java varargs when building the transition.
    pub const fn canvas_async() -> Self {
        Self(0)
    }

    /// Applies vanilla's velocity part of an absolute teleport transition.
    pub fn apply_velocity(
        self,
        current: [f64; 3],
        requested: [f64; 3],
        source: super::math::Rotation,
        target: super::math::Rotation,
    ) -> [f64; 3] {
        fn minecraft_trig(degrees: f32) -> (f64, f64) {
            const SCALE: f64 = 10_430.378_350_470_453;
            let radians = f64::from(degrees).to_radians() as f32;
            let scaled = f64::from(radians) * SCALE;
            let lookup = |position: f64| {
                let index = position as i64 & 65_535;
                f64::from((index as f64 / SCALE).sin() as f32)
            };
            (lookup(scaled), lookup(scaled + 16_384.0))
        }

        let [mut x, mut y, mut z] = current;
        if self.0 & Self::ROTATE_DELTA != 0 {
            let (sin, cos) =
                minecraft_trig(source.pitch - super::math::normalize_pitch(target.pitch));
            (y, z) = (y * cos + z * sin, z * cos - y * sin);
            let (sin, cos) = minecraft_trig(source.yaw - target.yaw);
            (x, z) = (x * cos + z * sin, z * cos - x * sin);
        }
        let mut velocity = requested;
        for (index, flag) in [Self::DELTA_X, Self::DELTA_Y, Self::DELTA_Z]
            .into_iter()
            .enumerate()
        {
            if self.0 & flag != 0 {
                velocity[index] += [x, y, z][index];
            }
        }
        velocity
    }

    pub const fn bits(self) -> u16 {
        self.0
    }
}

pub mod poi {
    use super::super::{Key, Keyed, Location};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Occupancy {
        HasSpace,
        IsOccupied,
        Any,
    }
    impl Occupancy {
        pub fn matches(self, free_tickets: u32, capacity: u32) -> bool {
            match self {
                Self::HasSpace => free_tickets > 0,
                Self::IsOccupied => free_tickets < capacity,
                Self::Any => true,
            }
        }
    }

    pub trait PoiType: Keyed {
        type BlockData;
        fn is(&self, block: &Self::BlockData) -> bool;
        fn has_occupants(&self) -> bool;
    }

    #[derive(Debug, Clone, PartialEq)]
    pub struct PoiSearchResult<P, W = Key> {
        pub poi_type: P,
        pub location: Location<W>,
    }

    pub struct PoiTypes;
    impl PoiTypes {
        pub const ARMORER: &str = "minecraft:armorer";
        pub const BEE_NEST: &str = "minecraft:bee_nest";
        pub const BEEHIVE: &str = "minecraft:beehive";
        pub const BUTCHER: &str = "minecraft:butcher";
        pub const CARTOGRAPHER: &str = "minecraft:cartographer";
        pub const CLERIC: &str = "minecraft:cleric";
        pub const FARMER: &str = "minecraft:farmer";
        pub const FISHERMAN: &str = "minecraft:fisherman";
        pub const FLETCHER: &str = "minecraft:fletcher";
        pub const HOME: &str = "minecraft:home";
        pub const LEATHERWORKER: &str = "minecraft:leatherworker";
        pub const LIBRARIAN: &str = "minecraft:librarian";
        pub const LIGHTNING_ROD: &str = "minecraft:lightning_rod";
        pub const LODESTONE: &str = "minecraft:lodestone";
        pub const MASON: &str = "minecraft:mason";
        pub const MEETING: &str = "minecraft:meeting";
        pub const NETHER_PORTAL: &str = "minecraft:nether_portal";
        pub const SHEPHERD: &str = "minecraft:shepherd";
        pub const TEST_INSTANCE: &str = "minecraft:test_instance";
        pub const TOOLSMITH: &str = "minecraft:toolsmith";
        pub const WEAPONSMITH: &str = "minecraft:weaponsmith";
    }
}
