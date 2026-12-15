//! The single-holder subset of ScoreboardCommand. Objective existence,
//! writable criteria and online holder resolution belong to execution.
use super::{Command, CommandError, TEAM_COLORS, UNKNOWN, team};
use crate::nbt::Tag;
use crate::registry::{RegistrySnapshot, StatId, StatRegistry};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScoreboardCommand {
    ListObjectives,
    Add(String, String, Option<Tag>),
    Remove(String),
    Display(String, Option<String>),
    ListPlayers(Option<String>),
    Get(String, String),
    Set(String, String, i32),
    AddScore(String, String, i32),
    RemoveScore(String, String, i32),
    Reset(String, Option<String>),
    Enable(String, String),
    Operation(String, String, ScoreOperation, String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreOperation {
    Assign,
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Min,
    Max,
    Swap,
}

impl ScoreOperation {
    pub(super) const ALL: [Self; 9] = [
        Self::Assign,
        Self::Add,
        Self::Subtract,
        Self::Multiply,
        Self::Divide,
        Self::Modulo,
        Self::Min,
        Self::Max,
        Self::Swap,
    ];

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Assign => "=",
            Self::Add => "+=",
            Self::Subtract => "-=",
            Self::Multiply => "*=",
            Self::Divide => "/=",
            Self::Modulo => "%=",
            Self::Min => "<",
            Self::Max => ">",
            Self::Swap => "><",
        }
    }

    pub(super) fn parse(symbol: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.symbol() == symbol)
    }

    /// Java Math.floorDiv / floorMod round toward negative infinity.
    /// Wrapping also handles Integer.MIN_VALUE divided by -1.
    pub fn apply(self, a: i32, b: i32) -> Option<i32> {
        Some(match self {
            Self::Assign | Self::Swap => b,
            Self::Add => a.wrapping_add(b),
            Self::Subtract => a.wrapping_sub(b),
            Self::Multiply => a.wrapping_mul(b),
            Self::Divide | Self::Modulo => {
                if b == 0 {
                    return None;
                }
                let remainder = a.wrapping_rem(b);
                let adjust = remainder != 0 && (a ^ b) < 0;
                if self == Self::Divide {
                    a.wrapping_div(b) - i32::from(adjust)
                } else if adjust {
                    remainder + b
                } else {
                    remainder
                }
            }
            Self::Min => a.min(b),
            Self::Max => a.max(b),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerAction {
    Simple,
    Add(i32),
    Set(i32),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScoreSuggestions<'a> {
    pub objectives: &'a [String],
    pub players: &'a [String],
    /// Trigger objectives whose score is unlocked for the caller.
    pub triggers: &'a [String],
    /// Trigger objectives missing or locked for the target of players enable.
    pub enable: &'a [String],
}

impl ScoreSuggestions<'_> {
    /// Identify the score holder when completing the objective argument.
    /// The caller resolves @s before looking up this holder's lock state.
    pub fn enable_target(input: &str) -> Option<&str> {
        let body = input.strip_prefix('/').unwrap_or(input);
        let (target, part) = body
            .strip_prefix("scoreboard players enable ")?
            .split_once(' ')?;
        (holder(target) && !part.contains(' ')).then_some(target)
    }
}

pub(super) const OBJECTIVES: [&str; 4] = ["list", "add", "remove", "setdisplay"];
pub(super) const PLAYERS: [&str; 8] = [
    "list",
    "set",
    "get",
    "add",
    "remove",
    "reset",
    "enable",
    "operation",
];
pub(super) const TRIGGER_ACTIONS: [&str; 2] = ["add", "set"];
/// Stat extends ObjectiveCriteria with a registry type and a target ID.
/// Vital indices follow ServerPlayer.doTick and color ids follow TeamColor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ScoreCriterion {
    Manual,
    Vital(usize),
    Death,
    TotalKill,
    PlayerKill,
    TeamKill(u8),
    KilledByTeam(u8),
    Statistic(StatId),
}

pub(super) static CRITERIA: std::sync::LazyLock<Vec<(String, ScoreCriterion)>> =
    std::sync::LazyLock::new(|| {
        use ScoreCriterion::*;
        let mut names = vec![
            ("dummy".into(), Manual),
            ("trigger".into(), Manual),
            ("deathCount".into(), Death),
            ("totalKillCount".into(), TotalKill),
            ("playerKillCount".into(), PlayerKill),
            ("health".into(), Vital(0)),
            ("food".into(), Vital(1)),
            ("air".into(), Vital(2)),
            ("armor".into(), Vital(3)),
            ("xp".into(), Vital(4)),
            ("level".into(), Vital(5)),
        ];
        for (id, color) in TEAM_COLORS.into_iter().enumerate() {
            names.push((format!("teamkill.{color}"), TeamKill(id as u8)));
            names.push((format!("killedByTeam.{color}"), KilledByTeam(id as u8)));
        }
        names
    });

impl ScoreCriterion {
    pub(crate) fn parse(name: &str, stats: &StatRegistry) -> Option<Self> {
        if name.contains(':') {
            return stats.parse(name).map(Self::Statistic);
        }
        CRITERIA.iter().find(|(id, _)| id == name).map(|&(_, c)| c)
    }

    pub(crate) fn canonical(self, input: &str, stats: &StatRegistry) -> Option<String> {
        match self {
            Self::Statistic(id) => stats.name(id),
            _ => Some(input.to_owned()),
        }
    }
}

pub(super) fn slot(name: &str) -> bool {
    matches!(name, "list" | "sidebar" | "below_name")
        || name
            .strip_prefix("sidebar.team.")
            .is_some_and(|color| TEAM_COLORS.contains(&color))
}

// ScoreHolderArgument reads through to a space, including literal # names.
pub(super) fn holder(name: &str) -> bool {
    name == "@s"
        || (!matches!(name, "" | "*")
            && !name.starts_with('@')
            && !name.contains(char::is_whitespace))
}

fn objective(names: &[&str]) -> Result<Option<String>, CommandError> {
    match names {
        [] => Ok(None),
        [name] if team::word(name) => Ok(Some((*name).into())),
        _ => Err(UNKNOWN),
    }
}

pub(super) fn trigger(args: &str) -> Result<Command, CommandError> {
    let mut fields = args.split(' ');
    let name = fields
        .next()
        .filter(|name| team::word(name))
        .ok_or(UNKNOWN)?;
    let action = match (fields.next(), fields.next(), fields.next()) {
        (None, None, None) => TriggerAction::Simple,
        (Some(action), Some(value), None) if !value.starts_with('+') => {
            let amount = value.parse::<i32>().map_err(|_| UNKNOWN)?;
            match action {
                "add" => TriggerAction::Add(amount),
                "set" => TriggerAction::Set(amount),
                _ => return Err(UNKNOWN),
            }
        }
        _ => return Err(UNKNOWN),
    };
    Ok(Command::Trigger {
        objective: name.into(),
        action,
    })
}

pub(super) fn parse(
    args: &str,
    registry: &RegistrySnapshot,
) -> Result<ScoreboardCommand, CommandError> {
    use ScoreboardCommand::*;
    // Keep the final component intact, including any spaces in quoted text.
    let fields: Vec<_> = args.splitn(5, ' ').collect();
    Ok(match fields.as_slice() {
        ["objectives", "list"] => ListObjectives,
        ["objectives", "add", name, criterion, display @ ..] if team::word(name) => {
            let stats = registry.statistics();
            let id = ScoreCriterion::parse(criterion, &stats)
                .and_then(|c| c.canonical(criterion, &stats))
                .ok_or(UNKNOWN)?;
            Add(
                (*name).into(),
                id,
                display.first().map(|s| team::label(s)).transpose()?,
            )
        }
        ["objectives", "remove", name] if team::word(name) => Remove((*name).into()),
        ["objectives", "setdisplay", id, names @ ..] if slot(id) => {
            Display((*id).into(), objective(names)?)
        }
        ["players", "list"] => ListPlayers(None),
        ["players", "list", name] if holder(name) => ListPlayers(Some((*name).into())),
        ["players", "get", name, key] if holder(name) && team::word(key) => {
            Get((*name).into(), (*key).into())
        }
        ["players", "enable", name, key] if holder(name) && team::word(key) => {
            Enable((*name).into(), (*key).into())
        }
        ["players", "reset", name, names @ ..] if holder(name) => {
            Reset((*name).into(), objective(names)?)
        }
        ["players", "operation", target, name, rest] if holder(target) && team::word(name) => {
            let (symbol, other) = rest.split_once(' ').ok_or(UNKNOWN)?;
            let operation =
                ScoreOperation::parse(symbol).ok_or(CommandError("Invalid operation"))?;
            let (source, key) = other.split_once(' ').ok_or(UNKNOWN)?;
            if !holder(source) || !team::word(key) {
                return Err(UNKNOWN);
            }
            Operation(
                (*target).into(),
                (*name).into(),
                operation,
                source.into(),
                key.into(),
            )
        }
        ["players", action, name, key, number]
            if holder(name) && team::word(key) && !number.starts_with('+') =>
        {
            let score = number.parse::<i32>().map_err(|_| UNKNOWN)?;
            let command = match *action {
                "set" => Set,
                "add" if score >= 0 => AddScore,
                "remove" if score >= 0 => RemoveScore,
                _ => return Err(UNKNOWN),
            };
            command((*name).into(), (*key).into(), score)
        }
        _ => return Err(UNKNOWN),
    })
}
