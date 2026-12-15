//! WanderingTraderSpawner.tick, after the local-player gate in ServerChunkCache.
use super::*;

impl Simulation {
    pub(in crate::play::world) fn trader_attempt(
        &self,
        chunks: &mut Chunks,
        random: &mut impl RandomSource,
    ) -> bool {
        if self.dimension != BuiltinDimension::Overworld {
            return false;
        }
        let rules = self.clock.rules();
        if !rules.spawn_mobs {
            return false;
        }
        let config = &self.wandering_trader;
        let data = &mut chunks.trader;
        if data.tick_delay == i32::MIN {
            data.tick_delay = config.spawn_minute_length;
            data.spawn_delay = config.spawn_day_length;
            data.spawn_chance = config.spawn_chance_min;
        }
        if !rules.spawn_wandering_traders {
            return false;
        }
        data.tick_delay = data.tick_delay.wrapping_sub(1);
        if data.tick_delay > 0 {
            return false;
        }
        data.tick_delay = config.spawn_minute_length;
        data.spawn_delay = data.spawn_delay.wrapping_sub(config.spawn_minute_length);
        if data.spawn_delay > 0 {
            return false;
        }
        data.spawn_delay = config.spawn_day_length;
        // The increment affects the next attempt, including failures in
        // the placement phase after this roll.
        let chance = data.spawn_chance;
        data.spawn_chance = chance
            .wrapping_add(config.spawn_chance_failure_increment)
            .max(config.spawn_chance_min)
            .min(config.spawn_chance_max);
        random.next_bounded(100) <= chance
    }

    pub(in crate::play::world) fn trader_success(&self, chunks: &mut Chunks) {
        chunks.trader.spawn_chance = self.wandering_trader.spawn_chance_min;
    }
}
