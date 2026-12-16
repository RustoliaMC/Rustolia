mod saved;
pub use saved::{LevelOverrides, WorldGenSettings};

use super::{ANVIL_VERSION, MCREGION_VERSION, dimension_path, invalid};
use crate::chunk::DATA_VERSION;
use crate::nbt::{Compound, Tag};
use std::io::{self, ErrorKind};
use std::ops::Deref;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Current,
    Older,
    Newer,
    DifferentSeries,
    ConversionRequired,
    Inconsistent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub dimension: String,
    pub pos: [i32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl Default for Spawn {
    fn default() -> Self {
        Self {
            dimension: "minecraft:overworld".into(),
            pos: [0; 3],
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

impl Spawn {
    fn validate(&self) -> io::Result<()> {
        dimension_path(".", &self.dimension)?;
        if !(-180.0..=180.0).contains(&self.yaw) || !(-90.0..=90.0).contains(&self.pitch) {
            return Err(invalid("invalid spawn rotation"));
        }
        Ok(())
    }

    fn parse(fields: &Compound) -> io::Result<Self> {
        Self::parse_in(fields, string(fields, "dimension", "")?)
    }

    fn parse_in(fields: &Compound, dimension: String) -> io::Result<Self> {
        let Some(Tag::IntArray(pos)) = fields.get("pos") else {
            return Err(invalid("missing or invalid spawn position"));
        };
        let result = Self {
            dimension,
            pos: pos
                .as_slice()
                .try_into()
                .map_err(|_| invalid("expected 3 spawn coordinates"))?,
            yaw: float(fields, "yaw")?,
            pitch: float(fields, "pitch")?,
        };
        result.validate()?;
        Ok(result)
    }
}

/// The values used by LevelVersion, LevelSettings and PrimaryLevelData.
/// The original NBT remains authoritative for unknown or omitted fields.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelInfo {
    pub name: String,
    pub data_version: i32,
    pub storage_version: i32,
    pub version_id: i32,
    pub version_name: String,
    pub series: String,
    pub snapshot: bool,
    pub last_played: i64,
    pub game_time: i64,
    pub game_type: i32,
    pub initialized: bool,
    pub allow_commands: bool,
    pub hardcore: bool,
    pub difficulty: String,
    pub difficulty_locked: bool,
    pub spawn: Spawn,
    pub paper_spawn_dimension: String,
}

#[derive(Clone, Debug)]
pub struct LevelMetadata {
    info: LevelInfo,
    root: Compound,
    pub(super) upgrade_source: Option<super::LevelSource>,
}

impl Deref for LevelMetadata {
    type Target = LevelInfo;
    fn deref(&self) -> &Self::Target {
        &self.info
    }
}

fn string(fields: &Compound, key: &str, default: &str) -> io::Result<String> {
    match fields.get(key) {
        Some(Tag::String(value)) => Ok(value.to_string_lossy()),
        None => Ok(default.into()),
        _ => Err(invalid(format!("expected string for {key}"))),
    }
}

fn compound<'a>(fields: &'a Compound, key: &str) -> io::Result<Option<&'a Compound>> {
    match fields.get(key) {
        Some(Tag::Compound(value)) => Ok(Some(value)),
        None => Ok(None),
        _ => Err(invalid(format!("expected compound for {key}"))),
    }
}

fn integer(fields: &Compound, key: &str, default: i64) -> io::Result<i64> {
    match fields.get(key) {
        Some(&Tag::Long(n)) => Ok(n),
        Some(&Tag::Int(n)) => Ok(n.into()),
        Some(&Tag::Short(n)) => Ok(n.into()),
        Some(&Tag::Byte(n)) => Ok(n.into()),
        None => Ok(default),
        _ => Err(invalid(format!("expected integer for {key}"))),
    }
}

fn int(fields: &Compound, key: &str, default: i32) -> io::Result<i32> {
    integer(fields, key, default.into())?
        .try_into()
        .map_err(|_| invalid(format!("{key} is out of range")))
}

fn boolean(fields: &Compound, key: &str, default: bool) -> io::Result<bool> {
    Ok(integer(fields, key, default.into())? != 0)
}

// LevelSettings.parse reads all three fields through one required codec.
// If any field is absent or invalid, Java takes the whole DEFAULT record.
// Explicit Paper overrides have their own strict saved-data decoder.
fn level_difficulty(data: &Compound) -> Option<(String, bool, bool)> {
    let settings = compound(data, "difficulty_settings").ok()??;
    let name = string(settings, "difficulty", "").ok()?;
    if !matches!(name.as_str(), "peaceful" | "easy" | "normal" | "hard") {
        return None;
    }
    let flag = |key| {
        settings.get(key)?;
        boolean(settings, key, false).ok()
    };
    Some((name, flag("locked")?, flag("hardcore")?))
}

fn saved_document(data: Compound) -> Compound {
    [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("data", Tag::Compound(data)),
    ]
    .into_iter()
    .collect()
}

fn game_type(fields: &Compound, key: &str) -> io::Result<i32> {
    // GameType.byId uses survival when an integer is out of bounds.
    Ok(match int(fields, key, 0)? {
        id @ 0..=3 => id,
        _ => 0,
    })
}

fn float(fields: &Compound, key: &str) -> io::Result<f32> {
    match fields.get(key) {
        Some(&Tag::Float(bits)) => Ok(f32::from_bits(bits)),
        Some(&Tag::Double(bits)) => Ok(f64::from_bits(bits) as f32),
        _ => Err(invalid(format!("expected float for {key}"))),
    }
}

impl LevelMetadata {
    pub fn from_nbt(root: Compound) -> io::Result<Self> {
        let data = compound(&root, "Data")?.ok_or_else(|| invalid("missing Data compound"))?;
        let data_version = int(data, "DataVersion", -1)?;
        let info = Self::parse_info(data, data_version).map_err(|e| {
            if data_version > DATA_VERSION {
                // A schema change in a newer save is not evidence that an
                // older backup should be selected.
                io::Error::new(
                    ErrorKind::Unsupported,
                    format!("newer DataVersion {data_version}: {e}"),
                )
            } else {
                e
            }
        })?;
        Ok(Self {
            info,
            root,
            upgrade_source: None,
        })
    }

    /// The input metadata file selected during an offline upgrade.
    pub fn upgrade_source(&self) -> Option<super::LevelSource> {
        self.upgrade_source
    }

    fn parse_info(data: &Compound, data_version: i32) -> io::Result<LevelInfo> {
        let storage_version = int(data, "version", 0)?;
        if storage_version == 0 {
            return Err(invalid("missing save format version"));
        }
        if !matches!(storage_version, ANVIL_VERSION | MCREGION_VERSION) {
            return Err(io::Error::new(
                ErrorKind::Unsupported,
                format!("unknown level format {storage_version}"),
            ));
        }
        let empty = Compound::new();
        let version = compound(data, "Version")?.unwrap_or(&empty);
        let (difficulty, difficulty_locked, hardcore) = match level_difficulty(data) {
            Some(settings) => settings,
            None => {
                let name = match int(data, "Difficulty", 2)? {
                    0 => "peaceful",
                    1 => "easy",
                    3 => "hard",
                    _ => "normal",
                };
                (
                    name.into(),
                    boolean(data, "DifficultyLocked", false)?,
                    boolean(data, "hardcore", false)?,
                )
            }
        };
        let game_type = game_type(data, "GameType")?;
        let spawn = compound(data, "spawn")?
            .map(Spawn::parse)
            .transpose()?
            .unwrap_or(Spawn {
                pos: [
                    int(data, "SpawnX", 0)?,
                    int(data, "SpawnY", 0)?,
                    int(data, "SpawnZ", 0)?,
                ],
                yaw: if data.get("SpawnAngle").is_some() {
                    float(data, "SpawnAngle")?
                } else {
                    0.
                },
                ..Spawn::default()
            });
        spawn.validate()?;
        let paper_spawn_dimension = string(data, "paperSpawnDimension", &spawn.dimension)?;
        dimension_path(".", &paper_spawn_dimension)?;
        Ok(LevelInfo {
            name: string(data, "LevelName", "")?,
            data_version,
            storage_version,
            version_id: int(version, "Id", 0)?,
            version_name: string(version, "Name", "")?,
            series: string(version, "Series", "main")?,
            snapshot: boolean(version, "Snapshot", false)?,
            last_played: integer(data, "LastPlayed", 0)?,
            game_time: integer(data, "Time", 0)?,
            game_type,
            initialized: boolean(data, "initialized", true)?,
            allow_commands: boolean(data, "allowCommands", game_type == 1)?,
            difficulty,
            difficulty_locked,
            hardcore,
            spawn,
            paper_spawn_dimension,
        })
    }

    pub fn as_nbt(&self) -> &Compound {
        &self.root
    }

    pub fn into_nbt(self) -> Compound {
        self.root
    }

    pub fn compatibility(&self) -> Compatibility {
        if self.series != "main" {
            Compatibility::DifferentSeries
        } else if self.storage_version == MCREGION_VERSION {
            Compatibility::ConversionRequired
        } else if self.data_version > DATA_VERSION || self.version_id > DATA_VERSION {
            Compatibility::Newer
        } else if self.data_version != self.version_id
            && (self.version_id != 0 || self.data_version == DATA_VERSION)
        {
            Compatibility::Inconsistent
        } else if self.data_version < DATA_VERSION {
            Compatibility::Older
        } else {
            Compatibility::Current
        }
    }

    /// No implicit upgrades or downgrades. In particular, old versions may
    /// require moving dimension files as well as updating the NBT schema.
    pub fn require_current(&self) -> io::Result<()> {
        match self.compatibility() {
            Compatibility::Current => Ok(()),
            other => Err(io::Error::new(
                ErrorKind::Unsupported,
                format!(
                    "world requires compatible save data ({other:?}, DataVersion {}, Version.Id {}, series {})",
                    self.data_version, self.version_id, self.series
                ),
            )),
        }
    }

    pub(crate) fn fields(&self) -> &Compound {
        let Some(Tag::Compound(data)) = self.root.get("Data") else {
            unreachable!("validated level metadata");
        };
        data
    }

    pub(crate) fn world_seed(&self) -> io::Result<Option<i64>> {
        let data = self.fields();
        if let Some(settings) =
            compound(data, "world_gen_settings")?.or(compound(data, "WorldGenSettings")?)
            && settings.get("seed").is_some()
        {
            return integer(settings, "seed", 0).map(Some);
        }
        data.get("RandomSeed")
            .map(|_| integer(data, "RandomSeed", 0))
            .transpose()
    }

    pub(crate) fn weather(&self) -> io::Result<super::WeatherData> {
        let data = self.fields();
        if let Some(fields) = compound(data, "weather_data")? {
            return super::WeatherData::from_nbt(&saved_document(fields.clone()));
        }
        Ok(super::WeatherData {
            clear_weather_time: int(data, "clearWeatherTime", 0)?,
            rain_time: int(data, "rainTime", 0)?,
            thunder_time: int(data, "thunderTime", 0)?,
            raining: boolean(data, "raining", false)?,
            thundering: boolean(data, "thundering", false)?,
        })
    }

    pub(crate) fn world_border(&self, game_time: i64) -> io::Result<super::WorldBorder> {
        let fields = self.fields();
        if let Some(fields) = compound(fields, "world_border")? {
            return super::WorldBorder::from_nbt(&saved_document(fields.clone()), game_time);
        }
        let mut border = super::WorldBorder::default().at(game_time);
        for (name, value) in [
            ("BorderCenterX", &mut border.center_x),
            ("BorderCenterZ", &mut border.center_z),
            ("BorderDamagePerBlock", &mut border.damage_per_block),
            ("BorderSafeZone", &mut border.safe_zone),
            ("BorderSize", &mut border.size),
            ("BorderSizeLerpTarget", &mut border.lerp_target),
        ] {
            if let Some(tag) = fields.get(name) {
                *value = match *tag {
                    Tag::Double(bits) => f64::from_bits(bits),
                    Tag::Float(bits) => f64::from(f32::from_bits(bits)),
                    _ => return Err(invalid(format!("invalid {name}"))),
                };
            }
        }
        border.lerp_time = integer(fields, "BorderSizeLerpTime", 0)? / 50;
        border.warning_blocks = int(fields, "BorderWarningBlocks", border.warning_blocks)?;
        border.warning_time =
            int(fields, "BorderWarningTime", border.warning_time / 20)?.saturating_mul(20);
        let mut data = Compound::new();
        border.write(&mut data);
        super::WorldBorder::from_nbt(&saved_document(data), game_time)
    }

    fn data_mut(&mut self) -> &mut Compound {
        let Some(Tag::Compound(data)) = self.root.get_mut("Data") else {
            unreachable!()
        };
        data
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        self.data_mut()
            .insert("LevelName", Tag::String(name.as_str().into()));
        self.info.name = name;
    }

    pub fn set_game_time(&mut self, time: i64) {
        self.data_mut().insert("Time", Tag::Long(time));
        self.info.game_time = time;
    }

    /// Update the spawn without replacing custom keys in its compound or a
    /// separately configured Paper respawn dimension.
    pub fn set_spawn(&mut self, spawn: Spawn) -> io::Result<()> {
        spawn.validate()?;
        if self.paper_spawn_dimension == self.spawn.dimension {
            if self.data_mut().get("paperSpawnDimension").is_some() {
                self.data_mut().insert(
                    "paperSpawnDimension",
                    Tag::String(spawn.dimension.as_str().into()),
                );
            }
            self.info.paper_spawn_dimension = spawn.dimension.clone();
        }
        let data = self.data_mut();
        if data.get("spawn").is_none() {
            data.insert("spawn", Tag::Compound(Compound::new()));
        }
        let Some(Tag::Compound(fields)) = data.get_mut("spawn") else {
            unreachable!()
        };
        fields.insert("dimension", Tag::String(spawn.dimension.as_str().into()));
        fields.insert("pos", Tag::IntArray(spawn.pos.to_vec()));
        fields.insert("yaw", Tag::Float(spawn.yaw.to_bits()));
        fields.insert("pitch", Tag::Float(spawn.pitch.to_bits()));
        self.info.spawn = spawn;
        Ok(())
    }
}
