//! World and local coordinate arguments. Rotation is ordered pitch, yaw.

use super::{Argument, Reader, Result, SyntaxError, basic::Anchor};
use crate::{phys::Vec3, physics::sin_cos_degrees};

const INCOMPLETE: &str = "argument.pos3d.incomplete";
const MIXED: &str = "argument.pos.mixed";
const MISSING_DOUBLE: &str = "argument.pos.missing.double";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldCoordinate {
    pub relative: bool,
    pub value: f64,
}

impl WorldCoordinate {
    const UNCHANGED: Self = Self {
        relative: true,
        value: 0.0,
    };

    pub fn resolve(self, value: f64) -> f64 {
        if self.relative {
            self.value + value
        } else {
            self.value
        }
    }

    pub fn parse_double(reader: &mut Reader<'_>, center: bool) -> Result<Self> {
        Self::parse(reader, Number::Double { center })
    }

    pub fn parse_int(reader: &mut Reader<'_>) -> Result<Self> {
        Self::parse(reader, Number::Int)
    }

    fn parse(reader: &mut Reader<'_>, number: Number) -> Result<Self> {
        match reader.peek() {
            Some('^') => return Err(reader.error(MIXED, vec![])),
            None => {
                return Err(reader.error(
                    match number {
                        Number::Int => "argument.pos.missing.int",
                        Number::Double { .. } => MISSING_DOUBLE,
                    },
                    vec![],
                ));
            }
            _ => {}
        }
        let relative = reader.eat('~');
        let start = reader.offset();
        let mut value = if matches!(reader.peek(), None | Some(' ')) {
            0.0
        } else if matches!(number, Number::Int) && !relative {
            f64::from(reader.read_int()?)
        } else {
            reader.read_double()?
        };
        if matches!(number, Number::Double { center: true })
            && !relative
            && !reader.input()[start..reader.offset()].contains('.')
        {
            value += 0.5;
        }
        Ok(Self { relative, value })
    }
}

