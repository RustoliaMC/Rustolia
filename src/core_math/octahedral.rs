//! Signed permutations of the three coordinate axes.
use crate::phys::{Axis, BlockPos, Direction};

use super::core::FrontAndTop;
use super::math::{Matrix, Matrix3};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SymmetricGroup3 {
    P123,
    P213,
    P132,
    P312,
    P231,
    P321,
}

impl SymmetricGroup3 {
    pub const ALL: [Self; 6] = [
        Self::P123,
        Self::P213,
        Self::P132,
        Self::P312,
        Self::P231,
        Self::P321,
    ];

    pub const fn permute(self, axis: usize) -> usize {
        [
            [0, 1, 2],
            [1, 0, 2],
            [0, 2, 1],
            [2, 0, 1],
            [1, 2, 0],
            [2, 1, 0],
        ][self as usize][axis]
    }

    pub const fn permute_axis(self, axis: Axis) -> Axis {
        Axis::ALL[self.permute(axis.index())]
    }

    pub fn permute_vector<T: Copy>(self, vector: [T; 3]) -> [T; 3] {
        std::array::from_fn(|i| vector[self.permute(i)])
    }

    pub const fn compose(self, rhs: Self) -> Self {
        let a = self.permute(rhs.permute(0));
        let b = self.permute(rhs.permute(1));
        match (a, b) {
            (0, 1) => Self::P123,
            (1, 0) => Self::P213,
            (0, 2) => Self::P132,
            (2, 0) => Self::P312,
            (1, 2) => Self::P231,
            (2, 1) => Self::P321,
            _ => panic!("invalid permutation"),
        }
    }

    pub const fn inverse(self) -> Self {
        match self {
            Self::P231 => Self::P312,
            Self::P312 => Self::P231,
            _ => self,
        }
    }

    pub fn transformation(self) -> Matrix3 {
        let mut matrix = Matrix([[0.; 3]; 3]);
        for i in 0..3 {
            matrix.0[i][self.permute(i)] = 1.;
        }
        matrix
    }
}

