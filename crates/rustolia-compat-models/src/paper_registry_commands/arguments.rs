//! Brigadier readers and Paper's vanilla argument adapters.

use super::catalog::RegistryId;
use super::commands::{CommandError, CommandHost};
use super::registry::EntryHandle;
use super::sets::{Key, TypedKey};
use super::source::{Component, Location, PaperCommandSourceStack};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub range: Range<usize>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArgumentType {
    Word,
    String,
    GreedyString,
    Bool,
    Integer { min: i32, max: i32 },
    Long { min: i64, max: i64 },
    Float { min: f32, max: f32 },
    Double { min: f64, max: f64 },
    Entity,
    Entities,
    Player,
    Players,
    PlayerProfiles,
    BlockPosition,
    ColumnBlockPosition,
    BlockInWorldPredicate,
    FinePosition { center_integers: bool },
    ColumnFinePosition { center_integers: bool },
    Rotation,
    Angle,
    Axes,
    BlockState,
    ItemStack,
    ItemStackPredicate,
    NamedColor,
    HexColor,
    Component,
    Style,
    SignedMessage,
    ScoreboardDisplaySlot,
    NamespacedKey,
    Key,
    IntegerRange,
    DoubleRange,
    World,
    GameMode,
    HeightMap,
    Uuid,
    ObjectiveCriteria,
    EntityAnchor,
    Time { min_ticks: i32 },
    TemplateMirror,
    TemplateRotation,
    ResourceKey(RegistryId),
    Resource(RegistryId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coordinate {
    Absolute(f64),
    Relative(f64),
    Local(f64),
}

impl Coordinate {
    pub fn angle(self, origin: Location) -> Option<f32> {
        self.resolve(f64::from(origin.yaw))
            .map(|value| ((value as f32 + 180.0).rem_euclid(360.0)) - 180.0)
    }

    pub fn resolve(self, origin: f64) -> Option<f64> {
        match self {
            Self::Absolute(value) => Some(value),
            Self::Relative(value) => Some(origin + value),
            Self::Local(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnBlockPosition {
    pub x: i32,
    pub z: i32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnFinePosition {
    pub x: f64,
    pub z: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position<const N: usize>(pub [Coordinate; N]);

impl Position<3> {
    pub fn resolve(self, origin: Location) -> [f64; 3] {
        let [x, y, z] = origin.position;
        let [a, b, c] = self.0;
        match (a, b, c) {
            (Coordinate::Local(left), Coordinate::Local(up), Coordinate::Local(forward)) => {
                let (sin_yaw, cos_yaw) = f64::from(origin.yaw).to_radians().sin_cos();
                let (sin_pitch, cos_pitch) = f64::from(origin.pitch).to_radians().sin_cos();
                [
                    x + left * cos_yaw - sin_yaw * (forward * cos_pitch + up * sin_pitch),
                    y - forward * sin_pitch + up * cos_pitch,
                    z + left * sin_yaw + cos_yaw * (forward * cos_pitch + up * sin_pitch),
                ]
            }
            _ => [
                a.resolve(x).unwrap_or(x),
                b.resolve(y).unwrap_or(y),
                c.resolve(z).unwrap_or(z),
            ],
        }
    }

    pub fn block(self, origin: Location) -> [i32; 3] {
        self.resolve(origin).map(|value| value.floor() as i32)
    }
}

impl Position<2> {
    pub fn column_fine(self, origin: Location) -> ColumnFinePosition {
        ColumnFinePosition {
            x: self.0[0]
                .resolve(origin.position[0])
                .unwrap_or(origin.position[0]),
            z: self.0[1]
                .resolve(origin.position[2])
                .unwrap_or(origin.position[2]),
        }
    }

    pub fn column_block(self, origin: Location) -> ColumnBlockPosition {
        let fine = self.column_fine(origin);
        ColumnBlockPosition {
            x: fine.x.floor() as i32,
            z: fine.z.floor() as i32,
        }
    }

    /// The native rotation resolver returns yaw followed by pitch.
    pub fn rotation(self, origin: Location) -> [f32; 2] {
        [
            self.0[0]
                .resolve(f64::from(origin.yaw))
                .unwrap_or(f64::from(origin.yaw)) as f32,
            self.0[1]
                .resolve(f64::from(origin.pitch))
                .unwrap_or(f64::from(origin.pitch)) as f32,
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeArgument {
    pub kind: NativeKind,
    pub handle: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeKind {
    Entity { multiple: bool, players_only: bool },
    PlayerProfiles,
    BlockInWorldPredicate,
    BlockState,
    ItemStack,
    ItemStackPredicate,
    Component,
    Style,
    World,
    ObjectiveCriteria,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeResolution {
    Value,
    TestBlock {
        world: super::source::WorldHandle,
        position: [i32; 3],
        load_chunk: bool,
    },
    TestItem {
        item: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeValue {
    Entities(Vec<super::source::EntityHandle>),
    Profiles(Vec<u64>),
    BlockSnapshot(u64),
    ItemStack(u64),
    World(super::source::WorldHandle),
    Criteria(u64),
    Component(Component),
    Style(String),
    Match(bool),
    UnloadedChunk,
}

impl NativeArgument {
    pub fn resolve(
        &self,
        host: &mut dyn CommandHost,
        source: PaperCommandSourceStack,
        request: NativeResolution,
    ) -> Result<NativeValue, CommandError> {
        host.resolve_native(self, source, request)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedMessage {
    pub content: String,
    pub signature: Option<Vec<u8>>,
    pub unsigned_content: Option<Component>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArgumentValue {
    Text(String),
    Bool(bool),
    Integer(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Key(Key),
    TypedKey(TypedKey),
    Resource(EntryHandle),
    BlockPosition(Position<3>),
    FinePosition(Position<3>),
    ColumnBlockPosition(Position<2>),
    ColumnFinePosition(Position<2>),
    Rotation(Position<2>),
    Angle(Coordinate),
    Axes(u8),
    Color(u32),
    Uuid([u8; 16]),
    IntegerRange { min: Option<i32>, max: Option<i32> },
    DoubleRange { min: Option<f64>, max: Option<f64> },
    SignedMessage(String),
    Native(NativeArgument),
}

pub struct StringReader<'a> {
    input: &'a str,
    cursor: usize,
}

impl<'a> StringReader<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, cursor: 0 }
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn input(&self) -> &'a str {
        self.input
    }
    pub fn remaining(&self) -> &'a str {
        &self.input[self.cursor..]
    }
    pub fn set_cursor(&mut self, cursor: usize) -> Result<(), CommandError> {
        if !self.input.is_char_boundary(cursor) {
            return Err(self.error("invalid reader position"));
        }
        self.cursor = cursor;
        Ok(())
    }
    pub fn peek(&self) -> Option<char> {
        self.remaining().chars().next()
    }
    pub fn read_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.cursor += ch.len_utf8();
        Some(ch)
    }
    pub fn skip_spaces(&mut self) {
        while self.peek() == Some(' ') {
            self.cursor += 1;
        }
    }
    pub fn take_while(&mut self, predicate: impl Fn(char) -> bool) -> &'a str {
        let start = self.cursor;
        while self.peek().is_some_and(&predicate) {
            self.read_char();
        }
        &self.input[start..self.cursor]
    }
    pub fn identifier(&mut self) -> Result<Key, CommandError> {
        let raw = self.take_while(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || "_:./-".contains(ch)
        });
        Key::parse(raw.strip_prefix(':').unwrap_or(raw))
            .map_err(|error| self.error(error.to_string()))
    }

    pub fn token(&mut self) -> &'a str {
        self.take_while(|ch| ch != ' ')
    }
    pub fn word(&mut self) -> &'a str {
        self.take_while(|ch| ch.is_ascii_alphanumeric() || "_-.+".contains(ch))
    }
    pub fn greedy(&mut self) -> &'a str {
        let rest = self.remaining();
        self.cursor = self.input.len();
        rest
    }
    pub fn string(&mut self) -> Result<String, CommandError> {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return Ok(self.word().into());
        };
        self.read_char();
        let mut text = String::new();
        while let Some(ch) = self.read_char() {
            if ch == quote {
                return Ok(text);
            }
            if ch == '\\' {
                match self.read_char() {
                    Some(escaped) if escaped == quote || escaped == '\\' => text.push(escaped),
                    _ => return Err(self.error("invalid quoted string escape")),
                }
            } else {
                text.push(ch);
            }
        }
        Err(self.error("unclosed quoted string"))
    }
    pub fn error(&self, message: impl Into<String>) -> CommandError {
        CommandError::Syntax {
            cursor: self.cursor,
            message: message.into(),
        }
    }
}

const COLORS: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("dark_blue", 0x0000aa),
    ("dark_green", 0x00aa00),
    ("dark_aqua", 0x00aaaa),
    ("dark_red", 0xaa0000),
    ("dark_purple", 0xaa00aa),
    ("gold", 0xffaa00),
    ("gray", 0xaaaaaa),
    ("dark_gray", 0x555555),
    ("blue", 0x5555ff),
    ("green", 0x55ff55),
    ("aqua", 0x55ffff),
    ("red", 0xff5555),
    ("light_purple", 0xff55ff),
    ("yellow", 0xffff55),
    ("white", 0xffffff),
];

impl ArgumentType {
    pub fn client_type(self) -> &'static str {
        use ArgumentType::*;
        match self {
            Word | String | GreedyString => "brigadier:string",
            Bool => "brigadier:bool",
            Integer { .. } => "brigadier:integer",
            Long { .. } => "brigadier:long",
            Float { .. } => "brigadier:float",
            Double { .. } => "brigadier:double",
            Entity | Entities | Player | Players => "minecraft:entity",
            PlayerProfiles => "minecraft:game_profile",
            BlockPosition => "minecraft:block_pos",
            ColumnBlockPosition => "minecraft:column_pos",
            BlockInWorldPredicate => "minecraft:block_predicate",
            FinePosition { .. } => "minecraft:vec3",
            ColumnFinePosition { .. } => "minecraft:vec2",
            Rotation => "minecraft:rotation",
            Angle => "minecraft:angle",
            Axes => "minecraft:swizzle",
            BlockState => "minecraft:block_state",
            ItemStack => "minecraft:item_stack",
            ItemStackPredicate => "minecraft:item_predicate",
            NamedColor => "minecraft:team_color",
            HexColor => "minecraft:hex_color",
            Component => "minecraft:component",
            Style => "minecraft:style",
            SignedMessage => "minecraft:message",
            ScoreboardDisplaySlot => "minecraft:scoreboard_slot",
            NamespacedKey | Key => "minecraft:resource_location",
            IntegerRange => "minecraft:int_range",
            DoubleRange => "minecraft:float_range",
            World => "minecraft:dimension",
            GameMode => "minecraft:gamemode",
            HeightMap => "minecraft:heightmap",
            Uuid => "minecraft:uuid",
            ObjectiveCriteria => "minecraft:objective_criteria",
            EntityAnchor => "minecraft:entity_anchor",
            Time { .. } => "minecraft:time",
            TemplateMirror => "minecraft:template_mirror",
            TemplateRotation => "minecraft:template_rotation",
            ResourceKey(_) => "minecraft:resource_key",
            Resource(_) => "minecraft:resource",
        }
    }

    pub fn native(self) -> Option<NativeKind> {
        use ArgumentType::*;
        Some(match self {
            Entity => NativeKind::Entity {
                multiple: false,
                players_only: false,
            },
            Entities => NativeKind::Entity {
                multiple: true,
                players_only: false,
            },
            Player => NativeKind::Entity {
                multiple: false,
                players_only: true,
            },
            Players => NativeKind::Entity {
                multiple: true,
                players_only: true,
            },
            PlayerProfiles => NativeKind::PlayerProfiles,
            BlockInWorldPredicate => NativeKind::BlockInWorldPredicate,
            BlockState => NativeKind::BlockState,
            ItemStack => NativeKind::ItemStack,
            ItemStackPredicate => NativeKind::ItemStackPredicate,
            Component => NativeKind::Component,
            Style => NativeKind::Style,
            World => NativeKind::World,
            ObjectiveCriteria => NativeKind::ObjectiveCriteria,
            _ => return None,
        })
    }

    fn choices(self) -> &'static [&'static str] {
        match self {
            Self::Bool => &["true", "false"],
            Self::GameMode => &["survival", "creative", "adventure", "spectator"],
            Self::HeightMap => &[
                "world_surface",
                "ocean_floor",
                "motion_blocking",
                "motion_blocking_no_leaves",
            ],
            Self::EntityAnchor => &["feet", "eyes"],
            Self::TemplateMirror => &["none", "left_right", "front_back"],
            Self::TemplateRotation => &[
                "none",
                "clockwise_90",
                "clockwise_180",
                "counterclockwise_90",
            ],
            _ => &[],
        }
    }

    pub fn parse(
        self,
        reader: &mut StringReader<'_>,
        source: PaperCommandSourceStack,
        host: &dyn CommandHost,
    ) -> Result<ArgumentValue, CommandError> {
        let start = reader.cursor();
        let value = self.parse_inner(reader, source, host);
        match value {
            Ok(value) if reader.cursor() > start => Ok(value),
            Ok(_) => Err(reader.error("expected argument")),
            Err(error) => {
                reader.set_cursor(start)?;
                Err(error)
            }
        }
    }

    fn parse_inner(
        self,
        reader: &mut StringReader<'_>,
        source: PaperCommandSourceStack,
        host: &dyn CommandHost,
    ) -> Result<ArgumentValue, CommandError> {
        use ArgumentType::*;
        if let Some(kind) = self.native() {
            let handle = host.parse_native(kind, reader, source)?;
            return Ok(ArgumentValue::Native(NativeArgument { kind, handle }));
        }
        let result = match self {
            Word => ArgumentValue::Text(reader.word().into()),
            String => ArgumentValue::Text(reader.string()?),
            GreedyString => ArgumentValue::Text(reader.greedy().into()),
            SignedMessage => ArgumentValue::SignedMessage(reader.greedy().into()),
            Bool => match reader.word() {
                "true" => ArgumentValue::Bool(true),
                "false" => ArgumentValue::Bool(false),
                _ => return Err(reader.error("expected boolean")),
            },
            Integer { min, max } => {
                let value = parse_number(reader, |ch| ch.is_ascii_digit() || ch == '-')?;
                if !(min..=max).contains(&value) {
                    return Err(reader.error("integer out of range"));
                }
                ArgumentValue::Integer(value)
            }
            Long { min, max } => {
                let value = parse_number(reader, |ch| ch.is_ascii_digit() || ch == '-')?;
                if !(min..=max).contains(&value) {
                    return Err(reader.error("long integer out of range"));
                }
                ArgumentValue::Long(value)
            }
            Float { min, max } => {
                let value: f32 =
                    parse_number(reader, |ch| ch.is_ascii_digit() || "-.".contains(ch))?;
                if !value.is_finite() || !(min..=max).contains(&value) {
                    return Err(reader.error("float out of range"));
                }
                ArgumentValue::Float(value)
            }
            Double { min, max } => {
                let value: f64 =
                    parse_number(reader, |ch| ch.is_ascii_digit() || "-.".contains(ch))?;
                if !value.is_finite() || !(min..=max).contains(&value) {
                    return Err(reader.error("number out of range"));
                }
                ArgumentValue::Double(value)
            }
            BlockPosition => ArgumentValue::BlockPosition(position(reader, true, false, true)?),
            ColumnBlockPosition => {
                ArgumentValue::ColumnBlockPosition(position(reader, true, false, false)?)
            }
            FinePosition { center_integers } => {
                ArgumentValue::FinePosition(position(reader, false, center_integers, true)?)
            }
            ColumnFinePosition { center_integers } => {
                ArgumentValue::ColumnFinePosition(position(reader, false, center_integers, false)?)
            }
            Rotation => ArgumentValue::Rotation(position(reader, false, false, false)?),
            Angle => ArgumentValue::Angle(coordinate(reader, false, false, false)?),
            Axes => {
                let mut axes = 0;
                for ch in reader.token().chars() {
                    let bit = match ch {
                        'x' => 1,
                        'y' => 2,
                        'z' => 4,
                        _ => return Err(reader.error("invalid swizzle")),
                    };
                    if axes & bit != 0 {
                        return Err(reader.error("duplicate axis"));
                    }
                    axes |= bit;
                }
                ArgumentValue::Axes(axes)
            }
            NamedColor => {
                let token = reader.word();
                let color = COLORS
                    .iter()
                    .find(|(name, _)| token.eq_ignore_ascii_case(name))
                    .map(|(_, value)| *value)
                    .ok_or_else(|| reader.error("invalid named color"))?;
                ArgumentValue::Color(color)
            }
            HexColor => {
                let token = reader.word();
                if !matches!(token.len(), 3 | 6)
                    || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err(reader.error("invalid hex color"));
                }
                let mut color = u32::from_str_radix(token, 16)
                    .map_err(|_| reader.error("invalid hex color"))?;
                if token.len() == 3 {
                    let red = (color >> 8) * 17;
                    let green = ((color >> 4) & 15) * 17;
                    let blue = (color & 15) * 17;
                    color = (red << 16) | (green << 8) | blue;
                }
                ArgumentValue::Color(color)
            }
            NamespacedKey | Key => ArgumentValue::Key(reader.identifier()?),
            ResourceKey(registry) | Resource(registry) => {
                let key = TypedKey {
                    registry,
                    key: reader.identifier()?,
                };
                if matches!(self, ResourceKey(_)) {
                    ArgumentValue::TypedKey(key)
                } else {
                    ArgumentValue::Resource(
                        host.registries()
                            .ok_or(CommandError::Unavailable("registry access"))?
                            .get(&key)?
                            .handle,
                    )
                }
            }
            Uuid => ArgumentValue::Uuid(parse_uuid(reader)?),
            IntegerRange => {
                let (min, max) = parse_range(reader, str::parse::<i32>)?;
                ArgumentValue::IntegerRange { min, max }
            }
            DoubleRange => {
                let (min, max) = parse_range(reader, |value: &str| {
                    value
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .ok_or(())
                })?;
                ArgumentValue::DoubleRange { min, max }
            }
            Time { min_ticks } => {
                let value: f32 =
                    parse_number(reader, |ch| ch.is_ascii_digit() || "-.".contains(ch))?;
                let multiplier = match reader.word() {
                    "d" => 24_000.0,
                    "s" => 20.0,
                    "t" | "" => 1.0,
                    _ => return Err(reader.error("invalid time unit")),
                };
                let ticks = (value * multiplier + 0.5).floor() as i32;
                if ticks < min_ticks {
                    return Err(reader.error("time below minimum"));
                }
                ArgumentValue::Integer(ticks)
            }
            ScoreboardDisplaySlot => {
                let token = reader.token();
                if !["list", "sidebar", "below_name"].contains(&token)
                    && !token
                        .strip_prefix("sidebar.team.")
                        .is_some_and(|color| COLORS.iter().any(|(name, _)| color == *name))
                {
                    return Err(reader.error("invalid display slot"));
                }
                ArgumentValue::Text(token.into())
            }
            GameMode | HeightMap | EntityAnchor | TemplateMirror | TemplateRotation => {
                let token = reader.word();
                let token = if self == HeightMap {
                    token.to_ascii_lowercase()
                } else {
                    token.into()
                };
                if !self.choices().contains(&token.as_str()) {
                    return Err(reader.error("unknown argument value"));
                }
                ArgumentValue::Text(token)
            }
            _ => return Err(CommandError::Unavailable("native argument")),
        };
        Ok(result)
    }

    pub fn suggestions(
        self,
        prefix: &str,
        source: PaperCommandSourceStack,
        host: &dyn CommandHost,
    ) -> Vec<String> {
        use ArgumentType::*;
        if let Some(kind) = self.native() {
            return host.suggest_native(kind, prefix, source);
        }
        let choices: Vec<std::string::String> = match self {
            NamedColor => COLORS.iter().map(|(name, _)| (*name).into()).collect(),
            HexColor => vec!["F00".into(), "FF0000".into()],
            ResourceKey(id) | Resource(id) => host
                .registries()
                .and_then(|access| access.registry(id).ok())
                .map(|registry| {
                    registry
                        .entries()
                        .iter()
                        .map(|entry| entry.key.key.to_string())
                        .collect()
                })
                .unwrap_or_default(),
            ScoreboardDisplaySlot => ["list", "sidebar", "below_name"]
                .map(str::to_string)
                .into_iter()
                .chain(
                    COLORS
                        .iter()
                        .map(|(name, _)| format!("sidebar.team.{name}")),
                )
                .collect(),
            Time { .. } => ["d", "s", "t"]
                .iter()
                .map(|unit| {
                    format!(
                        "{}{unit}",
                        prefix.trim_end_matches(|ch: char| ch.is_ascii_alphabetic())
                    )
                })
                .collect(),
            _ => self.choices().iter().map(|name| (*name).into()).collect(),
        };
        let prefix = prefix.to_ascii_lowercase();
        choices
            .into_iter()
            .filter(|value| {
                value.to_ascii_lowercase().starts_with(&prefix)
                    || matches!(self, ResourceKey(_) | Resource(_))
                        && !prefix.contains(':')
                        && value
                            .split_once(':')
                            .is_some_and(|(_, path)| path.starts_with(&prefix))
            })
            .collect()
    }
}

fn parse_number<T: std::str::FromStr>(
    reader: &mut StringReader<'_>,
    valid: impl Fn(char) -> bool,
) -> Result<T, CommandError> {
    reader
        .take_while(valid)
        .parse()
        .map_err(|_| reader.error("expected number"))
}

fn coordinate(
    reader: &mut StringReader<'_>,
    integer: bool,
    center: bool,
    allow_local: bool,
) -> Result<Coordinate, CommandError> {
    let marker = reader.peek().filter(|marker| matches!(marker, '~' | '^'));
    if marker.is_some() {
        reader.read_char();
    }
    if marker == Some('^') && !allow_local {
        return Err(reader.error("local coordinate is not allowed"));
    }
    let text = reader.take_while(|ch| ch.is_ascii_digit() || "-.".contains(ch));
    let value = if text.is_empty() && marker.is_some() {
        0.0
    } else if integer && marker.is_none() {
        f64::from(
            text.parse::<i32>()
                .map_err(|_| reader.error("expected integer coordinate"))?,
        )
    } else {
        text.parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| reader.error("invalid coordinate"))?
    };
    Ok(match marker {
        Some('~') => Coordinate::Relative(value),
        Some('^') => Coordinate::Local(value),
        _ if center && !text.contains('.') => Coordinate::Absolute(value + 0.5),
        _ => Coordinate::Absolute(value),
    })
}

fn position<const N: usize>(
    reader: &mut StringReader<'_>,
    integer: bool,
    center: bool,
    allow_local: bool,
) -> Result<Position<N>, CommandError> {
    let local = allow_local && reader.peek() == Some('^');
    let mut result = [Coordinate::Absolute(0.0); N];
    for (index, slot) in result.iter_mut().enumerate() {
        if index != 0 && reader.read_char() != Some(' ') {
            return Err(reader.error("incomplete position"));
        }
        *slot = coordinate(reader, integer, center && (N == 2 || index != 1), local)?;
        if local && !matches!(slot, Coordinate::Local(_)) {
            return Err(reader.error("mixed local and world coordinates"));
        }
    }
    Ok(Position(result))
}

fn parse_range<T: Copy + PartialOrd, E>(
    reader: &mut StringReader<'_>,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<(Option<T>, Option<T>), CommandError> {
    let token = reader.token();
    let read = |text: &str| {
        if text.is_empty() {
            return Ok(None);
        }
        parse(text)
            .map(Some)
            .map_err(|_| reader.error("invalid range bound"))
    };
    let (min, max) = match token.split_once("..") {
        Some((min, max)) => (read(min)?, read(max)?),
        None => {
            let value = read(token)?;
            (value, value)
        }
    };
    if min.is_none() && max.is_none() || matches!((min, max), (Some(min), Some(max)) if min > max) {
        return Err(reader.error("invalid range"));
    }
    Ok((min, max))
}

fn parse_uuid(reader: &mut StringReader<'_>) -> Result<[u8; 16], CommandError> {
    let text = reader.token().as_bytes();
    if text.len() != 36 || [8, 13, 18, 23].iter().any(|index| text[*index] != b'-') {
        return Err(reader.error("invalid UUID"));
    }
    let digits: Vec<_> = text
        .iter()
        .enumerate()
        .filter(|(index, _)| ![8, 13, 18, 23].contains(index))
        .map(|(_, byte)| *byte)
        .collect();
    let mut result = [0; 16];
    for (output, pair) in result.iter_mut().zip(digits.as_chunks::<2>().0) {
        if !pair.iter().all(u8::is_ascii_hexdigit) {
            return Err(reader.error("invalid UUID"));
        }
        let pair = std::str::from_utf8(pair).map_err(|_| reader.error("invalid UUID"))?;
        *output = u8::from_str_radix(pair, 16).map_err(|_| reader.error("invalid UUID"))?;
    }
    Ok(result)
}
