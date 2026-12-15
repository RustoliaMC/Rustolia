use super::Key;
use std::collections::BTreeMap;

pub const MINECRAFT_VERSION: &str = "26.3";
pub const CANVAS_REVISION: &str = "0cb80d2c";
pub const PAPER_REVISION: &str = "1f0289c0fb4ee09305f07053638e58b2a015975c";
pub const BRAND_PAPER_ID: &str = "papermc:paper";
pub const BRAND_FOLIA_ID: &str = "papermc:folia";
pub const BRAND_CANVAS_ID: &str = "canvasmc:canvas";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Representation {
    Simple,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildInfoError {
    Brand,
    Number,
    Time,
}

/// ISO-8601 UTC instant. The boot clock is supplied by the embedding runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTime(String);

impl BuildTime {
    pub fn parse(value: &str) -> Result<Self, BuildInfoError> {
        fn number(text: &str, digits: usize) -> Result<i32, BuildInfoError> {
            if text.len() != digits || !text.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(BuildInfoError::Time);
            }
            text.parse().map_err(|_| BuildInfoError::Time)
        }
        fn month_days(year: i32, month: i32) -> i32 {
            match month {
                4 | 6 | 9 | 11 => 30,
                2 => 28 + i32::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)),
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                _ => 0,
            }
        }
        if !value.is_ascii() {
            return Err(BuildInfoError::Time);
        }
        let (date, time) = value.split_once(['T', 't']).ok_or(BuildInfoError::Time)?;
        let (year_month, day) = date.rsplit_once('-').ok_or(BuildInfoError::Time)?;
        let (year, month) = year_month.rsplit_once('-').ok_or(BuildInfoError::Time)?;
        let mut month = number(month, 2)?;
        let mut day = number(day, 2)?;
        let unsigned_year = year.trim_start_matches(['+', '-']);
        if unsigned_year.len() < 4
            || unsigned_year.len() > 10
            || (unsigned_year == year && year.len() != 4)
            || (year.starts_with('+') && unsigned_year.len() == 4)
        {
            return Err(BuildInfoError::Time);
        }
        let mut year = number(unsigned_year, unsigned_year.len())?
            * if year.starts_with('-') { -1 } else { 1 };
        if !(-1_000_000_000..=1_000_000_000).contains(&year)
            || day == 0
            || day > month_days(year, month)
        {
            return Err(BuildInfoError::Time);
        }

        let (time, offset) = if let Some(time) = time.strip_suffix(['Z', 'z']) {
            (time, 0)
        } else {
            let offset_start = time.find(['+', '-']).ok_or(BuildInfoError::Time)?;
            let (time, offset) = time.split_at(offset_start);
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            let mut parts = offset[1..].split(':');
            let hour = number(parts.next().ok_or(BuildInfoError::Time)?, 2)?;
            let minute = number(parts.next().ok_or(BuildInfoError::Time)?, 2)?;
            let second = parts
                .next()
                .map(|text| number(text, 2))
                .transpose()?
                .unwrap_or(0);
            if parts.next().is_some()
                || hour > 18
                || minute > 59
                || second > 59
                || (hour == 18 && minute + second != 0)
            {
                return Err(BuildInfoError::Time);
            }
            (time, sign * (hour * 3600 + minute * 60 + second))
        };
        let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
        let mut clock = clock.split(':');
        let hour = number(clock.next().ok_or(BuildInfoError::Time)?, 2)?;
        let minute = number(clock.next().ok_or(BuildInfoError::Time)?, 2)?;
        let mut second = number(clock.next().ok_or(BuildInfoError::Time)?, 2)?;
        let fraction = if fraction.is_empty() {
            0
        } else {
            if fraction.len() > 9 {
                return Err(BuildInfoError::Time);
            }
            number(fraction, fraction.len())? * 10_i32.pow(9 - fraction.len() as u32)
        };
        if clock.next().is_some()
            || hour > 24
            || minute > 59
            || second > 60
            || (hour == 24 && minute + second + fraction != 0)
        {
            return Err(BuildInfoError::Time);
        }
        if second == 60 {
            if hour != 23 || minute != 59 {
                return Err(BuildInfoError::Time);
            }
            second = 59;
        }
        let seconds = hour * 3600 + minute * 60 + second - offset;
        day += seconds.div_euclid(86_400);
        if day > month_days(year, month) {
            day = 1;
            month += 1;
            if month == 13 {
                month = 1;
                year += 1;
            }
        } else if day < 1 {
            month -= 1;
            if month == 0 {
                month = 12;
                year -= 1;
            }
            day = month_days(year, month);
        }
        if !(-1_000_000_000..=1_000_000_000).contains(&year) {
            return Err(BuildInfoError::Time);
        }
        let seconds = seconds.rem_euclid(86_400);
        let hour = seconds / 3600;
        let minute = (seconds / 60) % 60;
        let second = seconds % 60;
        let year = match year {
            ..=-1 => format!("-{:04}", -year),
            0..=9999 => format!("{year:04}"),
            _ => format!("+{year}"),
        };
        let fraction = if fraction == 0 {
            String::new()
        } else if fraction % 1_000_000 == 0 {
            format!(".{:03}", fraction / 1_000_000)
        } else if fraction % 1_000 == 0 {
            format!(".{:06}", fraction / 1_000)
        } else {
            format!(".{fraction:09}")
        };
        Ok(Self(format!(
            "{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{fraction}Z"
        )))
    }

    pub fn seconds(&self) -> String {
        match self.0.split_once('.') {
            Some((whole, _)) => format!("{whole}Z"),
            None => self.0.clone(),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerBuildInfo {
    pub brand_id: Key,
    pub brand_name: String,
    pub minecraft_version_id: String,
    pub minecraft_version_name: String,
    pub build_number: Option<i32>,
    pub build_time: BuildTime,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
    pub brand_vendor: Option<String>,
    pub brand_website: Option<String>,
    pub contributors: String,
}

impl ServerBuildInfo {
    pub fn from_manifest(
        manifest: &BTreeMap<String, String>,
        boot: BuildTime,
    ) -> Result<Self, BuildInfoError> {
        let attr = |name: &str| {
            manifest.iter().find_map(|(key, value)| {
                (key.eq_ignore_ascii_case(name) && !value.is_empty()).then_some(value.as_str())
            })
        };
        Ok(Self {
            brand_id: Key::parse(attr("Brand-Id").unwrap_or(BRAND_CANVAS_ID))
                .map_err(|_| BuildInfoError::Brand)?,
            brand_name: attr("Brand-Name").unwrap_or("Canvas").into(),
            minecraft_version_id: MINECRAFT_VERSION.into(),
            minecraft_version_name: MINECRAFT_VERSION.into(),
            build_number: attr("Build-Number")
                .map(str::parse)
                .transpose()
                .map_err(|_| BuildInfoError::Number)?,
            build_time: attr("Build-Time")
                .map(BuildTime::parse)
                .transpose()?
                .unwrap_or(boot),
            git_branch: attr("Git-Branch").map(str::to_owned),
            git_commit: attr("Git-Commit").map(str::to_owned),
            brand_vendor: attr("Brand-Vendor").map(str::to_owned),
            brand_website: attr("Brand-Website").map(str::to_owned),
            contributors: attr("Contributors").unwrap_or("[]").into(),
        })
    }

    pub fn is_brand_compatible(&self, brand: &Key) -> bool {
        brand == &self.brand_id
            || (brand.namespace() == "papermc" && matches!(brand.value(), "paper" | "folia"))
    }

    pub fn as_string(&self, representation: Representation) -> String {
        let number = self
            .build_number
            .map_or_else(|| "DEV".into(), |n| n.to_string());
        let mut result = format!("{}-{number}", self.minecraft_version_id);
        if self.git_branch.is_some() || self.git_commit.is_some() {
            result.push('-');
        }
        if representation == Representation::Full
            && let Some(branch) = &self.git_branch
        {
            result.push_str(branch);
            if self.git_commit.is_some() {
                result.push('@');
            }
        }
        if let Some(commit) = &self.git_commit {
            result.push_str(commit);
        }
        if representation == Representation::Full {
            result.push_str(&format!(" ({})", self.build_time.seconds()));
        }
        result
    }
}
