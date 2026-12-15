//! Section-ordered box scans and caller-ordered point scans.

use std::ops::ControlFlow;

use super::{BlockPos, LevelHeightAccessor};

pub type BlockStateConsumer<'a, S> = dyn FnMut(BlockPos, &S) -> ControlFlow<()> + 'a;

pub trait BlockSection {
    type State;
    fn maybe_has(&self, predicate: &dyn Fn(&Self::State) -> bool) -> bool;
    fn block_state(&self, relative: [u8; 3]) -> &Self::State;
}

pub trait SectionReader: LevelHeightAccessor {
    type Section: BlockSection;
    fn section(&self, section_pos: BlockPos) -> Option<&Self::Section>;
    fn air(&self) -> &<Self::Section as BlockSection>::State;
}

type State<W> = <<W as SectionReader>::Section as BlockSection>::State;
type StatePredicate<'a, S> = Box<dyn Fn(&S) -> bool + 'a>;
type PositionPredicate<'a> = Box<dyn Fn(BlockPos) -> bool + 'a>;

#[derive(Clone, Copy)]
struct CacheEntry<'a, S> {
    key: BlockPos,
    section: Option<&'a S>,
}

pub struct FilteredSectionCache<'a, W: SectionReader + ?Sized> {
    level: &'a W,
    predicate: &'a dyn Fn(&State<W>) -> bool,
    cache: [Option<CacheEntry<'a, W::Section>>; 8],
}

impl<'a, W: SectionReader + ?Sized> FilteredSectionCache<'a, W> {
    pub fn new(level: &'a W, predicate: &'a dyn Fn(&State<W>) -> bool) -> Self {
        Self {
            level,
            predicate,
            cache: std::array::from_fn(|_| None),
        }
    }

    pub fn block_state(&mut self, pos: BlockPos) -> Option<&'a State<W>> {
        let section_pos = pos.map(|n| n >> 4);
        let [x, y, z] = section_pos.map(|n| (n & 1) as usize);
        if self.level.sections_count() == 0
            || !(self.level.min_section_y()..=self.level.max_section_y()).contains(&section_pos[1])
        {
            let air = self.level.air();
            return (self.predicate)(air).then_some(air);
        }
        let slot = &mut self.cache[(z << 2) | (y << 1) | x];
        if slot.as_ref().is_none_or(|entry| entry.key != section_pos) {
            let section = self
                .level
                .section(section_pos)
                .filter(|s| s.maybe_has(self.predicate));
            *slot = Some(CacheEntry {
                key: section_pos,
                section,
            });
        }
        let state = slot
            .as_ref()?
            .section?
            .block_state(pos.map(|n| (n & 15) as u8));
        (self.predicate)(state).then_some(state)
    }
}

pub struct BlockScanUtils;

