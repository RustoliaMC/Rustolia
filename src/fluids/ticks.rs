use super::{FluidKind, Pos};
use crate::chunk::{ChunkData, DATA_VERSION};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::region::ChunkPos;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;

/// SavedTick's delay is signed and relative to the save time. A negative
/// delay is an overdue request in a chunk which could not yet tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidTick {
    pub pos: Pos,
    pub kind: FluidKind,
    pub delay: i32,
    pub priority: i8,
}

fn chunk(pos: Pos) -> ChunkPos {
    ChunkPos::new(pos[0] >> 4, pos[2] >> 4)
}

impl FluidTick {
    pub fn new(pos: Pos, kind: FluidKind, delay: i32) -> Self {
        Self {
            pos,
            kind,
            delay,
            priority: 0,
        }
    }
    pub fn chunk(self) -> ChunkPos {
        chunk(self.pos)
    }
    pub(crate) fn read(entry: &Compound) -> io::Result<Self> {
        let int = |name: &str| match entry.get(name) {
            Some(&Tag::Int(i)) => Ok(i),
            _ => Err(invalid("invalid saved fluid tick integer")),
        };
        let Some(Tag::String(name)) = entry.get("i") else {
            return Err(invalid("missing scheduled fluid"));
        };
        let kind = FluidKind::from_name(&name.to_string_lossy())
            .ok_or_else(|| invalid("unknown scheduled fluid"))?;
        Ok(Self {
            pos: [int("x")?, int("y")?, int("z")?],
            kind,
            delay: int("t")?,
            priority: int("p")?.clamp(-3, 3) as i8,
        })
    }
    fn write(&self, mut entry: Compound) -> Tag {
        let [x, y, z] = self.pos;
        entry.insert("i", Tag::String(self.kind.name().into()));
        for (k, n) in [
            ("x", x),
            ("y", y),
            ("z", z),
            ("t", self.delay),
            ("p", i32::from(self.priority)),
        ] {
            entry.insert(k, Tag::Int(n));
        }
        Tag::Compound(entry)
    }
}

// ScheduledTick.DRAIN_ORDER. Position and kind are tie-breakers only across
// chunks unpacked with the same negative sub-tick order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Pending {
    at: i64,
    priority: i8,
    order: i64,
    pos: Pos,
    kind: FluidKind,
}
impl Pending {
    fn key(self) -> (Pos, FluidKind) {
        (self.pos, self.kind)
    }
    fn relative(self, now: i64) -> FluidTick {
        FluidTick {
            pos: self.pos,
            kind: self.kind,
            priority: self.priority,
            delay: self.at.wrapping_sub(now) as i32,
        }
    }
}

