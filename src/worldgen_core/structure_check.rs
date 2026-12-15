//! Chunk structure-start lookup, partial storage reads and generation caches.

use super::pieces::numeric;
use crate::{
    nbt::{Compound, Tag},
    region::ChunkPos,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, hash_map::Entry},
    hash::Hash,
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureCheckResult {
    StartPresent,
    StartNotPresent,
    ChunkLoadNeeded,
}

pub struct StructureScanContext<'a> {
    pub dimension: &'a str,
    pub level_stem: &'a str,
    pub generator: &'a str,
}

pub trait StructureCheckContext {
    type Error;

    /// Scans DataVersion and the legacy and current starts fields in the chunk.
    fn scan_chunk(&self, pos: ChunkPos) -> Result<Option<Compound>, Self::Error>;

    /// Upgrades the partial chunk tag after injecting the level and generator context.
    fn fix_chunk(
        &self,
        tag: Compound,
        version: i32,
        context: &StructureScanContext<'_>,
    ) -> Result<Compound, Self::Error>;

    fn is_registered(&self, structure: &str) -> bool;
    fn placement_allows(&self, pos: ChunkPos, structure: &str, seed: i64) -> bool;
    fn can_create_structure(&self, pos: ChunkPos, structure: &str, seed: i64) -> bool;
}

type Starts = HashMap<String, i32>;

struct BoundedMap<K, V> {
    limit: usize,
    next_sequence: u64,
    entries: HashMap<K, (u64, V)>,
    order: BTreeMap<u64, K>,
}

impl<K: Copy + Hash + Eq, V> BoundedMap<K, V> {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            next_sequence: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    fn get(&self, key: K) -> Option<&V> {
        self.entries.get(&key).map(|(_, value)| value)
    }

    fn insert(&mut self, key: K, value: V) {
        match self.entries.entry(key) {
            Entry::Occupied(mut entry) => entry.get_mut().1 = value,
            Entry::Vacant(entry) => {
                let sequence = self.next_sequence;
                self.next_sequence += 1;
                entry.insert((sequence, value));
                self.order.insert(sequence, key);
                if self.entries.len() > self.limit {
                    let (_, oldest) = self.order.pop_first().unwrap();
                    self.entries.remove(&oldest);
                }
            }
        }
    }

    fn remove(&mut self, key: K) {
        if let Some((sequence, _)) = self.entries.remove(&key) {
            self.order.remove(&sequence);
        }
    }
}

struct Cache {
    starts: BoundedMap<ChunkPos, Arc<Starts>>,
    generation: HashMap<String, BoundedMap<ChunkPos, bool>>,
    storage_misses: HashSet<ChunkPos>,
    empty_starts: Arc<Starts>,
}

pub struct StructureCheck<'a, C> {
    context: C,
    scan: StructureScanContext<'a>,
    seed: i64,
    cache: Mutex<Cache>,
}

impl<'a, C: StructureCheckContext> StructureCheck<'a, C> {
    const CHUNK_LIMIT: usize = 50 * 201 * 201;
    const MISS_LIMIT: usize = 131_072;

    pub fn new(context: C, scan: StructureScanContext<'a>, seed: i64) -> Self {
        Self {
            context,
            scan,
            seed,
            cache: Mutex::new(Cache {
                starts: BoundedMap::new(Self::CHUNK_LIMIT),
                generation: HashMap::new(),
                storage_misses: HashSet::new(),
                empty_starts: Arc::default(),
            }),
        }
    }

