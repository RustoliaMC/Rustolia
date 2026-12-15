//! Pack format intervals and the pack metadata section.

use super::{MetadataSectionType, component, integer, object};
use crate::packs::{PackType, invalid};
use serde_json::Value;
use std::{fmt, io};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PackFormat {
    pub major: i32,
    pub minor: i32,
}

impl PackFormat {
    pub const fn new(major: i32, minor: i32) -> Self {
        Self { major, minor }
    }
    pub const fn last_pre_minor_version(pack_type: PackType) -> i32 {
        match pack_type {
            PackType::ClientResources => 64,
            PackType::ServerData => 81,
        }
    }
    pub fn minor_range(self) -> InclusiveRange<Self> {
        InclusiveRange {
            min: self,
            max: Self::new(self.major, i32::MAX),
        }
    }
    pub fn from_json(value: &Value, default_minor: i32) -> io::Result<Self> {
        let non_negative = |value: &Value| {
            let n = integer(value)?;
            if n >= 0 {
                Ok(n)
            } else {
                Err(invalid("negative pack format bound"))
            }
        };
        match value {
            Value::Array(parts) if (1..=256).contains(&parts.len()) => {
                let numbers = parts
                    .iter()
                    .map(non_negative)
                    .collect::<io::Result<Vec<_>>>()?;
                Ok(Self::new(
                    numbers[0],
                    numbers.get(1).copied().unwrap_or(default_minor),
                ))
            }
            _ => Ok(Self::new(non_negative(value)?, default_minor)),
        }
    }
}

