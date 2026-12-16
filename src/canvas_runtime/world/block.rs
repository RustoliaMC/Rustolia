//! Sleeping and time-gated block entity tick wrappers.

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
