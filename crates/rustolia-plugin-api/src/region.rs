// SPDX-License-Identifier: GPL-3.0-only
//! Region topology, tick telemetry, and lifecycle operations.
use crate::{HostBridge, Result, Uuid, scheduler::Task};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum TickFrame {
    Seconds5,
    Seconds15,
    Minutes1,
    Minutes5,
    Minutes15,
}

impl TickFrame {
    pub const ALL: [Self; 5] = [
        Self::Seconds5,
        Self::Seconds15,
        Self::Minutes1,
        Self::Minutes5,
        Self::Minutes15,
    ];

    pub const fn seconds(self) -> i32 {
        [5, 15, 60, 300, 900][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegionTickSnapshot {
    pub region_id: u64,
    pub world: Uuid,
    pub center_chunk: (i32, i32),
    pub chunk_count: usize,
    pub current_tick: u64,
    pub tps: [f64; 5],
    pub mspt: [f64; 5],
    pub utilization: [f64; 5],
}

pub type RegionTickData = RegionTickSnapshot;

impl RegionTickSnapshot {
    pub fn tps(&self, frame: TickFrame) -> f64 {
        self.tps[frame as usize]
    }

    pub fn mspt(&self, frame: TickFrame) -> f64 {
        self.mspt[frame as usize]
    }

    pub fn utilization(&self, frame: TickFrame) -> f64 {
        self.utilization[frame as usize]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkRegionState {
    Transient,
    Ready,
    Ticking,
    Dead,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChunkRegion {
    pub tick_data: RegionTickData,
    pub state: ChunkRegionState,
    pub owned_chunks: Vec<(i32, i32)>,
    pub dead_section_fraction: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionizerConfig {
    pub section_shift: u32,
    pub region_section_merge_radius: u32,
    pub empty_section_create_radius: u32,
    pub max_dead_region_percent: f64,
}

pub struct WorldRegionizer<'a> {
    pub(crate) host: &'a dyn HostBridge,
    pub world: Uuid,
}

impl WorldRegionizer<'_> {
    pub fn config(&self) -> Result<RegionizerConfig> {
        self.host.regionizer_config(self.world)
    }

    pub fn region_at(&self, cx: i32, cz: i32) -> Result<Option<RegionTickSnapshot>> {
        self.host.region_at(self.world, cx, cz)
    }

    pub fn all_regions(&self) -> Result<Vec<RegionTickSnapshot>> {
        self.host.all_regions(self.world)
    }

    pub fn chunk_region(&self, region_id: u64) -> Result<Option<ChunkRegion>> {
        self.host.chunk_region(self.world, region_id)
    }

    /// Submit a checkpoint ticket to the region owning the given chunk.
    pub fn propagate_save_all(&self, world: Uuid, cx: i32, cz: i32, flush: bool) -> Result {
        self.host.propagate_save_all(world, cx, cz, flush)
    }
}

pub struct RegionThreadingTickManager<'a>(pub(crate) &'a dyn HostBridge);

impl RegionThreadingTickManager<'_> {
    pub fn tick_rate(&self) -> Result<f32> {
        self.0.tick_rate()
    }

    pub fn set_tick_rate(&self, rate: f32) -> Result {
        self.0.set_tick_rate(rate)
    }

    pub fn is_frozen(&self) -> Result<bool> {
        self.0.is_frozen()
    }

    pub fn set_frozen(&self, frozen: bool) -> Result {
        self.0.set_frozen(frozen)
    }

    pub fn step_ticks(&self, ticks: u32) -> Result<bool> {
        self.0.step_ticks(ticks)
    }

    pub fn sprint_ticks(&self, ticks: u32) -> Result<bool> {
        self.0.sprint_ticks(ticks)
    }
}

pub struct ServerShutdownHandler<'a>(pub(crate) &'a dyn HostBridge);

impl ServerShutdownHandler<'_> {
    pub fn run_shutdown_at(&self, world: Uuid, cx: i32, cz: i32, task: Task) -> Result {
        self.0.run_shutdown_at(world, cx, cz, task)
    }

    pub fn worlds(&self) -> Result<Vec<Uuid>> {
        self.0.worlds()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldUnloadResult {
    Success,
    FailedNotFound,
    FailedHasPlayers,
    FailedUnsupported,
}

pub type WorldUnloadCallback = Arc<dyn Fn(WorldUnloadResult) + Send + Sync>;

/// Hooks run with the storage locked. They must avoid re-entering this storage.
/// The tick offset adjusts absolute deadlines when moving data into a region.
pub trait RegionizedDataHooks<T>: Send + Sync {
    fn create(&self, region: &RegionTickData) -> T;
    fn merge(&self, from: T, into: &mut T, from_tick_offset: i64);
    fn split(&self, from: T, into: &mut RegionSplit<'_, T>);
}

/// Data and section routing for one split. Coordinates passed to
/// `at_chunk` are chunk coordinates, including negative coordinates.
pub struct RegionSplit<'a, T> {
    section_shift: u32,
    sections: &'a BTreeMap<(i32, i32), u64>,
    values: &'a mut BTreeMap<u64, T>,
}

impl<T> RegionSplit<'_, T> {
    pub fn at_chunk(&mut self, cx: i32, cz: i32) -> Option<&mut T> {
        let id = self
            .sections
            .get(&(cx >> self.section_shift, cz >> self.section_shift))?;
        self.values.get_mut(id)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = (u64, &mut T)> {
        self.values.iter_mut().map(|(&id, value)| (id, value))
    }
}

/// Typed storage keyed by world and region. Owners apply topology changes
/// with `merge`, `split`, or `remove` when they retire a region.
pub struct RegionizedData<T> {
    values: Mutex<BTreeMap<(Uuid, u64), T>>,
    hooks: Box<dyn RegionizedDataHooks<T>>,
}

impl<T> RegionizedData<T> {
    pub fn new(hooks: impl RegionizedDataHooks<T> + 'static) -> Self {
        Self {
            values: Mutex::default(),
            hooks: Box::new(hooks),
        }
    }

    pub fn with<R>(&self, region: &RegionTickData, visit: impl FnOnce(&mut T) -> R) -> Result<R> {
        let mut values = self.values.lock().map_err(|_| "region data poisoned")?;
        Ok(visit(
            values
                .entry((region.world, region.region_id))
                .or_insert_with(|| self.hooks.create(region)),
        ))
    }

    pub fn create(&self, region: &RegionTickData) -> Result<()> {
        self.with(region, |_| ())
    }

    pub fn remove(&self, world: Uuid, region_id: u64) -> Result<Option<T>> {
        Ok(self
            .values
            .lock()
            .map_err(|_| "region data poisoned")?
            .remove(&(world, region_id)))
    }

    pub fn merge(&self, from_id: u64, into: &RegionTickData, from_tick_offset: i64) -> Result<()> {
        if from_id != into.region_id {
            let mut values = self.values.lock().map_err(|_| "region data poisoned")?;
            if let Some(from) = values.remove(&(into.world, from_id)) {
                let target = values
                    .entry((into.world, into.region_id))
                    .or_insert_with(|| self.hooks.create(into));
                self.hooks.merge(from, target, from_tick_offset);
            }
        }
        Ok(())
    }

    pub fn split(
        &self,
        world: Uuid,
        from_id: u64,
        children: &[RegionTickData],
        section_shift: u32,
        sections: &BTreeMap<(i32, i32), u64>,
    ) -> Result<()> {
        let mut values = self.values.lock().map_err(|_| "region data poisoned")?;
        let mut targets = BTreeMap::new();
        for child in children {
            if child.world != world
                || child.region_id == from_id
                || targets.insert(child.region_id, child).is_some()
                || values.contains_key(&(world, child.region_id))
            {
                return Err("invalid region split child".into());
            }
        }
        if targets.is_empty()
            || section_shift >= i32::BITS
            || sections.values().any(|id| !targets.contains_key(id))
        {
            return Err("invalid region split topology".into());
        }
        if let Some(from) = values.remove(&(world, from_id)) {
            let mut into = targets
                .into_iter()
                .map(|(id, region)| (id, self.hooks.create(region)))
                .collect();
            self.hooks.split(
                from,
                &mut RegionSplit {
                    section_shift,
                    sections,
                    values: &mut into,
                },
            );
            values.extend(into.into_iter().map(|(id, value)| ((world, id), value)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        PluginContext,
        commands::CommandBuilder,
        events::EventRegistry,
        pdc::{NamespacedKey, Value},
        scheduler::{Schedule, TaskHandle},
        text::Component,
        world::{BlockPos, BlockState},
    };
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    const WORLD: Uuid = (2, 3);

    fn sample(region_id: u64) -> RegionTickData {
        RegionTickData {
            region_id,
            world: WORLD,
            center_chunk: (-2, 5),
            chunk_count: 3,
            current_tick: 90,
            tps: [1., 2., 3., 4., 5.],
            mspt: [10., 20., 30., 40., 50.],
            utilization: [0.1, 0.2, 0.3, 0.4, 0.5],
        }
    }

    #[derive(Default)]
    struct TestBridge {
        rate: AtomicU32,
        frozen: AtomicBool,
        saved: AtomicBool,
    }

    impl HostBridge for TestBridge {
        fn schedule(&self, _: Schedule, _: Task, _: Option<Task>) -> Result<TaskHandle> {
            crate::unavailable("schedule")
        }
        fn register_command(&self, _: CommandBuilder) -> Result {
            Ok(())
        }
        fn register_events(&self, _: EventRegistry) -> Result {
            Ok(())
        }
        fn broadcast(&self, _: Component) {}
        fn send_message(&self, _: Uuid, _: Component) -> Result {
            Ok(())
        }
        fn log(&self, _: &str) {}
        fn has_permission(&self, _: Uuid, _: &str) -> bool {
            false
        }
        fn get_block(&self, _: Uuid, _: BlockPos) -> Result<BlockState> {
            crate::unavailable("get_block")
        }
        fn player_data(&self, _: Uuid, _: &NamespacedKey) -> Result<Option<Value>> {
            Ok(None)
        }
        fn set_player_data(&self, _: Uuid, _: &NamespacedKey, _: Value) -> Result {
            Ok(())
        }
        fn worlds(&self) -> Result<Vec<Uuid>> {
            Ok(vec![WORLD])
        }
        fn regionizer_config(&self, world: Uuid) -> Result<RegionizerConfig> {
            assert_eq!(world, WORLD);
            Ok(RegionizerConfig {
                section_shift: 4,
                region_section_merge_radius: 1,
                empty_section_create_radius: 1,
                max_dead_region_percent: 1.0 / 6.0,
            })
        }
        fn region_at(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<RegionTickSnapshot>> {
            Ok((world == WORLD && (cx, cz) == (-2, 5)).then(|| sample(1)))
        }
        fn all_regions(&self, world: Uuid) -> Result<Vec<RegionTickSnapshot>> {
            assert_eq!(world, WORLD);
            Ok(vec![sample(1), sample(2)])
        }
        fn propagate_save_all(&self, world: Uuid, cx: i32, cz: i32, flush: bool) -> Result {
            assert_eq!((world, cx, cz, flush), (WORLD, -2, 5, true));
            self.saved.store(true, Ordering::Relaxed);
            Ok(())
        }
        fn tick_rate(&self) -> Result<f32> {
            Ok(f32::from_bits(self.rate.load(Ordering::Relaxed)))
        }
        fn set_tick_rate(&self, rate: f32) -> Result {
            self.rate.store(rate.to_bits(), Ordering::Relaxed);
            Ok(())
        }
        fn is_frozen(&self) -> Result<bool> {
            Ok(self.frozen.load(Ordering::Relaxed))
        }
        fn set_frozen(&self, frozen: bool) -> Result {
            self.frozen.store(frozen, Ordering::Relaxed);
            Ok(())
        }
        fn step_ticks(&self, ticks: u32) -> Result<bool> {
            Ok(self.is_frozen()? && ticks > 0)
        }
        fn sprint_ticks(&self, ticks: u32) -> Result<bool> {
            Ok(ticks > 0)
        }
        fn run_shutdown_at(&self, world: Uuid, cx: i32, cz: i32, task: Task) -> Result {
            assert_eq!((world, cx, cz), (WORLD, -2, 5));
            task();
            Ok(())
        }
    }

    #[test]
    fn wrappers_preserve_world_coordinates_and_frame_order() -> Result {
        let mock = Arc::new(TestBridge::default());
        let ctx = PluginContext(mock.clone());
        let world = ctx.world(WORLD);
        let regionizer = world.regionizer();
        assert_eq!(regionizer.config()?.section_shift, 4);
        assert!(regionizer.region_at(0, 0)?.is_none());
        let data = regionizer.region_at(-2, 5)?.unwrap();
        assert_eq!(data, sample(1));
        for (index, frame) in TickFrame::ALL.into_iter().enumerate() {
            assert_eq!(frame.seconds(), [5, 15, 60, 300, 900][index]);
            assert_eq!(data.tps(frame), data.tps[index]);
            assert_eq!(data.mspt(frame), data.mspt[index]);
            assert_eq!(data.utilization(frame), data.utilization[index]);
        }
        assert_eq!(regionizer.all_regions()?.len(), 2);
        regionizer.propagate_save_all(WORLD, -2, 5, true)?;
        assert!(mock.saved.load(Ordering::Relaxed));
        assert!(ctx.server().is_global_tick_thread().is_err());
        Ok(())
    }

    #[test]
    fn tick_manager_and_shutdown_delegate_without_losing_the_task() -> Result {
        let ctx = PluginContext(Arc::new(TestBridge::default()));
        let server = ctx.server();
        let ticks = server.tick_manager();
        ticks.set_tick_rate(30.5)?;
        assert_eq!(ticks.tick_rate()?, 30.5);
        assert!(!ticks.step_ticks(1)?);
        ticks.set_frozen(true)?;
        assert!(ticks.is_frozen()?);
        assert!(ticks.step_ticks(5)?);
        assert!(!ticks.sprint_ticks(0)?);
        assert!(ticks.sprint_ticks(5)?);
        let shutdown = server.shutdown_handler();
        assert_eq!(shutdown.worlds()?, vec![WORLD]);
        let ran = Arc::new(AtomicBool::new(false));
        let marker = ran.clone();
        shutdown.run_shutdown_at(
            WORLD,
            -2,
            5,
            Arc::new(move || marker.store(true, Ordering::Relaxed)),
        )?;
        assert!(ran.load(Ordering::Relaxed));
        Ok(())
    }

    struct Data;
    type Entries = BTreeMap<(i32, i32), i64>;

    impl RegionizedDataHooks<Entries> for Data {
        fn create(&self, region: &RegionTickData) -> Entries {
            BTreeMap::from([((0, 0), region.current_tick as i64)])
        }

        fn merge(&self, from: Entries, into: &mut Entries, offset: i64) {
            into.extend(from.into_iter().map(|(chunk, tick)| (chunk, tick + offset)));
        }

        fn split(&self, from: Entries, into: &mut RegionSplit<'_, Entries>) {
            for ((x, z), tick) in from {
                if let Some(target) = into.at_chunk(x, z) {
                    target.insert((x, z), tick);
                }
            }
        }
    }

    #[test]
    fn region_data_is_atomic_across_create_merge_and_split() -> Result {
        let storage = RegionizedData::new(Data);
        let from = sample(1);
        let into = sample(2);
        let other = RegionTickSnapshot {
            world: (0, 8),
            ..from.clone()
        };
        storage.create(&into)?;
        storage.with(&from, |value| {
            value.insert((-1, -17), 40);
        })?;
        storage.with(&other, |value| {
            value.insert((-1, -17), 14);
        })?;
        storage.merge(from.region_id, &into, 15)?;
        assert_eq!(storage.remove(WORLD, from.region_id)?, None);
        assert_eq!(storage.with(&into, |value| value[&(-1, -17)])?, 55);
        let sections = BTreeMap::from([((-1, -2), 3), ((0, 0), 4)]);
        assert!(storage.split(WORLD, 2, &[sample(3)], 4, &sections).is_err());
        storage.split(WORLD, 2, &[sample(3), sample(4)], 4, &sections)?;
        assert_eq!(storage.remove(WORLD, 2)?, None);
        assert_eq!(storage.with(&sample(3), |value| value[&(-1, -17)])?, 55);
        assert_eq!(storage.with(&sample(4), |value| value[&(0, 0)])?, 105);
        assert_eq!(storage.with(&other, |value| value[&(-1, -17)])?, 14);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    storage
                        .with(&other, |value| {
                            *value.get_mut(&(-1, -17)).unwrap() += 1;
                        })
                        .unwrap()
                });
            }
        });
        assert_eq!(storage.with(&other, |value| value[&(-1, -17)])?, 22);
        Ok(())
    }
}
