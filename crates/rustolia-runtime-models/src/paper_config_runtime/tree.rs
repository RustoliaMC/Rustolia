use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, fs, io, path::Path};

pub type Map = BTreeMap<String, Node>;
pub type Result<T> = std::result::Result<T, ConfigError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub path: Vec<String>,
    pub message: String,
}

impl ConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            path: Vec::new(),
            message: message.into(),
        }
    }

    pub fn at(mut self, path: &[&str]) -> Self {
        self.path
            .splice(..0, path.iter().map(|key| (*key).to_owned()));
        self
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.path.is_empty() {
            write!(formatter, "{}: ", self.path.join("."))?;
        }
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Node {
    #[default]
    Null,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    List(Vec<Node>),
    Map(Map),
}

impl From<&str> for Node {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<i32> for Node {
    fn from(value: i32) -> Self {
        Self::Integer(value.into())
    }
}

impl Node {
    pub fn map() -> Self {
        Self::Map(Map::new())
    }

    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_map_mut(&mut self) -> Option<&mut Map> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(list) => Some(list),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn scalar_text(&self) -> Option<String> {
        match self {
            Self::String(value) => Some(value.clone()),
            Self::Integer(value) => Some(value.to_string()),
            Self::Float(value) => Some(value.to_string()),
            Self::Bool(value) => Some(value.to_string()),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Integer(value) => i32::try_from(*value).ok(),
            // Configurate uses the magnitude when coercing integral floating-point nodes.
            Self::Float(value)
                if value.fract().abs() < f64::from(f32::MIN_POSITIVE)
                    && value.abs() <= f64::from(i32::MAX) =>
            {
                Some(value.abs() as i32)
            }
            Self::String(value) => {
                let (digits, radix, negative, unsigned) = integer_text(value, 'i')?;
                let magnitude = u32::from_str_radix(digits, radix).ok()?;
                if unsigned {
                    Some(magnitude as i32)
                } else {
                    let signed = i64::from(magnitude) * if negative { -1 } else { 1 };
                    i32::try_from(signed).ok()
                }
            }
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            Self::Float(value)
                if value.fract().abs() < f64::from(f32::MIN_POSITIVE)
                    && value.abs() <= i64::MAX as f64 =>
            {
                Some(value.abs() as i64)
            }
            Self::String(value) => {
                let (digits, radix, negative, unsigned) = integer_text(value, 'l')?;
                let magnitude = u64::from_str_radix(digits, radix).ok()?;
                if unsigned {
                    Some(magnitude as i64)
                } else {
                    let signed = i128::from(magnitude) * if negative { -1 } else { 1 };
                    i64::try_from(signed).ok()
                }
            }
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Integer(value) => Some(*value as f64),
            Self::Float(value) => Some(*value),
            Self::String(value) => java_double(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Integer(value) => Some(*value != 0),
            Self::Float(_) => Some(true),
            Self::String(value) => match value.to_ascii_lowercase().as_str() {
                "true" | "yes" | "y" | "t" | "1" => Some(true),
                "false" | "no" | "n" | "f" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn get(&self, path: &[&str]) -> Option<&Self> {
        path.iter()
            .try_fold(self, |node, key| node.as_map()?.get(*key))
            .filter(|node| !matches!(node, Self::Null))
    }

    pub fn set(&mut self, path: &[&str], value: Self) {
        let Some((key, rest)) = path.split_first() else {
            *self = value;
            return;
        };
        if !matches!(self, Self::Map(_)) {
            *self = Self::map();
        }
        if let Self::Map(map) = self {
            map.entry((*key).to_owned()).or_default().set(rest, value);
        }
    }

    pub fn take(&mut self, path: &[&str]) -> Option<Self> {
        let Some((key, rest)) = path.split_first() else {
            return Some(std::mem::take(self));
        };
        let map = self.as_map_mut()?;
        if rest.is_empty() {
            map.remove(*key).filter(|node| !matches!(node, Self::Null))
        } else {
            map.get_mut(*key)?.take(rest)
        }
    }

    pub fn move_path(&mut self, from: &[&str], to: &[&str]) {
        if from != to
            && let Some(value) = self.take(from)
            && !matches!(value, Self::Null)
        {
            self.set(to, value);
        }
    }

    /// Fill missing nodes, keeping local scalar and list overrides.
    pub fn inherit(&mut self, defaults: &Self) {
        match (self, defaults) {
            (local @ Self::Map(_), defaults) if local.as_map().is_some_and(Map::is_empty) => {
                *local = defaults.clone()
            }
            (local @ Self::List(_), defaults)
                if local.as_list().is_some_and(<[Self]>::is_empty) =>
            {
                *local = defaults.clone()
            }
            (Self::Map(local), Self::Map(defaults)) => {
                for (key, value) in defaults {
                    local.entry(key.clone()).or_default().inherit(value);
                }
            }
            (local @ Self::Null, defaults) => *local = defaults.clone(),
            _ => {}
        }
    }
}

fn integer_text(value: &str, suffix: char) -> Option<(&str, u32, bool, bool)> {
    let value = value
        .strip_suffix([suffix, suffix.to_ascii_uppercase()])
        .unwrap_or(value);
    let (value, unsigned) = value
        .strip_suffix('u')
        .map_or((value, false), |value| (value, true));
    let negative = value.starts_with('-');
    if negative && unsigned {
        return None;
    }
    let value = value.strip_prefix(['-', '+']).unwrap_or(value);
    let (digits, radix) =
        if let Some(value) = value.strip_prefix("0x").or_else(|| value.strip_prefix('#')) {
            (value, 16)
        } else if let Some(value) = value.strip_prefix("0b") {
            (value, 2)
        } else {
            (value, 10)
        };
    if digits.starts_with(['-', '+']) {
        return None;
    }
    Some((digits, radix, negative, unsigned))
}

fn java_double(value: &str) -> Option<f64> {
    let value = value.trim_matches(|ch: char| ch <= ' ');
    let (sign, unsigned) = if let Some(value) = value.strip_prefix('-') {
        (-1.0, value)
    } else {
        (1.0, value.strip_prefix('+').unwrap_or(value))
    };
    if unsigned == "NaN" {
        return Some(f64::NAN);
    }
    if unsigned == "Infinity" {
        return Some(sign * f64::INFINITY);
    }
    let value = unsigned
        .strip_suffix(['d', 'D', 'f', 'F'])
        .unwrap_or(unsigned);
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        let (mantissa, exponent) = hex.split_once(['p', 'P'])?;
        let exponent = exponent.parse::<i32>().ok()?;
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if whole.is_empty() && fraction.is_empty() {
            return None;
        }
        let mut number = 0.0;
        for digit in whole.chars() {
            number = number * 16.0 + f64::from(digit.to_digit(16)?);
        }
        let mut part = 0.0;
        for digit in fraction.chars().rev() {
            part = (part + f64::from(digit.to_digit(16)?)) / 16.0;
        }
        Some(sign * (number + part) * 2.0_f64.powi(exponent))
    } else if value
        .bytes()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-'))
        && !value.starts_with(['+', '-'])
    {
        value.parse::<f64>().ok().map(|number| sign * number)
    } else {
        None
    }
}

/// The two-space block YAML loader used by the Paper configuration files.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConfigurationLoader<'a> {
    pub header: Option<&'a str>,
}

impl ConfigurationLoader<'_> {
    pub fn parse(self, yaml: &str) -> Result<Node> {
        let options = serde_saphyr::options! {
            duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
        };
        match serde_saphyr::from_str_with_options(yaml, options)
            .map_err(|error| ConfigError::new(error.to_string()))?
        {
            Node::Null => Ok(Node::map()),
            node @ Node::Map(_) => Ok(node),
            _ => Err(ConfigError::new("Expected a configuration map at the root")),
        }
    }

    pub fn emit(self, node: &Node) -> Result<String> {
        let mut yaml = String::new();
        if let Some(header) = self.header {
            for line in header.lines() {
                yaml.push('#');
                if !line.is_empty() {
                    yaml.push(' ');
                    yaml.push_str(line);
                }
                yaml.push('\n');
            }
            yaml.push('\n');
        }
        yaml.push_str(
            &serde_saphyr::to_string(node).map_err(|error| ConfigError::new(error.to_string()))?,
        );
        Ok(yaml)
    }

    pub fn load(self, path: &Path) -> Result<Option<Node>> {
        match fs::read_to_string(path) {
            Ok(yaml) => self
                .parse(&yaml)
                .map(Some)
                .map_err(|error| error.at(&[&path.to_string_lossy()])),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(ConfigError::new(error.to_string()).at(&[&path.to_string_lossy()])),
        }
    }

    pub fn save(self, path: &Path, node: &Node) -> Result<()> {
        self.save_io(path, node)
            .map_err(|error| ConfigError::new(error.to_string()).at(&[&path.to_string_lossy()]))
    }

    pub(super) fn save_io(self, path: &Path, node: &Node) -> io::Result<()> {
        use io::Write;
        let document = self.emit(node).map_err(io::Error::other)?;
        let target = resolve_symlinks(path)?;
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        if let Ok(metadata) = fs::metadata(&target) {
            let permissions = metadata.permissions();
            if permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Configuration file is read-only",
                ));
            }
            staged.as_file().set_permissions(permissions)?;
        }
        staged.write_all(document.as_bytes())?;
        staged.as_file().sync_all()?;
        staged.persist(target).map_err(|error| error.error)?;
        Ok(())
    }
}

fn resolve_symlinks(path: &Path) -> io::Result<std::path::PathBuf> {
    let mut target = path.to_owned();
    for _ in 0..40 {
        match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_symlink() => {
                let next = fs::read_link(&target)?;
                target = if next.is_absolute() {
                    next
                } else {
                    target.parent().unwrap_or(Path::new(".")).join(next)
                };
            }
            Ok(_) => return Ok(target),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(target),
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "Too many configuration symlinks",
    ))
}
