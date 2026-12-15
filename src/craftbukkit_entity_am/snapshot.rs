use std::collections::BTreeMap;

use super::{
    CraftEntity, EntityError, EntityHandle, EntityHost, EntityResult, EntityType, Location,
    Operation, Value, ViewKind, WorldId, protocol::with_view,
};

pub type Compound = BTreeMap<String, Value>;

/// Detached copy of serialized entity data. A snapshot never tracks changes to
/// the captured entity and does not retain a live handle.
#[derive(Debug, Clone, PartialEq)]
pub struct CraftEntitySnapshot {
    entity_type: EntityType,
    data: Compound,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SnapshotDestination {
    /// Instantiate a detached entity in this world using its stored position.
    World(WorldId),
    /// Set the entity's coordinates and add it to the world. Preserve stored rotation.
    Location {
        world: WorldId,
        position: super::Vec3,
    },
}

/// The codec uses the host's Minecraft tag format and type registry.
pub trait SnapshotCodec {
    fn parse_compound(&mut self, snbt: &str) -> EntityResult<Compound>;
    fn format_compound(&mut self, tag: &Compound) -> String;

    fn entity_type_of(&mut self, tag: &Compound) -> Option<EntityType> {
        match tag.get("id") {
            Some(Value::Text(key)) => EntityType::from_key(key),
            _ => None,
        }
    }
}

pub trait SnapshotHost: EntityHost {
    /// Load recursively with the LOAD reason. If decoding the entity fails, try
    /// constructing by the stored type before applying the snapshot's data.
    fn restore_snapshot(
        &mut self,
        snapshot: &CraftEntitySnapshot,
        destination: SnapshotDestination,
    ) -> EntityResult<Option<EntityHandle>>;
}

impl CraftEntitySnapshot {
    /// The host serializes as a passenger without UUIDs or positions, preserving serializable passengers.
    pub fn capture(host: &mut impl EntityHost, handle: EntityHandle) -> EntityResult<Option<Self>> {
        let operation = Operation::new(ViewKind::CraftEntitySnapshot, "save_as_passenger");
        with_view(host, handle, ViewKind::CraftEntity, |entity| {
            let entity_type = entity.identity().entity_type;
            match entity.invoke(operation, &[])? {
                Value::Record(data) => Ok(Some(Self { entity_type, data })),
                Value::Null => Ok(None),
                _ => Err(EntityError::InvalidResponse(operation)),
            }
        })
    }

    pub fn from_data(data: Compound, entity_type: EntityType) -> Option<Self> {
        (!data.is_empty()).then_some(Self { entity_type, data })
    }

    pub fn from_compound(codec: &mut impl SnapshotCodec, data: Compound) -> Option<Self> {
        let entity_type = codec.entity_type_of(&data)?;
        Self::from_data(data, entity_type)
    }

    pub const fn entity_type(&self) -> EntityType {
        self.entity_type
    }

    pub fn data(&self) -> &Compound {
        &self.data
    }

    pub fn as_snbt(&self, codec: &mut impl SnapshotCodec) -> String {
        codec.format_compound(&self.data)
    }

    pub fn create_in_world(
        &self,
        host: &mut impl SnapshotHost,
        world: WorldId,
    ) -> EntityResult<CraftEntity> {
        self.restore(host, SnapshotDestination::World(world))
    }

    pub fn create_at(
        &self,
        host: &mut impl SnapshotHost,
        location: Location,
    ) -> EntityResult<CraftEntity> {
        let world = location
            .world
            .ok_or(EntityError::IllegalArgument("Location has no world"))?;
        self.restore(
            host,
            SnapshotDestination::Location {
                world,
                position: location.position,
            },
        )
    }

    fn restore(
        &self,
        host: &mut impl SnapshotHost,
        destination: SnapshotDestination,
    ) -> EntityResult<CraftEntity> {
        let handle = host
            .restore_snapshot(self, destination)?
            .ok_or(EntityError::IllegalArgument("Error creating new entity"))?;
        CraftEntity::attach(host, handle)
    }
}

pub struct CraftEntityFactory;

impl CraftEntityFactory {
    pub fn create_entity_snapshot(
        codec: &mut impl SnapshotCodec,
        input: &str,
    ) -> EntityResult<CraftEntitySnapshot> {
        let malformed = || EntityError::InvalidSnapshot(format!("Could not parse Entity: {input}"));
        let data = codec.parse_compound(input).map_err(|_| malformed())?;
        CraftEntitySnapshot::from_compound(codec, data).ok_or_else(malformed)
    }
}
