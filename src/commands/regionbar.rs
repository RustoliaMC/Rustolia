//! Canvas registers this subcommand under /canvas and as two direct roots.
//! The type and placement arguments are words, validated in the executor.
use super::{Command, CommandError, UNKNOWN, spawnpoint, team};
use crate::player_data::BarPlacement;

pub(super) const TYPES: [&str; 2] = ["tps_bar", "ram_bar"];
pub(super) const PLACEMENTS: [&str; 2] = ["action_bar", "boss_bar"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionBar {
    Tps,
    Ram,
}

impl RegionBar {
    /// RegionBarSubCommand uses the Java enum name in success messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tps => "TPS_BAR",
            Self::Ram => "RAM_BAR",
        }
    }
}

pub(super) fn parse(root: &str, args: &str) -> Result<Command, CommandError> {
    let args = if root == "canvas" {
        args.strip_prefix("regionbar ").ok_or(UNKNOWN)?
    } else {
        args
    };
    let mut fields = args.split(' ');
    let kind = fields.next().filter(|s| team::word(s)).ok_or(UNKNOWN)?;
    let target = fields.next();
    let placement = fields.next();
    if fields.next().is_some()
        || target.is_some_and(|s| !spawnpoint::target_name(s))
        || placement.is_some_and(|s| !team::word(s))
    {
        return Err(UNKNOWN);
    }
    let bar = match kind {
        name if name.eq_ignore_ascii_case(TYPES[0]) => RegionBar::Tps,
        name if name.eq_ignore_ascii_case(TYPES[1]) => RegionBar::Ram,
        _ => {
            return Err(CommandError(
                r#"Invalid bar type: must be "tps_bar" or "ram_bar"."#,
            ));
        }
    };
    let placement = match placement {
        None => None,
        Some(name) if name.eq_ignore_ascii_case(PLACEMENTS[0]) => Some(BarPlacement::ActionBar),
        Some(name) if name.eq_ignore_ascii_case(PLACEMENTS[1]) => Some(BarPlacement::BossBar),
        _ => {
            return Err(CommandError(
                r#"Invalid placement: must be "action_bar" or "boss_bar"."#,
            ));
        }
    };
    Ok(Command::RegionBar {
        bar,
        target: target.map(str::to_owned),
        placement,
    })
}
