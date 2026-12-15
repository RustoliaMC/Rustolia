use super::Key;
use std::collections::BTreeMap;

pub const MINECRAFT_VERSION: &str = "26.3";
pub const CANVAS_REVISION: &str = "0cb80d2c";
pub const PAPER_REVISION: &str = "1f0289c0fb4ee09305f07053638e58b2a015975c";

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
        fn digits(text: Option<&str>) -> Result<u32, BuildInfoError> {
            let text = text.ok_or(BuildInfoError::Time)?;
            if !text.bytes().all(|c| c.is_ascii_digit()) {
                return Err(BuildInfoError::Time);
            }
            text.parse().map_err(|_| BuildInfoError::Time)
        }
        let body = value.strip_suffix(['Z', 'z']).ok_or(BuildInfoError::Time)?;
        let (date, fraction) = body
            .split_once('.')
            .map_or((body, None), |(a, b)| (a, Some(b)));
        if date.len() != 19
            || fraction.is_some_and(|f| f.len() > 9 || !f.bytes().all(|c| c.is_ascii_digit()))
            || !matches!(
                date.as_bytes(),
                [
                    _,
                    _,
                    _,
                    _,
                    b'-',
                    _,
                    _,
                    b'-',
                    _,
                    _,
                    b'T' | b't',
                    _,
                    _,
                    b':',
                    _,
                    _,
                    b':',
                    _,
                    _
                ]
            )
        {
            return Err(BuildInfoError::Time);
        }
        let year = digits(date.get(..4))?;
        let month = digits(date.get(5..7))?;
        let day = digits(date.get(8..10))?;
        let hour = digits(date.get(11..13))?;
        let minute = digits(date.get(14..16))?;
        let second = digits(date.get(17..19))?;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            4 | 6 | 9 | 11 => 30,
            2 => 28 + u32::from(leap),
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        };
        if day == 0 || day > days || hour > 23 || minute > 59 || second > 59 {
            return Err(BuildInfoError::Time);
        }
        Ok(Self(format!("{}Z", body.to_ascii_uppercase())))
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
pub struct ServerBuildInfoImpl {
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

impl ServerBuildInfoImpl {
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
            brand_id: Key::parse(attr("Brand-Id").unwrap_or("canvasmc:canvas"))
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
        brand == &self.brand_id || matches!(brand.as_str(), "papermc:paper" | "papermc:folia")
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