impl fmt::Display for PackFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.minor == i32::MAX {
            write!(f, "{}.*", self.major)
        } else {
            write!(f, "{}.{}", self.major, self.minor)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InclusiveRange<T> {
    pub min: T,
    pub max: T,
}

impl<T: Ord> InclusiveRange<T> {
    pub fn new(min: T, max: T) -> io::Result<Self> {
        if min <= max {
            Ok(Self { min, max })
        } else {
            Err(invalid("reversed inclusive range"))
        }
    }
    pub fn contains(&self, value: T) -> bool {
        self.min <= value && value <= self.max
    }
    pub fn contains_range(&self, range: &Self) -> bool {
        self.min <= range.min && range.max <= self.max
    }
}

fn old_range(value: &Value) -> io::Result<InclusiveRange<i32>> {
    let (min, max) = match value {
        Value::Array(bounds) if bounds.len() == 2 => (integer(&bounds[0])?, integer(&bounds[1])?),
        Value::Object(fields) => (
            integer(
                fields
                    .get("min_inclusive")
                    .ok_or_else(|| invalid("missing min_inclusive"))?,
            )?,
            integer(
                fields
                    .get("max_inclusive")
                    .ok_or_else(|| invalid("missing max_inclusive"))?,
            )?,
        ),
        _ => (integer(value)?, integer(value)?),
    };
    InclusiveRange::new(min, max)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntermediaryFormat {
    pub min: Option<PackFormat>,
    pub max: Option<PackFormat>,
    pub format: Option<i32>,
    pub supported: Option<InclusiveRange<i32>>,
}

impl IntermediaryFormat {
    pub fn from_json(value: &Value, overlay: bool) -> io::Result<Self> {
        let fields = object(value)?;
        let min = fields
            .get("min_format")
            .map(|v| PackFormat::from_json(v, 0))
            .transpose()?;
        let max = fields
            .get("max_format")
            .map(|v| PackFormat::from_json(v, i32::MAX))
            .transpose()?;
        let legacy_key = if overlay {
            "formats"
        } else {
            "supported_formats"
        };
        let format = if overlay {
            min.map(|v| v.major)
        } else {
            fields.get("pack_format").map(integer).transpose()?
        };
        Ok(Self {
            min,
            max,
            format,
            supported: fields.get(legacy_key).map(old_range).transpose()?,
        })
    }

    pub fn from_range(range: InclusiveRange<PackFormat>, cutoff: i32) -> Self {
        let legacy = range.min.major <= cutoff && cutoff <= range.max.major;
        Self {
            min: Some(range.min),
            max: Some(range.max),
            format: legacy.then_some(range.min.major),
            supported: legacy.then_some(InclusiveRange {
                min: range.min.major,
                max: range.max.major,
            }),
        }
    }

    pub fn effective_min_major_version(&self) -> i32 {
        self.min
            .map_or(i32::MAX, |v| v.major)
            .min(self.supported.map_or(i32::MAX, |v| v.min))
    }

    pub fn validate(
        self,
        cutoff: i32,
        pack: bool,
        require_old: bool,
    ) -> io::Result<InclusiveRange<PackFormat>> {
        let validate_main = |lower, upper| {
            let main = self.format.ok_or_else(|| invalid("missing pack_format"))?;
            if !(lower..=upper).contains(&main) || main < 15 {
                return Err(invalid(
                    "pack_format must be in the declared range and at least 15 for a multi-version pack",
                ));
            }
            Ok(())
        };
        if self.min.is_some() != self.max.is_some() {
            return Err(invalid("must declare both min_format and max_format"));
        }
        if require_old && self.supported.is_none() {
            return Err(invalid(
                "every overlay must declare formats when supporting legacy versions",
            ));
        }
        if let (Some(min), Some(max)) = (self.min, self.max) {
            let range = InclusiveRange::new(min, max)?;
            if min.major > cutoff && !require_old {
                if self.supported.is_some() {
                    return Err(invalid(
                        "legacy format range is deprecated for these bounds",
                    ));
                }
                if pack && self.format.is_some() {
                    validate_main(min.major, max.major)?;
                }
            } else {
                let supported = self
                    .supported
                    .ok_or_else(|| invalid("legacy support requires a legacy format range"))?;
                if supported.min != min.major
                    || (supported.max != max.major && supported.max != cutoff)
                {
                    return Err(invalid(
                        "legacy format range disagrees with min_format or max_format",
                    ));
                }
                if pack {
                    validate_main(min.major, max.major)?;
                }
            }
            return Ok(range);
        }
        if let Some(range) = self.supported {
            if range.max > cutoff {
                return Err(invalid("modern formats require min_format and max_format"));
            }
            if pack {
                validate_main(range.min, range.max)?;
            }
            return InclusiveRange::new(
                PackFormat::new(range.min, 0),
                PackFormat::new(range.max, 0),
            );
        }
        if let Some(main) = self.format.filter(|_| pack) {
            if main > cutoff {
                return Err(invalid("modern formats require min_format and max_format"));
            }
            let version = PackFormat::new(main, 0);
            return InclusiveRange::new(version, version);
        }
        Err(invalid("missing pack format version information"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackMetadataSection {
    pub description: Value,
    pub supported_formats: InclusiveRange<PackFormat>,
}

impl PackMetadataSection {
    pub const CLIENT_TYPE: MetadataSectionType<Self> =
        MetadataSectionType::new("pack", |v| Self::parse(v, PackType::ClientResources));
    pub const SERVER_TYPE: MetadataSectionType<Self> =
        MetadataSectionType::new("pack", |v| Self::parse(v, PackType::ServerData)).with_variant(1);
    pub const FALLBACK_TYPE: MetadataSectionType<Self> = MetadataSectionType::new("pack", |v| {
        let unknown = PackFormat::new(i32::MAX, 0);
        Ok(Self {
            description: Self::description(v)?,
            supported_formats: InclusiveRange {
                min: unknown,
                max: unknown,
            },
        })
    })
    .with_variant(2);

    pub const fn for_pack_type(pack_type: PackType) -> MetadataSectionType<Self> {
        match pack_type {
            PackType::ClientResources => Self::CLIENT_TYPE,
            PackType::ServerData => Self::SERVER_TYPE,
        }
    }

    fn description(value: &Value) -> io::Result<Value> {
        component(
            object(value)?
                .get("description")
                .ok_or_else(|| invalid("missing pack description"))?,
        )
    }

    pub fn parse(value: &Value, pack_type: PackType) -> io::Result<Self> {
        Ok(Self {
            description: Self::description(value)?,
            supported_formats: IntermediaryFormat::from_json(value, false)?.validate(
                PackFormat::last_pre_minor_version(pack_type),
                true,
                false,
            )?,
        })
    }
}
