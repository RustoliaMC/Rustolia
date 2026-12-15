use super::{CommandError, UNKNOWN, team};

// Standalone servers have no JVM system properties. Use the same names and
// value convention as SharedConstants; the JVM launcher passes its live flags.
pub(crate) fn debug_commands() -> bool {
    let enabled = |name| {
        std::env::var(name)
            .is_ok_and(|value| value.is_empty() || value.eq_ignore_ascii_case("true"))
    };
    enabled("Canvas.isRunningInIDE")
        || (enabled("MC_DEBUG_ENABLED") && enabled("MC_DEBUG_DEV_COMMANDS"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidCommand {
    Start(i32),
    Stop,
    Check,
    Sound { local: bool },
    SpawnLeader,
    SetOmen(i32),
    Glow,
}

pub(crate) enum RaidResult {
    Started,
    Already,
    Failed,
    Vetoed,
    Stopped,
    Missing,
    Status {
        groups: i32,
        omen: i32,
        mobs: usize,
        health: f32,
        total: f32,
    },
    Changed(i32),
    TooHigh(i32),
    Captain,
    NoCaptain,
    Silent,
}

pub(super) const ACTIONS: [&str; 7] = [
    "start",
    "stop",
    "check",
    "sound",
    "spawnleader",
    "setomen",
    "glow",
];

pub(super) fn parse(args: &str) -> Result<RaidCommand, CommandError> {
    let level = |value: &str| {
        value
            .parse::<i32>()
            .ok()
            .filter(|&n| n >= 0 && !value.starts_with('+'))
            .ok_or(UNKNOWN)
    };
    Ok(match args {
        "stop" => RaidCommand::Stop,
        "check" => RaidCommand::Check,
        "spawnleader" => RaidCommand::SpawnLeader,
        "glow" => RaidCommand::Glow,
        _ => match args.split_once(' ').ok_or(UNKNOWN)? {
            ("start", value) => RaidCommand::Start(level(value)?),
            ("setomen", value) => RaidCommand::SetOmen(level(value)?),
            ("sound", value) => RaidCommand::Sound {
                local: matches!(team::label(value)?, crate::nbt::Tag::String(text) if text.to_string_lossy() == "local"),
            },
            _ => return Err(UNKNOWN),
        },
    })
}
