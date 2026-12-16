use super::invalid;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

const SECOND: i128 = 1_000_000_000;
const DAY: i128 = 86_400 * SECOND;
const YEAR: i128 = 31_556_952 * SECOND;
// java.time.Instant's bounds, including the final second's fractional part.
const MIN_INSTANT: i128 = -31_557_014_167_219_200 * SECOND;
const MAX_INSTANT: i128 = 31_556_889_864_403_200 * SECOND - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    Nanos,
    Micros,
    Millis,
    Seconds,
    Minutes,
    Hours,
    HalfDays,
    Days,
    Weeks,
    Months,
    Years,
    Decades,
    Centuries,
    Millennia,
    Eras,
    Forever,
}

const UNITS: &[(TimeUnit, i128, &[&str])] = &[
    (
        TimeUnit::Nanos,
        1,
        &["ns", "nano", "nanos", "nanosecond", "nanoseconds"],
    ),
    (
        TimeUnit::Micros,
        1_000,
        &["us", "micro", "micros", "microsecond", "microseconds"],
    ),
    (
        TimeUnit::Millis,
        1_000_000,
        &["ms", "milli", "millis", "millisecond", "milliseconds"],
    ),
    (
        TimeUnit::Seconds,
        SECOND,
        &["s", "sec", "secs", "second", "seconds"],
    ),
    (
        TimeUnit::Minutes,
        60 * SECOND,
        &["m", "min", "mins", "minute", "minutes"],
    ),
    (
        TimeUnit::Hours,
        3_600 * SECOND,
        &["h", "hr", "hrs", "hour", "hours"],
    ),
    (TimeUnit::Days, DAY, &["d", "day", "days"]),
    (TimeUnit::Weeks, 7 * DAY, &["w", "week", "weeks"]),
    (TimeUnit::Months, YEAR / 12, &["mo", "month", "months"]),
    (TimeUnit::Years, YEAR, &["y", "yr", "yrs", "year", "years"]),
];

#[derive(Debug)]
pub struct TimeSpan {
    unit: TimeUnit,
    count: i64,
    unit_nanos: i128,
    alias: &'static str,
    accept_large_units: AtomicBool,
}

impl TimeSpan {
    pub fn of(unit: TimeUnit, count: i64) -> io::Result<Self> {
        let &(_, unit_nanos, aliases) =
            UNITS
                .iter()
                .find(|(candidate, _, _)| *candidate == unit)
                .ok_or_else(|| invalid(format!("No alias for unit: {unit:?}")))?;
        Ok(Self {
            unit,
            count,
            unit_nanos,
            alias: aliases[0],
            accept_large_units: AtomicBool::new(false),
        })
    }

