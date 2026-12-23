//! Canvas's per-pass natural spawn chunk membership.

use crate::region::ChunkPos;
use std::collections::HashMap;

const MAX_RADIUS: i32 = 8;
const REGION_SHIFT: u32 = 3;
const REGION_MASK: i32 = (1 << REGION_SHIFT) - 1;

/// The event receives the configured radius clamped to the player's view.
pub fn default_spawn_radius(configured: i8, view: u8) -> i32 {
    i32::from(configured).min(i32::from(view)).min(MAX_RADIUS)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnRadiusEvent {
    pub radius: i32,
    pub cancelled: bool,
}

#[derive(Default)]
pub struct NatureSpawnChunkMap {
    centers: [Vec<i64>; MAX_RADIUS as usize + 1],
    regions: HashMap<i64, u64>,
}

impl NatureSpawnChunkMap {
    pub fn clear(&mut self) {
        self.centers.iter_mut().for_each(Vec::clear);
        self.regions.clear();
    }

    pub fn add_player(
        &mut self,
        center: ChunkPos,
        spectator: bool,
        event: Option<SpawnRadiusEvent>,
    ) {
        if !spectator
            && let Some(event) = event
            && !event.cancelled
            && event.radius >= 0
        {
            self.centers[event.radius.min(MAX_RADIUS) as usize].push(center.packed());
        }
    }

    pub fn build(&mut self) {
        for (radius, centers) in self.centers.iter_mut().enumerate() {
            centers.sort_unstable();
            centers.dedup();
            let radius = radius as i32;
            // Each Canvas offset row covers exactly this integer disk.
            // Offset order only affects writes to the private membership map.
            for &center in centers.iter() {
                let center = ChunkPos::from_packed(center);
                for dz in -radius..=radius {
                    let width = (radius * radius - dz * dz).isqrt();
                    for dx in -width..=width {
                        let pos =
                            ChunkPos::new(center.x.wrapping_add(dx), center.z.wrapping_add(dz));
                        let (region, bit) = region_bit(pos);
                        *self.regions.entry(region).or_default() |= bit;
                    }
                }
            }
        }
    }

    pub fn contains(&self, pos: ChunkPos) -> bool {
        let (region, bit) = region_bit(pos);
        self.regions.get(&region).is_some_and(|set| set & bit != 0)
    }

    /// Append eligible chunks in the order supplied by the ticking list.
    pub fn collect_spawning_chunks<T>(
        &self,
        chunks: impl IntoIterator<Item = T>,
        pos: impl Fn(&T) -> ChunkPos,
        out: &mut Vec<T>,
    ) {
        out.extend(chunks.into_iter().filter(|chunk| self.contains(pos(chunk))));
    }

    #[cfg(test)]
    fn in_range(center: ChunkPos, pos: ChunkPos, radius: i32) -> bool {
        let x = pos.x.wrapping_sub(center.x);
        let z = pos.z.wrapping_sub(center.z);
        (-radius..=radius).contains(&x)
            && (-radius..=radius).contains(&z)
            && x * x + z * z <= radius * radius
    }
}

fn region_bit(pos: ChunkPos) -> (i64, u64) {
    let key = ChunkPos::new(pos.x >> REGION_SHIFT, pos.z >> REGION_SHIFT).packed();
    let index = ((pos.z & REGION_MASK) << REGION_SHIFT) | (pos.x & REGION_MASK);
    (key, 1 << index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(radius: i32) -> Option<SpawnRadiusEvent> {
        Some(SpawnRadiusEvent {
            radius,
            cancelled: false,
        })
    }

    #[test]
    fn natural_spawn_disks_cover_the_pinned_offsets_across_packed_regions() {
        let center = ChunkPos::new(-8, 7);
        for (radius, count) in [1, 5, 13, 29, 49, 81, 113, 149, 197]
            .into_iter()
            .enumerate()
        {
            let radius = radius as i32;
            let mut map = NatureSpawnChunkMap::default();
            map.add_player(center, false, event(radius));
            assert!(!map.contains(center));
            map.build();
            let mut hits = 0;
            for dz in -9..=9 {
                for dx in -9..=9 {
                    let pos = ChunkPos::new(center.x + dx, center.z + dz);
                    let expected = dx * dx + dz * dz <= radius * radius;
                    assert_eq!(map.contains(pos), expected, "radius {radius}, {pos:?}");
                    assert_eq!(NatureSpawnChunkMap::in_range(center, pos, radius), expected);
                    hits += usize::from(expected);
                }
            }
            assert_eq!(hits, count);
        }
        assert!(!NatureSpawnChunkMap::in_range(center, center, -1));
    }

    #[test]
    fn natural_spawn_filters_events_and_clamps_before_and_after_callbacks() {
        assert_eq!(default_spawn_radius(-1, 20), -1);
        assert_eq!(default_spawn_radius(6, 4), 4);
        assert_eq!(default_spawn_radius(30, 20), 8);
        let mut map = NatureSpawnChunkMap::default();
        let rejected = ChunkPos::new(200, 200);
        map.add_player(rejected, false, None);
        map.add_player(rejected, false, event(-1));
        map.add_player(rejected, true, event(8));
        map.add_player(
            rejected,
            false,
            Some(SpawnRadiusEvent {
                radius: 4,
                cancelled: true,
            }),
        );
        map.add_player(ChunkPos::new(i32::MAX, i32::MIN), false, event(i32::MAX));
        map.build();
        assert!(!map.contains(rejected));
        assert!(map.contains(ChunkPos::new(i32::MIN, i32::MIN)));
        assert!(map.contains(ChunkPos::new(i32::MAX, i32::MAX - 7)));
        assert!(!map.contains(ChunkPos::new(i32::MAX, i32::MAX - 8)));
    }

    #[test]
    fn natural_spawn_collection_keeps_order_duplicates_and_existing_output() {
        let mut map = NatureSpawnChunkMap::default();
        let a = ChunkPos::new(-1, -1); // bit 63
        let b = ChunkPos::new(0, 0);
        let c = ChunkPos::new(0, 1);
        map.add_player(a, false, event(0));
        map.add_player(a, false, event(0));
        map.add_player(b, false, event(1));
        map.build();
        map.build();
        assert_eq!(map.centers[0], [a.packed()]);
        let mut out = vec![(0, c)];
        let outside = ChunkPos::new(-1, 1);
        map.collect_spawning_chunks(
            [(1, c), (2, outside), (3, a), (4, c)],
            |item| item.1,
            &mut out,
        );
        assert_eq!(out, [(0, c), (1, c), (3, a), (4, c)]);
        map.clear();
        map.add_player(outside, false, event(0));
        map.build();
        assert!(!map.contains(a));
        assert!(!map.contains(c));
        assert!(map.contains(outside));
    }
}