    pub fn check_start(
        &self,
        pos: ChunkPos,
        structure: &str,
        require_unreferenced: bool,
    ) -> StructureCheckResult {
        use StructureCheckResult::*;
        let Some(structure) = super::identifier(structure) else {
            return StartNotPresent;
        };
        let should_scan = {
            let cache = self
                .cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(starts) = cache.starts.get(pos) {
                return check_refs(starts, &structure, require_unreferenced);
            }
            !cache.storage_misses.contains(&pos)
        };
        if should_scan {
            let result = self.read_starts(pos);
            let mut cache = self.cache.lock().unwrap();
            if let Some(starts) = cache.starts.get(pos) {
                return check_refs(starts, &structure, require_unreferenced);
            }
            match result {
                Err(_) => return ChunkLoadNeeded,
                Ok(Some(starts)) => {
                    let result = check_refs(&starts, &structure, require_unreferenced);
                    Self::store_results(&mut cache, pos, starts);
                    return result;
                }
                Ok(None) => {
                    if cache.storage_misses.len() >= Self::MISS_LIMIT {
                        cache.storage_misses.clear();
                    }
                    cache.storage_misses.insert(pos);
                }
            }
        }
        if !self.context.placement_allows(pos, &structure, self.seed) {
            return StartNotPresent;
        }
        let cached_generation = |cache: &Cache| {
            cache
                .generation
                .get(&structure)
                .and_then(|checks| checks.get(pos))
                .copied()
        };
        {
            let cache = self
                .cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(starts) = cache.starts.get(pos) {
                return check_refs(starts, &structure, require_unreferenced);
            }
            if let Some(possible) = cached_generation(&cache) {
                return if possible {
                    ChunkLoadNeeded
                } else {
                    StartNotPresent
                };
            }
        }

        let possible = self
            .context
            .can_create_structure(pos, &structure, self.seed);
        let mut cache = self.cache.lock().unwrap();
        if let Some(starts) = cache.starts.get(pos) {
            return check_refs(starts, &structure, require_unreferenced);
        }
        cache
            .generation
            .entry(structure)
            .or_insert_with(|| BoundedMap::new(Self::CHUNK_LIMIT))
            .insert(pos, possible);
        if possible {
            ChunkLoadNeeded
        } else {
            StartNotPresent
        }
    }

    fn read_starts(&self, pos: ChunkPos) -> Result<Option<Starts>, C::Error> {
        let Some(tag) = self.context.scan_chunk(pos)? else {
            return Ok(None);
        };
        let version = numeric(tag.get("DataVersion")).unwrap_or(-1);
        let tag = self.context.fix_chunk(tag, version, &self.scan)?;
        let Some(Tag::Compound(structures)) = tag.get("structures") else {
            return Ok(None);
        };
        let Some(Tag::Compound(starts)) = structures.get("starts") else {
            return Ok(None);
        };
        Ok(Some(starts.iter().filter_map(|(key, value)| {
            let id = super::identifier(&key.to_string_lossy())?;
            let Tag::Compound(start) = value else { return None; };
            if !self.context.is_registered(&id)
                || matches!(start.get("id"), Some(Tag::String(id)) if id.to_string_lossy() == "INVALID")
            {
                return None;
            }
            Some((id, numeric(start.get("references")).unwrap_or(0)))
        }).collect()))
    }

    fn store_results(cache: &mut Cache, pos: ChunkPos, starts: Starts) {
        let stored = if starts.is_empty() {
            cache.empty_starts.clone()
        } else {
            Arc::new(starts)
        };
        cache.starts.insert(pos, stored);
        for checks in cache.generation.values_mut() {
            checks.remove(pos);
        }
        cache.storage_misses.remove(&pos);
    }

    /// An absent reference count represents an invalid structure start.
    pub fn on_structure_load<'b>(
        &self,
        pos: ChunkPos,
        starts: impl IntoIterator<Item = (&'b str, Option<i32>)>,
    ) {
        let starts = starts
            .into_iter()
            .filter_map(|(id, refs)| Some((super::identifier(id)?, refs?)))
            .collect();
        Self::store_results(&mut self.cache.lock().unwrap(), pos, starts);
    }

    pub fn increment_reference(&self, pos: ChunkPos, structure: &str) {
        if let Some(id) = super::identifier(structure) {
            let mut cache = self.cache.lock().unwrap();
            let mut counts = cache
                .starts
                .get(pos)
                .map_or_else(HashMap::new, |starts| (**starts).clone());
            let count = counts.entry(id).or_default();
            *count = count.wrapping_add(1);
            cache.starts.insert(pos, Arc::new(counts));
            cache.storage_misses.remove(&pos);
        }
    }
}

fn check_refs(
    starts: &Starts,
    structure: &str,
    require_unreferenced: bool,
) -> StructureCheckResult {
    let count = starts.get(structure).copied().unwrap_or(-1);
    if count == -1 || require_unreferenced && count != 0 {
        StructureCheckResult::StartNotPresent
    } else {
        StructureCheckResult::StartPresent
    }
}
