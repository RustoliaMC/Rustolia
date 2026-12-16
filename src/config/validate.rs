use super::{
    CanvasConfig, NumberComparison, ServerConfig, StringType, StringValidation, TimeSpan, Type,
    WorldConfig, invalid,
};
use std::io;
use std::time::Duration;

impl CanvasConfig {
    /// RegionizedServer skips periodic saves at zero but still permits forced
    /// saves. TimeSpan.asNanoSpan checks signed long overflow at scheduling
    /// time, after configuration parsing has accepted the count and unit.
    pub fn autosave_interval(&self) -> io::Result<Option<Duration>> {
        let span = TimeSpan::parse(self.server.autosave.autosave_frequency.as_str())
            .map_err(|_| invalid("invalid autosave.autosave-frequency"))?;
        span.verify_isnt_large_unit()
            .map_err(|_| invalid("invalid autosave.autosave-frequency"))?;
        let nanos = span
            .as_nano_span()
            .map_err(|_| invalid("autosave.autosave-frequency exceeds signed long nanoseconds"))?;
        Ok((nanos > 0).then(|| Duration::from_nanos(nanos as u64)))
    }
}

impl ServerConfig {
    pub(super) fn validate(&self) -> io::Result<()> {
        StringValidation::new(StringType::SingleWord)
            .validate(Some(&self.server_mod_name))
            .map_err(|error| invalid(format!("server-mod-name: {error}")))?;
        let scheduler = &self.region_scheduler;
        let affinity = &scheduler.affinity_scheduler;
        let positive = NumberComparison::new(Type::GreaterThan, &[0.0]);
        let nonnegative = NumberComparison::new(Type::GreaterThanOrEqualTo, &[0.0]);
        positive
            .validate(Some(scheduler.overloaded_log_millis as f32))
            .map_err(|error| invalid(format!("region-scheduler.overloaded-log-millis: {error}")))?;
        if !scheduler.default_tick_rate.is_finite() {
            return Err(invalid(
                "region-scheduler.default-tick-rate must be positive and finite",
            ));
        }
        positive
            .validate(Some(scheduler.default_tick_rate))
            .map_err(|error| invalid(format!("region-scheduler.default-tick-rate: {error}")))?;
        nonnegative
            .validate(Some(affinity.steal_threshold_millis as f32))
            .map_err(|error| invalid(format!("steal-threshold-millis: {error}")))?;
        nonnegative
            .validate(Some(affinity.run_tasks_buffer_millis as f32))
            .map_err(|error| invalid(format!("run-tasks-buffer-millis: {error}")))?;
        if affinity.tick_region_affinity.iter().any(|core| *core < 0) {
            return Err(invalid(
                "tick-region-affinity contains a negative CPU index",
            ));
        }
        positive
            .validate(Some(self.networking.player_info_send_interval as f32))
            .map_err(|error| invalid(format!("networking.player-info-send-interval: {error}")))?;
        NumberComparison::new(Type::Between, &[1.0, 6.0])
            .validate(Some(self.purpur_containers.barrel_rows as f32))
            .map_err(|error| invalid(format!("purpur-containers.barrel-rows: {error}")))?;
        TimeSpan::parse(self.autosave.autosave_frequency.as_str())
            .and_then(|span| span.verify_isnt_large_unit().map(|_| ()))
            .map_err(|_| invalid("invalid autosave.autosave-frequency"))?;
        // Check the cleaner's configuration without reading or removing logs.
        if self.logs.enable_log_cleaner
            && TimeSpan::parse(self.logs.cleaner_time_span.as_str()).is_err()
        {
            return Err(invalid("invalid logs.cleaner-time-span"));
        }
        Ok(())
    }
}

impl WorldConfig {
    pub(super) fn validate(&self) -> io::Result<()> {
        let nonnegative = NumberComparison::new(Type::GreaterThanOrEqualTo, &[0.0]);
        nonnegative
            .validate(Some(
                self.entities
                    .item_entities
                    .item_entity_velocity_on_death_factor as f32,
            ))
            .map_err(|error| invalid(format!("item-entity-velocity-on-death-factor: {error}")))?;
        let spawner = &self.blocks.spawner;
        for (key, value) in [
            ("min-spawn-delay", spawner.min_spawn_delay),
            ("max-spawn-delay", spawner.max_spawn_delay),
            ("spawn-count", spawner.spawn_count),
            ("max-nearby-entities", spawner.max_nearby_entities),
            ("required-player-range", spawner.required_player_range),
            ("spawn-range", spawner.spawn_range),
        ] {
            nonnegative
                .validate(Some(value as f32))
                .map_err(|error| invalid(format!("blocks.spawner.{key}: {error}")))?;
        }
        if !self.combat.critical_hit_multiplier.is_finite() {
            return Err(invalid("combat.critical-hit-multiplier must be finite"));
        }
        Ok(())
    }

    pub(super) fn validate_dimension(&self) -> io::Result<()> {
        self.validate()?;
        for id in &self.entities.projectiles.load_chunks {
            StringValidation::new(StringType::Identifier)
                .validate(Some(id))
                .map_err(|error| {
                    invalid(format!(
                        "invalid identifier in entities.projectiles.load-chunks: {error}"
                    ))
                })?;
        }
        if self.blocks.spawner.min_spawn_delay > self.blocks.spawner.max_spawn_delay {
            return Err(invalid(
                "blocks.spawner.min-spawn-delay exceeds max-spawn-delay",
            ));
        }
        Ok(())
    }
}
