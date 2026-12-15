use super::{
    Command, CommandError, PlayerSelector, RegistrySnapshot, UNKNOWN, position_components,
    stopwatch_id, summon,
};
use crate::nbt::{Compound, Tag, snbt};
use crate::protocol::particle::{self, REGISTRY};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Point {
    World([f64; 3]),
    Local([f64; 3]),
}

impl Point {
    pub(super) fn parse(
        input: &str,
        origin: [f64; 3],
        center: bool,
    ) -> Result<(Self, &str), CommandError> {
        if input.starts_with('^') {
            let (pos, tail) = summon::local(input)?;
            Ok((Self::Local(pos), tail))
        } else {
            let (pos, tail) = position_components(input, origin, false, center)?;
            Ok((Self::World(pos), tail))
        }
    }

    pub(crate) fn resolve(self, origin: [f64; 3], rotation: [f32; 2]) -> [f64; 3] {
        match self {
            Self::World(pos) => pos,
            Self::Local(pos) => summon::local_position(origin, rotation, pos),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub(crate) name: String,
    options: Vec<u8>,
    pos: Point,
    delta: Point,
    speed: f32,
    count: i32,
    pub(crate) force: bool,
    pub(crate) viewers: Option<PlayerSelector>,
}

impl Particle {
    pub(crate) fn packet(
        self,
        origin: [f64; 3],
        rotation: [f32; 2],
    ) -> ([f64; 3], crate::protocol::Packet) {
        let pos = self.pos.resolve(origin, rotation);
        let [x, y, z] = self.delta.resolve(origin, rotation).map(|v| v as f32);
        let motion = [x, y, z, self.speed, self.speed, self.speed];
        (
            pos,
            particle::packet(self.options, self.force, pos, motion, self.count as usize),
        )
    }
}

pub(super) fn split(input: &str) -> Result<(&str, Compound, &str), CommandError> {
    let index = input.find([' ', '{']).unwrap_or(input.len());
    let (name, tail) = input.split_at(index);
    if tail.starts_with('{') {
        if let Ok((Tag::Compound(fields), rest)) = snbt::prefix(tail) {
            Ok((name, fields, rest))
        } else {
            Err(CommandError("Invalid particle options"))
        }
    } else {
        Ok((name, Compound::new(), tail))
    }
}

pub(super) fn parse(
    input: &str,
    origin: [f64; 3],
    registry: &RegistrySnapshot,
) -> Result<Command, CommandError> {
    let (key, fields, tail) = split(input)?;
    let name = stopwatch_id(key).ok_or(UNKNOWN)?;
    registry
        .id(REGISTRY, &name)
        .ok_or(CommandError("Unknown particle"))?;
    let options = particle::options(registry, &name, &fields)
        .ok_or(CommandError("Invalid particle options"))?;
    let mut particle = Particle {
        name,
        options,
        pos: Point::World(origin),
        delta: Point::World([0.; 3]),
        speed: 0.,
        count: 0,
        force: false,
        viewers: None,
    };
    if !tail.is_empty() {
        let (pos, tail) = Point::parse(tail.strip_prefix(' ').ok_or(UNKNOWN)?, origin, true)?;
        particle.pos = pos;
        if !tail.is_empty() {
            let (delta, tail) = Point::parse(tail, origin, false)?;
            particle.delta = delta;
            let mut words = tail.splitn(4, ' ');
            let speed = words.next().ok_or(UNKNOWN)?;
            if !speed.chars().all(super::numeric) {
                return Err(UNKNOWN);
            }
            particle.speed = speed
                .parse::<f32>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.)
                .ok_or(UNKNOWN)?;
            particle.count = words
                .next()
                .filter(|w| !w.starts_with('+'))
                .and_then(|w| w.parse().ok())
                .filter(|n| *n >= 0)
                .ok_or(UNKNOWN)?;
            if let Some(mode) = words.next() {
                particle.force = match mode {
                    "force" => true,
                    "normal" => false,
                    _ => return Err(UNKNOWN),
                };
                if let Some(mut viewers) = words.next() {
                    particle.viewers = Some(PlayerSelector::parse(&mut viewers)?);
                    if !viewers.is_empty() {
                        return Err(UNKNOWN);
                    }
                }
            }
        }
    }
    Ok(Command::Particle(Box::new(particle)))
}
