//! EffectCommands accepts registered holders. Dispatch decides which living
//! targets can receive the effect and whether adding or removing it succeeded.
use super::{Command, CommandError, RegistrySnapshot, UNKNOWN, block, execute};

pub(super) const REGISTRY: &str = "minecraft:mob_effect";
pub(super) const MAX_SECONDS: i32 = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectAction {
    /// None removes all active effects.
    Clear(Option<String>),
    Give {
        effect: String,
        /// Omitted uses the effect's default. The literal infinite maps to -1.
        seconds: Option<i32>,
        amplifier: u8,
        hide_particles: bool,
    },
}

impl EffectAction {
    /// EffectCommands.computeDurationInTicks treats the numeric argument as
    /// ticks for instantaneous effects, including Saturation.
    pub fn duration_ticks(&self, instant: bool) -> Option<i32> {
        let Self::Give { seconds, .. } = self else {
            return None;
        };
        Some(match *seconds {
            None if instant => 1,
            None => 600,
            Some(n) if instant || n == -1 => n,
            Some(n) => n.wrapping_mul(20),
        })
    }
}

pub(super) fn id(raw: &str, registry: &RegistrySnapshot) -> Result<String, CommandError> {
    let name = block::qualified(raw);
    registry
        .id(REGISTRY, &name)
        .ok_or(CommandError("Unknown effect"))?;
    Ok(name)
}

pub(super) fn seconds(raw: &str) -> Result<i32, CommandError> {
    if raw == "infinite" {
        return Ok(-1);
    }
    raw.parse::<i32>()
        .ok()
        .filter(|n| !raw.starts_with('+') && (1..=MAX_SECONDS).contains(n))
        .ok_or(UNKNOWN)
}

pub(super) fn amplifier(raw: &str) -> Result<u8, CommandError> {
    // Brigadier accepts -0 as an integer, but not a leading plus.
    raw.parse::<i32>()
        .ok()
        .filter(|_| !raw.starts_with('+'))
        .and_then(|n| n.try_into().ok())
        .ok_or(UNKNOWN)
}

pub(super) fn parse(args: &str, registry: &RegistrySnapshot) -> Result<Command, CommandError> {
    if args.ends_with(' ') {
        return Err(UNKNOWN);
    }
    let (op, args) = args.split_once(' ').unwrap_or((args, ""));
    let (target, tail) = if args.is_empty() && op == "clear" {
        ("@s", "")
    } else {
        execute::target_prefix(args, true)?
    };
    let mut fields = tail.split_terminator(' ');
    let effect = fields.next().map(|raw| id(raw, registry)).transpose()?;
    let action = match op {
        "clear" => EffectAction::Clear(effect),
        "give" => EffectAction::Give {
            effect: effect.ok_or(UNKNOWN)?,
            seconds: fields.next().map(seconds).transpose()?,
            amplifier: fields.next().map(amplifier).transpose()?.unwrap_or(0),
            // BoolArgumentType reads a possibly quoted Brigadier string.
            hide_particles: match fields.next() {
                None => false,
                Some(raw) if raw.trim() == raw => {
                    block::unquote(raw).parse().map_err(|_| UNKNOWN)?
                }
                _ => return Err(UNKNOWN),
            },
        },
        _ => return Err(UNKNOWN),
    };
    if fields.next().is_some() {
        return Err(UNKNOWN);
    }
    Ok(Command::Effect {
        target: target.into(),
        action,
    })
}