impl BlockScanUtils {
    pub fn find_blocks_in_section<S: BlockSection>(
        section: &S,
        origin: BlockPos,
        from: [u8; 3],
        to: [u8; 3],
        predicate: &dyn Fn(&S::State) -> bool,
        consumer: &mut BlockStateConsumer<'_, S::State>,
    ) -> bool {
        let [end_x, end_y, end_z] = to.map(|n| n.min(15));
        for y in from[1]..=end_y {
            for z in from[2]..=end_z {
                for x in from[0]..=end_x {
                    let relative = [x, y, z];
                    let state = section.block_state(relative);
                    if predicate(state) {
                        let pos = std::array::from_fn(|axis| {
                            origin[axis].wrapping_add(i32::from(relative[axis]))
                        });
                        if consumer(pos, state).is_break() {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub fn find_blocks<W: SectionReader + ?Sized>(
        level: &W,
        from: BlockPos,
        to: BlockPos,
        predicate: &dyn Fn(&State<W>) -> bool,
        consumer: &mut BlockStateConsumer<'_, State<W>>,
    ) -> bool {
        let min: BlockPos = std::array::from_fn(|axis| from[axis].min(to[axis]));
        let max: BlockPos = std::array::from_fn(|axis| from[axis].max(to[axis]));
        let min_section = min.map(|n| n >> 4);
        let max_section = max.map(|n| n >> 4);

        if level.sections_count() != 0 {
            for x in min_section[0]..=max_section[0] {
                for z in min_section[2]..=max_section[2] {
                    for y in min_section[1].max(level.min_section_y())
                        ..=max_section[1].min(level.max_section_y())
                    {
                        let Some(section) = level.section([x, y, z]) else {
                            continue;
                        };
                        if !section.maybe_has(predicate) {
                            continue;
                        }
                        let origin = [x, y, z].map(|n| n << 4);
                        let low =
                            std::array::from_fn(|axis| (origin[axis].max(min[axis]) & 15) as u8);
                        let high = std::array::from_fn(|axis| {
                            ((origin[axis] | 15).min(max[axis]) & 15) as u8
                        });
                        if Self::find_blocks_in_section(
                            section, origin, low, high, predicate, consumer,
                        ) {
                            return true;
                        }
                    }
                }
            }
        }

        let air = level.air();
        let below = min[1] < level.min_y();
        let above = max[1] > level.max_y();
        if level.sections_count() == 0 {
            return predicate(air) && Self::scan_air(min, max, min[1], max[1], air, consumer);
        }
        if (below || above) && predicate(air) {
            if below && Self::scan_air(min, max, min[1], level.min_y() - 1, air, consumer) {
                return true;
            }
            if above && Self::scan_air(min, max, level.max_y() + 1, max[1], air, consumer) {
                return true;
            }
        }
        false
    }

    fn scan_air<S>(
        min: BlockPos,
        max: BlockPos,
        min_y: i32,
        max_y: i32,
        air: &S,
        consumer: &mut BlockStateConsumer<'_, S>,
    ) -> bool {
        for z in min[2]..=max[2] {
            for y in min_y..=max_y {
                for x in min[0]..=max[0] {
                    if consumer([x, y, z], air).is_break() {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn find_blocks_with_cache<W: SectionReader + ?Sized>(
        level: &W,
        positions: impl IntoIterator<Item = BlockPos>,
        predicate: &dyn Fn(&State<W>) -> bool,
        consumer: &mut BlockStateConsumer<'_, State<W>>,
    ) -> bool {
        let mut cache = FilteredSectionCache::new(level, predicate);
        for pos in positions {
            if let Some(state) = cache.block_state(pos)
                && consumer(pos, state).is_break()
            {
                return true;
            }
        }
        false
    }
}

pub trait BlockMatcher {
    type State;

    fn matches_state(&self, state: &Self::State) -> bool;
    fn scan(
        &self,
        predicate: &dyn Fn(&Self::State) -> bool,
        consumer: &mut BlockStateConsumer<'_, Self::State>,
    ) -> bool;

    fn for_each_until(
        &self,
        mut consumer: impl FnMut(BlockPos, &Self::State) -> ControlFlow<()>,
    ) -> bool {
        self.scan(&|state| self.matches_state(state), &mut consumer)
    }

    fn for_each(&self, mut consumer: impl FnMut(BlockPos, &Self::State)) {
        self.for_each_until(|pos, state| {
            consumer(pos, state);
            ControlFlow::Continue(())
        });
    }

    fn at_least_matched(&self, n: i32) -> bool {
        let mut count = 0;
        self.for_each_until(|_, _| {
            count += 1;
            if count >= n {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
    }

    fn at_most_matched(&self, n: i32) -> bool {
        !self.at_least_matched(n.wrapping_add(1))
    }
    fn any_matched(&self) -> bool {
        self.at_least_matched(1)
    }
    fn none_matched(&self) -> bool {
        !self.any_matched()
    }

    fn all_matched(&self) -> bool {
        !self.scan(&|state| !self.matches_state(state), &mut |_, _| {
            ControlFlow::Break(())
        })
    }
}

pub struct BoxBlockMatcher<'a, W: SectionReader + ?Sized> {
    level: &'a W,
    from: BlockPos,
    to: BlockPos,
    predicates: Vec<StatePredicate<'a, State<W>>>,
}

impl<'a, W: SectionReader + ?Sized> BoxBlockMatcher<'a, W> {
    pub fn new(level: &'a W, from: BlockPos, to: BlockPos) -> Self {
        Self {
            level,
            from,
            to,
            predicates: vec![],
        }
    }

    pub fn filter_state(mut self, predicate: impl Fn(&State<W>) -> bool + 'a) -> Self {
        self.predicates.push(Box::new(predicate));
        self
    }
}

impl<W: SectionReader + ?Sized> BlockMatcher for BoxBlockMatcher<'_, W> {
    type State = State<W>;

    fn matches_state(&self, state: &Self::State) -> bool {
        self.predicates.iter().all(|p| p(state))
    }

    fn scan(
        &self,
        predicate: &dyn Fn(&Self::State) -> bool,
        consumer: &mut BlockStateConsumer<'_, Self::State>,
    ) -> bool {
        BlockScanUtils::find_blocks(self.level, self.from, self.to, predicate, consumer)
    }
}

pub struct OrderedBlockMatcher<'a, W: SectionReader + ?Sized, I = Vec<BlockPos>> {
    level: &'a W,
    positions: I,
    position_filters: Vec<PositionPredicate<'a>>,
    state_filters: Vec<StatePredicate<'a, State<W>>>,
}

impl<'a, W: SectionReader + ?Sized, I: Clone + IntoIterator<Item = BlockPos>>
    OrderedBlockMatcher<'a, W, I>
{
    pub fn new(level: &'a W, positions: I) -> Self {
        Self {
            level,
            positions,
            position_filters: vec![],
            state_filters: vec![],
        }
    }

    pub fn filter_pos(mut self, predicate: impl Fn(BlockPos) -> bool + 'a) -> Self {
        self.position_filters.push(Box::new(predicate));
        self
    }

    pub fn filter_state(mut self, predicate: impl Fn(&State<W>) -> bool + 'a) -> Self {
        self.state_filters.push(Box::new(predicate));
        self
    }

    pub fn find_first(&self) -> Option<BlockPos> {
        self.find_first_where(|_, _| true)
    }

    pub fn find_first_where(
        &self,
        predicate: impl Fn(BlockPos, &State<W>) -> bool,
    ) -> Option<BlockPos> {
        let mut found = None;
        self.for_each_until(|pos, state| {
            if predicate(pos, state) {
                found = Some(pos);
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        found
    }
}

impl<W: SectionReader + ?Sized, I: Clone + IntoIterator<Item = BlockPos>> BlockMatcher
    for OrderedBlockMatcher<'_, W, I>
{
    type State = State<W>;

    fn matches_state(&self, state: &Self::State) -> bool {
        self.state_filters.iter().all(|p| p(state))
    }

    fn scan(
        &self,
        predicate: &dyn Fn(&Self::State) -> bool,
        consumer: &mut BlockStateConsumer<'_, Self::State>,
    ) -> bool {
        let positions = self
            .positions
            .clone()
            .into_iter()
            .filter(|&pos| self.position_filters.iter().all(|p| p(pos)));
        BlockScanUtils::find_blocks_with_cache(self.level, positions, predicate, consumer)
    }
}
