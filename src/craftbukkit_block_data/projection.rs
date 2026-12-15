//! Shared implementations for the property accessors exposed by Bukkit interfaces.

use super::{
    BlockDataError, BlockFace, CraftBlockData, ProjectionClass, PropertyDescriptor, PropertyKind,
    PropertyValue, TypedBlockData,
};

pub trait Access {
    fn data(&self) -> &CraftBlockData;
    fn data_mut(&mut self) -> &mut CraftBlockData;
}

impl<C: ProjectionClass> Access for TypedBlockData<C> {
    fn data(&self) -> &CraftBlockData {
        &self.data
    }

    fn data_mut(&mut self) -> &mut CraftBlockData {
        &mut self.data
    }
}

pub(super) type Result<T> = std::result::Result<T, BlockDataError>;

pub(super) trait Value: Sized {
    fn decode(value: PropertyValue) -> Option<Self>;
    fn encode(self, property: &PropertyDescriptor) -> Result<PropertyValue>;
}

impl Value for bool {
    fn decode(value: PropertyValue) -> Option<Self> {
        match value {
            PropertyValue::Boolean(value) => Some(value),
            _ => None,
        }
    }

    fn encode(self, _: &PropertyDescriptor) -> Result<PropertyValue> {
        Ok(PropertyValue::Boolean(self))
    }
}

impl Value for i32 {
    fn decode(value: PropertyValue) -> Option<Self> {
        match value {
            PropertyValue::Integer(value) => Some(value),
            _ => None,
        }
    }

    fn encode(self, _: &PropertyDescriptor) -> Result<PropertyValue> {
        Ok(PropertyValue::Integer(self))
    }
}

pub(super) trait Choice: Sized {
    fn from_token(token: &str) -> Option<Self>;
    fn tokens(self) -> &'static [&'static str];
}

impl<T: Choice> Value for T {
    fn decode(value: PropertyValue) -> Option<Self> {
        match value {
            PropertyValue::Enum(token) => Self::from_token(token),
            _ => None,
        }
    }

    fn encode(self, property: &PropertyDescriptor) -> Result<PropertyValue> {
        let tokens = self.tokens();
        tokens
            .iter()
            .copied()
            .map(PropertyValue::Enum)
            .find(|&value| property.kind.accepts(value))
            .ok_or_else(|| BlockDataError::InvalidValue {
                key: property.key,
                value: tokens.join("/"),
            })
    }
}

fn property(data: &CraftBlockData, key: &str) -> Result<&'static PropertyDescriptor> {
    data.class()
        .property(key)
        .ok_or_else(|| BlockDataError::UnknownProperty(key.into()))
}

pub(super) fn get<T: Value>(data: &CraftBlockData, key: &str) -> Result<T> {
    let (index, property) = data.property_index(key)?;
    let value = data.values[index];
    T::decode(value).ok_or_else(|| BlockDataError::InvalidValue {
        key: property.key,
        value: value.to_string(),
    })
}

pub(super) fn set<T: Value>(data: &mut CraftBlockData, key: &str, value: T) -> Result<()> {
    let value = value.encode(property(data, key)?)?;
    data.set(key, value)
}

pub(super) fn set_direction(data: &mut CraftBlockData, key: &str, face: BlockFace) -> Result<()> {
    set(data, key, face).map_err(|_| BlockDataError::InvalidFace(face))
}

pub(super) fn bounds(data: &CraftBlockData, key: &str) -> Result<(i32, i32)> {
    let property = property(data, key)?;
    match property.kind {
        PropertyKind::Integer { min, max } => Ok((min, max)),
        _ => Err(BlockDataError::InvalidValue {
            key: property.key,
            value: "expected integer".into(),
        }),
    }
}

pub(super) fn choices<T: Choice>(data: &CraftBlockData, key: &str) -> Result<Vec<T>> {
    let property = property(data, key)?;
    match property.kind {
        PropertyKind::Enum(values) => values
            .iter()
            .map(|&value| {
                T::from_token(value).ok_or_else(|| BlockDataError::InvalidValue {
                    key: property.key,
                    value: value.into(),
                })
            })
            .collect(),
        _ => Err(BlockDataError::InvalidValue {
            key: property.key,
            value: "expected enum".into(),
        }),
    }
}

const CARTESIAN_FACES: [BlockFace; 6] = [
    BlockFace::North,
    BlockFace::East,
    BlockFace::South,
    BlockFace::West,
    BlockFace::Up,
    BlockFace::Down,
];

pub(super) fn face_key(
    data: &CraftBlockData,
    face: BlockFace,
    boolean: bool,
) -> Result<&'static str> {
    // The generated maps bind only Cartesian faces to like-named properties.
    let [key] = face.tokens() else {
        return Err(BlockDataError::InvalidFace(face));
    };
    data.class()
        .property(key)
        .filter(|property| {
            matches!(
                (boolean, property.kind),
                (true, PropertyKind::Boolean) | (false, PropertyKind::Enum(_))
            )
        })
        .map(|property| property.key)
        .ok_or(BlockDataError::InvalidFace(face))
}

pub(super) fn faces(data: &CraftBlockData, boolean: bool, only_set: bool) -> Vec<BlockFace> {
    CARTESIAN_FACES
        .into_iter()
        .filter(|&face| {
            face_key(data, face, boolean)
                .is_ok_and(|key| !only_set || data.get(key) == Some(PropertyValue::Boolean(true)))
        })
        .collect()
}

pub(super) fn index_key(index: i32, keys: &[&'static str]) -> Result<&'static str> {
    usize::try_from(index)
        .ok()
        .and_then(|index| keys.get(index).copied())
        .ok_or(BlockDataError::InvalidIndex {
            index,
            len: keys.len(),
        })
}

pub(super) fn set_indices(data: &CraftBlockData, keys: &[&str]) -> Vec<i32> {
    keys.iter()
        .enumerate()
        .filter(|&(_, key)| data.get(key) == Some(PropertyValue::Boolean(true)))
        .map(|(index, _)| index as i32)
        .collect()
}

const ROTATION_CYCLE: [BlockFace; 16] = [
    BlockFace::South,
    BlockFace::SouthSouthWest,
    BlockFace::SouthWest,
    BlockFace::WestSouthWest,
    BlockFace::West,
    BlockFace::WestNorthWest,
    BlockFace::NorthWest,
    BlockFace::NorthNorthWest,
    BlockFace::North,
    BlockFace::NorthNorthEast,
    BlockFace::NorthEast,
    BlockFace::EastNorthEast,
    BlockFace::East,
    BlockFace::EastSouthEast,
    BlockFace::SouthEast,
    BlockFace::SouthSouthEast,
];

pub(super) fn get_rotation(data: &CraftBlockData) -> Result<BlockFace> {
    let segment: i32 = get(data, "rotation")?;
    ROTATION_CYCLE
        .get(segment as usize)
        .copied()
        .ok_or_else(|| BlockDataError::InvalidValue {
            key: "rotation",
            value: segment.to_string(),
        })
}

pub(super) fn set_rotation(data: &mut CraftBlockData, face: BlockFace) -> Result<()> {
    let segment = ROTATION_CYCLE
        .iter()
        .position(|&candidate| candidate == face)
        .ok_or(BlockDataError::InvalidFace(face))?;
    set(data, "rotation", segment as i32)
}
