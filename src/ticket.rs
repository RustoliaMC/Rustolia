//! Per-world ticket sources and chunk levels from Moonrise's ChunkHolderManager
//! and ThreadedTicketLevelPropagator. Edits accumulate until the coordinator
//! calls `apply`. Holder creation, generation and ticking are separate concerns.

use crate::region::{ChunkPos, Regionizer};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const ENTITY_TICKING_LEVEL: u8 = 31;
pub const BLOCK_TICKING_LEVEL: u8 = 32;
pub const FULL_CHUNK_LEVEL: u8 = 33;
pub const MAX_TICKET_LEVEL: u8 = 44;
pub const UNLOADED: u8 = MAX_TICKET_LEVEL + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullChunkStatus {
    Inaccessible,
    Full,
    BlockTicking,
    EntityTicking,
}

pub const fn full_status(level: u8) -> FullChunkStatus {
    match level {
        ..=ENTITY_TICKING_LEVEL => FullChunkStatus::EntityTicking,
        BLOCK_TICKING_LEVEL => FullChunkStatus::BlockTicking,
        FULL_CHUNK_LEVEL => FullChunkStatus::Full,
        _ => FullChunkStatus::Inaccessible,
    }
}

/// Statuses reachable from the full chunk step's accumulated dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationStatus {
    StructureStarts,
    Biomes,
    Terrain,
    InitializeLight,
    Full,
}

