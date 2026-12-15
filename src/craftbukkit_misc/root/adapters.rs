use super::super::{Holder, Key, Location, Uuid, tag::TaggedRegistry};
use super::{BiomeSection, ChunkSection, CraftChunkSnapshot, OfflinePlayerLists, SnapshotWorld};
use std::{collections::BTreeMap, sync::Arc};

/// Keyed and direct holder conversion. A projection supplies the rules for inline values.
pub enum RegistryHolder<T> {
    Reference(Key),
    Direct(Arc<T>),
}

pub struct CraftRegistry<T, B, F> {
    native: TaggedRegistry<T>,
    project: F,
    direct: bool,
    projected: std::collections::BTreeMap<Key, Arc<B>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    Missing(Key),
    UnsupportedDirect,
}

impl<T, B, F> CraftRegistry<T, B, F>
where
    F: Fn(Option<&Key>, &Arc<T>) -> B,
{
    pub fn new(native: TaggedRegistry<T>, project: F, direct: bool) -> Self {
        Self {
            native,
            project,
            direct,
            projected: std::collections::BTreeMap::new(),
        }
    }
    pub fn native(&self) -> &TaggedRegistry<T> {
        &self.native
    }
    pub fn get(&mut self, key: &Key) -> Option<Arc<B>> {
        let native = self.native.get(key)?;
        Some(
            self.projected
                .entry(key.clone())
                .or_insert_with(|| Arc::new((self.project)(Some(key), &native.value)))
                .clone(),
        )
    }
    pub fn from_wire_holder(&mut self, holder: RegistryHolder<T>) -> Result<Arc<B>, RegistryError> {
        match holder {
            RegistryHolder::Reference(key) => self.get(&key).ok_or(RegistryError::Missing(key)),
            RegistryHolder::Direct(value) if self.direct => {
                Ok(Arc::new((self.project)(None, &value)))
            }
            RegistryHolder::Direct(_) => Err(RegistryError::UnsupportedDirect),
        }
    }
    pub fn from_serialized_key<V>(
        &mut self,
        key: Key,
        version: V,
        update: impl FnOnce(Key, V) -> Key,
    ) -> Option<Arc<B>> {
        self.get(&update(key, version))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub registry_id: u32,
    pub fixed_range: Option<f32>,
}

pub type CraftSound = Holder<Sound>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldBorderError {
    Size,
    Center,
    Duration,
    WarningTime,
}

#[derive(Clone, Copy, Debug)]
struct BorderLerp {
    from: f64,
    to: f64,
    start: i64,
    ticks: u32,
}

#[derive(Clone, Debug)]
pub struct CraftWorldBorder {
    pub world: Option<Uuid>,
    pub damage_amount: f64,
    pub damage_buffer: f64,
    pub warning_distance: i32,
    center: [f64; 2],
    warning_ticks: i32,
    size: f64,
    movement: Option<BorderLerp>,
}

impl CraftWorldBorder {
    pub const MAX_SIZE: f64 = 59_999_968.0;
    pub const MAX_CENTER: f64 = 29_999_984.0;

    pub fn new(world: Option<Uuid>) -> Self {
        Self {
            world,
            damage_amount: 0.2,
            damage_buffer: 5.0,
            warning_distance: 5,
            center: [0.0; 2],
            warning_ticks: 300,
            size: Self::MAX_SIZE,
            movement: None,
        }
    }
    pub fn reset(&mut self) {
        *self = Self::new(self.world);
    }
    pub fn is_virtual(&self) -> bool {
        self.world.is_none()
    }
    pub fn center(&self) -> Location {
        Location {
            world: self.world,
            position: [self.center[0], 0.0, self.center[1]],
        }
    }
    pub fn set_center(&mut self, x: f64, z: f64) -> Result<(), WorldBorderError> {
        if !(x.abs() <= Self::MAX_CENTER && z.abs() <= Self::MAX_CENTER) {
            return Err(WorldBorderError::Center);
        }
        self.center = [x, z];
        Ok(())
    }
    pub fn warning_time_ticks(&self) -> i32 {
        self.warning_ticks
    }
    pub fn set_warning_time_ticks(&mut self, ticks: i32) -> Result<(), WorldBorderError> {
        if ticks < 0 {
            return Err(WorldBorderError::WarningTime);
        }
        self.warning_ticks = ticks;
        Ok(())
    }
    pub fn size_at(&self, now: i64) -> f64 {
        let Some(movement) = self.movement else {
            return self.size;
        };
        let elapsed = now.saturating_sub(movement.start) as f64 / f64::from(movement.ticks);
        if elapsed >= 1.0 {
            movement.to
        } else {
            movement.from + elapsed * (movement.to - movement.from)
        }
    }
    pub fn set_size(&mut self, size: f64) -> Result<(), WorldBorderError> {
        self.change_size(size, 0, 0)
    }
    pub fn change_size(&mut self, size: f64, ticks: i64, now: i64) -> Result<(), WorldBorderError> {
        if !(0..=i64::from(i32::MAX)).contains(&ticks) {
            return Err(WorldBorderError::Duration);
        }
        if !(1.0..=Self::MAX_SIZE).contains(&size) {
            return Err(WorldBorderError::Size);
        }
        let from = self.size_at(now);
        self.size = size;
        self.movement = (ticks > 0 && from != size).then_some(BorderLerp {
            from,
            to: size,
            start: if self.is_virtual() { 0 } else { now },
            ticks: ticks as u32,
        });
        Ok(())
    }
    pub fn is_inside(&self, location: &Location, now: i64) -> bool {
        if self.world.is_some() && self.world != location.world {
            return false;
        }
        let radius = self.size_at(now) / 2.0;
        [location.position[0], location.position[2]]
            .into_iter()
            .zip(self.center)
            .all(|(pos, center)| {
                let min = (center - radius).max(-Self::MAX_CENTER);
                let max = (center + radius).min(Self::MAX_CENTER);
                let pos = pos.floor();
                pos >= min && pos < max
            })
    }
}

/// World projections needed by immutable snapshots and virtual borders.
pub struct CraftWorld {
    pub id: Uuid,
    pub snapshot_world: SnapshotWorld,
    pub full_time: i64,
    pub has_sky_light: bool,
    pub border: CraftWorldBorder,
}

impl CraftWorld {
    pub fn new(id: Uuid, snapshot_world: SnapshotWorld, has_sky_light: bool) -> Self {
        Self {
            id,
            snapshot_world,
            full_time: 0,
            has_sky_light,
            border: CraftWorldBorder::new(Some(id)),
        }
    }

    pub fn empty_chunk_snapshot(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        biomes: &[Option<BiomeSection>],
        include_biomes: bool,
        include_biome_temperature: bool,
    ) -> CraftChunkSnapshot {
        let air = super::super::BlockState {
            material: "minecraft:air".parse().expect("vanilla block key"),
            properties: BTreeMap::new(),
            legacy_data: 0,
        };
        let capture_biomes = include_biomes || include_biome_temperature;
        let sky = if self.has_sky_light { 255 } else { 0 };
        let sections = biomes
            .iter()
            .map(|biomes| ChunkSection {
                blocks: Box::new(std::array::from_fn(|_| air.clone())),
                biomes: if capture_biomes { biomes.clone() } else { None },
                sky_light: Some(Box::new([sky; 2048])),
                emitted_light: Some(Box::new([0; 2048])),
                empty: true,
            })
            .collect();
        CraftChunkSnapshot::new(
            chunk_x,
            chunk_z,
            self.snapshot_world.clone(),
            self.full_time,
            sections,
            Some(Box::new(
                [self.snapshot_world.min_height.wrapping_sub(1); 256],
            )),
        )
    }
}

#[derive(Default)]
pub struct CraftServer {
    worlds: BTreeMap<Uuid, CraftWorld>,
    pub player_lists: OfflinePlayerLists,
    pub resource_pack: Option<super::super::packs::CraftResourcePack>,
}

impl CraftServer {
    pub fn world(&self, id: Uuid) -> Option<&CraftWorld> {
        self.worlds.get(&id)
    }
    pub fn world_mut(&mut self, id: Uuid) -> Option<&mut CraftWorld> {
        self.worlds.get_mut(&id)
    }
    pub fn worlds(&self) -> impl Iterator<Item = &CraftWorld> {
        self.worlds.values()
    }
    pub fn register_world(&mut self, world: CraftWorld) -> Option<CraftWorld> {
        self.worlds.insert(world.id, world)
    }
    pub fn tick_manager(&self) -> super::CraftServerTickManager {
        super::CraftServerTickManager
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_empty_snapshot_uses_empty_height_and_full_sky_light() {
        let world = CraftWorld::new(
            4,
            SnapshotWorld {
                name: "Test".into(),
                key: "overworld".parse().unwrap(),
                min_height: 0,
                max_height: 15,
                sea_level: 63,
            },
            true,
        );
        let snapshot = world.empty_chunk_snapshot(0, 0, &[None], false, false);
        assert_eq!(snapshot.highest_block_y(0, 0), Ok(-1));
        assert_eq!(snapshot.is_section_empty(0), Ok(true));
        assert_eq!(snapshot.light(true, 15, 15, 15), Ok(15));
        assert_eq!(snapshot.light(false, 15, 15, 15), Ok(0));
    }
}