/// Owner-local LevelChunkTicks. A queue can hold one or several chunks.
/// Only the first request for a position and an exact fluid is retained.
#[derive(Clone, Default, Debug)]
pub struct FluidTicks {
    // Saved delays stay relative until the first startTickingChunk. Their
    // keys still participate in duplicate detection while registered.
    pending: HashMap<ChunkPos, Vec<FluidTick>>,
    queue: BTreeSet<Pending>,
    keys: HashSet<(Pos, FluidKind)>,
    next_order: i64,
    extras: HashMap<(Pos, FluidKind), Compound>,
    dirty: HashSet<ChunkPos>,
    saved: HashMap<ChunkPos, i64>,
}
impl FluidTicks {
    pub fn len(&self) -> usize {
        self.keys.len()
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
    pub fn next_due(&self) -> Option<i64> {
        self.queue.first().map(|p| p.at)
    }
    pub fn contains(&self, pos: Pos, kind: FluidKind) -> bool {
        self.keys.contains(&(pos, kind))
    }
    pub fn is_dirty(&self, now: i64) -> bool {
        !self.dirty.is_empty() || self.saved.values().any(|&at| at != now)
    }
    pub fn chunk_dirty(&self, pos: ChunkPos, now: i64) -> bool {
        self.dirty.contains(&pos) || self.saved.get(&pos).is_some_and(|&at| at != now)
    }
    fn insert_reserved(&mut self, now: i64, tick: FluidTick, order: i64) {
        self.queue.insert(Pending {
            at: now.wrapping_add(i64::from(tick.delay)),
            priority: tick.priority.clamp(-3, 3),
            order,
            pos: tick.pos,
            kind: tick.kind,
        });
    }
    pub fn schedule(&mut self, now: i64, tick: FluidTick) -> bool {
        self.schedule_ordered(now, tick, self.next_order)
    }
    /// The live world shares the insertion counter across chunk queues.
    pub(crate) fn schedule_ordered(&mut self, now: i64, tick: FluidTick, order: i64) -> bool {
        if !self.keys.insert((tick.pos, tick.kind)) {
            return false;
        }
        self.insert_reserved(now, tick, order);
        self.next_order = order.wrapping_add(1);
        self.dirty.insert(tick.chunk());
        true
    }
    /// A chunk competes with its first due tick only. Its later entries
    /// may have higher priority but cannot bypass this head.
    pub(crate) fn due_order(&self, now: i64) -> Option<(i32, i64)> {
        let tick = self.queue.first()?;
        (tick.at <= now).then_some((tick.priority.into(), tick.order))
    }
    pub(crate) fn pop_due(&mut self, now: i64) -> Option<FluidTick> {
        self.due_order(now)?;
        let p = self.queue.pop_first()?;
        Some(self.detach(p, now))
    }
    fn detach(&mut self, p: Pending, now: i64) -> FluidTick {
        self.keys.remove(&p.key());
        self.extras.remove(&p.key());
        self.dirty.insert(chunk(p.pos));
        p.relative(now)
    }
    pub fn drain_due(&mut self, now: i64, limit: usize) -> Vec<FluidTick> {
        self.drain_due_where(now, limit, |_| true)
    }
    /// Tickets that are not yet ticking remain at their original deadline.
    pub fn drain_due_where(
        &mut self,
        now: i64,
        limit: usize,
        mut active: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<FluidTick> {
        let due = self
            .queue
            .iter()
            .take_while(|p| p.at <= now)
            .filter(|p| active(chunk(p.pos)))
            .take(limit)
            .copied()
            .collect::<Vec<_>>();
        let mut result = Vec::with_capacity(due.len());
        for p in due {
            self.queue.remove(&p);
            result.push(self.detach(p, now));
        }
        result
    }
    /// Shift trigger times and saved timestamps when region clocks merge.
    pub fn offset_ticks(&mut self, delta: i64) {
        if delta != 0 {
            self.queue = std::mem::take(&mut self.queue)
                .into_iter()
                .map(|mut p| {
                    p.at = p.at.wrapping_add(delta);
                    p
                })
                .collect();
            for at in self.saved.values_mut() {
                *at = at.wrapping_add(delta);
            }
        }
    }
    /// Decode everything before changing the queue. Refuse to overwrite an
    /// existing chunk's work, including a dirty but newly empty queue.
    pub fn load_chunk(&mut self, data: &ChunkData, now: i64) -> io::Result<()> {
        self.register_chunk(data)?;
        self.unpack(data.pos(), now);
        Ok(())
    }
    pub(crate) fn register_chunk(&mut self, data: &ChunkData) -> io::Result<()> {
        let cell = data.pos();
        if data.data_version() != DATA_VERSION
            || self.dirty.contains(&cell)
            || self.saved.contains_key(&cell)
            || self.pending.contains_key(&cell)
        {
            return Err(invalid("incompatible or already loaded fluid ticks"));
        }
        let raw = data.fluid_ticks().map_err(io::Error::other)?;
        let mut pending = Vec::with_capacity(raw.len());
        let mut seen = HashSet::new();
        for tag in raw {
            let Tag::Compound(entry) = tag else {
                return Err(invalid("expected a fluid tick compound"));
            };
            let tick = FluidTick::read(entry)?;
            if tick.chunk() != cell || !seen.insert((tick.pos, tick.kind)) {
                return Err(invalid("misplaced or duplicate saved fluid tick"));
            }
            pending.push(tick);
        }
        for (tick, tag) in pending.iter().zip(raw) {
            self.keys.insert((tick.pos, tick.kind));
            if let Tag::Compound(entry) = tag
                && entry.len() > 6
            {
                self.extras.insert((tick.pos, tick.kind), entry.clone());
            }
        }
        if !pending.is_empty() {
            self.pending.insert(cell, pending);
        }
        Ok(())
    }
    pub(crate) fn unpack(&mut self, cell: ChunkPos, now: i64) {
        let Some(pending) = self.pending.remove(&cell) else {
            return;
        };
        self.saved.insert(cell, now);
        let first = -(pending.len() as i64);
        for (i, tick) in pending.into_iter().enumerate() {
            self.insert_reserved(now, tick, first + i as i64);
        }
    }
    /// Pack in original sub-tick order, independent of due date. This also
    /// serializes an empty queue after its last tick has run.
    pub fn save_chunk(&mut self, data: &mut ChunkData, now: i64) -> io::Result<()> {
        if data.data_version() != DATA_VERSION {
            return Err(invalid("incompatible fluid tick version"));
        }
        let cell = data.pos();
        let mut live = self
            .queue
            .iter()
            .filter(|p| chunk(p.pos) == cell)
            .collect::<Vec<_>>();
        live.sort_by_key(|p| p.order);
        if live.is_empty() {
            self.saved.remove(&cell);
        } else {
            self.saved.insert(cell, now);
        }
        let entries = self
            .pending
            .get(&cell)
            .into_iter()
            .flatten()
            .copied()
            .chain(live.into_iter().map(|p| p.relative(now)))
            .map(|tick| {
                tick.write(
                    self.extras
                        .get(&(tick.pos, tick.kind))
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .collect();
        data.set_fluid_ticks(entries);
        self.dirty.remove(&cell);
        Ok(())
    }
}
