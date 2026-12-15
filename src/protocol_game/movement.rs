use std::io;

use super::wire::{LIST_LIMIT, invalid};
use super::{PacketReader, PacketWriter, Vec3, WireCodec};

pub trait MovementPacket {
    fn has_position(&self) -> bool;
    fn has_rotation(&self) -> bool;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VecDeltaCodec {
    base: Vec3,
}

impl VecDeltaCodec {
    pub const fn new(base: Vec3) -> Self {
        Self { base }
    }

    pub fn encode_coordinate(value: f64) -> i64 {
        // Math.round uses a tie toward positive infinity and saturates to long.
        let scaled = value * 4096.0;
        let floor = scaled.floor();
        (floor + f64::from(scaled - floor >= 0.5)) as i64
    }

    pub fn decode_coordinate(value: i64) -> f64 {
        value as f64 / 4096.0
    }

    pub fn encoding_precision_loss(value: f64) -> f64 {
        Self::decode_coordinate(Self::encode_coordinate(value)) - value
    }

    pub fn is_delta_too_big(delta: [i64; 3]) -> bool {
        delta.into_iter().any(|axis| i16::try_from(axis).is_err())
    }

    pub fn encode(&self, pos: Vec3) -> [i64; 3] {
        let target = pos.to_array();
        let base = self.base.to_array();
        std::array::from_fn(|axis| {
            Self::encode_coordinate(target[axis]).wrapping_sub(Self::encode_coordinate(base[axis]))
        })
    }

    pub fn decode(&self, delta: [i64; 3]) -> Vec3 {
        let base = self.base.to_array();
        let [x, y, z] = std::array::from_fn(|axis| {
            if delta[axis] == 0 {
                base[axis]
            } else {
                Self::decode_coordinate(
                    Self::encode_coordinate(base[axis]).wrapping_add(delta[axis]),
                )
            }
        });
        Vec3::new(x, y, z)
    }

    pub fn try_encode(&self, path: &PositionPath) -> Option<VecDelta> {
        let encode_delta = |codec: Self, pos| {
            let [x, y, z] = codec.encode(pos);
            Some([
                i16::try_from(x).ok()?,
                i16::try_from(y).ok()?,
                i16::try_from(z).ok()?,
            ])
        };
        match path {
            PositionPath::Linear(pos) => Some(VecDelta::Linear(encode_delta(*self, *pos)?)),
            PositionPath::Stepped(steps) => {
                let mut codec = *self;
                let mut output = Vec::with_capacity(steps.len());
                for step in steps {
                    output.push(DeltaStep {
                        delta: encode_delta(codec, step.position)?,
                        ticks: step.ticks,
                    });
                    codec.set_base(step.position);
                }
                Some(VecDelta::Stepped(output))
            }
        }
    }

    pub fn delta(&self, pos: Vec3) -> Vec3 {
        pos - self.base
    }

    pub fn set_base(&mut self, base: Vec3) {
        self.base = base;
    }

    pub const fn get_base(&self) -> Vec3 {
        self.base
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PositionPath {
    Linear(Vec3),
    Stepped(Vec<PositionStep>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionStep {
    pub position: Vec3,
    pub ticks: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VecDelta {
    Linear([i16; 3]),
    Stepped(Vec<DeltaStep>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeltaStep {
    pub delta: [i16; 3],
    pub ticks: i32,
}

impl VecDelta {
    pub const ZERO: Self = Self::Linear([0; 3]);

    pub fn step_count(&self) -> usize {
        match self {
            Self::Linear(_) => 0,
            Self::Stepped(steps) => steps.len(),
        }
    }

    pub fn has_delta_x(&self) -> bool {
        self.has_delta_axis(0)
    }

    pub fn has_delta_z(&self) -> bool {
        self.has_delta_axis(2)
    }

    fn has_delta_axis(&self, axis: usize) -> bool {
        match self {
            Self::Linear(delta) => delta[axis] != 0,
            Self::Stepped(steps) => steps.iter().any(|step| step.delta[axis] != 0),
        }
    }

    pub fn decode(&self, mut codec: VecDeltaCodec) -> PositionPath {
        match self {
            Self::Linear(delta) => PositionPath::Linear(codec.decode(delta.map(i64::from))),
            Self::Stepped(steps) if steps.is_empty() => PositionPath::Linear(codec.get_base()),
            Self::Stepped(steps) => PositionPath::Stepped(
                steps
                    .iter()
                    .map(|step| {
                        let position = codec.decode(step.delta.map(i64::from));
                        codec.set_base(position);
                        PositionStep {
                            position,
                            ticks: step.ticks,
                        }
                    })
                    .collect(),
            ),
        }
    }

    pub fn read(input: &mut PacketReader<'_, '_>, step_count: usize) -> io::Result<Self> {
        let read_delta = |input: &mut PacketReader<'_, '_>| -> io::Result<[i16; 3]> {
            Ok([i16::read(input)?, i16::read(input)?, i16::read(input)?])
        };
        if step_count == 0 {
            return Ok(Self::Linear(read_delta(input)?));
        }
        if step_count > input.remaining() / 7 {
            return Err(invalid(
                "entity movement step count exceeds available bytes",
            ));
        }
        let mut steps = Vec::with_capacity(step_count.min(256));
        for _ in 0..step_count {
            steps.push(DeltaStep {
                ticks: input.var_int()?,
                delta: read_delta(input)?,
            });
        }
        Ok(Self::Stepped(steps))
    }

    pub fn write(&self, output: &mut PacketWriter) -> io::Result<()> {
        let write_delta = |output: &mut PacketWriter, delta: [i16; 3]| {
            for axis in delta {
                axis.write(output)?;
            }
            Ok(())
        };
        match self {
            Self::Linear(delta) => write_delta(output, *delta),
            Self::Stepped(steps) => {
                if steps.is_empty() || steps.len() > LIST_LIMIT / 7 {
                    return Err(invalid("invalid number of entity movement steps"));
                }
                for step in steps {
                    output.var_int(step.ticks)?;
                    write_delta(output, step.delta)?;
                }
                Ok(())
            }
        }
    }
}

pub fn clamp_horizontal(value: f64) -> f64 {
    value.clamp(-30_000_000.0, 30_000_000.0)
}

pub fn clamp_vertical(value: f64) -> f64 {
    value.clamp(-20_000_000.0, 20_000_000.0)
}

pub fn unpack_degrees(value: i8) -> f32 {
    f32::from(value) * 360.0 / 256.0
}
