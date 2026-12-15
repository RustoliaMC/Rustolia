use serde::{Deserialize, Deserializer};

/// The Java codec accepts ISO instants. Ban entries store them as Dates,
/// which encode back as UTC instants with millisecond precision.
pub(super) fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(de)?
        .map(|value| {
            utc_millis(&value).ok_or_else(|| {
                serde::de::Error::custom(format!("Invalid ISO-8601 instant: {value}"))
            })
        })
        .transpose()
}

fn number(text: &str, width: usize) -> Option<i64> {
    if text.len() != width || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn utc_millis(value: &str) -> Option<String> {
    let (days, seconds, millis) = parse_instant(value)?;
    let (year, month, day) = civil_from_days(days);
    let year = match year {
        0..=9999 => format!("{year:04}"),
        -9999..=-1 => format!("-{:04}", -year),
        _ => format!("{year:+}"),
    };
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let fraction = if millis == 0 {
        String::new()
    } else {
        format!(".{millis:03}")
    };
    Some(format!(
        "{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{fraction}Z"
    ))
}

pub(super) fn expired(instant: &str, now: std::time::SystemTime) -> bool {
    let Some((days, seconds, millis)) = parse_instant(instant) else {
        return false;
    };
    let since_epoch = (days - days_from_civil(1970, 1, 1)) * 86400 + seconds;
    let now_millis = match now.duration_since(std::time::UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis() as i128,
        Err(error) => -(error.duration().as_millis() as i128),
    };
    i128::from(since_epoch) * 1000 + i128::from(millis) < now_millis
}

fn parse_instant(value: &str) -> Option<(i64, i64, u16)> {
    let (date, time) = value.split_once(['T', 't'])?;
    let (year_month, day) = date.rsplit_once('-')?;
    let (year, month) = year_month.rsplit_once('-')?;
    let digits = year.trim_start_matches(['+', '-']);
    let year_number = number(digits, digits.len())?;
    if !(4..=9).contains(&digits.len()) || (digits.len() > 4 && year.len() == digits.len()) {
        return None;
    }
    let year = if year.starts_with('-') {
        -year_number
    } else {
        year_number
    };
    let month = number(month, 2)?;
    let day = number(day, 2)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let max_day = month_days.get(usize::try_from(month - 1).ok()?)?;
    if !(1..=*max_day).contains(&day) {
        return None;
    }

    let (time, offset) = if let Some(time) = time.strip_suffix(['Z', 'z']) {
        (time, 0)
    } else {
        let index = time.find(['+', '-'])?;
        let (time, zone) = time.split_at(index);
        let mut parts = zone[1..].split(':');
        let hours = number(parts.next()?, 2)?;
        let minutes = number(parts.next()?, 2)?;
        let seconds = parts.next().map_or(Some(0), |part| number(part, 2))?;
        if hours > 18
            || minutes > 59
            || seconds > 59
            || (hours == 18 && (minutes != 0 || seconds != 0))
            || parts.next().is_some()
        {
            return None;
        }
        let offset = hours * 3600 + minutes * 60 + seconds;
        (
            time,
            if zone.starts_with('-') {
                -offset
            } else {
                offset
            },
        )
    };

    let (time, fraction) = time.split_once('.').unwrap_or((time, ""));
    if fraction.len() > 9 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let millis = fraction
        .bytes()
        .chain(std::iter::repeat(b'0'))
        .take(3)
        .fold(0, |value, digit| value * 10 + u16::from(digit - b'0'));
    let (hour, rest) = time.split_once(':')?;
    let (minute, second) = rest.split_once(':')?;
    let hour = number(hour, 2)?;
    let minute = number(minute, 2)?;
    let second = number(second, 2)?;
    if minute > 59
        || hour > 24
        || second > 60
        || (hour == 24 && (minute != 0 || second != 0 || fraction.bytes().any(|byte| byte != b'0')))
        || (second == 60 && (hour != 23 || minute != 59))
    {
        return None;
    }

    let seconds = hour * 3600 + minute * 60 + second.min(59) - offset;
    let days = days_from_civil(year, month, day) + seconds.div_euclid(86400);
    Some((days, seconds.rem_euclid(86400), millis))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_in_era = year.rem_euclid(400);
    let month = if month > 2 { month - 3 } else { month + 9 };
    let day_in_year = (153 * month + 2) / 5 + day - 1;
    era * 146097 + year_in_era * 365 + year_in_era / 4 - year_in_era / 100 + day_in_year
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let era = days.div_euclid(146097);
    let day_in_era = days.rem_euclid(146097);
    let year_in_era =
        (day_in_era - day_in_era / 1460 + day_in_era / 36524 - day_in_era / 146096) / 365;
    let day_in_year = day_in_era - (365 * year_in_era + year_in_era / 4 - year_in_era / 100);
    let shifted_month = (5 * day_in_year + 2) / 153;
    let day = day_in_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_in_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
