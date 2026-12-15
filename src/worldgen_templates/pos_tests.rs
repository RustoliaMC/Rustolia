//! Position predicates for structure processor rules.

use std::io;

use crate::{
    nbt::{Compound, Tag},
    phys::{Axis, BlockPos},
    random::RandomSource,
};

use super::codec::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PosRuleTestType {
    AlwaysTrue,
    LinearPos,
    AxisAlignedLinearPos,
}

impl PosRuleTestType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::AlwaysTrue => "always_true",
            Self::LinearPos => "linear_pos",
            Self::AxisAlignedLinearPos => "axis_aligned_linear_pos",
        }
    }
}

/// Shared range and interpolation for the linear position predicates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearChance {
    min_chance: f32,
    max_chance: f32,
    min_dist: i32,
    max_dist: i32,
}

impl LinearChance {
    pub fn new(min_chance: f32, max_chance: f32, min_dist: i32, max_dist: i32) -> io::Result<Self> {
        if min_dist >= max_dist {
            return Err(invalid(format!(
                "invalid position rule range [{min_dist}, {max_dist}]"
            )));
        }
        Ok(Self {
            min_chance,
            max_chance,
            min_dist,
            max_dist,
        })
    }

    fn decode(map: &Compound) -> io::Result<Self> {
        Self::new(
            optional(map, "min_chance", float)?.unwrap_or_default(),
            optional(map, "max_chance", float)?.unwrap_or_default(),
            optional(map, "min_dist", int)?.unwrap_or_default(),
            optional(map, "max_dist", int)?.unwrap_or_default(),
        )
    }

    fn encode(self, map: &mut Compound) {
        for (name, value) in [
            ("min_chance", self.min_chance),
            ("max_chance", self.max_chance),
        ] {
            if value.to_bits() != 0 {
                map.insert(name, float_tag(value));
            }
        }
        for (name, value) in [("min_dist", self.min_dist), ("max_dist", self.max_dist)] {
            if value != 0 {
                map.insert(name, Tag::Int(value));
            }
        }
    }

    fn test(self, distance: i32, random: &mut impl RandomSource) -> bool {
        let sample = random.next_float();
        let distance = distance as f32;
        let min = self.min_dist as f32;
        let max = self.max_dist as f32;
        let fraction = (distance - min) / (max - min);
        let chance = if fraction < 0.0 {
            self.min_chance
        } else if fraction > 1.0 {
            self.max_chance
        } else {
            self.min_chance + fraction * (self.max_chance - self.min_chance)
        };
        sample <= chance
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PosRuleTest {
    #[default]
    AlwaysTrue,
    LinearPos(LinearChance),
    AxisAlignedLinearPos {
        chance: LinearChance,
        axis: Axis,
    },
}

impl PosRuleTest {
    pub const fn kind(self) -> PosRuleTestType {
        match self {
            Self::AlwaysTrue => PosRuleTestType::AlwaysTrue,
            Self::LinearPos(_) => PosRuleTestType::LinearPos,
            Self::AxisAlignedLinearPos { .. } => PosRuleTestType::AxisAlignedLinearPos,
        }
    }

    pub fn test(
        self,
        _template_pos: BlockPos,
        world_pos: BlockPos,
        reference: BlockPos,
        random: &mut impl RandomSource,
    ) -> bool {
        match self {
            Self::AlwaysTrue => true,
            Self::LinearPos(chance) => {
                let deltas = std::array::from_fn::<_, 3, _>(|i| {
                    world_pos[i].wrapping_sub(reference[i]).wrapping_abs() as f32
                });
                chance.test((deltas[0] + deltas[1] + deltas[2]) as i32, random)
            }
            Self::AxisAlignedLinearPos { chance, axis } => {
                let i = axis.index();
                let distance = world_pos[i].wrapping_sub(reference[i]).wrapping_abs() as f32;
                chance.test(distance as i32, random)
            }
        }
    }
}

impl TemplateCodec for PosRuleTest {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        Ok(match vanilla_dispatch(map, "predicate_type")?.as_str() {
            "always_true" => Self::AlwaysTrue,
            "linear_pos" => Self::LinearPos(LinearChance::decode(map)?),
            "axis_aligned_linear_pos" => {
                let axis = match optional(map, "axis", text)?.as_deref().unwrap_or("y") {
                    "x" => Axis::X,
                    "y" => Axis::Y,
                    "z" => Axis::Z,
                    axis => return Err(invalid(format!("unknown axis {axis}"))),
                };
                Self::AxisAlignedLinearPos {
                    chance: LinearChance::decode(map)?,
                    axis,
                }
            }
            name => return Err(invalid(format!("unknown position rule test {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let mut map = tagged("predicate_type", self.kind().name());
        match *self {
            Self::AlwaysTrue => {}
            Self::LinearPos(chance) => chance.encode(&mut map),
            Self::AxisAlignedLinearPos { chance, axis } => {
                chance.encode(&mut map);
                match axis {
                    Axis::X => {
                        map.insert("axis", string("x"));
                    }
                    Axis::Y => {}
                    Axis::Z => {
                        map.insert("axis", string("z"));
                    }
                }
            }
        }
        Ok(Tag::Compound(map))
    }
}
