//! PlaySoundCommand accepts arbitrary resource-pack sounds and defaults to
//! the player who issued the command. StopSoundCommand requires a target.
use super::{Command, CommandError, PlayerSelector, UNKNOWN, coordinates, numeric, stopwatch_id};

pub(super) const SOURCES: [&str; 11] = [
    "master", "music", "record", "weather", "block", "hostile", "neutral", "player", "ambient",
    "voice", "ui",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SoundSource(u8);

impl SoundSource {
    pub fn name(self) -> &'static str {
        SOURCES[self.0 as usize]
    }
    pub fn id(self) -> u8 {
        self.0
    }
}

fn source(name: &str) -> Result<SoundSource, CommandError> {
    SOURCES
        .iter()
        .position(|value| *value == name)
        .map(|id| SoundSource(id as u8))
        .ok_or(UNKNOWN)
}

fn sound(name: &str) -> Result<String, CommandError> {
    if name.is_empty() {
        return Err(UNKNOWN);
    }
    stopwatch_id(name).ok_or(UNKNOWN)
}

#[derive(Clone, Debug, PartialEq)]
pub enum SoundAction {
    Play {
        name: String,
        source: SoundSource,
        position: [f64; 3],
        volume: f32,
        pitch: f32,
        minimum: f32,
    },
    Stop {
        name: Option<String>,
        source: Option<SoundSource>,
    },
}

fn number(value: &str, max: f32) -> Result<f32, CommandError> {
    if !value.chars().all(numeric) {
        return Err(UNKNOWN);
    }
    value
        .parse::<f32>()
        .ok()
        .filter(|n| (0.0..=max).contains(n))
        .ok_or(UNKNOWN)
}

pub(super) fn play(args: &str, origin: [f64; 3]) -> Result<Command, CommandError> {
    if args.ends_with(' ') {
        return Err(UNKNOWN);
    }
    let mut parts = args.splitn(3, ' ');
    let name = sound(parts.next().ok_or(UNKNOWN)?)?;
    let source = source(parts.next().unwrap_or("master"))?;
    let (target, tail) = match parts.next() {
        Some(args) => {
            let (target, tail) = PlayerSelector::prefix(args, true)?;
            (Some(target), tail)
        }
        None => (None, ""),
    };
    let (position, rest) = if tail.is_empty() {
        (origin, "")
    } else {
        coordinates(tail, origin, false)?
    };
    let mut params = rest.split_terminator(' ');
    let volume = number(params.next().unwrap_or("1"), f32::MAX)?;
    let pitch = number(params.next().unwrap_or("1"), 2.)?;
    let minimum = number(params.next().unwrap_or("0"), 1.)?;
    if params.next().is_some() {
        return Err(UNKNOWN);
    }
    Ok(Command::Sound {
        target: target.map(str::to_owned),
        action: SoundAction::Play {
            name,
            source,
            position,
            volume,
            pitch,
            minimum,
        },
    })
}

pub(super) fn stop(args: &str) -> Result<Command, CommandError> {
    if args.ends_with(' ') {
        return Err(UNKNOWN);
    }
    let (target, tail) = PlayerSelector::prefix(args, true)?;
    let mut parts = tail.splitn(2, ' ').filter(|part| !part.is_empty());
    let category = parts.next();
    let name = parts.next().map(sound).transpose()?;
    let source = match category {
        Some("*") if name.is_some() => None,
        Some(key) => Some(source(key)?),
        None => None,
    };
    Ok(Command::Sound {
        target: Some(target.into()),
        action: SoundAction::Stop { name, source },
    })
}
