use super::*;
use BlockFace::*;

value!(Rails, LEGACY_RAILS);
value!(ExtendedRails);
value!(PoweredRail, LEGACY_POWERED_RAIL);
value!(DetectorRail, LEGACY_DETECTOR_RAIL);

fn direction(data: u8) -> BlockFace {
    match data {
        1 | 2 => East,
        3 => West,
        4 => North,
        6 => NorthWest,
        7 => NorthEast,
        8 => SouthEast,
        9 => SouthWest,
        _ => South,
    }
}

fn encode(face: BlockFace, slope: bool) -> Option<u8> {
    Some(match (face, slope) {
        (East, true) => 2,
        (West, true) => 3,
        (North, true) => 4,
        (South, true) => 5,
        (East | West, false) => 1,
        (North | South, false) => 0,
        (NorthWest, _) => 6,
        (NorthEast, _) => 7,
        (SouthEast, _) => 8,
        (SouthWest, _) => 9,
        _ => return None,
    })
}

impl Rails {
    pub fn is_on_slope(&self) -> bool {
        matches!(self.data(), 2..=5)
    }
    pub fn is_curve(&self) -> bool {
        matches!(self.data(), 6..=9)
    }
    pub fn direction(&self) -> BlockFace {
        direction(self.data())
    }
    pub fn set_direction(&mut self, face: BlockFace, slope: bool) {
        if let Some(data) = encode(face, slope) {
            self.set_data(data);
        }
    }
}

macro_rules! extended_rails {
    ($($name:ident),+ $(,)?) => {$(
        impl $name {
            pub fn is_on_slope(&self) -> bool { matches!(self.data() & 7, 2..=5) }
            pub const fn is_curve(&self) -> bool { false }
            pub fn direction(&self) -> BlockFace { direction(self.data() & 7) }
            pub fn set_direction(&mut self, face: BlockFace, slope: bool) -> Result<(), MaterialError> {
                let data = encode(face, slope)
                    .filter(|&data| data < 6)
                    .ok_or(MaterialError::UnsupportedFace(face))?;
                self.set_data((self.data() & 8) | data);
                Ok(())
            }
        }
    )+};
}
extended_rails!(ExtendedRails, PoweredRail, DetectorRail);

impl PoweredRail {
    flag!(powered, set_powered, 8, !8);
}
power!(PoweredRail, self, self.powered());
impl DetectorRail {
    flag!(pressed, set_pressed, 8, !8);
}
impl PressureSensor for DetectorRail {
    fn is_pressed(&self) -> bool {
        self.pressed()
    }
}
