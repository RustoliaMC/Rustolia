use super::{CanvasConfig, ServerConfig, WorldConfig, invalid};
use std::io;
use std::time::Duration;

impl CanvasConfig {
    /// RegionizedServer skips periodic saves at zero but still permits forced
    /// saves. TimeSpan.asNanoSpan checks signed long overflow at scheduling
    /// time, after configuration parsing has accepted the count and unit.
    pub fn autosave_interval(&self) -> io::Result<Option<Duration>> {
        let span = valid_time_span(&self.server.autosave.autosave_frequency, false)
            .ok_or_else(|| invalid("invalid autosave.autosave-frequency"))?;
        let nanos = i64::try_from(span)
            .map_err(|_| invalid("autosave.autosave-frequency exceeds signed long nanoseconds"))?;
        Ok((nanos > 0).then(|| Duration::from_nanos(nanos as u64)))
    }
}

impl ServerConfig {
    pub(super) fn validate(&self) -> io::Result<()> {
        // StringValidation.SINGLE_WORD uses Character.isWhitespace, whose
        // Unicode definition excludes non-breaking spaces and includes the
        // ASCII file, group, record and unit separators.
        let java_whitespace = |c: char| {
            (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}'))
                || ('\u{1c}'..='\u{1f}').contains(&c)
        };
        if self.server_mod_name.is_empty() || self.server_mod_name.contains(java_whitespace) {
            return Err(invalid("server-mod-name must be one nonempty word"));
        }
        let scheduler = &self.region_scheduler;
        let affinity = &scheduler.affinity_scheduler;
        if scheduler.overloaded_log_millis <= 0 {
            return Err(invalid(
                "region-scheduler.overloaded-log-millis must be positive",
            ));
        }
        if scheduler.default_tick_rate <= 0.0 || !scheduler.default_tick_rate.is_finite() {
            return Err(invalid(
                "region-scheduler.default-tick-rate must be positive and finite",
            ));
        }
        if affinity.steal_threshold_millis < 0 {
            return Err(invalid("steal-threshold-millis must not be negative"));
        }
        if (affinity.run_tasks_buffer_millis as f32) < 0.0 {
            return Err(invalid("run-tasks-buffer-millis must not be negative"));
        }
        if affinity.tick_region_affinity.iter().any(|core| *core < 0) {
            return Err(invalid(
                "tick-region-affinity contains a negative CPU index",
            ));
        }
        if self.networking.player_info_send_interval <= 0 {
            return Err(invalid(
                "networking.player-info-send-interval must be positive",
            ));
        }
        if !(1..=6).contains(&self.purpur_containers.barrel_rows) {
            return Err(invalid(
                "purpur-containers.barrel-rows must be between 1 and 6",
            ));
        }
        if valid_time_span(&self.autosave.autosave_frequency, false).is_none() {
            return Err(invalid("invalid autosave.autosave-frequency"));
        }
        // Check the cleaner's configuration without reading or removing logs.
        if self.logs.enable_log_cleaner
            && valid_time_span(&self.logs.cleaner_time_span, true).is_none()
        {
            return Err(invalid("invalid logs.cleaner-time-span"));
        }
        Ok(())
    }
}

impl WorldConfig {
    pub(super) fn validate(&self) -> io::Result<()> {
        // NumberComparison in Canvas converts every value to Java float.
        if (self
            .entities
            .item_entities
            .item_entity_velocity_on_death_factor as f32)
            < 0.0
        {
            return Err(invalid(
                "item-entity-velocity-on-death-factor must not be negative",
            ));
        }
        let spawner = &self.blocks.spawner;
        for (key, value) in [
            ("min-spawn-delay", spawner.min_spawn_delay),
            ("max-spawn-delay", spawner.max_spawn_delay),
            ("spawn-count", spawner.spawn_count),
            ("max-nearby-entities", spawner.max_nearby_entities),
            ("required-player-range", spawner.required_player_range),
            ("spawn-range", spawner.spawn_range),
        ] {
            if value < 0 {
                return Err(invalid(format!(
                    "blocks.spawner.{key} must not be negative"
                )));
            }
        }
        if !self.combat.critical_hit_multiplier.is_finite() {
            return Err(invalid("combat.critical-hit-multiplier must be finite"));
        }
        Ok(())
    }

    pub(super) fn validate_dimension(&self) -> io::Result<()> {
        self.validate()?;
        for id in &self.entities.projectiles.load_chunks {
            let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
            let valid = |c: u8| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.')
            };
            if !namespace.bytes().all(valid) || !path.bytes().all(|c| c == b'/' || valid(c)) {
                return Err(invalid(format!(
                    "invalid identifier in entities.projectiles.load-chunks: {id}"
                )));
            }
        }
        if self.blocks.spawner.min_spawn_delay > self.blocks.spawner.max_spawn_delay {
            return Err(invalid(
                "blocks.spawner.min-spawn-delay exceeds max-spawn-delay",
            ));
        }
        Ok(())
    }
}

// io.canvasmc.canvas.util.TimeSpan.parse accepts a positive or zero Java
// long, optional ASCII whitespace and a case-insensitive unit alias. Use
// i128 so every valid count fits even for ChronoUnit.YEARS.
pub(super) fn valid_time_span(text: &str, accept_large: bool) -> Option<i128> {
    const SECOND: i128 = 1_000_000_000;
    const DAY: i128 = 86_400 * SECOND;
    const YEAR: i128 = 31_556_952 * SECOND; // ChronoUnit.getDuration()
    let text = text.trim_matches(|c| c <= ' ');
    let index = text.find(|c: char| !c.is_ascii_digit())?;
    let count = text[..index].parse::<i64>().ok()?;
    let unit = text[index..]
        .trim_start_matches([' ', '\t', '\r', '\n', '\x0b', '\x0c'])
        .to_ascii_lowercase();
    let nanos = match unit.as_str() {
        "ns" | "nano" | "nanos" | "nanosecond" | "nanoseconds" => 1,
        "us" | "micro" | "micros" | "microsecond" | "microseconds" => 1_000,
        "ms" | "milli" | "millis" | "millisecond" | "milliseconds" => 1_000_000,
        "s" | "sec" | "secs" | "second" | "seconds" => SECOND,
        "m" | "min" | "mins" | "minute" | "minutes" => 60 * SECOND,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600 * SECOND,
        "d" | "day" | "days" => DAY,
        "w" | "week" | "weeks" if accept_large => 7 * DAY,
        "mo" | "month" | "months" if accept_large => YEAR / 12,
        "y" | "yr" | "yrs" | "year" | "years" if accept_large => YEAR,
        _ => return None,
    };
    Some(i128::from(count) * nanos)
}
