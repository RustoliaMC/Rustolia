//! SpreadPlayersCommand, including non-player entities.
use super::{Command, CommandError, UNKNOWN, coordinates, execute, numeric};

#[derive(Clone, Debug, PartialEq)]
pub struct Spread {
    pub center: [f32; 2],
    pub distance: f32,
    pub range: f32,
    pub height: Option<i32>,
    pub teams: bool,
    pub target: String,
}

fn number(value: &str, minimum: f32) -> Result<f32, CommandError> {
    value
        .chars()
        .all(numeric)
        .then(|| value.parse::<f32>().ok())
        .flatten()
        .filter(|n| n.is_finite() && *n >= minimum)
        .ok_or(UNKNOWN)
}

pub(super) fn parse(args: &str, origin: [f64; 3]) -> Result<Command, CommandError> {
    if args.ends_with(' ') {
        return Err(UNKNOWN);
    }
    let mut tail = args;
    let mut next = || {
        let (word, rest) = tail.split_once(' ').ok_or(UNKNOWN)?;
        tail = rest;
        Ok::<_, CommandError>(word)
    };
    let x = next()?;
    let z = next()?;
    // Vec2Argument uses the same WorldCoordinate centering as Vec3,
    // narrowing both resolved doubles to floats before the range is added.
    let ([x, _, z], _) = coordinates(&format!("{x} 0 {z}"), origin, false)?;
    let center = [x as f32, z as f32];
    let distance = number(next()?, 0.)?;
    let range = number(next()?, 1.)?;
    if center.iter().any(|p| !(p.abs() + range).is_finite()) {
        return Err(UNKNOWN);
    }
    let mut flag = next()?;
    let height = if flag == "under" {
        let text = next()?;
        if !text.chars().all(numeric) {
            return Err(UNKNOWN);
        }
        let height = text.parse().map_err(|_| UNKNOWN)?;
        flag = next()?;
        Some(height)
    } else {
        None
    };
    let teams = flag.parse().map_err(|_| UNKNOWN)?;
    let (target, rest) = execute::target_prefix(tail, true)?;
    if !rest.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Command::SpreadPlayers(Spread {
        center,
        distance,
        range,
        height,
        teams,
        target: target.to_owned(),
    }))
}