macro_rules! octahedral_group {
    ($($variant:ident => ($name:literal, $permutation:ident, $signs:literal)),+ $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
        pub enum OctahedralGroup { $(#[serde(rename = $name)] $variant),+ }

        impl OctahedralGroup {
            pub const ALL: [Self; 48] = [$(Self::$variant),+];
            pub const fn serialized_name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
            const fn parts(self) -> (SymmetricGroup3, u8) {
                match self { $(Self::$variant => (SymmetricGroup3::$permutation, $signs)),+ }
            }
        }
    };
}

octahedral_group! {
    IDENTITY => ("identity", P123, 0b000),
    ROT_180_FACE_XY => ("rot_180_face_xy", P123, 0b011),
    ROT_180_FACE_XZ => ("rot_180_face_xz", P123, 0b101),
    ROT_180_FACE_YZ => ("rot_180_face_yz", P123, 0b110),
    ROT_120_NNN => ("rot_120_nnn", P231, 0b000),
    ROT_120_NNP => ("rot_120_nnp", P312, 0b101),
    ROT_120_NPN => ("rot_120_npn", P312, 0b110),
    ROT_120_NPP => ("rot_120_npp", P231, 0b101),
    ROT_120_PNN => ("rot_120_pnn", P312, 0b011),
    ROT_120_PNP => ("rot_120_pnp", P231, 0b011),
    ROT_120_PPN => ("rot_120_ppn", P231, 0b110),
    ROT_120_PPP => ("rot_120_ppp", P312, 0b000),
    ROT_180_EDGE_XY_NEG => ("rot_180_edge_xy_neg", P213, 0b111),
    ROT_180_EDGE_XY_POS => ("rot_180_edge_xy_pos", P213, 0b100),
    ROT_180_EDGE_XZ_NEG => ("rot_180_edge_xz_neg", P321, 0b111),
    ROT_180_EDGE_XZ_POS => ("rot_180_edge_xz_pos", P321, 0b010),
    ROT_180_EDGE_YZ_NEG => ("rot_180_edge_yz_neg", P132, 0b111),
    ROT_180_EDGE_YZ_POS => ("rot_180_edge_yz_pos", P132, 0b001),
    ROT_90_X_NEG => ("rot_90_x_neg", P132, 0b100),
    ROT_90_X_POS => ("rot_90_x_pos", P132, 0b010),
    ROT_90_Y_NEG => ("rot_90_y_neg", P321, 0b001),
    ROT_90_Y_POS => ("rot_90_y_pos", P321, 0b100),
    ROT_90_Z_NEG => ("rot_90_z_neg", P213, 0b010),
    ROT_90_Z_POS => ("rot_90_z_pos", P213, 0b001),
    INVERSION => ("inversion", P123, 0b111),
    INVERT_X => ("invert_x", P123, 0b001),
    INVERT_Y => ("invert_y", P123, 0b010),
    INVERT_Z => ("invert_z", P123, 0b100),
    ROT_60_REF_NNN => ("rot_60_ref_nnn", P312, 0b111),
    ROT_60_REF_NNP => ("rot_60_ref_nnp", P231, 0b001),
    ROT_60_REF_NPN => ("rot_60_ref_npn", P231, 0b100),
    ROT_60_REF_NPP => ("rot_60_ref_npp", P312, 0b100),
    ROT_60_REF_PNN => ("rot_60_ref_pnn", P231, 0b010),
    ROT_60_REF_PNP => ("rot_60_ref_pnp", P312, 0b001),
    ROT_60_REF_PPN => ("rot_60_ref_ppn", P312, 0b010),
    ROT_60_REF_PPP => ("rot_60_ref_ppp", P231, 0b111),
    SWAP_XY => ("swap_xy", P213, 0b000),
    SWAP_YZ => ("swap_yz", P132, 0b000),
    SWAP_XZ => ("swap_xz", P321, 0b000),
    SWAP_NEG_XY => ("swap_neg_xy", P213, 0b011),
    SWAP_NEG_YZ => ("swap_neg_yz", P132, 0b110),
    SWAP_NEG_XZ => ("swap_neg_xz", P321, 0b101),
    ROT_90_REF_X_NEG => ("rot_90_ref_x_neg", P132, 0b101),
    ROT_90_REF_X_POS => ("rot_90_ref_x_pos", P132, 0b011),
    ROT_90_REF_Y_NEG => ("rot_90_ref_y_neg", P321, 0b011),
    ROT_90_REF_Y_POS => ("rot_90_ref_y_pos", P321, 0b110),
    ROT_90_REF_Z_NEG => ("rot_90_ref_z_neg", P213, 0b110),
    ROT_90_REF_Z_POS => ("rot_90_ref_z_pos", P213, 0b101),
}

impl OctahedralGroup {
    pub const BLOCK_ROT_X_270: Self = Self::ROT_90_X_POS;
    pub const BLOCK_ROT_X_180: Self = Self::ROT_180_FACE_YZ;
    pub const BLOCK_ROT_X_90: Self = Self::ROT_90_X_NEG;
    pub const BLOCK_ROT_Y_270: Self = Self::ROT_90_Y_POS;
    pub const BLOCK_ROT_Y_180: Self = Self::ROT_180_FACE_XZ;
    pub const BLOCK_ROT_Y_90: Self = Self::ROT_90_Y_NEG;
    pub const BLOCK_ROT_Z_270: Self = Self::ROT_90_Z_POS;
    pub const BLOCK_ROT_Z_180: Self = Self::ROT_180_FACE_XY;
    pub const BLOCK_ROT_Z_90: Self = Self::ROT_90_Z_NEG;

    const CAYLEY_TABLE: [[Self; 48]; 48] = {
        let mut fingerprints = [Self::IDENTITY; 48];
        let mut i = 0;
        while i < 48 {
            let (perm, sign) = Self::ALL[i].parts();
            fingerprints[(perm as usize) * 8 + sign as usize] = Self::ALL[i];
            i += 1;
        }

        let mut table = [[Self::IDENTITY; 48]; 48];
        i = 0;
        while i < 48 {
            let (first, first_sign) = Self::ALL[i].parts();
            let mut j = 0;
            while j < 48 {
                let (second, second_sign) = Self::ALL[j].parts();
                let mut sign = first_sign;
                let mut axis = 0;
                while axis < 3 {
                    sign ^= ((second_sign >> first.permute(axis)) & 1) << axis;
                    axis += 1;
                }
                let permutation = second.compose(first);
                table[i][j] = fingerprints[(permutation as usize) * 8 + sign as usize];
                j += 1;
            }
            i += 1;
        }
        table
    };

    const INVERSE_TABLE: [Self; 48] = {
        let mut result = [Self::IDENTITY; 48];
        let mut i = 0;
        while i < 48 {
            let mut j = 0;
            while j < 48 {
                if matches!(Self::CAYLEY_TABLE[i][j], Self::IDENTITY) {
                    result[i] = Self::ALL[j];
                    break;
                }
                j += 1;
            }
            i += 1;
        }
        result
    };

    /// Applies `rhs` first and then `self`, as in matrix multiplication.
    pub const fn compose(self, rhs: Self) -> Self {
        Self::CAYLEY_TABLE[self as usize][rhs as usize]
    }
    pub const fn inverse(self) -> Self {
        Self::INVERSE_TABLE[self as usize]
    }
    pub const fn permutation(self) -> SymmetricGroup3 {
        self.parts().0
    }
    pub const fn inverts(self, axis: Axis) -> bool {
        self.parts().1 & (1 << axis.index()) != 0
    }

    pub fn rotate(self, direction: Direction) -> Direction {
        let axis = self.permutation().inverse().permute_axis(direction.axis());
        Direction::from_axis(axis, direction.is_positive() ^ self.inverts(axis))
    }

    pub fn rotate_vector(self, vector: BlockPos) -> BlockPos {
        let permuted = self.permutation().permute_vector(vector);
        std::array::from_fn(|i| {
            if self.inverts(Axis::ALL[i]) {
                permuted[i].wrapping_neg()
            } else {
                permuted[i]
            }
        })
    }

    pub fn rotate_front_and_top(self, input: FrontAndTop) -> Option<FrontAndTop> {
        FrontAndTop::from_front_and_top(self.rotate(input.front()), self.rotate(input.top()))
    }

    pub fn transformation(self) -> Matrix3 {
        let mut matrix = self.permutation().transformation();
        for axis in Axis::ALL {
            if self.inverts(axis) {
                matrix.0[axis.index()][self.permutation().permute(axis.index())] = -1.0;
            }
        }
        matrix
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|element| element.serialized_name() == name)
    }
}

impl std::fmt::Display for OctahedralGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.serialized_name())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Quadrant {
    R0,
    R90,
    R180,
    R270,
}

