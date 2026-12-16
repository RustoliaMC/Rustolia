use super::*;
use crate::canvas_runtime::spark::plugin::{AbstractFoliaChunkInfo, ChunkRegionCenter};
use crate::scheduler::profiler::{
    RegionProfiler, SparkRegionSnapshot, SparkSnapshot, SparkWorldSnapshot,
};

impl TickWorld {
    pub(in crate::scheduler) fn profile_snapshot(
        &self,
        profiler: &RegionProfiler,
    ) -> Option<SparkSnapshot> {
        let (global_queue, global_control) = self.global.as_ref()?;
        let (runtime, sources, worker_names) = {
            // Use the resize lock order for a consistent slot count and names.
            let pool = self.pool.as_ref()?.lock().ok()?;
            let batch = self.batch.lock().ok()?;
            let world = &batch.world;
            let runtime = batch.runtime_snapshot(nanos(self.epoch), global_control);
            let mut sources = Vec::with_capacity(runtime.regions);
            for id in world.regions.region_ids() {
                let (deadline_ns, timings, players, sprinting) =
                    if let Some(active) = world.in_flight.get(&id) {
                        (
                            active.deadline,
                            active.timings.clone(),
                            active.players + active.entities.players,
                            active.control.is_sprinting(),
                        )
                    } else if let Some(handle) = world.handles.get(&id) {
                        (
                            handle.schedule.next,
                            handle.timings.clone(),
                            handle.entities.players,
                            handle.state.is_sprinting(),
                        )
                    } else {
                        // A stopped plugin host can retain topology without handles.
                        continue;
                    };
                let center = world
                    .regions
                    .center_chunk(id)
                    .map_or(ChunkRegionCenter::UNKNOWN, |chunk| {
                        ChunkRegionCenter::from_chunk(id as i64, chunk.x, chunk.z)
                    });
                let chunks = world
                    .regions
                    .chunks(id)
                    .map(|chunk| AbstractFoliaChunkInfo::new(chunk.x, chunk.z, center))
                    .collect::<Vec<_>>();
                sources.push((
                    SparkRegionSnapshot {
                        id,
                        state: world.regions.state(id),
                        deadline_ns,
                        center,
                        chunks,
                        metrics: None,
                    },
                    timings,
                    players,
                    sprinting,
                    world.rate,
                ));
            }
            let names = pool
                .active
                .iter()
                .filter_map(|worker| worker.thread.thread().name().map(str::to_owned))
                .collect();
            (runtime, sources, names)
        };
        let mut world = SparkWorldSnapshot {
            players: 0,
            chunks: 0,
            regions: Vec::with_capacity(sources.len()),
        };
        for (mut region, timings, players, sprinting, rate) in sources {
            region.metrics = timings
                .lock()
                .ok()
                .and_then(|times| times.report(nanos(self.epoch), rate, players, sprinting));
            world.players += players;
            world.chunks += region.chunks.len();
            world.regions.push(region);
        }

        Some(SparkSnapshot {
            stats: runtime.stats,
            worker_count: runtime.workers,
            policy: self.policy(),
            pending_tasks: runtime.pending + global_queue.pending(),
            target_tps: runtime.target_tps,
            global_tps: runtime.global_tps,
            global_frozen: runtime.global_frozen,
            global_sprinting: runtime.global_sprinting,
            stopped: runtime.stopped,
            workers: profiler.workers(worker_names),
            world,
        })
    }
}
