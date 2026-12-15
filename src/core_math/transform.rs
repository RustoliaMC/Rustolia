//! TRSR transformations and vanilla block-face UV space.
use std::sync::OnceLock;

use crate::phys::{Direction, Vec3};

use super::math::{Axis, Matrix, Matrix4, MatrixUtil, PI, Quaternion};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TransformComponents {
    pub translation: [f32; 3],
    pub left_rotation: Quaternion,
    pub scale: [f32; 3],
    pub right_rotation: Quaternion,
}

impl Default for TransformComponents {
    fn default() -> Self {
        Self {
            translation: [0.; 3],
            left_rotation: Quaternion::IDENTITY,
            scale: [1.; 3],
            right_rotation: Quaternion::IDENTITY,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Transformation {
    matrix: Matrix4,
    components: OnceLock<TransformComponents>,
}

impl PartialEq for Transformation {
    fn eq(&self, rhs: &Self) -> bool {
        self.matrix
            .0
            .iter()
            .flatten()
            .zip(rhs.matrix.0.iter().flatten())
            .all(|(a, b)| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()))
    }
}

impl Transformation {
    pub fn identity() -> Self {
        Self::from_components(TransformComponents::default())
    }

    pub const fn from_matrix(matrix: Matrix4) -> Self {
        Self {
            matrix,
            components: OnceLock::new(),
        }
    }

    pub fn from_components(components: TransformComponents) -> Self {
        let TransformComponents {
            translation,
            left_rotation,
            scale,
            right_rotation,
        } = components;
        let mut linear = left_rotation.matrix();
        for row in &mut linear.0 {
            for (value, factor) in row.iter_mut().zip(scale) {
                *value *= factor;
            }
        }
        let linear = linear.post_rotate(right_rotation.matrix());
        let mut matrix = Matrix4::from_linear(linear);
        for (row, value) in matrix.0.iter_mut().zip(translation) {
            row[3] = value;
        }
        Self {
            matrix,
            components: OnceLock::from(components),
        }
    }

    pub const fn matrix(&self) -> Matrix4 {
        self.matrix
    }

    pub fn components(&self) -> &TransformComponents {
        self.components.get_or_init(|| {
            let (translation, left_rotation, scale, right_rotation) =
                MatrixUtil::svd_decompose(self.matrix);
            TransformComponents {
                translation,
                left_rotation,
                scale,
                right_rotation,
            }
        })
    }

    pub fn translation(&self) -> [f32; 3] {
        self.components().translation
    }
    pub fn left_rotation(&self) -> Quaternion {
        self.components().left_rotation
    }
    pub fn scale(&self) -> [f32; 3] {
        self.components().scale
    }
    pub fn right_rotation(&self) -> Quaternion {
        self.components().right_rotation
    }
    pub fn compose(&self, rhs: &Self) -> Self {
        Self::from_matrix(self.matrix * rhs.matrix)
    }
    pub fn compose_optional(parent: Matrix4, transform: Option<&Self>) -> Matrix4 {
        transform.map_or(parent, |child| parent * child.matrix)
    }
    pub fn inverse(&self) -> Option<Self> {
        self.matrix.inverse_affine().map(Self::from_matrix)
    }

    pub fn slerp(&self, rhs: &Self, progress: f32) -> Self {
        let lerp =
            |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| (b[i] - a[i]) * progress + a[i]);
        Self::from_components(TransformComponents {
            translation: lerp(self.translation(), rhs.translation()),
            left_rotation: self.left_rotation().slerp(rhs.left_rotation(), progress),
            scale: lerp(self.scale(), rhs.scale()),
            right_rotation: self.right_rotation().slerp(rhs.right_rotation(), progress),
        })
    }

    pub fn decode_extended(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        if value.is_array() {
            // ExtraCodecs.MATRIX4F lists matrix elements in row order.
            let entries: [f32; 16] = serde_json::from_value(value)?;
            Ok(Self::from_matrix(Matrix(std::array::from_fn(|row| {
                std::array::from_fn(|col| entries[row * 4 + col])
            }))))
        } else {
            serde_json::from_value(value)
        }
    }
}

impl serde::Serialize for Transformation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.components().serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Transformation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        TransformComponents::deserialize(deserializer).map(Self::from_components)
    }
}

pub struct BlockMath;

impl BlockMath {
    pub fn local_to_global(face: Direction) -> Transformation {
        let left_rotation = match face {
            Direction::South => Quaternion::IDENTITY,
            Direction::East => Axis::YP.rotation(PI / 2.),
            Direction::West => Axis::YN.rotation(PI / 2.),
            Direction::North => Axis::YP.rotation(PI),
            Direction::Up => Axis::XN.rotation(PI / 2.),
            Direction::Down => Axis::XP.rotation(PI / 2.),
        };
        Transformation::from_components(TransformComponents {
            left_rotation,
            ..Default::default()
        })
    }

    pub fn global_to_local(face: Direction) -> Transformation {
        Self::local_to_global(face)
            .inverse()
            .expect("face rotation is invertible")
    }

    pub fn block_center_to_corner(transform: &Transformation) -> Transformation {
        Transformation::from_matrix(
            Matrix4::translation([0.5; 3]) * transform.matrix() * Matrix4::translation([-0.5; 3]),
        )
    }

    pub fn block_corner_to_center(transform: &Transformation) -> Transformation {
        Transformation::from_matrix(
            Matrix4::translation([-0.5; 3]) * transform.matrix() * Matrix4::translation([0.5; 3]),
        )
    }

    pub fn get_face_transformation(
        transform: &Transformation,
        original_side: Direction,
    ) -> Transformation {
        if transform.matrix().is_identity() {
            return transform.clone();
        }
        let action = transform.compose(&Self::local_to_global(original_side));
        let [x, y, z] = action
            .matrix()
            .transform_direction([0., 0., 1.])
            .map(f64::from);
        let new_side = Direction::approximate_nearest(Vec3::new(x, y, z));
        Self::global_to_local(new_side).compose(&action)
    }
}