impl Quadrant {
    pub const ALL: [Self; 4] = [Self::R0, Self::R90, Self::R180, Self::R270];

    pub fn from_degrees(degrees: i32) -> Result<Self, i32> {
        match degrees.rem_euclid(360) {
            0 => Ok(Self::R0),
            90 => Ok(Self::R90),
            180 => Ok(Self::R180),
            270 => Ok(Self::R270),
            _ => Err(degrees),
        }
    }
    pub fn degrees(self) -> i32 {
        self as i32 * 90
    }
    pub fn shift(self) -> i32 {
        self as i32
    }
    pub fn rotate_vertex_index(self, index: i32) -> i32 {
        index.wrapping_add(self.shift()) % 4
    }

    pub fn rotation(self, axis: Axis) -> OctahedralGroup {
        use OctahedralGroup as G;
        [
            [G::IDENTITY; 3],
            [G::BLOCK_ROT_X_90, G::BLOCK_ROT_Y_90, G::BLOCK_ROT_Z_90],
            [G::BLOCK_ROT_X_180, G::BLOCK_ROT_Y_180, G::BLOCK_ROT_Z_180],
            [G::BLOCK_ROT_X_270, G::BLOCK_ROT_Y_270, G::BLOCK_ROT_Z_270],
        ][self as usize][axis.index()]
    }
    pub fn from_xy_angles(x: Self, y: Self) -> OctahedralGroup {
        y.rotation(Axis::Y).compose(x.rotation(Axis::X))
    }
    pub fn from_xyz_angles(x: Self, y: Self, z: Self) -> OctahedralGroup {
        z.rotation(Axis::Z).compose(Self::from_xy_angles(x, y))
    }
}

impl serde::Serialize for Quadrant {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i32(self.degrees())
    }
}

impl<'de> serde::Deserialize<'de> for Quadrant {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let degrees = <i32 as serde::Deserialize>::deserialize(deserializer)?;
        Self::from_degrees(degrees).map_err(|value| {
            serde::de::Error::custom(format!(
                "invalid rotation {value}, expected a multiple of 90"
            ))
        })
    }
}
