//! Horse coat and marking IDs. Both mappings wrap out-of-range IDs.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Variant {
    #[default]
    White,
    Creamy,
    Chestnut,
    Brown,
    Black,
    Gray,
    DarkBrown,
}

impl Variant {
    pub const ALL: [Self; 7] = [
        Self::White,
        Self::Creamy,
        Self::Chestnut,
        Self::Brown,
        Self::Black,
        Self::Gray,
        Self::DarkBrown,
    ];

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn by_id(id: i32) -> Self {
        Self::ALL[id.rem_euclid(7) as usize]
    }

    pub const fn serialized_name(self) -> &'static str {
        [
            "white",
            "creamy",
            "chestnut",
            "brown",
            "black",
            "gray",
            "dark_brown",
        ][self as usize]
    }

    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|variant| variant.serialized_name() == name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Markings {
    #[default]
    None,
    White,
    WhiteField,
    WhiteDots,
    BlackDots,
}

impl Markings {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::White,
        Self::WhiteField,
        Self::WhiteDots,
        Self::BlackDots,
    ];

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn by_id(id: i32) -> Self {
        Self::ALL[id.rem_euclid(5) as usize]
    }
}
