//! Entity rotation, camera and swing arguments. Resolve source-relative
//! angles at dispatch, before switching to a selected player's owner.
use super::{
    Command, CommandError, CommandKind, PlayerSelector, UNKNOWN, coordinates, data::Selector,
    numeric, summon, time_number, time_ticks,
};

pub(super) const ANIMATIONS: [&str; 3] = ["none", "whack", "stab"];
pub(crate) const RGB: [u32; 16] = [
    0x000000, 0x0000aa, 0x00aa00, 0x00aaaa, 0xaa0000, 0xaa00aa, 0xffaa00, 0xaaaaaa, 0x555555,
    0x5555ff, 0x55ff55, 0x55ffff, 0xff5555, 0xff55ff, 0xffff55, 0xffffff,
];

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub(crate) targets: Selector,
    pub(crate) action: Action,
    pub(crate) explicit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Ride(Option<Selector>),
    Post(Post),
    Waypoint(IconEdit),
    Angles {
        angles: [f64; 2],
        relative: [bool; 2],
    },
    Location([f64; 3], Option<[f64; 3]>),
    Facing(Selector, bool),
    Spectate(Option<Selector>),
    Swing(Swing),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Post {
    Add(String),
    Remove(String),
    Clear,
    List,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum IconEdit {
    Color(Option<u8>),
    Hex(i32),
    Style(Option<String>),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum RideResult {
    Mounted,
    Dismounted(&'static str),
    Already(&'static str),
    NotRiding,
    Loop,
    Player,
    CrossRegion,
    Missing,
    Failed,
}

pub(crate) fn resource(raw: &str) -> Option<String> {
    let id = super::stopwatch_id(raw)?;
    (!id.ends_with(':')).then_some(id)
}

fn icon(args: &mut &str) -> Result<IconEdit, CommandError> {
    match (word(args), word(args)) {
        ("color", "reset") => Ok(IconEdit::Color(None)),
        ("color", "hex") => {
            let raw = word(args);
            if !matches!(raw.len(), 3 | 6) || !raw.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(UNKNOWN);
            }
            let rgb = raw.bytes().fold(0i32, |n, c| {
                let digit = (c as char).to_digit(16).unwrap() as i32;
                if raw.len() == 3 {
                    n * 256 + digit * 17
                } else {
                    n * 16 + digit
                }
            });
            Ok(IconEdit::Hex(rgb | 0xff000000u32 as i32))
        }
        ("color", name) => super::TEAM_COLORS
            .iter()
            .position(|&c| c == name)
            .map(|i| IconEdit::Color(Some(i as u8)))
            .ok_or(UNKNOWN),
        ("style", "set") => Ok(IconEdit::Style(Some(resource(word(args)).ok_or(UNKNOWN)?))),
        ("style", "reset") => Ok(IconEdit::Style(None)),
        _ => Err(UNKNOWN),
    }
}

impl Request {
    pub(super) fn uses_selector(&self, check: fn(&Selector) -> bool) -> bool {
        match &self.action {
            Action::Facing(other, _) => check(&self.targets) || check(other),
            Action::Spectate(target) | Action::Ride(target) => {
                target.as_ref().is_some_and(check) || (self.explicit && check(&self.targets))
            }
            Action::Swing(_) => self.explicit && check(&self.targets),
            _ => check(&self.targets),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Swing {
    pub offhand: bool,
    pub animation: u8,
    pub duration: i32,
}

impl Swing {
    pub(crate) const PACKET_ID: u32 = 123;

    pub(crate) const DEFAULT: Self = Self {
        offhand: false,
        animation: 1,
        duration: 6,
    };
    pub(crate) fn body(self, id: i32) -> Vec<u8> {
        let mut data = crate::drops::wire::header(id);
        data.extend([u8::from(self.offhand), self.animation]);
        crate::protocol::put_varint(&mut data, self.duration as usize);
        data
    }
}

fn word<'a>(args: &mut &'a str) -> &'a str {
    let (word, rest) = args.split_once(' ').unwrap_or((*args, ""));
    *args = rest.trim_start_matches(' ');
    word
}

fn rotate(args: &mut &str, origin: [f64; 3]) -> Result<Action, CommandError> {
    if let Some(rest) = args.strip_prefix("facing ") {
        let rest = rest.trim_start_matches(' ');
        if let Some(rest) = rest.strip_prefix("entity ") {
            *args = rest.trim_start_matches(' ');
            let entity = Selector::read(args).map_err(|_| UNKNOWN)?;
            let eyes = match word(args) {
                "" | "feet" => false,
                "eyes" => true,
                _ => return Err(UNKNOWN),
            };
            return Ok(Action::Facing(entity, eyes));
        }
        if rest.starts_with('^') {
            let (local, tail) = summon::local(rest)?;
            *args = tail;
            return Ok(Action::Location(origin, Some(local)));
        }
        let (point, tail) = coordinates(rest, origin, false)?;
        *args = tail;
        return Ok(Action::Location(point, None));
    }
    let mut angles = [0.; 2];
    let mut relative = [false; 2];
    for i in 0..2 {
        let field = word(args);
        relative[i] = field.starts_with('~');
        let number = field.strip_prefix('~').unwrap_or(field);
        if relative[i] && number.is_empty() {
            continue;
        }
        angles[i] = number
            .parse::<f64>()
            .ok()
            .filter(|a| number.chars().all(numeric) && (*a as f32).is_finite())
            .ok_or(UNKNOWN)?;
    }
    Ok(Action::Angles { angles, relative })
}

fn swing(args: &mut &str) -> Result<Swing, CommandError> {
    let mut animation = Swing::DEFAULT;
    animation.offhand = match word(args) {
        "" | "mainhand" => false,
        "offhand" => true,
        _ => return Err(UNKNOWN),
    };
    if !args.is_empty() {
        let name = word(args);
        animation.animation = ANIMATIONS.iter().position(|&a| a == name).ok_or(UNKNOWN)? as u8;
    }
    if !args.is_empty() {
        let (number, unit) = time_number(word(args)).ok_or(UNKNOWN)?;
        animation.duration = time_ticks(number, unit)?;
        if animation.duration < 1 {
            return Err(CommandError("Swing duration must be at least one tick"));
        }
    }
    Ok(animation)
}

pub(super) fn parse(
    kind: CommandKind,
    mut args: &str,
    origin: [f64; 3],
) -> Result<Command, CommandError> {
    args = args.trim_start_matches(' ');
    let (targets, action, explicit) = match kind {
        CommandKind::Ride => {
            let target = Selector::read(&mut args).map_err(|_| UNKNOWN)?;
            let vehicle = match word(&mut args) {
                "mount" => Some(Selector::read(&mut args).map_err(|_| UNKNOWN)?),
                "dismount" => None,
                _ => return Err(UNKNOWN),
            };
            (target, Action::Ride(vehicle), true)
        }
        CommandKind::PostEffect => {
            let verb = word(&mut args);
            let target = if verb == "list" {
                PlayerSelector::single(&mut args)?
            } else {
                PlayerSelector::parse(&mut args)?
            };
            let operation = match verb {
                "add" => Post::Add(resource(word(&mut args)).ok_or(UNKNOWN)?),
                "remove" => Post::Remove(resource(word(&mut args)).ok_or(UNKNOWN)?),
                "clear" => Post::Clear,
                "list" => Post::List,
                _ => return Err(UNKNOWN),
            };
            (target.0, Action::Post(operation), true)
        }
        CommandKind::Waypoint if args == "list" => return Ok(Command::WaypointList),
        CommandKind::Waypoint if word(&mut args) == "modify" => {
            let target = Selector::read(&mut args).map_err(|_| UNKNOWN)?;
            (target, Action::Waypoint(icon(&mut args)?), true)
        }
        CommandKind::Waypoint => return Err(UNKNOWN),
        CommandKind::Rotate => (
            Selector::read(&mut args).map_err(|_| UNKNOWN)?,
            rotate(&mut args, origin)?,
            true,
        ),
        CommandKind::Spectate => {
            let target = if args.is_empty() {
                None
            } else {
                Some(Selector::read(&mut args).map_err(|_| UNKNOWN)?)
            };
            let explicit = !args.is_empty();
            let observer = if explicit {
                PlayerSelector::single(&mut args)?.0
            } else {
                Selector::SelfPlayer
            };
            (observer, Action::Spectate(target), explicit)
        }
        CommandKind::Swing => {
            let explicit = !args.is_empty();
            let targets = if explicit {
                Selector::read_entities(&mut args, true).map_err(|_| UNKNOWN)?
            } else {
                Selector::SelfPlayer
            };
            (targets, Action::Swing(swing(&mut args)?), explicit)
        }
        _ => unreachable!(),
    };
    if !args.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Command::View(Box::new(Request {
        targets,
        action,
        explicit,
    })))
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Animation {
    Rotate(Turn),
    Swing(Swing),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Turn {
    Angles([f32; 2], [bool; 2]),
    Facing([f64; 3], Option<(i32, bool)>),
}

impl Turn {
    fn delta(angles: [f32; 2], relative: [bool; 2], previous: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| angles[i] - if relative[i] { previous[i] } else { 0. })
    }

    pub(crate) fn rotation(self, pos: [f64; 3], old: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Angles(angles, relative) => {
                let d = Self::delta(angles, relative, old);
                let mut result: [f32; 2] =
                    std::array::from_fn(|i| d[i] + if relative[i] { old[i] } else { 0. });
                result[1] = result[1].clamp(-90., 90.);
                result
            }
            Self::Facing([x, y, z], _) => {
                fn degrees(y: f64, x: f64) -> f32 {
                    (crate::mobs::aim_radians(y, x) * 180. / f64::from(std::f32::consts::PI)) as f32
                }
                fn wrap(value: f32) -> f32 {
                    let a = value % 360.;
                    if a >= 180. {
                        a - 360.
                    } else if a < -180. {
                        a + 360.
                    } else {
                        a
                    }
                }
                let (dx, dy, dz) = (x - pos[0], y - pos[1], z - pos[2]);
                [
                    wrap(degrees(dz, dx) - 90.),
                    wrap(-degrees(dy, (dx * dx + dz * dz).sqrt())),
                ]
            }
        }
    }

    pub(crate) fn packet(self, old: [f32; 2]) -> (u32, Vec<u8>) {
        match self {
            Self::Angles(angles, relative) => {
                let mut data = Vec::with_capacity(10);
                for (angle, flag) in Self::delta(angles, relative, old).into_iter().zip(relative) {
                    data.extend(angle.to_be_bytes());
                    data.push(flag as u8);
                }
                (74, data)
            }
            Self::Facing(pos, entity) => {
                let mut data = vec![0]; // EntityAnchorArgument.Anchor.FEET
                for value in pos {
                    data.extend(value.to_be_bytes());
                }
                data.push(entity.is_some() as u8);
                if let Some((id, eyes)) = entity {
                    crate::protocol::put_varint(&mut data, id as u32 as usize);
                    data.push(eyes as u8);
                }
                (72, data)
            }
        }
    }
}

impl Action {
    pub(crate) fn turn(&self, rotation: [f32; 2]) -> Option<Turn> {
        Some(match self {
            Self::Angles { angles, relative } => {
                let angles = std::array::from_fn(|i| {
                    (angles[i]
                        + if relative[i] {
                            f64::from(rotation[i])
                        } else {
                            0.
                        }) as f32
                });
                Turn::Angles(angles, *relative)
            }
            Self::Location(origin, local) => Turn::Facing(
                local.map_or(*origin, |xyz| {
                    summon::local_position(*origin, rotation, xyz)
                }),
                None,
            ),
            _ => return None,
        })
    }
}

// Transient LivingEntity.SwingState. New watchers start at the current
// sequence so an old arm swing is never played when the entity pairs.
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct SwingState {
    pub sequence: u32,
    pub animation: Option<Swing>,
    started: i32,
    modified: i32,
}

impl SwingState {
    pub(crate) fn start(&mut self, tick: i32, animation: Swing, modified: i32) {
        if self.animation.is_some()
            && (1..=self.modified / 2).contains(&tick.wrapping_sub(self.started))
        {
            return;
        }
        self.animation = Some(animation);
        self.sequence = self.sequence.wrapping_add(1);
        self.started = tick;
        self.modified = modified;
    }
}
