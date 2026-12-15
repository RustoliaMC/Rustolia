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
}

enum Ticker<T> {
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

    pub fn wake_up_now(&mut self) {
        if let Some(ticker) = self.sleeping_ticker.take()
            && self.wrapper.is_some()
        {
            self.wrapper = Some(ticker);
        }
    }

    pub fn set_wrapper(&mut self, ticker: Option<T>) {
        self.wrapper = ticker.map(Ticker::Active);
    }

    pub fn set_ticker(&mut self, delegate: T) {
        if self.wrapper.is_some() {
            self.wrapper = Some(Ticker::Active(delegate));
        }
    }

    pub fn set_timed_ticker(&mut self, invoker: SleepUntilTimeBlockEntityTickInvoker<T>) {
        if self.wrapper.is_some() {
            self.wrapper = Some(Ticker::Timed(invoker));
        }
    }

    pub fn ticker_position(&self) -> Option<[i32; 3]> {
        match self.wrapper.as_ref()? {
            Ticker::Sleeping => None,
            _ => Some(self.entity.position()),
        }
    }

    pub fn region_position(&self) -> [i32; 3] {
        self.entity.position()
    }

    pub fn ticker_kind(&self) -> Option<&str> {
        Some(match self.wrapper.as_ref()? {
            Ticker::Sleeping => "<lithium_sleeping>",
            _ => self.entity.kind(),
        })
    }

    pub fn ticker_is_removed(&self) -> bool {
        matches!(self.wrapper, Some(Ticker::Active(_) | Ticker::Timed(_)))
            && self.entity.is_removed()
    }

    pub fn tick(&mut self) {
        if let Some(Ticker::Timed(invoker)) = self.wrapper.as_ref()
            && invoker.ready_at(self.entity.game_time())
            && let Some(Ticker::Timed(invoker)) = self.wrapper.take()
        {
            self.wrapper = Some(Ticker::Active(invoker.delegate));
        }
        if let Some(Ticker::Active(ticker)) = &mut self.wrapper {
            ticker.tick(&mut self.entity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Entity(i64, usize);

    impl BlockEntity for Entity {
        fn game_time(&self) -> i64 {
            self.0
        }
        fn is_removed(&self) -> bool {
            false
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
        let mut state =
            SleepingBlockEntity::new(Entity(0, 0), Some(|entity: &mut Entity| entity.1 += 1));
        state.tick();
        state.start_sleeping();
        state.start_sleeping();
        state.tick();
        assert!(state.is_sleeping());
        assert_eq!(state.region_position(), [4, 5, 6]);
        assert_eq!(state.ticker_position(), None);
        assert_eq!(state.ticker_kind(), Some("<lithium_sleeping>"));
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
            SleepingBlockEntity::new(Entity(i64::MIN, 0), Some(tick as fn(&mut Entity)));
        state.set_timed_ticker(SleepUntilTimeBlockEntityTickInvoker {
            sleep_until_tick_exclusive: i64::MAX,
            delegate: tick,
        });
        state.tick();
        state.entity.0 = i64::MAX - 1;
        state.tick();
        assert_eq!(state.entity.1, 0);
        state.entity.0 = i64::MAX;
        state.tick();
        state.entity.0 = i64::MIN;
        state.tick();
        assert_eq!(state.entity.1, 2);
    }
}
