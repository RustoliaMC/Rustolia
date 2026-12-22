//! Canvas shares permissions across its root and standalone aliases.
use super::{Command, CommandError, CommandKind, CommandSet, UNKNOWN, team};

pub const ROOTS: [(&str, CommandKind, &str); 7] = [
    (
        "setmaxplayers",
        CommandKind::SetMaxPlayers,
        "canvas.command.setmaxplayers",
    ),
    (
        "regionbar",
        CommandKind::RegionBar,
        "canvas.command.regionbar",
    ),
    (
        "worlddistance",
        CommandKind::WorldDistance,
        "canvas.command.worlddistance",
    ),
    ("reload", CommandKind::CanvasReload, "canvas.command.reload"),
    ("mobcaps", CommandKind::MobCaps, "canvas.command.mobcaps"),
    ("tick", CommandKind::RegionTick, "canvas.command.tick"),
    ("help", CommandKind::CanvasHelp, "canvas.command.help"),
];

pub const CATEGORIES: [&str; 7] = [
    "monster",
    "animal",
    "axolotl",
    "water_underground_creature",
    "water_animal",
    "water_ambient",
    "ambient",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Get,
    Set(i32),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Server,
    Global,
    Region(Option<i32>, Option<i32>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Admin {
    Tick(crate::tick::Action, Handle),
    Rate(crate::tick::TickRate),
    Query(Handle),
    Players {
        count: i32,
        persist: bool,
    },
    Cap {
        category: String,
        change: Change,
    },
    Distance {
        simulation: bool,
        level: String,
        change: Change,
    },
}

fn count(word: &str) -> Result<i32, CommandError> {
    word.parse::<i32>()
        .ok()
        .filter(|n| *n >= 0 && !word.starts_with('+'))
        .ok_or(UNKNOWN)
}

fn tick_duration(word: &str, min: i32) -> Result<i32, CommandError> {
    let ticks = count(word)?;
    (min..=100_000).contains(&ticks).then_some(ticks).ok_or(UNKNOWN)
}

fn tick_handle(input: &str, optional: bool) -> Result<Handle, CommandError> {
    let fields: Vec<_> = input.split_whitespace().collect();
    let coordinate = |s: &str| {
        if s == "~" {
            Ok(None)
        } else {
            s.parse().map(Some).map_err(|_| UNKNOWN)
        }
    };
    match fields.as_slice() {
        [] if optional => Ok(Handle::Server),
        [scope, ..] if scope.eq_ignore_ascii_case("global") => Ok(Handle::Global),
        [scope, ..] if scope.eq_ignore_ascii_case("server") => Ok(Handle::Server),
        [x, z] => Ok(Handle::Region(coordinate(x)?, coordinate(z)?)),
        [_, _, _, ..] => Err(CommandError("Too many arguments provided for handle definition")),
        _ => Err(CommandError("Unknown argument(s) provided for handle definition")),
    }
}

pub(super) fn parse(kind: CommandKind, args: &str) -> Result<Command, CommandError> {
    if kind == CommandKind::RegionTick {
        use crate::tick::{Action, TickRate};
        let (verb, tail) = args.split_once(' ').unwrap_or((args, ""));
        let (action, handle) = match verb {
            "query" => return Ok(Command::Canvas(Admin::Query(tick_handle(tail, true)?))),
            "rate" => {
                if !tail.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
                    return Err(UNKNOWN);
                }
                let rate =
                    TickRate::new(tail.parse().map_err(|_| UNKNOWN)?).map_err(|_| UNKNOWN)?;
                return Ok(Command::Canvas(Admin::Rate(rate)));
            }
            "sprint" => {
                let (duration, handle) = tail.split_once(' ').ok_or(UNKNOWN)?;
                (
                    Action::Sprint(i64::from(tick_duration(duration, 0)?)),
                    tick_handle(handle, false)?,
                )
            }
            "step" => {
                let (duration, handle) = tail.split_once(' ').unwrap_or((tail, ""));
                let action = match duration {
                    "" => Action::Step(1),
                    "stop" => Action::StopStepping,
                    duration => Action::Step(tick_duration(duration, 1)? as u32),
                };
                (action, tick_handle(handle, true)?)
            }
            "freeze" => (Action::Pause, tick_handle(tail, true)?),
            "unsuspend" => (Action::Play, tick_handle(tail, true)?),
            "walk" => (Action::Walk, tick_handle(tail, false)?),
            "play" => (Action::Play, tick_handle(tail, false)?),
            "pause" => (Action::Pause, tick_handle(tail, false)?),
            _ => return Err(UNKNOWN),
        };
        return Ok(Command::Canvas(Admin::Tick(action, handle)));
    }
    let fields = args.split(' ').collect::<Vec<_>>();
    let value = match (kind, fields.as_slice()) {
        (CommandKind::SetMaxPlayers, [n] | [n, "false"]) => Admin::Players {
            count: count(n)?,
            persist: false,
        },
        (CommandKind::SetMaxPlayers, [n, "true"]) => Admin::Players {
            count: count(n)?,
            persist: true,
        },
        (CommandKind::MobCaps, [action, category, ..]) if team::word(category) => {
            let change = match (*action, &fields[2..]) {
                ("get", []) => Change::Get,
                ("reset", []) => Change::Reset,
                ("set", [n]) => Change::Set(count(n)?),
                _ => return Err(UNKNOWN),
            };
            Admin::Cap {
                category: category.to_string(),
                change,
            }
        }
        (CommandKind::WorldDistance, [field, level, ..]) if !level.is_empty() => {
            let simulation = match field.to_ascii_lowercase().as_str() {
                "view" | "v" => false,
                "simulation" | "sim" | "s" => true,
                _ => {
                    return Err(CommandError(
                        r#"Illegal type argument. Must be ["view", "simulation", "v", "s", or "sim"]"#,
                    ));
                }
            };
            let change = match &fields[2..] {
                ["get"] => Change::Get,
                ["unset"] => Change::Reset,
                ["set", n] => {
                    let value = n.parse::<i32>().map_err(|_| UNKNOWN)?;
                    if value <= 0 {
                        return Err(CommandError("New value must be above 0"));
                    }
                    Change::Set(value.min(29))
                }
                _ => return Err(UNKNOWN),
            };
            Admin::Distance {
                simulation,
                level: level
                    .strip_prefix("minecraft:")
                    .unwrap_or(level)
                    .to_string(),
                change,
            }
        }
        _ => return Err(UNKNOWN),
    };
    Ok(Command::Canvas(value))
}

impl CommandSet {
    pub(crate) fn canvas_mask(self) -> u8 {
        ROOTS.iter().enumerate().fold(0, |mask, (i, (_, kind, _))| {
            mask | (u8::from(self.contains(*kind)) << i)
        })
    }

    pub(crate) fn canvas_input(self, text: &str) -> bool {
        let Some((root, _)) = text.split_once(' ') else {
            return false;
        };
        root == "canvas" && self.canvas_mask() != 0
            || ROOTS.iter().any(|&(name, kind, _)| {
                !matches!(name, "reload" | "help")
                    && root.strip_prefix("canvas:").unwrap_or(root) == name
                    && self.contains(kind)
            })
    }

    pub(super) fn canvas_child(self, root: &str) -> Option<CommandKind> {
        ROOTS
            .into_iter()
            .find(|&(name, kind, _)| name == root && self.contains(kind))
            .map(|(_, kind, _)| kind)
    }
}

#[test]
fn tick_controls_parse_at_player_command_roots() {
    use crate::tick::Action;
    let registry = crate::registry::terrain_registry(&[]);
    let commands = CommandSet::only(&[CommandKind::RegionTick]);
    for (input, request) in [
        ("tick query", Admin::Query(Handle::Server)),
        ("canvas:tick query ~ -32", Admin::Query(Handle::Region(None, Some(-32)))),
        ("canvas tick query global", Admin::Query(Handle::Global)),
        ("tick freeze", Admin::Tick(Action::Pause, Handle::Server)),
        ("tick unsuspend ~ ~", Admin::Tick(Action::Play, Handle::Region(None, None))),
        ("tick step", Admin::Tick(Action::Step(1), Handle::Server)),
        ("tick step 12 global", Admin::Tick(Action::Step(12), Handle::Global)),
        ("tick step stop", Admin::Tick(Action::StopStepping, Handle::Server)),
    ] {
        assert_eq!(commands.parse(input, [0.; 3], &registry), Ok(Command::Canvas(request)));
    }
    for input in ["tick step 0", "tick step 100001", "tick step +2", "tick query 1"] {
        assert!(commands.parse(input, [0.; 3], &registry).is_err(), "{input}");
    }

    let tree = commands.tree();
    for literal in ["query", "freeze", "unsuspend", "step", "stepTicks"] {
        assert!(tree.windows(literal.len()).any(|bytes| bytes == literal.as_bytes()));
    }
}
