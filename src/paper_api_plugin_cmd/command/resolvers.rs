use super::super::datacomponent::{ItemStack, PlayerProfile};
use super::super::{Component, Key};
use super::{CommandContext, CommandSourceStack, CommandSyntaxError, Entity, Player};
use std::future::Future;
use std::ops::Bound;
use std::pin::Pin;

pub trait ArgumentResolver<T> {
    fn resolve(&self, source: &dyn CommandSourceStack) -> Result<T, CommandSyntaxError>;
}

impl<T, F> ArgumentResolver<T> for F
where
    F: Fn(&dyn CommandSourceStack) -> Result<T, CommandSyntaxError>,
{
    fn resolve(&self, source: &dyn CommandSourceStack) -> Result<T, CommandSyntaxError> {
        self(source)
    }
}

pub trait SelectorArgumentResolver<T>: ArgumentResolver<T> {}
impl<T, R: ArgumentResolver<T> + ?Sized> SelectorArgumentResolver<T> for R {}

pub type EntitySelectorArgumentResolver = dyn SelectorArgumentResolver<Vec<Entity>>;
pub type PlayerSelectorArgumentResolver = dyn SelectorArgumentResolver<Vec<Player>>;
pub type PlayerProfileListResolver = dyn ArgumentResolver<Vec<PlayerProfile>>;
pub type AngleResolver = dyn ArgumentResolver<f32>;
pub type BlockPositionResolver = dyn ArgumentResolver<BlockPosition>;
pub type FinePositionResolver = dyn ArgumentResolver<FinePosition>;
pub type ColumnBlockPositionResolver = dyn ArgumentResolver<ColumnBlockPosition>;
pub type ColumnFinePositionResolver = dyn ArgumentResolver<ColumnFinePosition>;
pub type RotationResolver = dyn ArgumentResolver<Rotation>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockPosition {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FinePosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnBlockPosition {
    pub x: i32,
    pub z: i32,
}

impl ColumnBlockPosition {
    pub fn block_x(self) -> i32 {
        self.x
    }
    pub fn block_z(self) -> i32 {
        self.z
    }
    pub fn to_position(self, y: i32) -> BlockPosition {
        BlockPosition {
            x: self.x,
            y,
            z: self.z,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnFinePosition {
    pub x: f64,
    pub z: f64,
}

impl ColumnFinePosition {
    pub fn to_position(self, y: f64) -> FinePosition {
        FinePosition {
            x: self.x,
            y,
            z: self.z,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation {
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockInWorld {
    pub world: Key,
    pub position: BlockPosition,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockPredicateResult {
    True,
    False,
    UnloadedChunk,
}

impl BlockPredicateResult {
    pub fn as_boolean(self) -> bool {
        self == Self::True
    }
}

pub trait BlockInWorldPredicate {
    fn test(&self, block: &BlockInWorld, load_chunk: bool) -> BlockPredicateResult;
    fn test_block(&self, block: &BlockInWorld) -> BlockPredicateResult {
        self.test(block, true)
    }
}

pub trait ItemStackPredicate {
    fn test(&self, item: &ItemStack) -> bool;
}

impl<F: Fn(&ItemStack) -> bool> ItemStackPredicate for F {
    fn test(&self, item: &ItemStack) -> bool {
        self(item)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedMessage {
    pub content: String,
    pub unsigned_content: Option<Component>,
    pub sender: u128,
    pub timestamp_seconds: i64,
    pub timestamp_nanos: u32,
    pub salt: i64,
    pub signature: Option<Vec<u8>>,
}

pub type SignedMessageFuture<'a> =
    Pin<Box<dyn Future<Output = Result<SignedMessage, CommandSyntaxError>> + 'a>>;

pub trait SignedMessageResolver {
    fn content(&self) -> &str;
    fn resolve_signed_message<'a>(
        &'a self,
        argument_name: &str,
        context: &'a CommandContext<'_>,
    ) -> Result<SignedMessageFuture<'a>, CommandSyntaxError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidRange;

impl std::fmt::Display for InvalidRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid or incomparable range endpoints")
    }
}

impl std::error::Error for InvalidRange {}

#[derive(Clone, Debug, PartialEq)]
pub struct Range<T> {
    lower: Bound<T>,
    upper: Bound<T>,
}

impl<T: PartialOrd> Range<T> {
    pub fn new(lower: Bound<T>, upper: Bound<T>) -> Result<Self, InvalidRange> {
        use Bound::*;
        let ordered = match (&lower, &upper) {
            (Included(a), Included(b) | Excluded(b)) | (Excluded(a), Included(b)) => a <= b,
            (Excluded(a), Excluded(b)) => a < b,
            (Included(value) | Excluded(value), Unbounded)
            | (Unbounded, Included(value) | Excluded(value)) => value.partial_cmp(value).is_some(),
            (Unbounded, Unbounded) => true,
        };
        if ordered {
            Ok(Self { lower, upper })
        } else {
            Err(InvalidRange)
        }
    }

    pub fn closed(min: T, max: T) -> Result<Self, InvalidRange> {
        Self::new(Bound::Included(min), Bound::Included(max))
    }

    pub fn lower_bound(&self) -> Bound<&T> {
        self.lower.as_ref()
    }
    pub fn upper_bound(&self) -> Bound<&T> {
        self.upper.as_ref()
    }

    pub fn contains(&self, value: &T) -> bool {
        let starts = match &self.lower {
            Bound::Unbounded => value.partial_cmp(value).is_some(),
            Bound::Included(lower) => value >= lower,
            Bound::Excluded(lower) => value > lower,
        };
        starts
            && match &self.upper {
                Bound::Unbounded => true,
                Bound::Included(upper) => value <= upper,
                Bound::Excluded(upper) => value < upper,
            }
    }
}

mod sealed {
    pub trait BoundType {}
    impl BoundType for f64 {}
    impl BoundType for i32 {}
}

pub trait RangeProvider<T: sealed::BoundType> {
    fn range(&self) -> &Range<T>;
}

impl<T: sealed::BoundType> RangeProvider<T> for Range<T> {
    fn range(&self) -> &Range<T> {
        self
    }
}

pub trait DoubleRangeProvider: RangeProvider<f64> {}
impl<T: RangeProvider<f64> + ?Sized> DoubleRangeProvider for T {}
pub trait IntegerRangeProvider: RangeProvider<i32> {}
impl<T: RangeProvider<i32> + ?Sized> IntegerRangeProvider for T {}
