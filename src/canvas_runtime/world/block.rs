//! Canvas block-state flags and block entity tick wrappers.

use crate::fluids::Fluids;
use crate::registry::{BlockMetadata, RegistrySnapshot};

pub struct BlockTags;

impl BlockTags {
    pub const RANDOMLY_TICKING: u8 = 0x01;
    pub const WATER: u8 = 0x02;
    pub const LAVA: u8 = 0x04;
    pub const CAN_HOLD_ANY_FLUID: u8 = 0x08;
    pub const INTERACTS_WITH_PRECIPITATION: u8 = 0x10;
    pub const FLUID: u8 = Self::WATER | Self::LAVA;

    /// Classify a state from the pinned block and fluid snapshots.
    pub fn init(registry: &RegistrySnapshot, fluids: &Fluids, state_id: u32) -> Option<u8> {
        Self::classify(registry, state_id, fluids.can_hold_any_fluid(state_id)?)
    }

    fn classify(registry: &RegistrySnapshot, state_id: u32, can_hold: bool) -> Option<u8> {
        let state = registry.block_state(state_id)?;
        let metadata = registry.block_metadata(state_id)?;
        Some(Self::flags(
            &state.name,
            Self::contained_fluid(registry, metadata)?,
            can_hold,
            metadata.randomly_ticking,
        ))
    }

    pub(crate) fn contained_fluid(
        registry: &RegistrySnapshot,
        metadata: &BlockMetadata,
    ) -> Option<u8> {
        if !metadata.has_fluid {
            return Some(0);
        }
        Some(Self::fluid_flags(
            &registry.fluid_state(metadata.fluid_state)?.name,
        ))
    }

    fn fluid_flags(name: &str) -> u8 {
        match name {
            "minecraft:water" | "minecraft:flowing_water" => Self::WATER,
            "minecraft:lava" | "minecraft:flowing_lava" => Self::LAVA,
            _ => 0,
        }
    }

    fn flags(block: &str, fluid: u8, can_hold_any_fluid: bool, randomly_ticking: bool) -> u8 {
        fluid
            | (u8::from(can_hold_any_fluid) * Self::CAN_HOLD_ANY_FLUID)
            | (u8::from(randomly_ticking) * Self::RANDOMLY_TICKING)
            | (u8::from(Self::interacts_with_precipitation(block))
                * Self::INTERACTS_WITH_PRECIPITATION)
    }

    fn interacts_with_precipitation(block: &str) -> bool {
        matches!(
            block,
            "minecraft:cauldron"
                | "minecraft:water_cauldron"
                | "minecraft:powder_snow_cauldron"
                | "minecraft:water"
                | "minecraft:lava"
        )
    }
}

/// Optional values supplied by a host with custom fluid tags or block classes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockTagOverrides {
    pub randomly_ticking: Option<bool>,
    pub water: Option<bool>,
    pub lava: Option<bool>,
    pub can_hold_any_fluid: Option<bool>,
    pub interacts_with_precipitation: Option<bool>,
}

impl BlockTagOverrides {
    fn apply(self, mut flags: u8) -> u8 {
        for (mask, override_value) in [
            (BlockTags::RANDOMLY_TICKING, self.randomly_ticking),
            (BlockTags::WATER, self.water),
            (BlockTags::LAVA, self.lava),
            (BlockTags::CAN_HOLD_ANY_FLUID, self.can_hold_any_fluid),
            (
                BlockTags::INTERACTS_WITH_PRECIPITATION,
                self.interacts_with_precipitation,
            ),
        ] {
            if let Some(value) = override_value {
                flags = (flags & !mask) | (u8::from(value) * mask);
            }
        }
        flags
    }
}

/// One precomputed byte per runtime ID, built from a matched registry and fluid
/// snapshot. Rebuild the table when those snapshots or host overrides change.
#[derive(Clone, Debug)]
pub struct BlockTagCache {
    tags: Box<[u8]>,
}

impl BlockTagCache {
    const MISSING: u8 = u8::MAX;

    pub fn new(registry: &RegistrySnapshot, fluids: &Fluids) -> Self {
        Self::from_fluid_holding(registry, |id| fluids.can_hold_any_fluid(id))
    }