    pub fn parse<'a>(text: impl Into<Option<&'a str>>) -> io::Result<Self> {
        let raw = text
            .into()
            .ok_or_else(|| invalid("Input string cannot be null"))?;
        // String.trim and the default Java regex use different whitespace sets.
        let trimmed = raw.trim_matches(|c| c <= ' ');
        let index = trimmed
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(trimmed.len());
        let (digits, suffix) = trimmed.split_at(index);
        let suffix = suffix.trim_start_matches([' ', '\t', '\r', '\n', '\x0b', '\x0c']);
        if digits.is_empty()
            || suffix.is_empty()
            || !suffix.bytes().all(|c| c.is_ascii_alphabetic())
        {
            return Err(invalid(format!("Invalid time span format: '{raw}'")));
        }
        let count = digits
            .parse::<i64>()
            .map_err(|_| invalid(format!("For input string: \"{digits}\"")))?;
        let alias = suffix.to_ascii_lowercase();
        let (unit, _, _) = UNITS
            .iter()
            .find(|(_, _, aliases)| aliases.contains(&alias.as_str()))
            .ok_or_else(|| invalid(format!("Unknown time unit: '{alias}' in '{raw}'")))?;
        Self::of(*unit, count)
    }

    pub fn accept_large_units(&self) -> &Self {
        self.accept_large_units.store(true, Ordering::Relaxed);
        self
    }

    pub fn verify_isnt_large_unit(&self) -> io::Result<&Self> {
        if self.unit_nanos > DAY {
            return Err(invalid(format!("Unit too large: {:?}", self.unit)));
        }
        Ok(self)
    }

    pub fn as_nano_span(&self) -> io::Result<i64> {
        i64::try_from(i128::from(self.count) * self.unit_nanos)
            .map_err(|_| invalid("time span exceeds signed long nanoseconds"))
    }

    pub fn to_millis(&self) -> io::Result<i64> {
        Ok(self.as_nano_span()? / 1_000_000)
    }

    pub fn to_seconds(&self) -> io::Result<i64> {
        Ok(self.as_nano_span()? / SECOND as i64)
    }

    /// Count whole ticks at the supplied tick duration.
    pub fn to_ticks(&self, tick_duration: Duration) -> io::Result<i64> {
        i128::from(self.as_nano_span()?)
            .checked_div(tick_duration.as_nanos() as i128)
            .map(|ticks| ticks as i64)
            .ok_or_else(|| invalid("tick duration must be positive"))
    }

    pub fn in_past(&self) -> io::Result<SystemTime> {
        self.past_at(SystemTime::now())
    }

    pub fn in_future(&self) -> io::Result<SystemTime> {
        self.shift(SystemTime::now(), 1)
    }

    pub(super) fn past_at(&self, now: SystemTime) -> io::Result<SystemTime> {
        self.shift(now, -1)
    }

    fn shift(&self, now: SystemTime, direction: i128) -> io::Result<SystemTime> {
        let nanos = if self.accept_large_units.load(Ordering::Relaxed) {
            i128::from(self.as_nano_span()?)
        } else {
            if matches!(
                self.unit,
                TimeUnit::Weeks | TimeUnit::Months | TimeUnit::Years
            ) {
                return Err(invalid(format!("Unsupported unit: {:?}", self.unit)));
            }
            // Instant's native unit arithmetic can exceed signed long nanoseconds.
            i128::from(self.count) * self.unit_nanos
        };
        let now = match now.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(duration) => duration.as_nanos() as i128,
            Err(error) => -(error.duration().as_nanos() as i128),
        };
        let target = now + direction * nanos;
        let out_of_range = || invalid("instant exceeds supported range");
        if !(MIN_INSTANT..=MAX_INSTANT).contains(&target) {
            return Err(out_of_range());
        }
        let absolute = target.unsigned_abs();
        let duration = Duration::new(
            (absolute / SECOND as u128) as u64,
            (absolute % SECOND as u128) as u32,
        );
        if target < 0 {
            SystemTime::UNIX_EPOCH.checked_sub(duration)
        } else {
            SystemTime::UNIX_EPOCH.checked_add(duration)
        }
        .ok_or_else(out_of_range)
    }
}

