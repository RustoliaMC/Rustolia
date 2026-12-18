//! Tick throttling, time sources and calendar helpers.

use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const NANOSECONDS_PER_SECOND: i64 = 1_000_000_000;
pub const NANOSECONDS_PER_MILLISECOND: i64 = 1_000_000;
pub const MILLISECONDS_PER_SECOND: i64 = 1_000;
pub const SECONDS_PER_HOUR: i64 = 3_600;
pub const SECONDS_PER_MINUTE: i32 = 60;

pub fn range_of_seconds(minimum: i32, maximum: i32) -> Option<RangeInclusive<i32>> {
    let start = minimum.wrapping_mul(20);
    let end = maximum.wrapping_mul(20);
    (start <= end).then_some(start..=end)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeUnit {
    Nanoseconds,
    Microseconds,
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
    Days,
}
impl TimeUnit {
    pub const fn from_nanos(self, nanos: i64) -> i64 {
        nanos
            / match self {
                Self::Nanoseconds => 1,
                Self::Microseconds => 1000,
                Self::Milliseconds => NANOSECONDS_PER_MILLISECOND,
                Self::Seconds => NANOSECONDS_PER_SECOND,
                Self::Minutes => 60 * NANOSECONDS_PER_SECOND,
                Self::Hours => 3600 * NANOSECONDS_PER_SECOND,
                Self::Days => 86400 * NANOSECONDS_PER_SECOND,
            }
    }
}
pub trait TimeSource {
    fn nanos(&self) -> i64;
    fn get(&self, unit: TimeUnit) -> i64 {
        unit.from_nanos(self.nanos())
    }
}
impl<F: Fn() -> i64> TimeSource for F {
    fn nanos(&self) -> i64 {
        self()
    }
}

pub fn constant(value: i64) -> impl TimeSource {
    move || value
}

type SharedClock = Arc<dyn TimeSource + Send + Sync>;
static CLOCK: Mutex<Option<SharedClock>> = Mutex::new(None);

pub fn nanos() -> i64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as i64
}
pub fn millis() -> i64 {
    TimeUnit::Milliseconds.from_nanos(nanos())
}
pub fn epoch_millis() -> i64 {
    let ms = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_millis() as i128,
        Err(error) => -(error.duration().as_nanos().div_ceil(1_000_000) as i128),
    };
    ms.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}
pub fn to_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).floor() as i32 as i64
}

pub fn time_source() -> impl TimeSource {
    || {
        let clock = CLOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        clock.map_or_else(nanos, |clock| clock.nanos())
    }
}
pub fn set_time_source(source: impl TimeSource + Send + Sync + 'static) {
    let old = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(Arc::new(source));
    drop(old);
}
pub fn shutdown_time_source() {
    set_time_source(constant(time_source().nanos()));
}

pub struct TickThrottler {
    step: i32,
    threshold: i32,
    count: AtomicI32,
}
impl TickThrottler {
    pub const fn new(step: i32, threshold: i32) -> Self {
        Self {
            step,
            threshold,
            count: AtomicI32::new(0),
        }
    }
    pub fn increment(&self) {
        self.count.fetch_add(self.step, Ordering::SeqCst);
    }
    pub fn tick(&self) {
        let mut value = self.count();
        while value > 0 {
            match self.count.compare_exchange_weak(
                value,
                value - 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break,
                Err(actual) => value = actual,
            }
        }
    }
    pub fn count(&self) -> i32 {
        self.count.load(Ordering::SeqCst)
    }
    pub fn is_under_threshold(&self) -> bool {
        self.threshold <= 0 || self.count() < self.threshold
    }
    pub fn is_increment_and_under_threshold(&self) -> bool {
        self.increment_and_check(self.step, self.threshold)
    }
    pub fn increment_and_check(&self, step: i32, threshold: i32) -> bool {
        threshold <= 0
            || self
                .count
                .fetch_add(step, Ordering::SeqCst)
                .wrapping_add(step)
                < threshold
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonthDay {
    pub month: u8,
    pub day: u8,
}
pub struct SpecialDates;
impl SpecialDates {
    pub const HALLOWEEN: MonthDay = MonthDay { month: 10, day: 31 };
    pub const CHRISTMAS: MonthDay = MonthDay { month: 12, day: 24 };
    pub const CHRISTMAS_RANGE: [MonthDay; 3] = [
        Self::CHRISTMAS,
        MonthDay { month: 12, day: 25 },
        MonthDay { month: 12, day: 26 },
    ];
    pub const NEW_YEAR: MonthDay = MonthDay { month: 1, day: 1 };

    /// Use the caller's local UTC offset at the instant being classified.
    pub fn day_at(unix_seconds: i64, utc_offset_seconds: i32) -> MonthDay {
        let days = (i128::from(unix_seconds) + i128::from(utc_offset_seconds)).div_euclid(86400);
        Self::civil_date(days).1
    }
    fn civil_date(days_since_epoch: i128) -> (i128, MonthDay) {
        let days = days_since_epoch + 719468;
        let era = days.div_euclid(146097);
        let day_of_era = days.rem_euclid(146097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_index = (5 * day_of_year + 2) / 153;
        let month = (month_index + 2) % 12 + 1;
        let day = day_of_year - (153 * month_index + 2) / 5 + 1;
        let year = era * 400 + year_of_era + i128::from(month <= 2);
        (
            year,
            MonthDay {
                month: month as u8,
                day: day as u8,
            },
        )
    }
    pub fn day_now(utc_offset_seconds: i32) -> MonthDay {
        Self::day_at(epoch_millis().div_euclid(1000), utc_offset_seconds)
    }
    pub fn is_halloween(day: MonthDay) -> bool {
        day == Self::HALLOWEEN
    }
    pub fn is_extended_christmas(day: MonthDay) -> bool {
        Self::CHRISTMAS_RANGE.contains(&day)
    }
}

pub fn filename_formatted_date_time(unix_seconds: i64, utc_offset_seconds: i32) -> String {
    let local = i128::from(unix_seconds) + i128::from(utc_offset_seconds);
    let (year, date) = SpecialDates::civil_date(local.div_euclid(86400));
    let time = local.rem_euclid(86400);
    format!(
        "{year:04}-{:02}-{:02}_{:02}.{:02}.{:02}",
        date.month,
        date.day,
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}