    pub(crate) fn from_fluid_holding(
        registry: &RegistrySnapshot,
        mut can_hold: impl FnMut(u32) -> Option<bool>,
    ) -> Self {
        Self::build(registry.block_states().len(), |id| {
            BlockTags::classify(registry, id, can_hold(id)?)
        })
    }

    pub fn with_overrides(
        registry: &RegistrySnapshot,
        fluids: &Fluids,
        mut overrides: impl FnMut(u32) -> BlockTagOverrides,
    ) -> Self {
        Self::build(registry.block_states().len(), |state_id| {
            let flags = BlockTags::init(registry, fluids, state_id)?;
            Some(overrides(state_id).apply(flags))
        })
    }

    fn build(states: usize, mut classify: impl FnMut(u32) -> Option<u8>) -> Self {
        let tags = (0..states)
            .map(|id| classify(id as u32).unwrap_or(Self::MISSING))
            .collect();
        Self { tags }
    }

    pub fn get(&self, state_id: u32) -> Option<u8> {
        self.tags
            .get(state_id as usize)
            .copied()
            .filter(|&flags| flags != Self::MISSING)
    }

    pub fn len(&self) -> usize {
        self.tags.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }
}

pub trait BlockEntityTicker<E> {
    fn tick(&mut self, entity: &mut E);
}

impl<E, F: FnMut(&mut E)> BlockEntityTicker<E> for F {
    fn tick(&mut self, entity: &mut E) {
        self(entity);
    }
}

pub trait BlockEntity {
    /// The level's game time on the current tick, including its region-local time.
    fn game_time(&self) -> i64;
    fn is_removed(&self) -> bool;
    fn position(&self) -> [i32; 3];
    fn kind(&self) -> &str;
}

pub struct SleepUntilTimeBlockEntityTickInvoker<T> {
    pub sleep_until_tick_exclusive: i64,
    pub delegate: T,
}

impl<T> SleepUntilTimeBlockEntityTickInvoker<T> {
    pub fn ready_at(&self, game_time: i64) -> bool {
        game_time >= self.sleep_until_tick_exclusive
    }

    pub fn tick<E: BlockEntity>(mut self, state: &mut SleepingBlockEntity<E, T>) -> Option<Self>
    where
        T: BlockEntityTicker<E>,
    {
        if !self.ready_at(state.entity.game_time()) {
            return Some(self);
        }
        if state.wrapper.is_some() {
            state.set_ticker(self.delegate);
            state.tick();
        } else {
            self.delegate.tick(&mut state.entity);
        }
        None
    }

    pub fn is_removed(&self, entity: &impl BlockEntity) -> bool {
        entity.is_removed()
    }

    pub fn position(&self, entity: &impl BlockEntity) -> [i32; 3] {
        entity.position()
    }

    pub fn kind<'a>(&self, entity: &'a impl BlockEntity) -> &'a str {
        entity.kind()
    }

    pub fn tile_entity<'a, E: BlockEntity>(&self, entity: &'a E) -> &'a E {
        entity
    }
}

pub enum Ticker<T> {
    Active(T),
    Sleeping,
    Timed(SleepUntilTimeBlockEntityTickInvoker<T>),
}

pub struct SleepingBlockEntity<E, T> {
    pub entity: E,
    wrapper: Option<Ticker<T>>,
    sleeping_ticker: Option<Ticker<T>>,
}

impl<E: BlockEntity, T: BlockEntityTicker<E>> SleepingBlockEntity<E, T> {
    pub fn new(entity: E, ticker: Option<T>) -> Self {
        Self {
            entity,
            wrapper: ticker.map(Ticker::Active),
            sleeping_ticker: None,
        }
    }

    pub fn is_sleeping(&self) -> bool {
        self.sleeping_ticker.is_some()
    }

    pub fn start_sleeping(&mut self) {
        if !self.is_sleeping() && self.wrapper.is_some() {
            self.sleeping_ticker = self.wrapper.replace(Ticker::Sleeping);
        }
    }

    pub fn on_change(&mut self) {}