impl fmt::Display for TimeSpan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", self.count, self.alias)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canvas_aliases_and_formats_the_first_alias() {
        for &(_, nanos, aliases) in UNITS {
            for alias in aliases {
                let span = TimeSpan::parse(
                    format!("\0 0002\t\n\x0b{}\x1f", alias.to_ascii_uppercase()).as_str(),
                )
                .unwrap();
                assert_eq!(span.to_string(), format!("2{}", aliases[0]));
                assert_eq!(i128::from(span.as_nano_span().unwrap()), 2 * nanos);
            }
        }
        assert_eq!(TimeSpan::parse("0d").unwrap().to_string(), "0d");
        for input in [
            "",
            "ms",
            "12",
            "+3ms",
            "-3ms",
            "1.5s",
            "２s",
            "3µs",
            "1\u{a0}s",
            "1\x1fs",
            "1s2",
            "1 m s",
            "3fortnights",
        ] {
            assert!(TimeSpan::parse(input).is_err(), "{input:?}");
        }
        assert_eq!(
            TimeSpan::parse(None).unwrap_err().to_string(),
            "Input string cannot be null"
        );
        assert_eq!(
            TimeSpan::parse("9223372036854775808 missing")
                .unwrap_err()
                .to_string(),
            "For input string: \"9223372036854775808\""
        );
        assert_eq!(
            TimeSpan::parse("1 TICK").unwrap_err().to_string(),
            "Unknown time unit: 'tick' in '1 TICK'"
        );
    }

    #[test]
    fn signed_construction_and_nano_conversion_match_java_long_bounds() {
        for count in [i64::MIN, -1, 0, i64::MAX] {
            let span = TimeSpan::of(TimeUnit::Nanos, count).unwrap();
            assert_eq!(span.to_string(), format!("{count}ns"));
            assert_eq!(span.as_nano_span().unwrap(), count);
        }
        for unit in [
            TimeUnit::HalfDays,
            TimeUnit::Decades,
            TimeUnit::Centuries,
            TimeUnit::Millennia,
            TimeUnit::Eras,
            TimeUnit::Forever,
        ] {
            assert!(TimeSpan::of(unit, 0).is_err());
        }
        assert_eq!(
            TimeSpan::parse("9223372036854775807ns")
                .unwrap()
                .as_nano_span()
                .unwrap(),
            i64::MAX
        );
        for count in [-9_223_372_036, 9_223_372_036] {
            assert_eq!(
                TimeSpan::of(TimeUnit::Seconds, count)
                    .unwrap()
                    .as_nano_span()
                    .unwrap(),
                count * SECOND as i64
            );
        }
        for count in [-9_223_372_037, 9_223_372_037, i64::MIN, i64::MAX] {
            assert!(
                TimeSpan::of(TimeUnit::Seconds, count)
                    .unwrap()
                    .as_nano_span()
                    .is_err()
            );
        }
        let span = TimeSpan::of(TimeUnit::Millis, -1_999).unwrap();
        assert_eq!(span.to_millis().unwrap(), -1_999);
        assert_eq!(span.to_seconds().unwrap(), -1);
        assert_eq!(span.to_ticks(Duration::from_millis(50)).unwrap(), -39);
        assert!(span.to_ticks(Duration::ZERO).is_err());
    }

    #[test]
    fn instant_arithmetic_distinguishes_native_and_large_unit_modes() {
        let epoch = SystemTime::UNIX_EPOCH;
        let micros = TimeSpan::of(TimeUnit::Micros, i64::MIN).unwrap();
        let duration = Duration::from_micros(i64::MIN.unsigned_abs());
        assert_eq!(micros.past_at(epoch).unwrap(), epoch + duration);
        assert_eq!(micros.shift(epoch, 1).unwrap(), epoch - duration);
        assert!(micros.accept_large_units().past_at(epoch).is_err());
        let days = TimeSpan::of(TimeUnit::Days, 110_000).unwrap();
        assert_eq!(
            days.past_at(epoch).unwrap(),
            epoch - Duration::from_secs(110_000 * 86_400)
        );
        assert!(days.accept_large_units().past_at(epoch).is_err());
        assert!(
            TimeSpan::of(TimeUnit::Days, i64::MAX)
                .unwrap()
                .past_at(epoch)
                .is_err()
        );

        for (text, seconds) in [("1w", 604_800), ("1mo", 2_629_746), ("1y", 31_556_952)] {
            let span = TimeSpan::parse(text).unwrap();
            assert!(span.verify_isnt_large_unit().is_err());
            assert!(span.past_at(epoch).is_err());
            assert!(span.shift(epoch, 1).is_err());
            assert!(std::ptr::eq(span.accept_large_units(), &span));
            assert!(span.verify_isnt_large_unit().is_err());
            assert_eq!(
                span.past_at(epoch).unwrap(),
                epoch - Duration::from_secs(seconds)
            );
            assert_eq!(
                span.shift(epoch, 1).unwrap(),
                epoch + Duration::from_secs(seconds)
            );
        }
        let span = TimeSpan::parse("1d").unwrap();
        let before = SystemTime::now();
        let past = span.in_past().unwrap();
        let future = span.in_future().unwrap();
        let after = SystemTime::now();
        let day = Duration::from_secs(86_400);
        assert!((before - day..=after - day).contains(&past));
        assert!((before + day..=after + day).contains(&future));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rejects_instants_outside_java_bounds() {
        let epoch = SystemTime::UNIX_EPOCH;
        let min = epoch - Duration::from_secs(31_557_014_167_219_200);
        let max = epoch + Duration::new(31_556_889_864_403_199, 999_999_999);
        let nano = Duration::from_nanos(1);
        let span = TimeSpan::parse("1ns").unwrap();
        assert_eq!(span.past_at(min + nano).unwrap(), min);
        assert!(span.past_at(min).is_err());
        assert_eq!(span.shift(max - nano, 1).unwrap(), max);
        assert!(span.shift(max, 1).is_err());
    }
}