pub const fn generation_status(level: u8) -> Option<GenerationStatus> {
    match level {
        ..=FULL_CHUNK_LEVEL => Some(GenerationStatus::Full),
        34 => Some(GenerationStatus::InitializeLight),
        35 => Some(GenerationStatus::Terrain),
        36 => Some(GenerationStatus::Biomes),
        37..=MAX_TICKET_LEVEL => Some(GenerationStatus::StructureStarts),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelChange {
    pub chunk: ChunkPos,
    pub old_level: u8,
    pub new_level: u8,
}

// A key combines level and ticket identity. None is reserved for the one-tick
// UNKNOWN ticket. Zero remaining ticks denotes a permanent ticket.
type Tickets = BTreeMap<(u8, Option<u64>), u64>;

fn minimum(tickets: &Tickets) -> u8 {
    tickets
        .first_key_value()
        .map_or(UNLOADED, |(&(level, _), _)| level)
}

#[derive(Debug, Default)]
pub struct TicketManager {
    sources: HashMap<ChunkPos, Tickets>,
    // ChunkHolderManager indexes expiry by region section. A merge or split
    // changes which owner visits a section without moving any ticket clocks.
    section_shift: u32,
    timed: BTreeMap<i64, BTreeSet<ChunkPos>>,
    // Minimum direct level before the first pending edit at each position.
    pending: HashMap<ChunkPos, u8>,
    levels: HashMap<ChunkPos, u8>,
}

impl TicketManager {
    pub(crate) fn for_world(regions: &Regionizer) -> Self {
        Self {
            section_shift: regions.section_shift(),
            ..Self::default()
        }
    }

    fn mark_timed(&mut self, chunk: ChunkPos, timed: bool) {
        let key =
            ChunkPos::new(chunk.x >> self.section_shift, chunk.z >> self.section_shift).packed();
        if timed {
            self.timed.entry(key).or_default().insert(chunk);
        } else if let Some(set) = self.timed.get_mut(&key) {
            set.remove(&chunk);
            if set.is_empty() {
                self.timed.remove(&key);
            }
        }
    }

    /// An ID represents the Canvas ticket type and identifier together. A
    /// duplicate refreshes its timeout and returns false. Zero means permanent.
    pub fn add(&mut self, chunk: ChunkPos, id: u64, level: u8, timeout_ticks: u64) -> bool {
        if level > MAX_TICKET_LEVEL {
            return false;
        }
        let tickets = self.sources.entry(chunk).or_default();
        let old = minimum(tickets);
        let replaced = tickets.insert((level, Some(id)), timeout_ticks);
        if level < old {
            self.pending.entry(chunk).or_insert(old);
        }
        if timeout_ticks > 0 {
            self.mark_timed(chunk, true);
        } else if replaced.is_some_and(|ticks| ticks > 0)
            && tickets.values().all(|&ticks| ticks == 0)
        {
            self.mark_timed(chunk, false);
        }
        replaced.is_none()
    }

    /// Like ChunkHolderManager.removeTicketAtLevel, preserve the old minimum
    /// until the next owner tick if this was the last ticket at that level.
    pub fn remove(&mut self, chunk: ChunkPos, id: u64, level: u8) -> bool {
        self.remove_ticket(chunk, id, level, true)
    }

    /// Release an explicit load without introducing an UNKNOWN ticket.
    pub fn remove_immediate(&mut self, chunk: ChunkPos, id: u64, level: u8) -> bool {
        self.remove_ticket(chunk, id, level, false)
    }

    fn remove_ticket(&mut self, chunk: ChunkPos, id: u64, level: u8, grace: bool) -> bool {
        let Some(tickets) = self.sources.get_mut(&chunk) else {
            return false;
        };
        let old = minimum(tickets);
        let Some(ticks) = tickets.remove(&(level, Some(id))) else {
            return false;
        };
        if old != minimum(tickets) {
            if grace {
                tickets.insert((old, None), 1);
                self.mark_timed(chunk, true);
                return true;
            }
            self.pending.entry(chunk).or_insert(old);
        }
        let untimed = ticks > 0 && tickets.values().all(|&ticks| ticks == 0);
        if tickets.is_empty() {
            self.sources.remove(&chunk);
        }
        if untimed {
            self.mark_timed(chunk, false);
        }
        true
    }

    /// Visit only the ticking owner's sections, including newly timed sources
    /// added while its handle was in flight.
    pub(crate) fn tick_sections(&mut self, sections: impl Iterator<Item = i64>) {
        if self.timed.is_empty() {
            return;
        }
        for section in sections {
            if let Some(set) = self.timed.get_mut(&section) {
                Self::expire(&mut self.sources, &mut self.pending, set, |_| true);
                if set.is_empty() {
                    self.timed.remove(&section);
                }
            }
        }
    }

    /// Advance selected timed sources in a standalone simulation. Returns
    /// the number of expired tickets, including UNKNOWN tickets.
    pub fn tick_where(&mut self, mut owns: impl FnMut(ChunkPos) -> bool) -> usize {
        let mut expired = 0;
        self.timed.retain(|_, set| {
            expired += Self::expire(&mut self.sources, &mut self.pending, set, &mut owns);
            !set.is_empty()
        });
        expired
    }

    fn expire(
        sources: &mut HashMap<ChunkPos, Tickets>,
        pending: &mut HashMap<ChunkPos, u8>,
        positions: &mut BTreeSet<ChunkPos>,
        mut owns: impl FnMut(ChunkPos) -> bool,
    ) -> usize {
        let mut expired = 0;
        positions.retain(|&chunk| {
            if !owns(chunk) {
                return true;
            }
            let tickets = sources.get_mut(&chunk).unwrap();
            let old = minimum(tickets);
            let mut still_timed = false;
            tickets.retain(|_, ticks| {
                if *ticks == 0 {
                    return true;
                }
                *ticks -= 1;
                if *ticks == 0 {
                    expired += 1;
                    return false;
                }
                still_timed = true;
                true
            });
            if minimum(tickets) != old {
                pending.entry(chunk).or_insert(old);
            }
            if tickets.is_empty() {
                sources.remove(&chunk);
            }
            still_timed
        });
        expired
    }

    /// Current minimum local ticket level, including pending edits.
    pub fn source_level(&self, chunk: ChunkPos) -> u8 {
        self.sources.get(&chunk).map_or(UNLOADED, minimum)
    }

    /// Last applied level, including influence from neighbouring sources.
    pub fn level(&self, chunk: ChunkPos) -> u8 {
        self.levels.get(&chunk).copied().unwrap_or(UNLOADED)
    }

    pub fn levels(&self) -> impl Iterator<Item = (ChunkPos, u8)> + '_ {
        self.levels.iter().map(|(&chunk, &level)| (chunk, level))
    }

    /// Propagate the batch and return one net change per affected chunk in
    /// coordinate order. Each of the eight neighbouring chunks costs one level.
    pub fn apply(&mut self) -> Vec<LevelChange> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let mut before = HashMap::new();
        let mut invalidate = Vec::new();
        let mut queues: [Vec<ChunkPos>; UNLOADED as usize] = std::array::from_fn(|_| Vec::new());
        for (&chunk, &old) in &self.pending {
            let new = self.source_level(chunk);
            if new > old {
                invalidate.push((chunk, old));
            } else if new < old {
                queues[new as usize].push(chunk);
            }
        }
        self.pending.clear();

        // Follow only outward paths that could have depended on a weakened
        // source. A surviving source at the same or better level stops a path.
        while let Some((chunk, old)) = invalidate.pop() {
            if self.level(chunk) != old || self.source_level(chunk) <= old {
                continue;
            }
            before.insert(chunk, old);
            self.levels.remove(&chunk);
            if old < MAX_TICKET_LEVEL {
                invalidate.extend(neighbours(chunk).map(|next| (next, old + 1)));
            }
        }

        // Reseed cleared positions from surviving local tickets and the stable
        // boundary. A cell may have lost only one of several equally good paths.
        for &chunk in before.keys() {
            let mut level = self.source_level(chunk);
            for next in neighbours(chunk) {
                level = level.min(self.level(next) + 1);
            }
            if level < UNLOADED {
                queues[level as usize].push(chunk);
            }
        }
        // Strongest first, so the first improvement at a position is final.
        for level in 0..=MAX_TICKET_LEVEL {
            while let Some(chunk) = queues[level as usize].pop() {
                let old = self.level(chunk);
                if old <= level {
                    continue;
                }
                before.entry(chunk).or_insert(old);
                self.levels.insert(chunk, level);
                if level < MAX_TICKET_LEVEL {
                    queues[level as usize + 1].extend(neighbours(chunk));
                }
            }
        }
        let mut changes: Vec<_> = before
            .into_iter()
            .filter_map(|(chunk, old_level)| {
                let new_level = self.level(chunk);
                (new_level != old_level).then_some(LevelChange {
                    chunk,
                    old_level,
                    new_level,
                })
            })
            .collect();
        changes.sort_unstable_by_key(|change| change.chunk);
        changes
    }
}

fn neighbours(chunk: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .map(move |(x, z)| ChunkPos::new(chunk.x.wrapping_add(x), chunk.z.wrapping_add(z)))
}

#[cfg(test)]
mod tests;
