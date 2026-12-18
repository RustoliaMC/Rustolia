use serde_json::{Value, json};
use std::collections::BTreeSet;

use super::Direction;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightLayer {
    Sky,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardinalLighting(pub [f32; 6]);

impl CardinalLighting {
    pub const DEFAULT: Self = Self([0.5, 1.0, 0.8, 0.8, 0.6, 0.6]);
    pub const NETHER: Self = Self([0.9, 0.9, 0.8, 0.8, 0.6, 0.6]);
    pub const fn by_face(self, direction: Direction) -> f32 {
        self.0[direction as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CardinalLightingType {
    #[default]
    Default,
    Nether,
}

impl CardinalLightingType {
    pub const fn lighting(self) -> CardinalLighting {
        match self {
            Self::Default => CardinalLighting::DEFAULT,
            Self::Nether => CardinalLighting::NETHER,
        }
    }
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Nether => "nether",
        }
    }
}

pub trait ColorResolver<B> {
    fn color(&self, biome: &B, x: f64, z: f64) -> i32;
}

impl<B, F: Fn(&B, f64, f64) -> i32> ColorResolver<B> for F {
    fn color(&self, biome: &B, x: f64, z: f64) -> i32 {
        self(biome, x, z)
    }
}

pub struct ColorMapColorUtil;

impl ColorMapColorUtil {
    pub fn get(temperature: f64, rain: f64, pixels: &[i32], default: i32) -> i32 {
        let rain = rain * temperature;
        let x = ((1.0 - temperature) * 255.0) as i32;
        let y = ((1.0 - rain) * 255.0) as i32;
        pixels
            .get(((y << 8) | x) as usize)
            .copied()
            .unwrap_or(default)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GrassColor<'a>(pub &'a [i32]);

impl GrassColor<'_> {
    pub const DEFAULT: i32 = -65281;
    pub fn get(self, temp: f64, rain: f64) -> i32 {
        ColorMapColorUtil::get(temp, rain, self.0, Self::DEFAULT)
    }
    pub fn default_color(self) -> i32 {
        self.get(0.5, 1.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FoliageColor<'a>(pub &'a [i32]);

impl FoliageColor<'_> {
    pub const EVERGREEN: i32 = -10380959;
    pub const BIRCH: i32 = -8345771;
    pub const DEFAULT: i32 = -12012264;
    pub const MANGROVE: i32 = -7158200;

    pub fn get(self, temp: f64, rain: f64) -> i32 {
        ColorMapColorUtil::get(temp, rain, self.0, Self::DEFAULT)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DryFoliageColor<'a>(pub &'a [i32]);

impl DryFoliageColor<'_> {
    pub const DEFAULT: i32 = -10732494;
    pub fn get(self, temp: f64, rain: f64) -> i32 {
        ColorMapColorUtil::get(temp, rain, self.0, Self::DEFAULT)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct DataPackConfig {
    #[serde(rename = "Enabled")]
    pub enabled: Vec<String>,
    #[serde(rename = "Disabled")]
    pub disabled: Vec<String>,
}

impl Default for DataPackConfig {
    fn default() -> Self {
        Self {
            enabled: vec!["vanilla".into()],
            disabled: vec![],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorldDataConfiguration {
    pub data_packs: DataPackConfig,
    pub enabled_features: BTreeSet<String>,
}

impl Default for WorldDataConfiguration {
    fn default() -> Self {
        Self {
            data_packs: DataPackConfig::default(),
            enabled_features: ["minecraft:vanilla".into()].into(),
        }
    }
}

impl WorldDataConfiguration {
    pub const ENABLED_FEATURES_ID: &str = "enabled_features";
    pub const REGISTERED_FEATURES: [&str; 4] = [
        "minecraft:vanilla",
        "minecraft:trade_rebalance",
        "minecraft:redstone_experiments",
        "minecraft:minecart_improvements",
    ];

    pub fn expand_features(mut self, new: impl IntoIterator<Item = String>) -> Self {
        self.enabled_features.extend(new);
        self
    }

    pub fn parse(input: &Value) -> Self {
        let defaults = Self::default();
        let data_packs = input
            .get("DataPacks")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or(defaults.data_packs);
        let enabled_features = input
            .get(Self::ENABLED_FEATURES_ID)
            .and_then(|value| serde_json::from_value::<Vec<String>>(value.clone()).ok())
            .and_then(|features| {
                features
                    .iter()
                    .map(|feature| {
                        normalize_identifier(feature)
                            .filter(|id| Self::REGISTERED_FEATURES.contains(&id.as_str()))
                    })
                    .collect()
            })
            .unwrap_or(defaults.enabled_features);
        Self {
            data_packs,
            enabled_features,
        }
    }

    pub fn save(&self) -> Value {
        let defaults = Self::default();
        let mut output = json!({});
        if self.data_packs != defaults.data_packs {
            output["DataPacks"] = json!(self.data_packs);
        }
        if self.enabled_features != defaults.enabled_features {
            output[Self::ENABLED_FEATURES_ID] = json!(self.enabled_features);
        }
        output
    }
}

pub(super) fn normalize_identifier(id: &str) -> Option<String> {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let base = |byte: u8| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
    };
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let length = namespace.len().checked_add(path.len())?.checked_add(1)?;
    if length > 21_845
        || namespace == ".."
        || !namespace.bytes().all(base)
        || !path.bytes().all(|b| base(b) || b == b'/')
    {
        return None;
    }
    Some(format!("{namespace}:{path}"))
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(i32)]
pub enum GameType {
    #[default]
    Survival,
    Creative,
    Adventure,
    Spectator,
}

impl GameType {
    pub const fn by_id(id: i32) -> Self {
        match id {
            1 => Self::Creative,
            2 => Self::Adventure,
            3 => Self::Spectator,
            _ => Self::Survival,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Peaceful,
    Easy,
    #[default]
    Normal,
    Hard,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct DifficultySettings {
    pub difficulty: Difficulty,
    pub hardcore: bool,
    pub locked: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LevelSettings {
    pub level_name: String,
    pub game_type: GameType,
    pub difficulty_settings: DifficultySettings,
    pub allow_commands: bool,
    pub data_configuration: WorldDataConfiguration,
}

impl LevelSettings {
    pub fn parse(input: &Value, data_configuration: WorldDataConfiguration) -> Self {
        let game_type = GameType::by_id(
            input
                .get("GameType")
                .and_then(Value::as_i64)
                .unwrap_or_default() as i32,
        );
        Self {
            level_name: input
                .get("LevelName")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
            game_type,
            difficulty_settings: input
                .get("difficulty_settings")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default(),
            allow_commands: input
                .get("allowCommands")
                .and_then(read_boolean)
                .unwrap_or(game_type == GameType::Creative),
            data_configuration,
        }
    }

    pub fn save(&self) -> Value {
        json!({ "LevelName": self.level_name, "GameType": self.game_type as i32,
            "difficulty_settings": self.difficulty_settings, "allowCommands": self.allow_commands })
    }

    pub fn with_game_type(mut self, game_type: GameType) -> Self {
        self.game_type = game_type;
        self
    }
    pub fn with_allow_commands(mut self, allow: bool) -> Self {
        self.allow_commands = allow;
        self
    }
    pub fn with_difficulty(mut self, difficulty: Difficulty) -> Self {
        self.difficulty_settings.difficulty = difficulty;
        self
    }
    pub fn with_difficulty_lock(mut self, locked: bool) -> Self {
        self.difficulty_settings.locked = locked;
        self
    }
    pub fn with_hardcore(mut self, hardcore: bool) -> Self {
        self.difficulty_settings.hardcore = hardcore;
        self
    }
    pub fn with_level_name(mut self, name: impl Into<String>) -> Self {
        self.level_name = name.into();
        self
    }
    pub fn with_data_configuration(mut self, data: WorldDataConfiguration) -> Self {
        self.data_configuration = data;
        self
    }
}

fn read_boolean(value: &Value) -> Option<bool> {
    value
        .as_bool()
        .or_else(|| value.as_i64().map(|number| number as i8 != 0))
}

#[derive(Clone, Debug, PartialEq)]
pub struct BaseCommandBlock {
    command: String,
    pub success_count: i32,
    pub custom_name: Option<Value>,
    pub track_output: bool,
    pub last_output: Option<Value>,
    pub update_last_execution: bool,
    pub last_execution: i64,
}

impl Default for BaseCommandBlock {
    fn default() -> Self {
        Self {
            command: String::new(),
            success_count: 0,
            custom_name: None,
            track_output: true,
            last_output: None,
            update_last_execution: true,
            last_execution: -1,
        }
    }
}

impl BaseCommandBlock {
    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn set_command(&mut self, command: impl Into<String>) {
        self.command = command.into();
        self.success_count = 0;
    }

    pub fn name(&self) -> Value {
        self.custom_name.clone().unwrap_or_else(|| json!("@"))
    }
    pub fn output(&self) -> Value {
        self.last_output.clone().unwrap_or_else(|| json!(""))
    }

    /// Command block execution is disabled in the region-threaded server.
    pub const fn perform_command(&mut self) -> bool {
        false
    }

    pub fn source(&self, send_feedback: bool, inform_admins: bool) -> CommandBlockSource {
        CommandBlockSource {
            send_feedback,
            inform_admins,
            track_output: self.track_output,
            closed: false,
        }
    }

    pub fn save(&self) -> Value {
        let mut out = json!({ "Command": self.command, "SuccessCount": self.success_count,
            "TrackOutput": self.track_output, "UpdateLastExecution": self.update_last_execution });
        if let Some(name) = &self.custom_name {
            out["CustomName"] = name.clone();
        }
        if self.track_output
            && let Some(output) = &self.last_output
        {
            out["LastOutput"] = output.clone();
        }
        if self.update_last_execution && self.last_execution != -1 {
            out["LastExecution"] = self.last_execution.into();
        }
        out
    }

    pub fn load(input: &Value) -> Self {
        let track_output = input
            .get("TrackOutput")
            .and_then(read_boolean)
            .unwrap_or(true);
        let update_last_execution = input
            .get("UpdateLastExecution")
            .and_then(read_boolean)
            .unwrap_or(true);
        let read_component = |key: &str| {
            input
                .get(key)
                .filter(|v| v.is_string() || v.is_array() || v.is_object())
                .cloned()
        };
        Self {
            command: input
                .get("Command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
            success_count: input
                .get("SuccessCount")
                .and_then(Value::as_i64)
                .unwrap_or_default() as i32,
            custom_name: read_component("CustomName"),
            track_output,
            last_output: if track_output {
                read_component("LastOutput")
            } else {
                None
            },
            update_last_execution,
            last_execution: if update_last_execution {
                input
                    .get("LastExecution")
                    .and_then(Value::as_i64)
                    .unwrap_or(-1)
            } else {
                -1
            },
        }
    }
}

pub struct CommandBlockSource {
    send_feedback: bool,
    inform_admins: bool,
    track_output: bool,
    closed: bool,
}

impl CommandBlockSource {
    pub const fn accepts_success(&self) -> bool {
        !self.closed && self.send_feedback
    }
    pub const fn accepts_failure(&self) -> bool {
        !self.closed && self.track_output
    }
    pub const fn should_inform_admins(&self) -> bool {
        !self.closed && self.inform_admins
    }

    /// Canvas suppresses output callbacks on this source.
    pub fn send_system_message(&self, _message: &Value) {}

    pub fn close(&mut self) {
        self.closed = true;
    }
}
