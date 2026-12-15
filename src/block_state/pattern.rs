//! Lazy world lookups and oriented three-dimensional block patterns.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use crate::phys::{BlockPos, Direction};

pub trait PatternWorld {
    type State: ?Sized;
    type BlockEntity: ?Sized;

    fn has_chunk_at(&self, pos: BlockPos) -> bool;
    fn block_state(&self, pos: BlockPos) -> Option<&Self::State>;
    fn block_entity(&self, pos: BlockPos) -> Option<&Self::BlockEntity>;
}

pub struct BlockInWorld<'a, W: PatternWorld + ?Sized> {
    world: &'a W,
    pos: BlockPos,
    load_chunks: bool,
    state: Cell<Option<&'a W::State>>,
    entity: OnceCell<Option<&'a W::BlockEntity>>,
}

impl<'a, W: PatternWorld + ?Sized> BlockInWorld<'a, W> {
    pub fn new(world: &'a W, pos: BlockPos, load_chunks: bool) -> Self {
        Self {
            world,
            pos,
            load_chunks,
            state: Cell::new(None),
            entity: OnceCell::new(),
        }
    }

    pub fn world(&self) -> &'a W {
        self.world
    }

    pub fn pos(&self) -> BlockPos {
        self.pos
    }

    pub fn state(&self) -> Option<&'a W::State> {
        if let Some(state) = self.state.get() {
            return Some(state);
        }
        if self.load_chunks || self.world.has_chunk_at(self.pos) {
            self.state.set(self.world.block_state(self.pos));
        }
        self.state.get()
    }

    pub fn entity(&self) -> Option<&'a W::BlockEntity> {
        *self
            .entity
            .get_or_init(|| self.world.block_entity(self.pos))
    }

    pub fn has_state(
        predicate: impl Fn(Option<&W::State>) -> bool,
    ) -> impl for<'b> Fn(Option<&BlockInWorld<'b, W>>) -> bool {
        move |input| input.is_some_and(|block| predicate(block.state()))
    }
}

type BlockTest<W> = Arc<dyn for<'a> Fn(&BlockInWorld<'a, W>) -> bool + Send + Sync>;

pub struct BlockPatternBuilder<W: PatternWorld + ?Sized> {
    aisles: Vec<Vec<Vec<u16>>>,
    symbols: HashMap<u16, BlockTest<W>>,
    width: usize,
    height: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PatternError {
    EmptyAisle,
    WrongHeight { expected: usize, actual: usize },
    WrongWidth { expected: usize, actual: usize },
    MissingPredicates(Vec<u16>),
    InvalidOrientation,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyAisle => f.write_str("empty pattern for aisle"),
            Self::WrongHeight { expected, actual } => {
                write!(f, "expected aisle height {expected}, found {actual}")
            }
            Self::WrongWidth { expected, actual } => {
                write!(f, "expected row width {expected}, found {actual}")
            }
            Self::MissingPredicates(symbols) => {
                write!(
                    f,
                    "missing predicates for {:?}",
                    String::from_utf16_lossy(symbols)
                )
            }
            Self::InvalidOrientation => f.write_str("forwards and up must be perpendicular"),
        }
    }
}

impl std::error::Error for PatternError {}

impl<W: PatternWorld + ?Sized> BlockPatternBuilder<W> {
    pub fn start() -> Self {
        let mut symbols = HashMap::<_, BlockTest<W>>::new();
        symbols.insert(u16::from(b' '), Arc::new(|_| true));
        Self {
            aisles: Vec::new(),
            symbols,
            width: 0,
            height: 0,
        }
    }

    pub fn aisle(&mut self, rows: &[&str]) -> Result<&mut Self, PatternError> {
        let first = rows
            .first()
            .filter(|row| !row.is_empty())
            .ok_or(PatternError::EmptyAisle)?;
        let (height, width) = if self.aisles.is_empty() {
            (rows.len(), first.encode_utf16().count())
        } else {
            (self.height, self.width)
        };
        if rows.len() != height {
            return Err(PatternError::WrongHeight {
                expected: height,
                actual: rows.len(),
            });
        }

        let mut aisle = Vec::with_capacity(height);
        for row in rows {
            let units: Vec<_> = row.encode_utf16().collect();
            if units.len() != width {
                return Err(PatternError::WrongWidth {
                    expected: width,
                    actual: units.len(),
                });
            }
            aisle.push(units);
        }
        (self.height, self.width) = (height, width);
        self.aisles.push(aisle);
        Ok(self)
    }

    /// Binds a Java char, represented as one UTF-16 code unit.
    pub fn where_symbol(
        &mut self,
        symbol: u16,
        predicate: impl for<'a> Fn(&BlockInWorld<'a, W>) -> bool + Send + Sync + 'static,
    ) -> &mut Self {
        self.symbols.insert(symbol, Arc::new(predicate));
        self
    }

    pub fn build(&self) -> Result<BlockPattern<W>, PatternError> {
        let missing: BTreeSet<_> = self
            .aisles
            .iter()
            .flatten()
            .flatten()
            .copied()
            .filter(|symbol| !self.symbols.contains_key(symbol))
            .collect();
        if !missing.is_empty() {
            return Err(PatternError::MissingPredicates(
                missing.into_iter().collect(),
            ));
        }
        let cells = self
            .aisles
            .iter()
            .flatten()
            .flatten()
            .map(|symbol| self.symbols[symbol].clone())
            .collect();
        Ok(BlockPattern {
            cells,
            width: self.width,
            height: self.height,
            depth: self.aisles.len(),
        })
    }
}

