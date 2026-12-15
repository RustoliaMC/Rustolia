use std::{
    fmt,
    io::Read,
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataVersion {
    pub version: i32,
    pub series: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackFormat {
    pub major: i32,
    pub minor: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackType {
    ClientResources,
    ServerData,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldVersion {
    pub id: String,
    pub name: String,
    pub data_version: DataVersion,
    pub protocol_version: i32,
    pub resource_pack_version: PackFormat,
    pub datapack_version: PackFormat,
    pub build_time: SystemTime,
    pub stable: bool,
}
impl WorldVersion {
    pub fn pack_version(&self, kind: PackType) -> PackFormat {
        match kind {
            PackType::ClientResources => self.resource_pack_version,
            PackType::ServerData => self.datapack_version,
        }
    }
}
#[derive(Debug)]
pub enum VersionError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Field(&'static str),
}
impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Game version information is corrupt: ")?;
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Field(field) => write!(f, "invalid or missing {field}"),
        }
    }
}
impl std::error::Error for VersionError {}

pub struct DetectedVersion;
impl DetectedVersion {
    pub const NAME: &'static str = "26.3";
    pub const DATA_VERSION: i32 = 5023;
    pub const PROTOCOL_VERSION: i32 = 777;
    pub const RESOURCE_PACK: PackFormat = PackFormat {
        major: 97,
        minor: 1,
    };
    pub const DATAPACK: PackFormat = PackFormat {
        major: 121,
        minor: 0,
    };
    pub fn create_built_in(
        id: impl Into<String>,
        name: impl Into<String>,
        stable: bool,
    ) -> WorldVersion {
        WorldVersion {
            id: id.into(),
            name: name.into(),
            data_version: DataVersion {
                version: Self::DATA_VERSION,
                series: "main".into(),
            },
            protocol_version: Self::PROTOCOL_VERSION,
            resource_pack_version: Self::RESOURCE_PACK,
            datapack_version: Self::DATAPACK,
            build_time: SystemTime::now(),
            stable,
        }
    }
    pub fn try_detect_version(
        resource: Option<&mut dyn Read>,
    ) -> Result<WorldVersion, VersionError> {
        let Some(resource) = resource else {
            return Ok(BUILT_IN.clone());
        };
        let mut bytes = Vec::new();
        resource.read_to_end(&mut bytes).map_err(VersionError::Io)?;
        let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(VersionError::Json)?;
        Self::from_json(&json)
    }
    pub fn from_json(value: &serde_json::Value) -> Result<WorldVersion, VersionError> {
        use serde_json::Value;
        fn string(value: &Value, name: &'static str) -> Result<String, VersionError> {
            value[name]
                .as_str()
                .map(str::to_owned)
                .ok_or(VersionError::Field(name))
        }
        fn integer(value: &Value, name: &'static str) -> Result<i32, VersionError> {
            value[name]
                .as_i64()
                .and_then(|num| i32::try_from(num).ok())
                .ok_or(VersionError::Field(name))
        }
        let packs = &value["pack_version"];
        Ok(WorldVersion {
            id: string(value, "id")?,
            name: string(value, "name")?,
            data_version: DataVersion {
                version: integer(value, "world_version")?,
                series: if value.get("series_id").is_some() {
                    string(value, "series_id")?
                } else {
                    "main".into()
                },
            },
            protocol_version: integer(value, "protocol_version")?,
            resource_pack_version: PackFormat {
                major: integer(packs, "resource_major")?,
                minor: integer(packs, "resource_minor")?,
            },
            datapack_version: PackFormat {
                major: integer(packs, "data_major")?,
                minor: integer(packs, "data_minor")?,
            },
            build_time: parse_build_time(&string(value, "build_time")?)
                .ok_or(VersionError::Field("build_time"))?,
            stable: value["stable"]
                .as_bool()
                .ok_or(VersionError::Field("stable"))?,
        })
    }
}
pub static BUILT_IN: LazyLock<WorldVersion> = LazyLock::new(|| {
    let mut uuid = [0; 16];
    getrandom::fill(&mut uuid).expect("system randomness for development version ID");
    uuid[6] = uuid[6] & 0x0f | 0x40;
    uuid[8] = uuid[8] & 0x3f | 0x80;
    let id: String = uuid.iter().map(|byte| format!("{byte:02x}")).collect();
    DetectedVersion::create_built_in(id, "Development Version", true)
});

fn parse_build_time(value: &str) -> Option<SystemTime> {
    let (date, offset_time) = value.split_once(['T', 't'])?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: i64 = date.next()?.parse().ok()?;
    let day: i64 = date.next()?.parse().ok()?;
    if date.next().is_some() || !(1..=12).contains(&month) || !(0..=9999).contains(&year) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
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
    if !(1..=days[(month - 1) as usize]).contains(&day) {
        return None;
    }

    let offset_time = offset_time.split('[').next()?;
    let (time, offset) = if let Some(time) = offset_time.strip_suffix(['Z', 'z']) {
        (time, 0)
    } else {
        let split = offset_time.find(['+', '-'])?;
        let (time, offset) = offset_time.split_at(split);
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let mut fields = offset[1..].split(':');
        let hour: i64 = fields.next()?.parse().ok()?;
        let minute: i64 = fields.next().unwrap_or("0").parse().ok()?;
        let second: i64 = fields.next().unwrap_or("0").parse().ok()?;
        if fields.next().is_some()
            || !(0..=18).contains(&hour)
            || !(0..60).contains(&minute)
            || !(0..60).contains(&second)
            || hour == 18 && minute + second != 0
        {
            return None;
        }
        (time, sign * (hour * 3600 + minute * 60 + second))
    };
    let mut time = time.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let seconds = time.next().unwrap_or("0");
    let (second, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    let second: i64 = second.parse().ok()?;
    if time.next().is_some()
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..60).contains(&second)
        || fraction.len() > 9
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    // java.util.Date stores millisecond precision.
    let millis = fraction
        .bytes()
        .chain(std::iter::repeat(b'0'))
        .take(3)
        .fold(0, |value, byte| value * 10 + u32::from(byte - b'0'));

    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let unix_ms =
        (days * 86_400 + hour * 3600 + minute * 60 + second - offset) * 1000 + i64::from(millis);
    let magnitude = Duration::from_millis(unix_ms.unsigned_abs());
    if unix_ms < 0 {
        UNIX_EPOCH.checked_sub(magnitude)
    } else {
        UNIX_EPOCH.checked_add(magnitude)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_detected_and_builtin_versions() {
        let mut resource = br#"{"id":"26.3","name":"26.3","world_version":5023,"series_id":"main",
          "protocol_version":777,"pack_version":{"resource_major":97,"resource_minor":1,"data_major":121,"data_minor":0},
          "build_time":"2026-09-15T11:20:48+00:00","stable":true}"#.as_slice();
        let version = DetectedVersion::try_detect_version(Some(&mut resource)).unwrap();
        assert_eq!(
            (version.id.as_str(), version.name.as_str()),
            ("26.3", "26.3")
        );
        assert_eq!(
            (version.data_version.version, version.protocol_version),
            (5023, 777)
        );
        assert_eq!(
            version.pack_version(PackType::ClientResources),
            PackFormat {
                major: 97,
                minor: 1
            }
        );
        assert_eq!(
            version.pack_version(PackType::ServerData),
            PackFormat {
                major: 121,
                minor: 0
            }
        );
        assert_eq!(
            version
                .build_time
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            1_789_471_248
        );
        let fallback = DetectedVersion::try_detect_version(None).unwrap();
        assert_eq!(fallback.name, "Development Version");
        assert_eq!(fallback.id.len(), 32);
        assert!(fallback.stable);
        assert!(DetectedVersion::try_detect_version(Some(&mut b"{}".as_slice())).is_err());
    }
}
