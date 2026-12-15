use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub fn monotonic_nanos() -> i64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_nanos() as i64
}

pub(super) fn epoch_nanos(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos().min(i64::MAX as u128) as i64,
        Err(error) => -(error.duration().as_nanos().min(i64::MAX as u128) as i64),
    }
}

pub(super) fn filename_date(time: SystemTime) -> String {
    date(time, "-", "", false)
}

pub(super) fn deviation_date(time: SystemTime) -> String {
    date(time, "_", ".", true)
}

pub(super) fn tick_date(time: SystemTime) -> String {
    date(time, "_", ".", false)
}

// Native report filenames use UTC.
fn date(time: SystemTime, separator: &str, dot: &str, fractional: bool) -> String {
    let nanos = epoch_nanos(time);
    let seconds = nanos.div_euclid(1_000_000_000);
    let days = seconds.div_euclid(86_400);
    let seconds = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_date(days);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut date = format!(
        "{year:04}-{month:02}-{day:02}{separator}{hour:02}{dot}{minute:02}{dot}{second:02}"
    );
    if fractional {
        let millis = nanos.rem_euclid(1_000_000_000) / 1_000_000;
        date.push_str(&format!(".{millis:03}"));
    }
    date
}

fn civil_date(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}
