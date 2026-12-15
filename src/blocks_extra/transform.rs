//! Block rotations, mirrors, and facing transformations.

use crate::{core_math::octahedral::OctahedralGroup, random::RandomSource};

use super::{Axis, Direction};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Rotation {
    #[default]
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}

impl Rotation {
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::Clockwise90,
        Self::Clockwise180,
        Self::Counterclockwise90,
    ];

    pub const fn from_id(id: i32) -> Self {
        Self::ALL[id.rem_euclid(4) as usize]
    }

    pub const fn id(self) -> i32 {
        self as i32
    }

    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Clockwise90 => "clockwise_90",
            Self::Clockwise180 => "180",
            Self::Counterclockwise90 => "counterclockwise_90",
        }
    }

    pub const fn get_rotated(self, next: Self) -> Self {
        Self::from_id(self.id() + next.id())
    }

    pub const fn rotation(self) -> OctahedralGroup {
        use OctahedralGroup::*;
        match self {
            Self::None => IDENTITY,
            Self::Clockwise90 => ROT_90_Y_NEG,
            Self::Clockwise180 => ROT_180_FACE_XZ,
            Self::Counterclockwise90 => ROT_90_Y_POS,
        }
    }

    pub const fn rotate(self, direction: Direction) -> Direction {
        match direction {
            Direction::Up | Direction::Down => direction,
            _ => {
                let index = match direction {
                    Direction::North => 0,
                    Direction::East => 1,
                    Direction::South => 2,
                    Direction::West => 3,
                    _ => return direction,
                };
                super::HORIZONTAL[(index + self as usize) % 4]
            }
        }
    }

    /// Java signed remainder and wrapping arithmetic, with zero steps represented by `None`.
    pub fn rotate_index(self, index: i32, steps: i32) -> Option<i32> {
        let delta = match self {
            Self::None => return Some(index),
            Self::Clockwise90 => steps / 4,
            Self::Clockwise180 => steps / 2,
            Self::Counterclockwise90 => steps.wrapping_mul(3) / 4,
        };
        (steps != 0).then(|| index.wrapping_add(delta).wrapping_rem(steps))
    }

    pub fn get_random(random: &mut impl RandomSource) -> Self {
        Self::from_id(random.next_bounded(4))
    }

    pub fn get_shuffled(random: &mut impl RandomSource) -> [Self; 4] {
        let mut values = Self::ALL;
        for size in (2..=4).rev() {
            values.swap(size as usize - 1, random.next_bounded(size) as usize);
        }
        values
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mirror {
    #[default]
    None,
    LeftRight,
    FrontBack,
}

impl Mirror {
    pub const ALL: [Self; 3] = [Self::None, Self::LeftRight, Self::FrontBack];

    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::LeftRight => "left_right",
            Self::FrontBack => "front_back",
        }
    }

    pub const fn symbol(self) -> &'static str {
        match self {
            Self::None => "mirror.none",
            Self::LeftRight => "mirror.left_right",
            Self::FrontBack => "mirror.front_back",
        }
    }

    pub const fn rotation(self) -> OctahedralGroup {
        match self {
            Self::None => OctahedralGroup::IDENTITY,
            Self::LeftRight => OctahedralGroup::INVERT_Z,
            Self::FrontBack => OctahedralGroup::INVERT_X,
        }
    }

    pub const fn get_rotation(self, direction: Direction) -> Rotation {
        match (self, direction.axis()) {
            (Self::LeftRight, Axis::Z) | (Self::FrontBack, Axis::X) => Rotation::Clockwise180,
            _ => Rotation::None,
        }
    }

    pub const fn mirror(self, direction: Direction) -> Direction {
        self.get_rotation(direction).rotate(direction)
    }

    pub fn mirror_index(self, index: i32, steps: i32) -> Option<i32> {
        let half = steps / 2;
        let corrected = if index > half {
            index.wrapping_sub(steps)
        } else {
            index
        };
        let value = match self {
            Self::None => return Some(index),
            Self::LeftRight => half.wrapping_sub(corrected).wrapping_add(steps),
            Self::FrontBack => steps.wrapping_sub(corrected),
        };
        (steps != 0).then(|| value.wrapping_rem(steps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn rotations_and_reflections_form_d4() {
        let mut transforms = HashSet::new();
        for r in Rotation::ALL {
            transforms.insert(super::super::HORIZONTAL.map(|d| r.rotate(d)));
            transforms
                .insert(super::super::HORIZONTAL.map(|d| r.rotate(Mirror::FrontBack.mirror(d))));
            for d in Direction::ALL {
                assert_eq!(r.rotation().rotate(d), r.rotate(d));
                for next in Rotation::ALL {
                    assert_eq!(r.get_rotated(next).rotate(d), next.rotate(r.rotate(d)));
                }
                for m in Mirror::ALL {
                    assert_eq!(m.rotation().rotate(d), m.mirror(d));
                    assert_eq!(m.mirror(m.mirror(d)), d);
                    let inverse = Rotation::from_id(-r.id());
                    assert_eq!(
                        m.mirror(r.rotate(m.mirror(d))),
                        if m == Mirror::None { r } else { inverse }.rotate(d)
                    );
                }
            }
        }
        assert_eq!(transforms.len(), 8);
    }

    #[test]
    fn segmented_angles_and_extremes() {
        assert_eq!(Rotation::Clockwise90.rotate_index(15, 16), Some(3));
        assert_eq!(Mirror::LeftRight.mirror_index(3, 16), Some(5));
        assert_eq!(Mirror::FrontBack.mirror_index(3, 16), Some(13));
        assert_eq!(Rotation::Clockwise180.rotate_index(i32::MIN, -1), Some(0));
        assert_eq!(Mirror::LeftRight.mirror_index(3, 0), None);
    }
}