    pub fn wake_up_now(&mut self) {
        if let Some(ticker) = self.sleeping_ticker.take() {
            self.rebind(ticker);
        }
    }

    pub fn tick_wrapper(&self) -> Option<&Ticker<T>> {
        self.wrapper.as_ref()
    }

    pub fn set_tick_wrapper(&mut self, ticker: Option<Ticker<T>>) {
        self.wrapper = ticker;
    }

    pub fn set_wrapper(&mut self, ticker: Option<T>) {
        self.set_tick_wrapper(ticker.map(Ticker::Active));
    }

    pub fn sleeping_ticker(&self) -> Option<&Ticker<T>> {
        self.sleeping_ticker.as_ref()
    }

    pub fn set_sleeping_ticker(&mut self, ticker: Option<Ticker<T>>) {
        self.sleeping_ticker = ticker;
    }

    pub fn set_ticker(&mut self, delegate: T) {
        self.rebind(Ticker::Active(delegate));
    }

    pub fn set_timed_ticker(&mut self, invoker: SleepUntilTimeBlockEntityTickInvoker<T>) {
        self.rebind(Ticker::Timed(invoker));
    }

    pub fn sleep_until(&mut self, sleep_until_tick_exclusive: i64, delegate: T) {
        self.set_timed_ticker(SleepUntilTimeBlockEntityTickInvoker {
            sleep_until_tick_exclusive,
            delegate,
        });
    }

    fn rebind(&mut self, ticker: Ticker<T>) {
        if self.wrapper.is_some() {
            self.wrapper = Some(ticker);
        }
    }

    pub fn ticker_position(&self) -> Option<[i32; 3]> {
        match self.wrapper.as_ref()? {
            Ticker::Sleeping => None,
            Ticker::Timed(invoker) => Some(invoker.position(&self.entity)),
            Ticker::Active(_) => Some(self.entity.position()),
        }
    }

    pub fn region_position(&self) -> [i32; 3] {
        self.region_entity().position()
    }

    pub fn region_entity(&self) -> &E {
        &self.entity
    }

    pub fn ticker_entity(&self) -> Option<&E> {
        match self.wrapper.as_ref()? {
            Ticker::Sleeping => None,
            Ticker::Timed(invoker) => Some(invoker.tile_entity(&self.entity)),
            Ticker::Active(_) => Some(&self.entity),
        }
    }

    pub fn ticker_kind(&self) -> Option<&str> {
        Some(match self.wrapper.as_ref()? {
            Ticker::Sleeping => "<lithium_sleeping>",
            Ticker::Timed(invoker) => invoker.kind(&self.entity),
            Ticker::Active(_) => self.entity.kind(),
        })
    }

    pub fn ticker_is_removed(&self) -> bool {
        match self.wrapper.as_ref() {
            Some(Ticker::Timed(invoker)) => invoker.is_removed(&self.entity),
            Some(Ticker::Active(_)) => self.entity.is_removed(),
            _ => false,
        }
    }

