//! PlaceCommand keeps the position relative until the /execute context is known.
use super::{CommandError, UNKNOWN, fill::BlockPosition, stopwatch_id};

pub(super) const ROTATIONS: [&str; 4] = ["none", "clockwise_90", "180", "counterclockwise_90"];
pub(super) const MIRRORS: [&str; 3] = ["none", "left_right", "front_back"];

#[derive(Clone, Debug, PartialEq)]
pub struct Place<P = [i32; 3]> {
    pub id: String,
    pub pos: P,
    pub kind: PlaceKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaceKind {
    Feature,
    Structure,
    Jigsaw {
        target: String,
        depth: i32,
    },
    Template {
        rotation: usize,
        mirror: usize,
        integrity: f32,
        seed: i32,
        strict: bool,
    },
}

impl PlaceKind {
    pub(crate) fn branch(&self) -> &'static str {
        match self {
            Self::Feature => "feature",
            Self::Structure => "structure",
            Self::Jigsaw { .. } => "jigsaw",
            Self::Template { .. } => "template",
        }
    }
}

impl Place<BlockPosition> {
    pub(crate) fn resolve(
        self,
        origin: impl Into<crate::command_args::coordinates::CoordinateSource> + Copy,
    ) -> Result<Place, CommandError> {
        Ok(Place {
            pos: self.pos.resolve(origin)?,
            id: self.id,
            kind: self.kind,
        })
    }
}

fn word<'a>(rest: &mut &'a str) -> &'a str {
    let (arg, tail) = rest.split_once(' ').unwrap_or((*rest, ""));
    *rest = tail;
    arg
}

fn integer(raw: &str) -> Result<i32, CommandError> {
    if raw.starts_with('+') {
        return Err(UNKNOWN);
    }
    raw.parse().map_err(|_| UNKNOWN)
}

pub(super) fn parse(mut args: &str) -> Result<Place<BlockPosition>, CommandError> {
    let branch = word(&mut args);
    let id = stopwatch_id(word(&mut args)).ok_or(UNKNOWN)?;
    let jigsaw = if branch == "jigsaw" {
        let target = stopwatch_id(word(&mut args)).ok_or(UNKNOWN)?;
        let depth = integer(word(&mut args))?;
        if !(1..=20).contains(&depth) {
            return Err(UNKNOWN);
        }
        Some(PlaceKind::Jigsaw { target, depth })
    } else {
        None
    };
    let (pos, mut tail) = BlockPosition::parse(if args.is_empty() { "~ ~ ~" } else { args })?;
    let kind = match branch {
        "feature" => PlaceKind::Feature,
        "structure" => PlaceKind::Structure,
        "jigsaw" => jigsaw.ok_or(UNKNOWN)?,
        "template" => {
            let mut choice = |names: &[&str]| {
                if tail.is_empty() {
                    return Ok(0);
                }
                let name = word(&mut tail);
                names.iter().position(|&n| n == name).ok_or(UNKNOWN)
            };
            let rotation = choice(&ROTATIONS)?;
            let mirror = choice(&MIRRORS)?;
            let integrity = if tail.is_empty() {
                1.
            } else {
                let word = word(&mut tail);
                if !word
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-')
                {
                    return Err(UNKNOWN);
                }
                word.parse::<f32>()
                    .ok()
                    .filter(|v| (0.0..=1.0).contains(v))
                    .ok_or(UNKNOWN)?
            };
            let seed = if tail.is_empty() {
                0
            } else {
                integer(word(&mut tail))?
            };
            let strict = tail == "strict";
            if strict {
                tail = "";
            }
            PlaceKind::Template {
                rotation,
                mirror,
                integrity,
                seed,
                strict,
            }
        }
        _ => return Err(UNKNOWN),
    };
    if !tail.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Place { id, pos, kind })
}
