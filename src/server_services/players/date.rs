use crate::civil_time::{civil_from_days, days_from_civil};
use std::fmt;

#[derive(Clone, Copy)]
pub(in crate::server_services) struct CivilTime {
    year: i64,
    month: i64,
    day: i64,
    clock: i64,
    offset: i32,
}

impl CivilTime {
    pub fn from_seconds(seconds: i64, offset: i32) -> Self {
        let local = seconds + i64::from(offset) * 60;
        let (year, month, day) = civil_from_days(local.div_euclid(86_400));
        Self {
            year,
            month,
            day,
            clock: local.rem_euclid(86_400),
            offset,
        }
    }

    pub fn next_month(self) -> Self {
        let month = (self.month % 12) + 1;
        let year = self.year + i64::from(month == 1);
        let max_day = (days_from_civil(year + i64::from(month == 12), month % 12 + 1, 1)
            - days_from_civil(year, month, 1))
        .min(self.day);
        Self {
            year,
            month,
            day: max_day,
            ..self
        }
    }

    fn seconds(self) -> i64 {
        days_from_civil(self.year, self.month, self.day) * 86_400 + self.clock
            - i64::from(self.offset) * 60
    }

    pub fn seconds_at(self, offset_at: fn(i64) -> i32) -> i64 {
        // Retain the old offset during an ambiguous local hour when possible.
        let offset = offset_at(self.seconds());
        let adjusted = Self { offset, ..self }.seconds();
        if offset_at(adjusted) == offset {
            adjusted
        } else {
            self.seconds().max(adjusted)
        }
    }

    pub fn parse_seconds(text: &str) -> Option<i64> {
        let mut words = text.split_whitespace();
        let mut date = words.next()?.split('-');
        let year: i64 = date.next()?.parse::<i32>().ok()?.into();
        let month: i64 = date.next()?.parse::<i32>().ok()?.into();
        let day: i64 = date.next()?.parse::<i32>().ok()?.into();
        let mut clock = words.next()?.split(':');
        let hour = i64::from(clock.next()?.parse::<i32>().ok()?);
        let minute = i64::from(clock.next()?.parse::<i32>().ok()?);
        let second = i64::from(clock.next()?.parse::<i32>().ok()?);
        if date.next().is_some() || clock.next().is_some() {
            return None;
        }
        let zone = words.next()?;
        let offset = match zone {
            "GMT" | "UTC" | "UT" | "Z" => 0,
            _ => {
                let zone = zone.strip_prefix("GMT").unwrap_or(zone);
                let sign = if zone.starts_with('-') {
                    -1
                } else if zone.starts_with('+') {
                    1
                } else {
                    return None;
                };
                let digits = zone.get(1..)?;
                let (hours, minutes) = if let Some((h, m)) = digits.split_once(':') {
                    (h, m)
                } else {
                    digits.split_at_checked(2)?
                };
                if minutes.len() != 2 {
                    return None;
                }
                let hours = hours.parse::<u8>().ok()?;
                let minutes = minutes.parse::<u8>().ok()?;
                if hours > 23 || minutes > 59 {
                    return None;
                }
                sign * (i32::from(hours) * 60 + i32::from(minutes))
            }
        };
        let year = year + (month - 1).div_euclid(12);
        let month = (month - 1).rem_euclid(12) + 1;
        Some(
            Self {
                year,
                month,
                day,
                clock: hour * 3600 + minute * 60 + second,
                offset,
            }
            .seconds(),
        )
    }

    fn hms(self) -> (i64, i64, i64) {
        (self.clock / 3600, self.clock / 60 % 60, self.clock % 60)
    }

    pub fn filename_date(self) -> String {
        let (hour, minute, second) = self.hms();
        format!(
            "{:04}-{:02}-{:02}_{hour:02}.{minute:02}.{second:02}",
            self.year, self.month, self.day
        )
    }

    pub fn java_date(self, seconds: i64) -> String {
        let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let (hour, minute, second) = self.hms();
        let day_name = days[(seconds.div_euclid(86_400) + 4).rem_euclid(7) as usize];
        let month = months[(self.month - 1) as usize];
        format!(
            "{day_name} {month} {:02} {hour:02}:{minute:02}:{second:02} UTC {:04}",
            self.day, self.year
        )
    }
}

impl fmt::Display for CivilTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (hour, minute, second) = self.hms();
        let offset = self.offset.unsigned_abs();
        let sign = if self.offset < 0 { '-' } else { '+' };
        write!(
            f,
            "{:04}-{:02}-{:02} {hour:02}:{minute:02}:{second:02} {sign}{:02}{:02}",
            self.year,
            self.month,
            self.day,
            offset / 60,
            offset % 60
        )
    }
}
