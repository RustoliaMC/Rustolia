//! Single-world ownership and topology from Canvas's `ThreadedRegionizer`
//! (minecraft-patches/base/0004-Region-Threading.patch).
//!
//! The coordinator serializes topology edits. Between `begin_tick` and
//! `end_tick`, a region's section ownership is fixed, even when new chunks
//! load beside it. Adjacent regions wait to merge until the owner releases.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

mod order;
pub use order::{ChunkOrder, DeadlineOrder};

pub type RegionId = u64;
static NEXT_REGION_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionState {
    Ready,
    Ticking,
    Transient,
    Dead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkBounds {
    pub min: ChunkPos,
    pub max: ChunkPos,
}

impl ChunkBounds {
    /// Inclusive bounds of loaded chunks. Empty buffer sections are excluded.
    pub fn enclosing(mut chunks: impl Iterator<Item = ChunkPos>) -> Option<Self> {
        let first = chunks.next()?;
        Some(chunks.fold(
            Self {
                min: first,
                max: first,
            },
            |bounds, chunk| Self {
                min: ChunkPos::new(bounds.min.x.min(chunk.x), bounds.min.z.min(chunk.z)),
                max: ChunkPos::new(bounds.max.x.max(chunk.x), bounds.max.z.max(chunk.z)),
            },
        ))
    }
}

/// Read-only view of one live region under the caller's topology borrow.
#[derive(Clone, Copy, Debug)]
pub struct ThreadedRegion<'a> {
    map: &'a Regionizer,
    id: RegionId,
}

impl ThreadedRegion<'_> {
    pub fn id(&self) -> RegionId {
        self.id
    }

    pub fn state(&self) -> RegionState {
        self.map.state(self.id)
    }

    pub fn section_keys(&self) -> impl Iterator<Item = i64> + '_ {
        self.map.section_keys(self.id)
    }

    pub fn chunks(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.map.chunks(self.id)
    }

    pub fn owns(&self, chunk: ChunkPos) -> bool {
        self.map.owner(chunk) == Some(self.id)
    }

    pub fn center_section(&self) -> Option<i64> {
        upper_median(self.section_keys().map(ChunkPos::from_packed)).map(ChunkPos::packed)
    }

    pub fn center_chunk(&self) -> Option<ChunkPos> {
        self.map.center_chunk(self.id)
    }

    pub fn chunk_bounds(&self) -> Option<ChunkBounds> {
        ChunkBounds::enclosing(self.chunks())
    }

    pub fn dead_section_fraction(&self) -> f64 {
        self.map.dead_section_fraction(self.id).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Canvas uses the low 32 bits for X and the high 32 bits for Z.
    pub const fn packed(self) -> i64 {
        ((self.z as i64) << 32) | (self.x as u32 as i64)
    }

    pub const fn from_packed(key: i64) -> Self {
        Self::new(key as i32, (key >> 32) as i32)
    }
}

/// Merges and splits include all retired and replacement IDs. They do not
/// emit additional Created/Destroyed events. Query the updated map to route
/// chunk-local data to the appropriate child after a split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegionChange {
    /// Query state before scheduling. A new region may already be transient.
    Created(RegionId),
    /// An existing handle became transient and must be descheduled.
    Inactive(RegionId),
    Merged {
        from: RegionId,
        into: RegionId,
    },
    Split {
        from: RegionId,
        into: Vec<RegionId>,
    },
    Destroyed(RegionId),
}

/// Synchronous hooks around topology changes, with the same section ownership
/// boundaries as Canvas's preMerge/preSplit and region-data migration callbacks.
/// Hooks run inside the topology edit and must return promptly without panicking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionLineage<'a> {
    BeforeMerge {
        from: RegionId,
        into: RegionId,
    },
    Merged {
        from: RegionId,
        into: RegionId,
    },
    BeforeSplit {
        from: RegionId,
        into: &'a [RegionId],
    },
    Split {
        from: RegionId,
        into: &'a [RegionId],
    },
}

type LineageCallback<'a> = dyn FnMut(&Regionizer, RegionLineage<'_>) + 'a;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionError {
    Stopped,
    DuplicateChunk(ChunkPos),
    MissingChunk(ChunkPos),
    UnknownRegion(RegionId),
    TransientRegion(RegionId),
    NotTicking(RegionId),
}