    pub fn tick(&mut self) {
        match self.wrapper.as_mut() {
            Some(Ticker::Active(ticker)) => ticker.tick(&mut self.entity),
            Some(wrapper @ Ticker::Timed(_)) => {
                let Ticker::Timed(invoker) = std::mem::replace(wrapper, Ticker::Sleeping) else {
                    unreachable!("matched timed ticker");
                };
                if let Some(pending) = invoker.tick(self) {
                    self.set_timed_ticker(pending);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_tags_combine_independent_canvas_bits() {
        for (name, expected) in [
            ("minecraft:water", BlockTags::WATER),
            ("minecraft:flowing_water", BlockTags::WATER),
            ("minecraft:lava", BlockTags::LAVA),
            ("minecraft:flowing_lava", BlockTags::LAVA),
            ("minecraft:empty", 0),
            ("example:water", 0),
        ] {
            assert_eq!(BlockTags::fluid_flags(name), expected);
        }
        let wet = BlockTags::flags("minecraft:oak_slab", BlockTags::WATER, true, true);
        assert_eq!(wet, 0x0b);
        assert_eq!(wet & BlockTags::FLUID, 0x02);
        assert_eq!(BlockTags::flags("minecraft:stone", 0, false, false), 0);
        for block in [
            "cauldron",
            "water_cauldron",
            "powder_snow_cauldron",
            "water",
            "lava",
        ] {
            let block = format!("minecraft:{block}");
            assert_eq!(BlockTags::flags(&block, 0, false, false), 0x10);
        }
        for block in [
            "minecraft:lava_cauldron",
            "minecraft:bubble_column",
            "minecraft:kelp",
            "example:cauldron",
        ] {
            assert!(!BlockTags::interacts_with_precipitation(block));
        }
    }

    struct Entity(i64, usize, bool);

    impl BlockEntity for Entity {
        fn game_time(&self) -> i64 {
            self.0
        }
        fn is_removed(&self) -> bool {
            self.2
        }
        fn position(&self) -> [i32; 3] {
            [4, 5, 6]
        }
        fn kind(&self) -> &str {
            "test"
        }
    }

    #[test]
    fn sleep_preserves_region_position_and_restores_saved_ticker() {
        let mut state = SleepingBlockEntity::new(
            Entity(0, 0, true),
            Some(|entity: &mut Entity| entity.1 += 1),
        );
        state.tick();
        state.start_sleeping();
        state.start_sleeping();
        state.on_change();
        state.tick();
        assert!(state.is_sleeping());
        assert_eq!(state.region_position(), [4, 5, 6]);
        assert_eq!(state.ticker_position(), None);
        assert_eq!(state.ticker_kind(), Some("<lithium_sleeping>"));
        assert!(state.ticker_entity().is_none());
        assert!(!state.ticker_is_removed());
        assert!(std::ptr::eq(state.region_entity(), &state.entity));
        assert!(matches!(state.tick_wrapper(), Some(Ticker::Sleeping)));
        assert!(matches!(state.sleeping_ticker(), Some(Ticker::Active(_))));
        assert_eq!(state.entity.1, 1);
        state.wake_up_now();
        state.wake_up_now();
        state.tick();
        assert_eq!(state.entity.1, 2);
        state.set_wrapper(None);
        state.start_sleeping();
        assert!(!state.is_sleeping());
    }

    #[test]
    fn timed_ticker_rebinds_and_ticks_at_exclusive_boundary() {
        fn tick(entity: &mut Entity) {
            entity.1 += 1;
        }
        let mut state =
            SleepingBlockEntity::new(Entity(i64::MIN, 0, true), Some(tick as fn(&mut Entity)));
        state.set_timed_ticker(SleepUntilTimeBlockEntityTickInvoker {
            sleep_until_tick_exclusive: i64::MAX,
            delegate: tick,
        });
        state.tick();
        assert_eq!(state.ticker_position(), Some([4, 5, 6]));
        assert_eq!(state.ticker_kind(), Some("test"));
        assert!(std::ptr::eq(state.ticker_entity().unwrap(), &state.entity));
        assert!(state.ticker_is_removed());
        state.entity.0 = i64::MAX - 1;
        state.tick();
        assert_eq!(state.entity.1, 0);
        state.entity.0 = i64::MAX;
        state.tick();
        assert!(matches!(state.tick_wrapper(), Some(Ticker::Active(_))));
        state.entity.0 = i64::MIN;
        state.tick();
        assert_eq!(state.entity.1, 2);
    }

    type TestTicker = fn(&mut Entity);

    fn first(entity: &mut Entity) {
        entity.1 += 1;
    }

    fn second(entity: &mut Entity) {
        entity.1 += 10;
    }

    #[test]
    fn wake_restores_saved_timed_delegate_over_replacement_wrapper() {
        let mut state =
            SleepingBlockEntity::<_, TestTicker>::new(Entity(-4, 0, false), Some(first));
        state.sleep_until(-3, second);
        assert!(!state.is_sleeping());
        state.start_sleeping();
        assert!(matches!(state.sleeping_ticker(), Some(Ticker::Timed(_))));
        state.set_tick_wrapper(Some(Ticker::Active(first)));
        state.wake_up_now();
        assert!(!state.is_sleeping());
        state.tick();
        assert_eq!(state.entity.1, 0);
        state.entity.0 = 4;
        state.tick();
        assert_eq!(state.entity.1, 10);
    }

    #[test]
    fn missing_wrapper_ignores_rebinds_and_wake_still_clears_saved_ticker() {
        let mut state = SleepingBlockEntity::<_, TestTicker>::new(Entity(0, 0, false), None);
        state.set_ticker(second);
        state.sleep_until(0, second);
        assert!(state.tick_wrapper().is_none());
        state.set_sleeping_ticker(Some(Ticker::Active(first)));
        assert!(state.is_sleeping());
        state.wake_up_now();
        assert!(state.sleeping_ticker().is_none());
        assert!(state.ticker_entity().is_none());
        assert_eq!(state.ticker_position(), None);
        assert_eq!(state.ticker_kind(), None);
        assert!(!state.ticker_is_removed());
        state.tick();
        assert_eq!(state.entity.1, 0);
    }

    #[test]
    fn timed_invoker_ticks_delegate_even_when_rebinding_has_no_wrapper() {
        let mut state = SleepingBlockEntity::<_, TestTicker>::new(Entity(0, 0, false), None);
        let invoker = SleepUntilTimeBlockEntityTickInvoker {
            sleep_until_tick_exclusive: 1,
            delegate: first as TestTicker,
        };
        let pending = invoker.tick(&mut state).unwrap();
        assert_eq!(state.entity.1, 0);
        state.entity.0 = 1;
        assert!(pending.tick(&mut state).is_none());
        assert_eq!(state.entity.1, 1);
        assert!(state.tick_wrapper().is_none());
    }
}

#[cfg(test)]
mod block_tag_cache_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn cache_retains_all_flags_and_distinguishes_missing_states_from_zero() {
        let visits = Cell::new(0);
        let cache = BlockTagCache::build(4, |id| {
            visits.set(visits.get() + 1);
            match id {
                0 => Some(0),
                1 => Some(BlockTags::flags(
                    "minecraft:water",
                    BlockTags::WATER,
                    true,
                    true,
                )),
                2 => Some(
                    BlockTagOverrides {
                        lava: Some(true),
                        water: Some(false),
                        interacts_with_precipitation: Some(false),
                        ..BlockTagOverrides::default()
                    }
                    .apply(0x1f),
                ),
                _ => None,
            }
        });
        assert!(!cache.is_empty());
        assert_eq!(cache.len(), 4);
        for _ in 0..4 {
            assert_eq!(cache.get(0), Some(0));
            assert_eq!(cache.get(1), Some(0x1b));
            assert_eq!(cache.get(2), Some(0x0d));
            assert_eq!(cache.get(3), None);
            assert_eq!(cache.get(u32::MAX), None);
        }
        assert_eq!(visits.get(), 4);
        assert!(BlockTagCache::build(0, |_| -> Option<u8> { unreachable!() }).is_empty());
    }

    #[test]
    #[ignore = "requires vanilla registry and fluids snapshots"]
    fn cache_matches_snapshot_classification_and_applies_per_state_overrides() -> std::io::Result<()>
    {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let fluids = Fluids::load(crate::fluids::VANILLA_FLUIDS, &registry)?;
        let base = BlockTagCache::new(&registry, &fluids);
        let water = registry.default_block_state("minecraft:water").unwrap();
        let overridden = BlockTagCache::with_overrides(&registry, &fluids, |id| {
            if id == water {
                BlockTagOverrides {
                    lava: Some(true),
                    ..BlockTagOverrides::default()
                }
            } else {
                BlockTagOverrides::default()
            }
        });
        for id in 0..registry.block_states().len() as u32 {
            assert_eq!(base.get(id), BlockTags::init(&registry, &fluids, id));
            assert_eq!(
                overridden.get(id),
                base.get(id).map(|flags| {
                    if id == water {
                        flags | BlockTags::LAVA
                    } else {
                        flags
                    }
                })
            );
        }
        assert_eq!(
            overridden.get(water).unwrap() & BlockTags::FLUID,
            BlockTags::FLUID
        );
        Ok(())
    }
}
