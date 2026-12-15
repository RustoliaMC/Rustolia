/// A truth table indexed by (first << 1) | second.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BooleanOp(u8);

impl BooleanOp {
    pub const FALSE: Self = Self(0b0000);
    pub const NOT_OR: Self = Self(0b0001);
    pub const ONLY_SECOND: Self = Self(0b0010);
    pub const NOT_FIRST: Self = Self(0b0011);
    pub const ONLY_FIRST: Self = Self(0b0100);
    pub const NOT_SECOND: Self = Self(0b0101);
    pub const NOT_SAME: Self = Self(0b0110);
    pub const NOT_AND: Self = Self(0b0111);
    pub const AND: Self = Self(0b1000);
    pub const SAME: Self = Self(0b1001);
    pub const SECOND: Self = Self(0b1010);
    pub const CAUSES: Self = Self(0b1011);
    pub const FIRST: Self = Self(0b1100);
    pub const CAUSED_BY: Self = Self(0b1101);
    pub const OR: Self = Self(0b1110);
    pub const TRUE: Self = Self(0b1111);

    pub const fn from_table([ff, ft, tf, tt]: [bool; 4]) -> Self {
        Self((ff as u8) | ((ft as u8) << 1) | ((tf as u8) << 2) | ((tt as u8) << 3))
    }

    pub const fn apply(self, first: bool, second: bool) -> bool {
        self.0 & (1 << (((first as u8) << 1) | second as u8)) != 0
    }
}