impl fmt::Display for RegionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => f.write_str("executor has stopped"),
            Self::DuplicateChunk(p) => write!(f, "chunk ({}, {}) already loaded", p.x, p.z),
            Self::MissingChunk(p) => write!(f, "chunk ({}, {}) not loaded", p.x, p.z),
            Self::UnknownRegion(id) => write!(f, "unknown region {id}"),
            Self::TransientRegion(id) => write!(f, "region {id} is waiting for a merge"),
            Self::NotTicking(id) => write!(f, "region {id} has no tick to release"),
        }
    }
}

impl std::error::Error for RegionError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SectionPos(i32, i32);

impl SectionPos {
    fn packed(self) -> i64 {
        ChunkPos::new(self.0, self.1).packed()
    }

    fn square(self, radius: i32) -> impl Iterator<Item = Self> {
        (-radius..=radius).flat_map(move |dx| {
            (-radius..=radius).map(move |dz| Self(self.0.wrapping_add(dx), self.1.wrapping_add(dz)))
        })
    }
}

#[derive(Debug)]
struct Section {
    owner: RegionId,
    chunks: BTreeSet<ChunkPos>,
    /// Number of occupied sections in the creation radius, including
    /// ourselves. Zero means dead, pending cleanup on release.
    coverage: usize,
}

#[derive(Debug, Default)]
struct Region {
    sections: BTreeSet<SectionPos>,
    dead: usize,
    ticking: bool,
    /// Each edge connects a transient source to a ticking target. Canvas
    /// calls these sets mergeIntoLater and expectingMergeFrom respectively.
    /// No region can be both a source and a target between coordinator edits.
    pending: BTreeSet<RegionId>,
}

impl Region {
    fn state(&self) -> RegionState {
        if self.ticking {
            RegionState::Ticking
        } else if self.pending.is_empty() {
            RegionState::Ready
        } else {
            RegionState::Transient
        }
    }
}

#[derive(Debug)]
pub struct Regionizer {
    shift: u32,
    create_radius: i32,
    min_recalc: usize,
    sections: BTreeMap<SectionPos, Section>,
    regions: BTreeMap<RegionId, Region>,
}

impl Default for Regionizer {
    fn default() -> Self {
        // GlobalConfiguration.ThreadedRegions.gridExponent (paper-patches/base/0002).
        Self::new(4)
    }
}

impl Regionizer {
    /// Uses TickRegions.init's exponent clamp and ServerLevel's section
    /// size, recalculation threshold, and buffer radius.
    pub fn new(grid_exponent: i32) -> Self {
        let shift = grid_exponent.clamp(0, 31) as u32;
        Self {
            shift,
            create_radius: (8 >> shift).max(1),
            min_recalc: ((8 * 16 * 16_u64) >> (2 * shift)).max(2) as usize,
            sections: BTreeMap::new(),
            regions: BTreeMap::new(),
        }
    }

    pub fn empty_section_create_radius(&self) -> i32 {
        self.create_radius
    }

    pub fn section_shift(&self) -> u32 {
        self.shift
    }

    fn section(&self, chunk: ChunkPos) -> SectionPos {
        SectionPos(chunk.x >> self.shift, chunk.z >> self.shift)
    }

    pub fn section_key(&self, chunk: ChunkPos) -> i64 {
        self.section(chunk).packed()
    }

    /// Location scheduler tickets are held at the lowest chunk in each section.
    pub fn section_origin(&self, chunk: ChunkPos) -> ChunkPos {
        let SectionPos(x, z) = self.section(chunk);
        ChunkPos::new(x << self.shift, z << self.shift)
    }

