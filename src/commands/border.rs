use super::{Command, CommandError, UNKNOWN, coordinates, numeric, time_number, time_ticks};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BorderCommand {
    Get,
    Center([f32; 2]),
    Size {
        add: bool,
        distance: f64,
        ticks: Option<i32>,
    },
    Damage(f32),
    Buffer(f32),
    WarningDistance(i32),
    WarningTime(i32),
}

fn ticks(raw: &str) -> Result<i32, CommandError> {
    let (value, unit) = time_number(raw).ok_or(UNKNOWN)?;
    let n = time_ticks(value, unit)?;
    if n < 0 {
        return Err(CommandError("Time must be at least zero"));
    }
    Ok(n)
}

fn amount(raw: &str) -> Result<f32, CommandError> {
    raw.parse::<f32>()
        .ok()
        .filter(|v| raw.chars().all(numeric) && v.is_finite() && *v >= 0.)
        .ok_or(UNKNOWN)
}

pub(super) fn parse(args: &str, origin: [f64; 3]) -> Result<Command, CommandError> {
    let words: Vec<_> = args.split(' ').collect();
    use BorderCommand::*;
    let action = match words.as_slice() {
        ["get"] => Get,
        ["center", x, z] => {
            let ([x, _, z], _) = coordinates(&format!("{x} 0 {z}"), origin, false)?;
            Center([x as f32, z as f32])
        }
        [verb @ ("set" | "add"), raw, rest @ ..] if rest.len() <= 1 => {
            let distance = raw
                .parse::<f64>()
                .ok()
                .filter(|n| {
                    raw.chars().all(numeric) && n.abs() <= crate::level::WorldBorder::MAX_SIZE
                })
                .ok_or(UNKNOWN)?;
            Size {
                add: *verb == "add",
                distance,
                ticks: rest.first().map(|t| ticks(t)).transpose()?,
            }
        }
        ["damage", "buffer", raw] => Buffer(amount(raw)?),
        ["damage", "amount", raw] => Damage(amount(raw)?),
        ["warning", "time", raw] => WarningTime(ticks(raw)?),
        ["warning", "distance", raw] => WarningDistance(
            raw.parse::<i32>()
                .ok()
                .filter(|n| *n >= 0 && raw.chars().all(numeric))
                .ok_or(UNKNOWN)?,
        ),
        _ => return Err(UNKNOWN),
    };
    Ok(Command::WorldBorder(action))
}
