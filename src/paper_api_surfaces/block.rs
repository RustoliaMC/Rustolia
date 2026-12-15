use super::{Key, Keyed};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockSet {
    Keys(BTreeSet<Key>),
    Tag(Key),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockPredicate {
    pub blocks: Option<BlockSet>,
}
impl BlockPredicate {
    pub fn predicate() -> BlockPredicateBuilder {
        BlockPredicateBuilder::default()
    }
    pub fn matches(&self, block: &Key, contains: impl FnOnce(&Key, &Key) -> bool) -> bool {
        match &self.blocks {
            None => true,
            Some(BlockSet::Keys(keys)) => keys.contains(block),
            Some(BlockSet::Tag(tag)) => contains(tag, block),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BlockPredicateBuilder(BlockPredicate);
impl BlockPredicateBuilder {
    pub fn blocks(mut self, blocks: Option<BlockSet>) -> Self {
        self.0.blocks = blocks;
        self
    }
    pub fn build(self) -> BlockPredicate {
        self.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum BlockLock<I> {
    #[default]
    Unlocked,
    Name(String),
    Item(I),
}
impl<I> BlockLock<I> {
    pub fn from_name(name: Option<String>) -> Self {
        match name.filter(|name| !name.is_empty()) {
            Some(name) => Self::Name(name),
            None => Self::Unlocked,
        }
    }
    pub fn from_item(item: Option<I>) -> Self {
        item.map_or(Self::Unlocked, Self::Item)
    }
    pub fn is_locked(&self) -> bool {
        !matches!(self, Self::Unlocked)
    }
    pub fn name(&self) -> &str {
        if let Self::Name(name) = self {
            name
        } else {
            ""
        }
    }
    pub fn permits(
        &self,
        candidate: &I,
        name: impl FnOnce(&I) -> Option<&str>,
        matches_item: impl FnOnce(&I, &I) -> bool,
    ) -> bool {
        match self {
            Self::Unlocked => true,
            Self::Name(required) => name(candidate) == Some(required.as_str()),
            Self::Item(required) => matches_item(required, candidate),
        }
    }
}

pub trait LockableTileState {
    type Item;
    fn lock(&self) -> &BlockLock<Self::Item>;
    fn set_lock(&mut self, lock: BlockLock<Self::Item>);
    fn custom_name(&self) -> Option<&super::text::Component>;
    fn set_custom_name(&mut self, name: Option<super::text::Component>);
    fn is_locked(&self) -> bool {
        self.lock().is_locked()
    }
}

pub trait MovingPiston {
    type BlockData;
    type BlockFace;
    fn moving_block(&self) -> &Self::BlockData;
    fn direction(&self) -> Self::BlockFace;
    fn is_extending(&self) -> bool;
    fn is_piston_head(&self) -> bool;
}

pub trait TileStateInventoryHolder {
    type Inventory;
    /// The live inventory when the holder is placed, otherwise its snapshot.
    fn inventory(&self) -> &Self::Inventory;
    fn snapshot_inventory(&self) -> &Self::Inventory;
}

pub mod bed {
    use super::super::text::Component;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BedEnterProblem {
        TooFarAway,
        Obstructed,
        NotSafe,
        Explosion,
        Other,
    }

    pub trait BedEnterActionBridge {
        fn too_far_away(&self) -> BedEnterProblem {
            BedEnterProblem::TooFarAway
        }
        fn obstructed(&self) -> BedEnterProblem {
            BedEnterProblem::Obstructed
        }
        fn not_safe(&self) -> BedEnterProblem {
            BedEnterProblem::NotSafe
        }
        fn explosion(&self) -> BedEnterProblem {
            BedEnterProblem::Explosion
        }
        fn other(&self) -> BedEnterProblem {
            BedEnterProblem::Other
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BedRuleResult(bool);
    impl BedRuleResult {
        pub const ALLOWED: Self = Self(true);
        pub const TOO_MUCH_LIGHT: Self = Self(false);
        pub const NEVER: Self = Self(false);
        pub const fn success(self) -> bool {
            self.0
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct BedEnterAction {
        pub can_sleep: BedRuleResult,
        pub can_set_spawn: BedRuleResult,
        pub problem: Option<BedEnterProblem>,
        pub error_message: Option<Component>,
    }
}

pub mod fluid {
    use super::super::{Key, Location};

    pub trait FluidData<W = Key>: Clone {
        fn fluid_type(&self) -> &Key;
        fn compute_flow_direction(&self, location: &Location<W>) -> [f64; 3];
        fn level(&self) -> u8;
        fn compute_height(&self, location: &Location<W>) -> f32;
        fn is_source(&self) -> bool;
    }

    pub trait FallingFluidData<W = Key>: FluidData<W> {
        fn is_falling(&self) -> bool;
    }
    pub trait FlowingFluidData<W = Key>: FallingFluidData<W> {}

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FluidKind {
        Empty,
        Source,
        Flowing,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct FluidState {
        fluid_type: Key,
        level: u8,
        kind: FluidKind,
        falling: bool,
    }
    impl FluidState {
        pub fn new(fluid_type: Key, level: u8, kind: FluidKind, falling: bool) -> Option<Self> {
            (level <= 8).then_some(Self {
                fluid_type,
                level,
                kind,
                falling,
            })
        }
        pub fn fluid_type(&self) -> &Key {
            &self.fluid_type
        }
        pub fn level(&self) -> u8 {
            self.level
        }
        pub fn kind(&self) -> FluidKind {
            self.kind
        }
        pub fn is_falling(&self) -> bool {
            self.falling
        }
        pub fn is_source(&self) -> bool {
            self.kind == FluidKind::Source
        }
    }
}

pub mod pot {
    use super::{Key, Keyed};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PotPatternType(pub Key);
    impl Keyed for PotPatternType {
        fn key(&self) -> &Key {
            &self.0
        }
    }

    pub struct PotPatternTypes;

    impl PotPatternTypes {
        /// Generated vanilla registry keys. Resolve these keys in the decorated pot pattern registry.
        pub const ANGLER: &str = "minecraft:angler";
        pub const ARCHER: &str = "minecraft:archer";
        pub const ARMS_UP: &str = "minecraft:arms_up";
        pub const BLADE: &str = "minecraft:blade";
        pub const BREWER: &str = "minecraft:brewer";
        pub const BURN: &str = "minecraft:burn";
        pub const DANGER: &str = "minecraft:danger";
        pub const EXPLORER: &str = "minecraft:explorer";
        pub const FLOW: &str = "minecraft:flow";
        pub const FRIEND: &str = "minecraft:friend";
        pub const GUSTER: &str = "minecraft:guster";
        pub const HEART: &str = "minecraft:heart";
        pub const HEARTBREAK: &str = "minecraft:heartbreak";
        pub const HOWL: &str = "minecraft:howl";
        pub const MINER: &str = "minecraft:miner";
        pub const MOURNER: &str = "minecraft:mourner";
        pub const PLENTY: &str = "minecraft:plenty";
        pub const PRIZE: &str = "minecraft:prize";
        pub const SCRAPE: &str = "minecraft:scrape";
        pub const SHEAF: &str = "minecraft:sheaf";
        pub const SHELTER: &str = "minecraft:shelter";
        pub const SKULL: &str = "minecraft:skull";
        pub const SNORT: &str = "minecraft:snort";
    }
}