    pub fn region_ids(&self) -> impl ExactSizeIterator<Item = RegionId> + '_ {
        self.regions.keys().copied()
    }

    pub fn region(&self, id: RegionId) -> Option<ThreadedRegion<'_>> {
        self.regions
            .contains_key(&id)
            .then_some(ThreadedRegion { map: self, id })
    }

    /// IDs are never reused. Unknown or retired IDs report Dead.
    pub fn state(&self, id: RegionId) -> RegionState {
        self.regions
            .get(&id)
            .map_or(RegionState::Dead, Region::state)
    }

    /// Claim a ready region. Only the successful caller should release it.
    pub fn begin_tick(&mut self, id: RegionId) -> Result<bool, RegionError> {
        self.try_begin_tick(id, || false)
    }

    /// Check the abort predicate only when the region could be claimed.
    pub fn try_begin_tick(
        &mut self,
        id: RegionId,
        abort: impl FnOnce() -> bool,
    ) -> Result<bool, RegionError> {
        let region = self
            .regions
            .get_mut(&id)
            .ok_or(RegionError::UnknownRegion(id))?;
        if region.state() != RegionState::Ready || abort() {
            return Ok(false);
        }
        region.ticking = true;
        Ok(true)
    }

    /// Includes empty buffer sections and dead sections awaiting reclamation.
    pub fn owner(&self, chunk: ChunkPos) -> Option<RegionId> {
        self.sections.get(&self.section(chunk)).map(|s| s.owner)
    }

    pub fn contains_chunk(&self, chunk: ChunkPos) -> bool {
        self.sections
            .get(&self.section(chunk))
            .is_some_and(|s| s.chunks.contains(&chunk))
    }

    fn owned_sections(&self, id: RegionId) -> impl Iterator<Item = &SectionPos> {
        self.regions.get(&id).into_iter().flat_map(|r| &r.sections)
    }

    /// Matches ThreadedRegion.getOwnedSections, including empty sections.
    pub fn section_keys(&self, id: RegionId) -> impl Iterator<Item = i64> + '_ {
        self.owned_sections(id).map(|p| p.packed())
    }

    pub fn chunks(&self, id: RegionId) -> impl Iterator<Item = ChunkPos> + '_ {
        self.owned_sections(id)
            .flat_map(|p| self.sections[p].chunks.iter().copied())
    }

    /// Canvas picks the upper median in Z, then X order.
    pub fn center_chunk(&self, id: RegionId) -> Option<ChunkPos> {
        upper_median(self.chunks(id))
    }

    pub fn dead_section_fraction(&self, id: RegionId) -> Option<f64> {
        self.regions
            .get(&id)
            .map(|r| r.dead as f64 / r.sections.len() as f64)
    }

    pub fn add_chunk(&mut self, chunk: ChunkPos) -> Result<Vec<RegionChange>, RegionError> {
        self.add_chunk_inner(chunk, None)
    }

    pub fn add_chunk_with_lineage(
        &mut self,
        chunk: ChunkPos,
        mut lineage: impl FnMut(&Regionizer, RegionLineage<'_>),
    ) -> Result<Vec<RegionChange>, RegionError> {
        self.add_chunk_inner(chunk, Some(&mut lineage))
    }

    fn add_chunk_inner(
        &mut self,
        chunk: ChunkPos,
        lineage: Option<&mut LineageCallback<'_>>,
    ) -> Result<Vec<RegionChange>, RegionError> {
        let center = self.section(chunk);
        if let Some(section) = self
            .sections
            .get_mut(&center)
            .filter(|s| !s.chunks.is_empty())
        {
            if !section.chunks.insert(chunk) {
                return Err(RegionError::DuplicateChunk(chunk));
            }
            // The buffer already exists for this occupied section.
            return Ok(Vec::new());
        }

        // An existing buffer may straddle several owners during a tick.
        // Update each section's actual owner, even if no new sections appear.
        let mut missing = Vec::new();
        for p in center.square(self.create_radius) {
            if let Some(section) = self.sections.get_mut(&p) {
                if section.coverage == 0 {
                    self.regions.get_mut(&section.owner).unwrap().dead -= 1;
                }
                section.coverage += 1;
            } else {
                missing.push(p);
            }
        }
        let changes = if missing.is_empty() {
            self.sections.get_mut(&center).unwrap().chunks.insert(chunk);
            Vec::new()
        } else {
            self.assign_sections(chunk, center, missing, lineage)
        };
        Ok(changes)
    }

    fn assign_sections(
        &mut self,
        chunk: ChunkPos,
        center: SectionPos,
        missing: Vec<SectionPos>,
        mut lineage: Option<&mut LineageCallback<'_>>,
    ) -> Vec<RegionChange> {
        // ServerLevel sets merge radius to one. Include existing buffers
        // in the search, even if they have only dead sections remaining.
        let nearby: BTreeSet<_> = center
            .square(self.create_radius + 1)
            .filter(|p| *p != center)
            .filter_map(|p| self.sections.get(&p).map(|s| s.owner))
            .collect();
        let mut changes = Vec::new();
        // Canvas takes any unlocked neighbour. Pick the oldest for repeatability.
        let existing = nearby.iter().copied().find(|id| !self.regions[id].ticking);
        let was_ready = existing.is_some_and(|id| self.state(id) == RegionState::Ready);
        let into = existing.unwrap_or_else(|| {
            let id = NEXT_REGION_ID.fetch_add(1, Ordering::Relaxed);
            self.regions.insert(id, Region::default());
            changes.push(RegionChange::Created(id));
            id
        });
        let region = self.regions.get_mut(&into).unwrap();
        for p in missing {
            region.sections.insert(p);
            self.sections.insert(
                p,
                Section {
                    owner: into,
                    chunks: BTreeSet::new(),
                    coverage: 1,
                },
            );
        }
        self.sections.get_mut(&center).unwrap().chunks.insert(chunk);
        for other in nearby {
            if self.regions[&other].ticking {
                self.defer_merge(into, other);
            } else if other != into {
                changes.push(self.merge(other, into, &mut lineage));
            }
        }
        if was_ready && self.state(into) == RegionState::Transient {
            changes.push(RegionChange::Inactive(into));
        }
        changes
    }

    fn defer_merge(&mut self, from: RegionId, into: RegionId) {
        debug_assert!(!self.regions[&from].ticking && self.regions[&into].ticking);
        self.regions.get_mut(&from).unwrap().pending.insert(into);
        self.regions.get_mut(&into).unwrap().pending.insert(from);
    }

    fn merge(
        &mut self,
        from: RegionId,
        into: RegionId,
        lineage: &mut Option<&mut LineageCallback<'_>>,
    ) -> RegionChange {
        if let Some(notify) = lineage {
            notify(self, RegionLineage::BeforeMerge { from, into });
        }
        let source = self.regions.remove(&from).unwrap();
        debug_assert!(!source.ticking);
        let target = self.regions.get_mut(&into).unwrap();
        for p in source.sections {
            self.sections.get_mut(&p).unwrap().owner = into;
            target.sections.insert(p);
        }
        target.dead += source.dead;
        // Forward every outstanding request to the survivor. The releasing
        // region already took its incoming set before starting these merges.
        for peer in source.pending {
            if peer != into {
                self.regions.get_mut(&peer).unwrap().pending.remove(&from);
                self.defer_merge(into, peer);
            }
        }
        if let Some(notify) = lineage {
            notify(self, RegionLineage::Merged { from, into });
        }
        RegionChange::Merged { from, into }
    }

    /// Dropping the last chunk in a section releases its buffer. Sections
    /// that become dead stay mapped until a qualifying tick boundary.
    pub fn remove_chunk(&mut self, chunk: ChunkPos) -> Result<(), RegionError> {
        let center = self.section(chunk);
        let section = self
            .sections
            .get_mut(&center)
            .ok_or(RegionError::MissingChunk(chunk))?;
        if !section.chunks.remove(&chunk) {
            return Err(RegionError::MissingChunk(chunk));
        }
        if section.chunks.is_empty() {
            for p in center.square(self.create_radius) {
                let neighbour = self.sections.get_mut(&p).unwrap();
                neighbour.coverage -= 1;
                if neighbour.coverage == 0 {
                    self.regions.get_mut(&neighbour.owner).unwrap().dead += 1;
                }
            }
        }
        Ok(())
    }

    /// Release a ticking region, or perform a single-step tick on a ready
    /// region. Apply changes in order: a release can merge several regions
    /// before becoming transient, splitting, or retiring.
    pub fn end_tick(&mut self, id: RegionId) -> Result<Vec<RegionChange>, RegionError> {
        self.end_tick_inner(id, None)
    }

    fn end_tick_inner(
        &mut self,
        id: RegionId,
        mut lineage: Option<&mut LineageCallback<'_>>,
    ) -> Result<Vec<RegionChange>, RegionError> {
        let region = self
            .regions
            .get_mut(&id)
            .ok_or(RegionError::UnknownRegion(id))?;
        if region.state() == RegionState::Transient {
            return Err(RegionError::TransientRegion(id));
        }
        region.ticking = false;
        let incoming = std::mem::take(&mut region.pending);
        let force_recalc = !incoming.is_empty();
        let mut changes = Vec::new();
        for from in incoming {
            changes.push(self.merge(from, id, &mut lineage));
        }

        let region = self.regions.get_mut(&id).unwrap();
        if !region.pending.is_empty() {
            // Another ticking owner will perform cleanup on final release.
            changes.push(RegionChange::Inactive(id));
            return Ok(changes);
        }

        // Deferred merges and fully dead regions bypass the normal thresholds.
        let total = region.sections.len();
        if region.dead == 0
            || (!force_recalc
                && region.dead < total
                && (total < self.min_recalc || region.dead * 6 < total))
        {
            return Ok(changes);
        }
        region.sections.retain(|p| {
            if self.sections[p].coverage == 0 {
                self.sections.remove(p);
                return false;
            }
            true
        });
        region.dead = 0;
        if region.sections.is_empty() {
            self.regions.remove(&id);
            changes.push(RegionChange::Destroyed(id));
            return Ok(changes);
        }

        // For splits, Canvas searches at max(merge radius, creation radius).
        let sections = if lineage.is_some() {
            region.sections.clone()
        } else {
            std::mem::take(&mut region.sections)
        };
        let mut parts = components(sections, self.create_radius);
        if parts.len() == 1 {
            region.sections = parts.pop().unwrap();
            return Ok(changes);
        }
        let into: Vec<_> = (0..parts.len())
            .map(|_| NEXT_REGION_ID.fetch_add(1, Ordering::Relaxed))
            .collect();
        if let Some(notify) = &mut lineage {
            notify(
                self,
                RegionLineage::BeforeSplit {
                    from: id,
                    into: &into,
                },
            );
        }
        self.regions.remove(&id);
        for (sections, &child) in parts.into_iter().zip(&into) {
            for p in &sections {
                self.sections.get_mut(p).unwrap().owner = child;
            }
            self.regions.insert(
                child,
                Region {
                    sections,
                    ..Region::default()
                },
            );
        }
        if let Some(notify) = &mut lineage {
            notify(
                self,
                RegionLineage::Split {
                    from: id,
                    into: &into,
                },
            );
        }
        changes.push(RegionChange::Split { from: id, into });
        Ok(changes)
    }

    /// Canvas's strict release operation. A release can retire the original ID.
    pub fn release_tick(&mut self, id: RegionId) -> Result<Vec<RegionChange>, RegionError> {
        self.release_tick_inner(id, None)
    }

    pub fn release_tick_with_lineage(
        &mut self,
        id: RegionId,
        mut lineage: impl FnMut(&Regionizer, RegionLineage<'_>),
    ) -> Result<Vec<RegionChange>, RegionError> {
        self.release_tick_inner(id, Some(&mut lineage))
    }

    fn release_tick_inner(
        &mut self,
        id: RegionId,
        lineage: Option<&mut LineageCallback<'_>>,
    ) -> Result<Vec<RegionChange>, RegionError> {
        match self.state(id) {
            RegionState::Ticking => self.end_tick_inner(id, lineage),
            RegionState::Dead => Err(RegionError::UnknownRegion(id)),
            _ => Err(RegionError::NotTicking(id)),
        }
    }
}

fn upper_median(chunks: impl Iterator<Item = ChunkPos>) -> Option<ChunkPos> {
    let mut chunks: Vec<_> = chunks.collect();
    if chunks.is_empty() {
        return None;
    }
    let middle = chunks.len() / 2;
    let (_, center, _) = chunks.select_nth_unstable_by_key(middle, |c| (c.z, c.x));
    Some(*center)
}

fn components(mut remaining: BTreeSet<SectionPos>, radius: i32) -> Vec<BTreeSet<SectionPos>> {
    let mut parts = Vec::new();
    while let Some(start) = remaining.pop_first() {
        let mut part = BTreeSet::new();
        let mut pending = vec![start];
        while let Some(p) = pending.pop() {
            part.insert(p);
            pending.extend(p.square(radius).filter(|n| remaining.remove(n)));
        }
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests;
