//! Position sources and section-local game-event listener delivery.

use super::invalid_data;
use crate::{
    core_math::core::{normalize_identifier, read_bytes, read_var, write_var},
    nbt::{Compound, Tag},
    phys::{BlockPos, Vec3},
    registry::RegistrySnapshot,
};
use std::io;

pub mod vibrations {
    //! Vibration types use the game-event position source interface.
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PositionSourceType {
    Block,
    Entity,
}

impl PositionSourceType {
    const REGISTRY: &str = "minecraft:position_source_type";

    pub fn name(self) -> &'static str {
        match self {
            Self::Block => "minecraft:block",
            Self::Entity => "minecraft:entity",
        }
    }

    fn from_name(name: &str) -> io::Result<Self> {
        match normalize_identifier(name).as_deref() {
            Some("minecraft:block") => Ok(Self::Block),
            Some("minecraft:entity") => Ok(Self::Entity),
            _ => Err(invalid_data("unknown position source type")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockPositionSource(pub BlockPos);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntityReference {
    Uuid([i32; 4]),
    Id(i32),
    Resolved { uuid: [i32; 4], id: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityPositionSource {
    pub entity: EntityReference,
    pub y_offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedEntity {
    pub uuid: [i32; 4],
    pub id: i32,
    pub position: Vec3,
}

pub trait EntityPositions {
    fn resolve(&self, entity: EntityReference) -> Option<ResolvedEntity>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionSource {
    Block(BlockPositionSource),
    Entity(EntityPositionSource),
}

impl PositionSource {
    pub fn kind(self) -> PositionSourceType {
        match self {
            Self::Block(_) => PositionSourceType::Block,
            Self::Entity(_) => PositionSourceType::Entity,
        }
    }

    pub fn position(&mut self, world: &(impl EntityPositions + ?Sized)) -> Option<Vec3> {
        match self {
            Self::Block(BlockPositionSource(pos)) => Some(Vec3::at_center_of(*pos)),
            Self::Entity(source) => {
                let entity = world.resolve(source.entity)?;
                source.entity = EntityReference::Resolved {
                    uuid: entity.uuid,
                    id: entity.id,
                };
                Some(entity.position + Vec3::new(0.0, f64::from(source.y_offset), 0.0))
            }
        }
    }

    pub fn encode(self) -> io::Result<Compound> {
        let mut nbt = Compound::new();
        nbt.insert("type", Tag::String(self.kind().name().into()));
        match self {
            Self::Block(BlockPositionSource(pos)) => {
                nbt.insert("pos", Tag::IntArray(pos.into()));
            }
            Self::Entity(source) => {
                let uuid = match source.entity {
                    EntityReference::Uuid(uuid) | EntityReference::Resolved { uuid, .. } => uuid,
                    EntityReference::Id(_) => {
                        return Err(invalid_data("entity source has no UUID"));
                    }
                };
                nbt.insert("source_entity", Tag::IntArray(uuid.into()));
                if source.y_offset != 0.0 {
                    nbt.insert("y_offset", Tag::Float(source.y_offset.to_bits()));
                }
            }
        }
        Ok(nbt)
    }

    pub fn decode(nbt: &Compound) -> io::Result<Self> {
        let Some(Tag::String(kind)) = nbt.get("type") else {
            return Err(invalid_data("missing position source type"));
        };
        match PositionSourceType::from_name(&kind.to_string_lossy())? {
            PositionSourceType::Block => {
                let Some(Tag::IntArray(pos)) = nbt.get("pos") else {
                    return Err(invalid_data("missing source block position"));
                };
                Ok(Self::Block(BlockPositionSource(
                    pos.as_slice()
                        .try_into()
                        .map_err(|_| invalid_data("invalid source block position"))?,
                )))
            }
            PositionSourceType::Entity => {
                let Some(Tag::IntArray(uuid)) = nbt.get("source_entity") else {
                    return Err(invalid_data("missing source entity UUID"));
                };
                let uuid = uuid
                    .as_slice()
                    .try_into()
                    .map_err(|_| invalid_data("invalid source entity UUID"))?;
                let y_offset = match nbt.get("y_offset") {
                    Some(Tag::Float(bits)) => f32::from_bits(*bits),
                    Some(Tag::Double(bits)) => f64::from_bits(*bits) as f32,
                    Some(Tag::Int(value)) => *value as f32,
                    Some(Tag::Long(value)) => *value as f32,
                    Some(Tag::Short(value)) => f32::from(*value),
                    Some(Tag::Byte(value)) => f32::from(*value),
                    _ => 0.0,
                };
                Ok(Self::Entity(EntityPositionSource {
                    entity: EntityReference::Uuid(uuid),
                    y_offset,
                }))
            }
        }
    }

    pub fn write(self, registry: &RegistrySnapshot, output: &mut Vec<u8>) -> io::Result<()> {
        let kind = registry
            .id(PositionSourceType::REGISTRY, self.kind().name())
            .ok_or_else(|| invalid_data("unregistered position source type"))?;
        let mut payload = Vec::new();
        match self {
            Self::Block(BlockPositionSource(pos)) => {
                payload.extend(super::pack_block_pos(pos).to_be_bytes());
            }
            Self::Entity(source) => {
                let id = match source.entity {
                    EntityReference::Id(id) | EntityReference::Resolved { id, .. } => id,
                    EntityReference::Uuid(_) => {
                        return Err(invalid_data("entity source has no network ID"));
                    }
                };
                write_var(u64::from(id as u32), &mut payload);
                payload.extend(source.y_offset.to_be_bytes());
            }
        }
        write_var(u64::from(kind), output);
        output.extend(payload);
        Ok(())
    }

    pub fn read(input: &mut impl io::Read, registry: &RegistrySnapshot) -> io::Result<Self> {
        let id = read_var(input, 5)?;
        let kind = u32::try_from(id)
            .ok()
            .and_then(|id| registry.name(PositionSourceType::REGISTRY, id))
            .ok_or_else(|| invalid_data("unknown position source registry ID"))?;
        match PositionSourceType::from_name(kind)? {
            PositionSourceType::Block => {
                let packed = i64::from_be_bytes(read_bytes(input)?);
                Ok(Self::Block(BlockPositionSource(super::unpack_block_pos(
                    packed,
                ))))
            }
            PositionSourceType::Entity => {
                let id = read_var(input, 5)? as i32;
                let y_offset = f32::from_be_bytes(read_bytes(input)?);
                Ok(Self::Entity(EntityPositionSource {
                    entity: EntityReference::Id(id),
                    y_offset,
                }))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryMode {
    Immediate,
    ByDistance,
}

#[derive(Clone, Debug)]
pub struct Listener {
    pub id: u64,
    pub source: PositionSource,
    pub radius: i32,
    pub delivery: DeliveryMode,
}

pub type ListenerVisitor<'a> = dyn FnMut(&mut dyn GameEventListenerRegistry, &Listener, Vec3) + 'a;

pub trait GameEventListenerRegistry {
    fn is_empty(&self) -> bool;
    fn register(&mut self, listener: Listener);
    fn unregister(&mut self, id: u64);
    fn visit_in_range_listeners(
        &mut self,
        world: &dyn EntityPositions,
        origin: Vec3,
        visit: &mut ListenerVisitor<'_>,
    ) -> bool;
}

pub struct NoopRegistry;

impl GameEventListenerRegistry for NoopRegistry {
    fn is_empty(&self) -> bool {
        true
    }
    fn register(&mut self, _: Listener) {}
    fn unregister(&mut self, _: u64) {}
    fn visit_in_range_listeners(
        &mut self,
        _: &dyn EntityPositions,
        _: Vec3,
        _: &mut ListenerVisitor<'_>,
    ) -> bool {
        false
    }
}

pub struct EuclideanGameEventListenerRegistry {
    listeners: Vec<Listener>,
    additions: Vec<Listener>,
    removals: std::collections::HashSet<u64>,
    depth: usize,
    section_y: i32,
    on_empty: Box<dyn FnMut(i32) + Send>,
}

impl EuclideanGameEventListenerRegistry {
    pub fn new(section_y: i32, on_empty: impl FnMut(i32) + Send + 'static) -> Self {
        Self {
            listeners: Vec::new(),
            additions: Vec::new(),
            removals: Default::default(),
            depth: 0,
            section_y,
            on_empty: Box::new(on_empty),
        }
    }

    /// Visits listeners in registration order. Nested visits share deferred changes.
    pub fn visit_in_range(
        &mut self,
        world: &(impl EntityPositions + ?Sized),
        origin: Vec3,
        mut visit: impl FnMut(&mut Self, &Listener, Vec3),
    ) -> bool {
        self.depth += 1;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut applicable = false;
            let block_origin = origin.to_array().map(f64::floor);
            for index in 0..self.listeners.len() {
                let listener = &mut self.listeners[index];
                if self.removals.contains(&listener.id) {
                    continue;
                }
                let Some(position) = listener.source.position(world) else {
                    continue;
                };
                let block = position.to_array().map(f64::floor);
                let distance: f64 = (0..3)
                    .map(|axis| (block[axis] - block_origin[axis]).powi(2))
                    .sum();
                if distance <= f64::from(listener.radius.wrapping_mul(listener.radius)) {
                    let listener = listener.clone();
                    visit(self, &listener, position);
                    applicable = true;
                }
            }
            applicable
        }));
        self.depth -= 1;
        if self.depth == 0 {
            let had_listeners = !self.listeners.is_empty();
            self.listeners.append(&mut self.additions);
            self.listeners
                .retain(|listener| !self.removals.contains(&listener.id));
            self.removals.clear();
            if had_listeners && self.listeners.is_empty() {
                (self.on_empty)(self.section_y);
            }
        }
        match result {
            Ok(applicable) => applicable,
            Err(error) => std::panic::resume_unwind(error),
        }
    }

    /// Delivers immediate listeners inline, then dispatches distance listeners with stable ties.
    pub fn dispatch(
        &mut self,
        world: &(impl EntityPositions + ?Sized),
        origin: Vec3,
        mut deliver: impl FnMut(&mut Self, &Listener, Vec3),
    ) -> bool {
        let mut deferred = Vec::new();
        let applicable =
            self.visit_in_range(world, origin, |registry, listener, pos| {
                match listener.delivery {
                    DeliveryMode::Immediate => deliver(registry, listener, pos),
                    DeliveryMode::ByDistance => deferred.push((listener.clone(), pos)),
                }
            });
        deferred.sort_by(|a, b| {
            a.1.distance_squared(origin)
                .total_cmp(&b.1.distance_squared(origin))
        });
        for (listener, position) in deferred {
            deliver(self, &listener, position);
        }
        applicable
    }
}

impl GameEventListenerRegistry for EuclideanGameEventListenerRegistry {
    fn visit_in_range_listeners(
        &mut self,
        world: &dyn EntityPositions,
        origin: Vec3,
        visit: &mut ListenerVisitor<'_>,
    ) -> bool {
        self.visit_in_range(world, origin, |registry, listener, pos| {
            visit(registry, listener, pos)
        })
    }

    fn is_empty(&self) -> bool {
        self.listeners.is_empty()
    }

    fn register(&mut self, listener: Listener) {
        if self.depth > 0 {
            self.additions.push(listener);
        } else {
            self.listeners.push(listener);
        }
    }

    fn unregister(&mut self, id: u64) {
        if self.depth > 0 {
            self.removals.insert(id);
        } else if let Some(index) = self.listeners.iter().position(|listener| listener.id == id) {
            self.listeners.remove(index);
        }
        if self.listeners.is_empty() {
            (self.on_empty)(self.section_y);
        }
    }
}

pub struct DynamicGameEventListener {
    pub listener: Listener,
    pub last_section: Option<BlockPos>,
}

pub trait ListenerSections: EntityPositions {
    fn loaded_registry(&mut self, section: BlockPos) -> Option<&mut dyn GameEventListenerRegistry>;
}

impl DynamicGameEventListener {
    pub fn new(listener: Listener) -> Self {
        Self {
            listener,
            last_section: None,
        }
    }
    pub fn add(&mut self, world: &mut impl ListenerSections) {
        self.move_listener(world);
    }

    pub fn remove(&mut self, world: &mut impl ListenerSections) {
        if let Some(registry) = self
            .last_section
            .take()
            .and_then(|section| world.loaded_registry(section))
        {
            registry.unregister(self.listener.id);
        }
    }

    pub fn move_listener(&mut self, world: &mut impl ListenerSections) {
        let Some(position) = self.listener.source.position(world) else {
            return;
        };
        let section = position
            .to_array()
            .map(|value| (value.floor() as i32).div_euclid(16));
        if self.last_section == Some(section) {
            return;
        }
        self.remove(world);
        self.last_section = Some(section);
        if let Some(registry) = world.loaded_registry(section) {
            registry.register(self.listener.clone());
        }
    }
}
