//! Protocol 777 player waypoint bodies, excluding the packet ID and frame.
//! Connections carry a UUID, a style asset identifier and an optional RGB tint.
use super::{put_string, put_varint};
mod icon;
pub(crate) use icon::Icon;

pub const WAYPOINT: u32 = 141;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Location {
    Block([i32; 3]),
    Chunk([i32; 2]),
    Azimuth(f32),
}

impl Location {
    /// Compare with the last position actually sent. The azimuth connection
    /// uses an absolute delta in radians, even across the ±PI boundary.
    pub fn should_update(self, next: Self) -> bool {
        match (self, next) {
            (Self::Azimuth(a), Self::Azimuth(b)) => (b - a).abs() > 0.008726646,
            _ => self != next,
        }
    }
}

/// Receiver minus source, before Vec3.rotateClockwise90 maps (x,z) to (-z,x).
pub fn angle(dx: f64, dz: f64) -> f32 {
    crate::mobs::aim_radians(dx, -dz) as f32
}

pub fn track(id: [u8; 16], color: Option<i32>, location: Location) -> Vec<u8> {
    styled(true, id, Icon::DEFAULT, color, location)
}

pub fn update(id: [u8; 16], color: Option<i32>, location: Location) -> Vec<u8> {
    styled(false, id, Icon::DEFAULT, color, location)
}

pub(crate) fn styled(
    track: bool,
    id: [u8; 16],
    style: &str,
    color: Option<i32>,
    location: Location,
) -> Vec<u8> {
    body(if track { 0 } else { 2 }, id, style, color, Some(location))
}

pub fn remove(id: [u8; 16]) -> Vec<u8> {
    // UNTRACK still writes Waypoint.Icon.NULL followed by the EMPTY type.
    body(1, id, Icon::DEFAULT, None, None)
}

fn body(
    operation: u8,
    id: [u8; 16],
    style: &str,
    color: Option<i32>,
    location: Option<Location>,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(56);
    data.extend([operation, 1]); // Either.left(UUID)
    data.extend(id);
    put_string(&mut data, style);
    data.push(color.is_some().into());
    if let Some(rgb) = color {
        data.extend_from_slice(&rgb.to_be_bytes()[1..]);
    }
    match location {
        None => data.push(0),
        Some(Location::Block([x, y, z])) => {
            data.push(1);
            for value in [x, y, z] {
                put_varint(&mut data, value as u32 as usize);
            }
        }
        Some(Location::Chunk([x, z])) => {
            data.push(2);
            for value in [x, z] {
                put_varint(&mut data, value as u32 as usize);
            }
        }
        Some(Location::Azimuth(angle)) => {
            data.push(3);
            data.extend(angle.to_be_bytes());
        }
    }
    data
}

#[cfg(test)]
mod comparison;
