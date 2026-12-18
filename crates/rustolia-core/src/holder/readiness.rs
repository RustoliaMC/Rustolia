use super::*;
use FullChunkStatus::{BlockTicking, EntityTicking, Full, Inaccessible};

const ORDER: [FullChunkStatus; 4] = [Inaccessible, Full, BlockTicking, EntityTicking];

fn bit(dx: i32, dz: i32) -> u32 {
    1 << (dx + dz * 5 + 12)
}

/// NewChunkHolder uses a 5 by 5 bitset, with the center at bit 12. Full
/// neighbours contribute to readiness only after owner-side activation.
pub fn status_for_mask(mask: u32) -> FullChunkStatus {
    const ALL: u32 = (1 << 25) - 1;
    const INNER: u32 = (7 << 6) | (7 << 11) | (7 << 16);
    if mask & ALL == ALL {
        EntityTicking
    } else if mask & INNER == INNER {
        BlockTicking
    } else if mask & bit(0, 0) != 0 {
        Full
    } else {
        Inaccessible
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusChange {
    pub chunk: ChunkPos,
    pub old_status: FullChunkStatus,
    pub new_status: FullChunkStatus,
}

impl HolderManager {
    pub(super) fn full_generation_complete(&mut self, chunk: ChunkPos) {
        // A replacement holder can appear beside a still-active neighbour
        // whose owner has yet to process its pending demotion.
        let mut mask = 0;
        for (pos, dx, dz) in square(chunk, 2) {
            if self
                .holders
                .get(&pos)
                .is_some_and(|h| h.status != Inaccessible)
            {
                mask |= bit(dx, dz);
            }
        }
        self.holders.get_mut(&chunk).unwrap().full_mask = mask;
        self.refresh_status(chunk);
    }

    pub(super) fn refresh_status(&mut self, chunk: ChunkPos) {
        let holder = self.holders.get_mut(&chunk).unwrap();
        let mut pending = status_for_mask(holder.full_mask);
        // The center bit is set by the FULL transition itself. Completing the
        // last generation stage makes that first transition possible.
        if pending == Inaccessible && holder.generated == Some(ChunkStatus::Full) {
            pending = Full;
        }
        let ceiling = full_status(holder.level);
        holder.pending = ORDER[(pending as usize).min(ceiling as usize)];
        if holder.pending != holder.status {
            self.changed.insert(chunk);
        } else {
            self.changed.remove(&chunk);
        }
    }

    fn notify_neighbours(&mut self, chunk: ChunkPos, loaded: bool) {
        for (pos, dx, dz) in square(chunk, 2) {
            if let Some(holder) = self.holders.get_mut(&pos) {
                if loaded {
                    holder.full_mask |= bit(-dx, -dz);
                } else {
                    holder.full_mask &= !bit(-dx, -dz);
                }
                self.refresh_status(pos);
            }
        }
    }

    /// Emit ordered, single-step transitions, including all intermediate
    /// statuses on a downgrade. Neighbours may queue work for a different owner.
    pub fn process_status_where(
        &mut self,
        mut owns: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<StatusChange> {
        let mut events = Vec::new();
        loop {
            let positions: Vec<_> = self.changed.iter().copied().filter(|&p| owns(p)).collect();
            if positions.is_empty() {
                break;
            }
            for chunk in positions {
                while self.changed.remove(&chunk) {
                    let holder = self.holders.get_mut(&chunk).unwrap();
                    let old_status = holder.status;
                    let current = old_status as usize;
                    let target = holder.pending as usize;
                    let new_status = match current.cmp(&target) {
                        std::cmp::Ordering::Less => ORDER[current + 1],
                        std::cmp::Ordering::Greater => ORDER[current - 1],
                        std::cmp::Ordering::Equal => break,
                    };
                    // startTickingChunk unpacks pending ticks only once. A
                    // second promotion before the next owner pass must not
                    // reorder this holder behind another saved queue.
                    if old_status == Full
                        && new_status == BlockTicking
                        && holder.tick_activation == 0
                    {
                        self.tick_activations += 1;
                        holder.tick_activation = self.tick_activations;
                    }
                    holder.status = new_status;
                    events.push(StatusChange {
                        chunk,
                        old_status,
                        new_status,
                    });
                    if new_status != holder.pending {
                        self.changed.insert(chunk);
                    }
                    if new_status == Inaccessible && holder.level == UNLOADED {
                        self.unload.insert(chunk);
                    }
                    if old_status == Inaccessible || new_status == Inaccessible {
                        self.notify_neighbours(chunk, new_status == Full);
                    }
                }
            }
        }
        events
    }
}

#[test]
fn block_tick_activation_tracks_promotions_across_reentry() {
    use crate::ticket::{
        BLOCK_TICKING_LEVEL, ENTITY_TICKING_LEVEL, FULL_CHUNK_LEVEL, TicketManager,
    };

    let center = ChunkPos::new(0, 0);
    let mut tickets = TicketManager::default();
    let mut holders = HolderManager::for_world(&Regionizer::default());
    tickets.add(center, 1, FULL_CHUNK_LEVEL, 0);
    tickets.add(center, 2, ENTITY_TICKING_LEVEL, 0);
    holders.apply(&tickets.apply());
    assert_eq!(holders.get(center).unwrap().tick_activation(), 0);
    let changes = holders.advance_where(|_| true);
    let mut last = 0;
    for event in changes.statuses {
        if event.old_status == Full && event.new_status == BlockTicking {
            last += 1;
            assert_eq!(holders.get(event.chunk).unwrap().tick_activation(), last);
        }
    }
    assert_eq!(last, 9);
    let first = holders.get(center).unwrap().tick_activation();
    tickets.remove_immediate(center, 2, ENTITY_TICKING_LEVEL);
    holders.apply(&tickets.apply());
    holders.advance_where(|_| true);
    assert_eq!(holders.get(center).unwrap().status(), Full);
    assert_eq!(holders.get(center).unwrap().tick_activation(), first);
    tickets.add(center, 3, BLOCK_TICKING_LEVEL, 0);
    holders.apply(&tickets.apply());
    holders.advance_where(|_| true);
    assert_eq!(holders.get(center).unwrap().status(), BlockTicking);
    assert_eq!(holders.get(center).unwrap().tick_activation(), first);

    // Only retiring the generated chunk gives this position a fresh activation.
    tickets.remove_immediate(center, 3, BLOCK_TICKING_LEVEL);
    tickets.remove_immediate(center, 1, FULL_CHUNK_LEVEL);
    holders.apply(&tickets.apply());
    holders.process_status_where(|_| true);
    holders.unload_where(usize::MAX, |_| true);
    assert!(holders.get(center).is_none());
    tickets.add(center, 4, BLOCK_TICKING_LEVEL, 0);
    holders.apply(&tickets.apply());
    assert_eq!(holders.get(center).unwrap().tick_activation(), 0);
    holders.advance_where(|_| true);
    assert_eq!(holders.get(center).unwrap().tick_activation(), last + 1);

    // A ticket can also return while the old generation is being saved.
    tickets.remove_immediate(center, 4, BLOCK_TICKING_LEVEL);
    holders.apply(&tickets.apply());
    holders.process_status_where(|_| true);
    let detached = holders.begin_unload_where(1, |key| key == center);
    assert_eq!(holders.get(center).unwrap().tick_activation(), 0);
    tickets.add(center, 5, BLOCK_TICKING_LEVEL, 0);
    holders.apply(&tickets.apply());
    assert!(!holders.finish_unload(detached.detached[0]));
    holders.advance_where(|_| true);
    assert_eq!(holders.get(center).unwrap().tick_activation(), last + 2);
}
