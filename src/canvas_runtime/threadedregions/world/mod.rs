//! Region-owned world records.

pub mod entities;
/// Package boundary for region-local scoreboard data.
pub mod scores {}

use crate::queue::{QueueKind, RegionQueue};
use crate::region::RegionId;
pub use crate::region::{ChunkBounds, ThreadedRegion};
use crate::scheduler::{RegionMetrics, TickWorld};
use crate::tick::{TickTimeSnapshot, TickWindow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionTaskDepths {
    pub tick: usize,
    pub chunk: usize,
}

impl RegionTaskDepths {
    /// Counts queue entries, matching Canvas's getScheduledTasks query.
    pub fn read(queue: &RegionQueue) -> Self {
        Self {
            tick: queue.scheduled(QueueKind::Tick),
            chunk: queue.scheduled(QueueKind::Chunk),
        }
    }
}

/// A diagnostic read of a handle's reports. Windows are sampled in order and
/// can span a tick boundary. A missing window has no readable history yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickReportData {
    pub region: RegionId,
    pub times: TickTimeSnapshot,
    pub windows: [(TickWindow, Option<RegionMetrics>); 5],
}

impl TickReportData {
    /// Long history and raw timestamp publication begin when first requested.
    pub fn read(world: &TickWorld, region: RegionId) -> Option<Self> {
        let control = world.region_control(region)?;
        world.enable_region_reports();
        let times = control.tick_times();
        let windows =
            TickWindow::ALL.map(|window| (window, world.region_report(region, window.seconds())));
        control
            .same_handle(&world.region_control(region)?)
            .then_some(Self {
                region,
                times,
                windows,
            })
    }
}

/// Loaded chunk bounds of a live handle. Section ownership can extend past
/// these bounds because the regionizer keeps empty buffer sections.
pub fn live_chunk_bounds(world: &TickWorld, region: RegionId) -> Option<ChunkBounds> {
    ChunkBounds::enclosing(world.region_chunks(region).into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas_runtime::world::region_bar::{
        RamSample, RegionizedRamBar, RegionizedTpsBar, TpsSample,
    };
    use crate::queue::Priority;
    use crate::region::ChunkPos;
    use crate::tick::TickRate;

    #[test]
    fn queue_depths_report_the_two_canvas_queues_independently() {
        let queue = RegionQueue::default();
        let chunk = ChunkPos::new(-1, 0);
        queue.push(chunk, QueueKind::Tick, Priority::Normal, || {}, || {});
        queue.push(chunk, QueueKind::Chunk, Priority::Highest, || {}, || {});
        queue.push(chunk, QueueKind::Chunk, Priority::Normal, || {}, || {});
        assert_eq!(
            RegionTaskDepths::read(&queue),
            RegionTaskDepths { tick: 1, chunk: 2 }
        );
        assert!(queue.execute(QueueKind::Tick));
        assert_eq!(
            RegionTaskDepths::read(&queue),
            RegionTaskDepths { tick: 0, chunk: 2 }
        );
    }

    #[test]
    fn native_bar_samples_match_canvas_text_and_progress_bits() {
        let mut tps_bar = RegionizedTpsBar::new(0);
        let all = Some("%tps% / <mspt> / %util% / <players>");
        for (tps, mspt, utilisation, players, expected) in [
            (21.125, 50.0, 1.0, 90_210, "21.12 / 50.00 / 100.0% / 90,210"),
            (4.875, 1234.125, 1.25, 1, "4.88 / 1,234.12 / 125.0% / 1"),
            (33.17, 11.7, 0.621, 48, "33.17 / 11.70 / 62.1% / 48"),
        ] {
            let rate = TickRate::new(if players == 48 { 40.0 } else { 20.0 }).unwrap();
            let (title, progress) = tps_bar.build_component(
                all,
                TpsSample {
                    tps,
                    average_tick_ns: mspt * 1e6,
                    utilisation,
                    players,
                    sprinting: false,
                    rate,
                },
            );
            assert_eq!(title.get_string(), expected);
            assert_eq!(
                progress.to_bits(),
                ((utilisation * 100.0) as f32 / 100.0).to_bits()
            );
        }
        let mib = 1024 * 1024;
        let (title, progress) = RegionizedRamBar::new(0).build_component(
            Some("%used% / %xmx% (%percent%%)"),
            RamSample::from_memory(1025 * mib, mib, 3072 * mib, TickRate::default()),
        );
        assert_eq!(title.get_string(), "1,024.0 MiB / 3,072.0 MiB (33.3%)");
        assert_eq!(progress.to_bits(), (1.0_f32 / 3.0).to_bits());
    }
}
