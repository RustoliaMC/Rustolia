use std::collections::BTreeMap;
use std::f64::consts::TAU;

use super::{
    NamespacedKey,
    util::{NumberConversions, Vector},
};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct WorldHandle {
    pub id: u128,
    pub key: NamespacedKey,
}

#[derive(Clone, Debug, Default)]
pub struct Location {
    pub world: Option<WorldHandle>,
    pub position: Vector,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocationError {
    MissingWorld,
    DifferentWorld,
}

impl Location {
    pub const fn new(world: Option<WorldHandle>, position: Vector, yaw: f32, pitch: f32) -> Self {
        Self {
            world,
            position,
            yaw,
            pitch,
        }
    }

    pub fn direction(&self) -> Vector {
        let (yaw_sin, yaw_cos) = f64::from(self.yaw).to_radians().sin_cos();
        let (pitch_sin, pitch_cos) = f64::from(self.pitch).to_radians().sin_cos();
        Vector::new(-pitch_cos * yaw_sin, -pitch_sin, pitch_cos * yaw_cos)
    }

    pub fn set_direction(&mut self, direction: Vector) -> &mut Self {
        let Vector { x, y, z } = direction;
        if x == 0.0 && z == 0.0 {
            self.pitch = if y > 0.0 { -90.0 } else { 90.0 };
        } else {
            self.yaw = (((-x).atan2(z) + TAU) % TAU).to_degrees() as f32;
            self.pitch = (-y / (x * x + z * z).sqrt()).atan().to_degrees() as f32;
        }
        self
    }

    pub fn distance_squared(&self, other: &Self) -> Result<f64, LocationError> {
        let (Some(first), Some(second)) = (&self.world, &other.world) else {
            return Err(LocationError::MissingWorld);
        };
        if first.id != second.id {
            return Err(LocationError::DifferentWorld);
        }
        Ok(self.position.distance_squared(other.position))
    }

    pub fn distance(&self, other: &Self) -> Result<f64, LocationError> {
        self.distance_squared(other).map(f64::sqrt)
    }

    pub fn block_coordinates(&self) -> [i32; 3] {
        self.position.block_coordinates()
    }
    pub fn chunk_coordinates(&self) -> [i32; 2] {
        let [x, _, z] = self.block_coordinates();
        [x >> 4, z >> 4]
    }
    pub fn chunk(
        &self,
        world: &dyn super::World,
    ) -> Result<Option<std::sync::Arc<dyn super::Chunk>>, LocationError> {
        let handle = self.world.as_ref().ok_or(LocationError::MissingWorld)?;
        if handle.id != world.handle().id {
            return Err(LocationError::DifferentWorld);
        }
        let [x, z] = self.chunk_coordinates();
        Ok(world.chunk_at(x, z))
    }

    pub fn to_block_location(&self) -> Self {
        Self {
            position: self.block_coordinates().map(f64::from).into(),
            ..self.clone()
        }
    }
    pub fn loc_to_block(coordinate: f64) -> i32 {
        NumberConversions::floor(coordinate)
    }

    pub fn normalize_yaw(yaw: f32) -> f32 {
        match yaw % 360.0 {
            angle if angle >= 180.0 => angle - 360.0,
            angle if angle < -180.0 => angle + 360.0,
            angle => angle,
        }
    }

    pub fn normalize_pitch(pitch: f32) -> f32 {
        pitch.clamp(-90.0, 90.0)
    }
    pub fn is_finite(&self) -> bool {
        self.position.is_finite() && self.yaw.is_finite() && self.pitch.is_finite()
    }

    pub fn serialize_coordinates(&self) -> BTreeMap<String, f64> {
        let mut fields = self.position.serialize();
        fields.insert("yaw".to_owned(), f64::from(self.yaw));
        fields.insert("pitch".to_owned(), f64::from(self.pitch));
        fields
    }

    pub fn deserialize_coordinates(
        world: Option<WorldHandle>,
        fields: &BTreeMap<String, f64>,
    ) -> Self {
        let angle = |key| fields.get(key).copied().unwrap_or_default() as f32;
        Self::new(
            world,
            Vector::deserialize(fields),
            angle("yaw"),
            angle("pitch"),
        )
    }
}

impl PartialEq for Location {
    fn eq(&self, other: &Self) -> bool {
        self.world.as_ref().map(|world| world.id) == other.world.as_ref().map(|world| world.id)
            && self.position.components().map(f64::to_bits)
                == other.position.components().map(f64::to_bits)
            && self.yaw.to_bits() == other.yaw.to_bits()
            && self.pitch.to_bits() == other.pitch.to_bits()
    }
}