pub struct BlockPattern<W: PatternWorld + ?Sized> {
    cells: Vec<BlockTest<W>>,
    width: usize,
    height: usize,
    depth: usize,
}

type BlockCache<'a, W> = HashMap<BlockPos, Rc<BlockInWorld<'a, W>>>;

pub struct BlockPatternMatch<'a, W: PatternWorld + ?Sized> {
    front_top_left: BlockPos,
    forwards: Direction,
    up: Direction,
    width: usize,
    height: usize,
    depth: usize,
    world: &'a W,
    cache: RefCell<BlockCache<'a, W>>,
}

impl<W: PatternWorld + ?Sized> BlockPattern<W> {
    pub fn dimensions(&self) -> [usize; 3] {
        [self.width, self.height, self.depth]
    }

    pub fn matches<'a>(
        &self,
        world: &'a W,
        origin: BlockPos,
        forwards: Direction,
        up: Direction,
    ) -> Result<Option<BlockPatternMatch<'a, W>>, PatternError> {
        if forwards.axis() == up.axis() {
            return Err(PatternError::InvalidOrientation);
        }
        let mut cache = HashMap::new();
        Ok(self
            .matches_at(world, origin, forwards, up, &mut cache)
            .then(|| self.make_match(world, origin, forwards, up, cache)))
    }

    pub fn find<'a>(&self, world: &'a W, origin: BlockPos) -> Option<BlockPatternMatch<'a, W>> {
        let mut cache = HashMap::new();
        let span = self.width.max(self.height).max(self.depth) as i32 - 1;
        let end = origin.map(|coordinate| coordinate.wrapping_add(span));
        let [min_x, min_y, min_z] = std::array::from_fn(|i| origin[i].min(end[i]));
        let [max_x, max_y, max_z] = std::array::from_fn(|i| origin[i].max(end[i]));
        for z in min_z..=max_z {
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    let pos = [x, y, z];
                    for forwards in Direction::ALL {
                        for up in Direction::ALL {
                            if forwards.axis() != up.axis()
                                && self.matches_at(world, pos, forwards, up, &mut cache)
                            {
                                return Some(self.make_match(world, pos, forwards, up, cache));
                            }
                        }
                    }
                }
            }
        }
        None
    }

    fn matches_at<'a>(
        &self,
        world: &'a W,
        origin: BlockPos,
        forwards: Direction,
        up: Direction,
        cache: &mut BlockCache<'a, W>,
    ) -> bool {
        let basis = Basis::new(forwards, up);
        for x in 0..self.width {
            for y in 0..self.height {
                for z in 0..self.depth {
                    let pos = basis.translate(origin, [x as i32, y as i32, z as i32]);
                    let block = cache
                        .entry(pos)
                        .or_insert_with(|| Rc::new(BlockInWorld::new(world, pos, false)));
                    let cell = (z * self.height + y) * self.width + x;
                    if !self.cells[cell](block) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn make_match<'a>(
        &self,
        world: &'a W,
        front_top_left: BlockPos,
        forwards: Direction,
        up: Direction,
        cache: BlockCache<'a, W>,
    ) -> BlockPatternMatch<'a, W> {
        BlockPatternMatch {
            front_top_left,
            forwards,
            up,
            width: self.width,
            height: self.height,
            depth: self.depth,
            world,
            cache: RefCell::new(cache),
        }
    }
}

impl<'a, W: PatternWorld + ?Sized> BlockPatternMatch<'a, W> {
    pub fn front_top_left(&self) -> BlockPos {
        self.front_top_left
    }

    pub fn forwards(&self) -> Direction {
        self.forwards
    }

    pub fn up(&self) -> Direction {
        self.up
    }

    pub fn dimensions(&self) -> [usize; 3] {
        [self.width, self.height, self.depth]
    }

    pub fn block(&self, right: i32, down: i32, forwards: i32) -> Rc<BlockInWorld<'a, W>> {
        let pos = Basis::new(self.forwards, self.up)
            .translate(self.front_top_left, [right, down, forwards]);
        self.cache
            .borrow_mut()
            .entry(pos)
            .or_insert_with(|| Rc::new(BlockInWorld::new(self.world, pos, false)))
            .clone()
    }
}

pub fn translate_and_rotate(
    origin: BlockPos,
    forwards: Direction,
    up: Direction,
    offset: [i32; 3],
) -> Result<BlockPos, PatternError> {
    if forwards.axis() == up.axis() {
        return Err(PatternError::InvalidOrientation);
    }
    Ok(Basis::new(forwards, up).translate(origin, offset))
}

struct Basis {
    right: [i32; 3],
    up: [i32; 3],
    forwards: [i32; 3],
}

impl Basis {
    fn new(forwards: Direction, up: Direction) -> Self {
        let [fx, fy, fz] = forwards.step();
        let [ux, uy, uz] = up.step();
        Self {
            right: [fy * uz - fz * uy, fz * ux - fx * uz, fx * uy - fy * ux],
            up: [ux, uy, uz],
            forwards: [fx, fy, fz],
        }
    }

    fn translate(&self, origin: BlockPos, [right, down, forwards]: [i32; 3]) -> BlockPos {
        std::array::from_fn(|i| {
            origin[i]
                .wrapping_add(self.right[i].wrapping_mul(right))
                .wrapping_sub(self.up[i].wrapping_mul(down))
                .wrapping_add(self.forwards[i].wrapping_mul(forwards))
        })
    }
}