#[derive(Clone, Copy)]
enum Number {
    Int,
    Double { center: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldCoordinates(pub [WorldCoordinate; 3]);

impl WorldCoordinates {
    pub fn absolute(position: [f64; 3]) -> Self {
        Self(position.map(|value| WorldCoordinate {
            relative: false,
            value,
        }))
    }

    pub fn parse_int(reader: &mut Reader<'_>) -> Result<Self> {
        Self::parse(reader, Number::Int, Number::Int)
    }

    pub fn parse_double(reader: &mut Reader<'_>, center: bool) -> Result<Self> {
        Self::parse(
            reader,
            Number::Double { center },
            Number::Double { center: false },
        )
    }

    fn parse(reader: &mut Reader<'_>, horizontal: Number, vertical: Number) -> Result<Self> {
        let start = reader.offset();
        let x = WorldCoordinate::parse(reader, horizontal)?;
        separator(reader, start, INCOMPLETE)?;
        let y = WorldCoordinate::parse(reader, vertical)?;
        separator(reader, start, INCOMPLETE)?;
        let z = WorldCoordinate::parse(reader, horizontal)?;
        Ok(Self([x, y, z]))
    }
}

fn separator(reader: &mut Reader<'_>, start: usize, key: &'static str) -> Result<()> {
    if reader.eat(' ') {
        Ok(())
    } else {
        reader.reset(start);
        Err(reader.error(key, vec![]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalCoordinates {
    pub left: f64,
    pub up: f64,
    pub forwards: f64,
}

impl LocalCoordinates {
    pub fn parse(reader: &mut Reader<'_>) -> Result<Self> {
        let start = reader.offset();
        let left = Self::read_axis(reader, start)?;
        separator(reader, start, INCOMPLETE)?;
        let up = Self::read_axis(reader, start)?;
        separator(reader, start, INCOMPLETE)?;
        let forwards = Self::read_axis(reader, start)?;
        Ok(Self { left, up, forwards })
    }

    fn read_axis(reader: &mut Reader<'_>, start: usize) -> Result<f64> {
        if reader.peek().is_none() {
            return Err(reader.error(MISSING_DOUBLE, vec![]));
        }
        if !reader.eat('^') {
            reader.reset(start);
            return Err(reader.error(MIXED, vec![]));
        }
        if matches!(reader.peek(), None | Some(' ')) {
            Ok(0.0)
        } else {
            reader.read_double()
        }
    }

    pub fn apply(self, position: [f64; 3], [pitch, yaw]: [f32; 2]) -> [f64; 3] {
        let (yaw_sin, yaw_cos) = sin_cos_degrees(yaw + 90.0);
        let (pitch_sin, pitch_cos) = sin_cos_degrees(-pitch);
        let (up_sin, up_cos) = sin_cos_degrees(-pitch + 90.0);
        let forwards = Vec3::from([yaw_cos * pitch_cos, pitch_sin, yaw_sin * pitch_cos]);
        let up = Vec3::from([yaw_cos * up_cos, up_sin, yaw_sin * up_cos]);
        let left = forwards.cross(up).scale(-1.0);
        let [forward_x, forward_y, forward_z] = forwards.to_array();
        let [up_x, up_y, up_z] = up.to_array();
        let [left_x, left_y, left_z] = left.to_array();
        let [x, y, z] = position;
        [
            x + (forward_x * self.forwards + up_x * self.up + left_x * self.left),
            y + (forward_y * self.forwards + up_y * self.up + left_y * self.left),
            z + (forward_z * self.forwards + up_z * self.up + left_z * self.left),
        ]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CoordinateSource {
    pub position: [f64; 3],
    pub rotation: [f32; 2],
    pub anchor: Anchor,
    pub eye_height: Option<f64>,
}

impl From<[f64; 3]> for CoordinateSource {
    fn from(position: [f64; 3]) -> Self {
        Self::command(position, [0.; 2], 0.)
    }
}

impl CoordinateSource {
    /// Command sources store yaw first. Only local axes use the anchor offset.
    pub(crate) fn command(position: [f64; 3], [yaw, pitch]: [f32; 2], eye_offset: f64) -> Self {
        Self {
            position,
            rotation: [pitch, yaw],
            anchor: if eye_offset == 0. {
                Anchor::Feet
            } else {
                Anchor::Eyes
            },
            eye_height: Some(eye_offset),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coordinates {
    World(WorldCoordinates),
    Local(LocalCoordinates),
}

impl Coordinates {
    pub fn position(self, source: CoordinateSource) -> [f64; 3] {
        match self {
            Self::World(WorldCoordinates([x, y, z])) => [
                x.resolve(source.position[0]),
                y.resolve(source.position[1]),
                z.resolve(source.position[2]),
            ],
            Self::Local(local) => local.apply(
                source.anchor.apply(source.position, source.eye_height),
                source.rotation,
            ),
        }
    }

    pub fn block(self, source: CoordinateSource) -> [i32; 3] {
        self.position(source).map(|value| {
            let truncated = value as i32;
            if value < f64::from(truncated) {
                truncated.wrapping_sub(1)
            } else {
                truncated
            }
        })
    }

    pub fn rotation(self, source: CoordinateSource) -> [f32; 2] {
        match self {
            Self::Local(_) => [0.0; 2],
            Self::World(WorldCoordinates([pitch, yaw, _])) => [
                pitch.resolve(f64::from(source.rotation[0])) as f32,
                yaw.resolve(f64::from(source.rotation[1])) as f32,
            ],
        }
    }

    pub fn relative(self) -> [bool; 3] {
        match self {
            Self::World(WorldCoordinates(parts)) => parts.map(|part| part.relative),
            Self::Local(_) => [true; 3],
        }
    }
}

pub struct BlockPosArgument;
pub struct ColumnPosArgument;
pub struct RotationArgument;
pub struct SwizzleArgument;

pub struct Vec2Argument {
    pub center: bool,
}

pub struct Vec3Argument {
    pub center: bool,
}

impl Default for Vec2Argument {
    fn default() -> Self {
        Self { center: true }
    }
}

impl Default for Vec3Argument {
    fn default() -> Self {
        Self { center: true }
    }
}

impl Argument for BlockPosArgument {
    type Output = Coordinates;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Coordinates> {
        if reader.peek() == Some('^') {
            LocalCoordinates::parse(reader).map(Coordinates::Local)
        } else {
            WorldCoordinates::parse_int(reader).map(Coordinates::World)
        }
    }
}

impl BlockPosArgument {
    pub fn loaded(
        position: [i32; 3],
        has_chunk: impl FnOnce([i32; 3]) -> bool,
        in_world: impl FnOnce([i32; 3]) -> bool,
    ) -> Result<[i32; 3]> {
        if !has_chunk(position) {
            return Err(SyntaxError::plain("argument.pos.unloaded", vec![]));
        }
        if !in_world(position) {
            return Err(SyntaxError::plain("argument.pos.outofworld", vec![]));
        }
        Ok(position)
    }

    pub fn spawnable(position: [i32; 3]) -> Result<[i32; 3]> {
        let [x, y, z] = position;
        if !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
            || !(-20_000_000..20_000_000).contains(&y)
        {
            return Err(SyntaxError::plain("argument.pos.outofbounds", vec![]));
        }
        Ok(position)
    }
}

impl Argument for Vec3Argument {
    type Output = Coordinates;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Coordinates> {
        if reader.peek() == Some('^') {
            LocalCoordinates::parse(reader).map(Coordinates::Local)
        } else {
            WorldCoordinates::parse_double(reader, self.center).map(Coordinates::World)
        }
    }
}

fn pair(
    reader: &mut Reader<'_>,
    number: Number,
    key: &'static str,
) -> Result<[WorldCoordinate; 2]> {
    let start = reader.offset();
    if reader.peek().is_none() {
        return Err(reader.error(key, vec![]));
    }
    let first = WorldCoordinate::parse(reader, number)?;
    separator(reader, start, key)?;
    Ok([first, WorldCoordinate::parse(reader, number)?])
}

impl Vec2Argument {
    pub fn resolve(coordinates: Coordinates, source: CoordinateSource) -> [f32; 2] {
        let [x, _, z] = coordinates.position(source);
        [x as f32, z as f32]
    }
}

impl Argument for Vec2Argument {
    type Output = Coordinates;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Coordinates> {
        let [x, z] = pair(
            reader,
            Number::Double {
                center: self.center,
            },
            "argument.pos2d.incomplete",
        )?;
        Ok(Coordinates::World(WorldCoordinates([
            x,
            WorldCoordinate::UNCHANGED,
            z,
        ])))
    }
}

impl ColumnPosArgument {
    pub fn resolve(coordinates: Coordinates, source: CoordinateSource) -> [i32; 2] {
        let [x, _, z] = coordinates.block(source);
        [x, z]
    }
}

impl Argument for ColumnPosArgument {
    type Output = Coordinates;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Coordinates> {
        let [x, z] = pair(reader, Number::Int, "argument.pos2d.incomplete")?;
        Ok(Coordinates::World(WorldCoordinates([
            x,
            WorldCoordinate::UNCHANGED,
            z,
        ])))
    }
}

impl Argument for RotationArgument {
    type Output = Coordinates;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Coordinates> {
        let [yaw, pitch] = pair(
            reader,
            Number::Double { center: false },
            "argument.rotation.incomplete",
        )?;
        Ok(Coordinates::World(WorldCoordinates([
            pitch,
            yaw,
            WorldCoordinate::UNCHANGED,
        ])))
    }
}

impl Argument for SwizzleArgument {
    type Output = [bool; 3];

    fn parse(&self, reader: &mut Reader<'_>) -> Result<[bool; 3]> {
        let mut axes = [false; 3];
        while !matches!(reader.peek(), None | Some(' ')) {
            let axis = match reader.read() {
                Some('x') => 0,
                Some('y') => 1,
                Some('z') => 2,
                _ => return Err(reader.error("arguments.swizzle.invalid", vec![])),
            };
            if std::mem::replace(&mut axes[axis], true) {
                return Err(reader.error("arguments.swizzle.invalid", vec![]));
            }
        }
        Ok(axes)
    }
}

#[test]
fn command_block_source_uses_pitch_for_forward_and_anchors_only_local_axes() {
    let source = CoordinateSource::command([-1.25, 63.5, 7.25], [0., -90.], 1.6);
    let block = |text| {
        BlockPosArgument
            .parse(&mut Reader::new(text))
            .unwrap()
            .block(source)
    };
    assert_eq!(block("^ ^ ^2"), [-2, 67, 7]);
    assert_eq!(block("~ ~ ~2"), [-2, 63, 9]);
}
