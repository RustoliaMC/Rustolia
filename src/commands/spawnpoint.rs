//! SetSpawnCommand and SetWorldSpawnCommand resolve position and rotation
//! against the command source, including when selecting another player.
use super::{COORDINATES, Command, CommandError, coordinates, give, numeric};

const ROTATION: CommandError = CommandError("Expected yaw and pitch");

/// RotationArgument reads doubles. The caller supplies the source's yaw and
/// pitch at execution time, before Java's conversion to a pair of floats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpawnRotation {
    values: [f64; 2],
    relative: [bool; 2],
}

impl SpawnRotation {
    fn parse(text: &str) -> Result<Self, CommandError> {
        let (yaw, pitch) = text.split_once(' ').ok_or(ROTATION)?;
        let mut rotation = Self::default();
        for (i, field) in [yaw, pitch].into_iter().enumerate() {
            let number = field.strip_prefix('~');
            rotation.relative[i] = number.is_some();
            let number = number.unwrap_or(field);
            if number.is_empty() && rotation.relative[i] {
                continue;
            }
            if !number.chars().all(numeric) {
                return Err(ROTATION);
            }
            let value = number.parse::<f64>().map_err(|_| ROTATION)?;
            if !(value as f32).is_finite() {
                return Err(ROTATION);
            }
            rotation.values[i] = value;
        }
        Ok(rotation)
    }

    pub fn resolve(self, source: [f32; 2]) -> [f32; 2] {
        let [yaw, pitch] = std::array::from_fn(|i| {
            if self.relative[i] {
                (self.values[i] + f64::from(source[i])) as f32
            } else {
                self.values[i] as f32
            }
        });
        let mut yaw = yaw % 360.0;
        if yaw >= 180.0 {
            yaw -= 360.0;
        } else if yaw < -180.0 {
            yaw += 360.0;
        }
        [yaw, pitch.clamp(-90.0, 90.0)]
    }
}

pub(super) fn target_name(target: &str) -> bool {
    target == "@a" || give::target_name(target)
}

pub(super) fn parse(args: &str, origin: [f64; 3]) -> Result<Command, CommandError> {
    let (target, location) = personal(args)?;
    let (pos, rotation) = location.resolve(origin)?;
    Ok(Command::SpawnPoint {
        target,
        pos,
        rotation,
    })
}

pub(super) fn personal(args: &str) -> Result<(Option<String>, Location), CommandError> {
    let (target, position) = args
        .split_once(' ')
        .map_or((args, None), |(name, pos)| (name, Some(pos)));
    if !args.is_empty() && !target_name(target) {
        return Err(CommandError("Expected a player name, @s or @a"));
    }
    Ok((
        (!target.is_empty()).then(|| target.to_owned()),
        Location::parse(position)?,
    ))
}

pub(super) fn destination(
    position: Option<&str>,
    origin: [f64; 3],
) -> Result<([i32; 3], SpawnRotation), CommandError> {
    Location::parse(position)?.resolve(origin)
}

/// Preserve fractional relative offsets until all execute redirects have
/// changed the source dimension and position. Omitted arguments use the
/// resulting block position without an explicit spawn-bounds check.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    position: Option<([f64; 3], [bool; 3])>,
    rotation: SpawnRotation,
}
impl Location {
    pub(super) fn parse(position: Option<&str>) -> Result<Self, CommandError> {
        let Some(text) = position else {
            return Ok(Self {
                position: None,
                rotation: SpawnRotation::default(),
            });
        };
        let (point, angles) = coordinates(text, [0.; 3], true)?;
        let mut parts = text.split(' ');
        let relative = std::array::from_fn(|_| parts.next().is_some_and(|s| s.starts_with('~')));
        let rotation = if angles.is_empty() {
            SpawnRotation::default()
        } else {
            SpawnRotation::parse(angles)?
        };
        Ok(Self {
            position: Some((point, relative)),
            rotation,
        })
    }

    pub(crate) fn resolve(
        self,
        origin: [f64; 3],
    ) -> Result<([i32; 3], SpawnRotation), CommandError> {
        let point = match self.position {
            Some((values, relative)) => std::array::from_fn(|i| {
                if relative[i] {
                    origin[i] + values[i]
                } else {
                    values[i]
                }
            }),
            None => origin,
        };
        if !point.iter().all(|v| v.is_finite()) {
            return Err(COORDINATES);
        }
        let pos = point.map(|v| v.floor() as i32);
        // BlockPosArgument.getSpawnablePos only checks an explicit argument.
        if self.position.is_some()
            && (!(-30_000_000..30_000_000).contains(&pos[0])
                || !(-20_000_000..20_000_000).contains(&pos[1])
                || !(-30_000_000..30_000_000).contains(&pos[2]))
        {
            return Err(CommandError("Position is outside spawnable bounds"));
        }
        Ok((pos, self.rotation))
    }
}
