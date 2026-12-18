use super::{BlockPos, lock};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, Weak};

pub trait CountedBlock {
    fn is_air(&self) -> bool;
    fn randomly_ticks(&self) -> bool;
    fn has_fluid(&self) -> bool;
    fn fluid_randomly_ticks(&self) -> bool;
    fn special_collision(&self) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockCountingEntry<'a, T> {
    pub count: usize,
    pub state: &'a T,
    pub coords: Option<Vec<u16>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitStorageError {
    Layout,
    Index,
    Value,
    MissingPaletteEntry(u32),
}

pub trait BlockCountingBitStorage {
    fn count_blocks<'a, T: CountedBlock>(
        &self,
        palette: &'a [T],
    ) -> Result<Vec<BlockCountingEntry<'a, T>>, BitStorageError>;
}

#[derive(Debug, Clone)]
pub struct BitStorage {
    bits: u8,
    size: usize,
    words: Vec<u64>,
}

impl BitStorage {
    pub fn new(bits: u8, size: usize, words: Vec<u64>) -> Result<Self, BitStorageError> {
        let word_count = match bits {
            0 => 0,
            1..=32 => size.div_ceil(64 / usize::from(bits)),
            _ => return Err(BitStorageError::Layout),
        };
        if size > usize::from(u16::MAX) + 1 || words.len() != word_count {
            return Err(BitStorageError::Layout);
        }
        Ok(Self { bits, size, words })
    }
    fn slot(&self, index: usize) -> (usize, usize, u64) {
        let per_word = 64 / usize::from(self.bits);
        (
            index / per_word,
            (index % per_word) * usize::from(self.bits),
            (1u64 << self.bits) - 1,
        )
    }
    pub fn get(&self, index: usize) -> Option<u32> {
        if index >= self.size {
            return None;
        }
        if self.bits == 0 {
            return Some(0);
        }
        let (word, shift, mask) = self.slot(index);
        Some(((self.words.get(word)? >> shift) & mask) as u32)
    }
    pub fn set(&mut self, index: usize, value: u32) -> Result<u32, BitStorageError> {
        let previous = self.get(index).ok_or(BitStorageError::Index)?;
        if u64::from(value) >= (1u64 << self.bits) {
            return Err(BitStorageError::Value);
        }
        if self.bits != 0 {
            let (word, shift, mask) = self.slot(index);
            let word = self.words.get_mut(word).ok_or(BitStorageError::Layout)?;
            *word = (*word & !(mask << shift)) | (u64::from(value) << shift);
        }
        Ok(previous)
    }
}

impl BlockCountingBitStorage for BitStorage {
    fn count_blocks<'a, T: CountedBlock>(
        &self,
        palette: &'a [T],
    ) -> Result<Vec<BlockCountingEntry<'a, T>>, BitStorageError> {
        if self.bits == 0 {
            let state = palette
                .first()
                .ok_or(BitStorageError::MissingPaletteEntry(0))?;
            return Ok(vec![BlockCountingEntry {
                count: self.size,
                state,
                coords: state
                    .randomly_ticks()
                    .then(|| (0..self.size).map(|i| i as u16).collect()),
            }]);
        }
        let mut by_id = HashMap::new();
        let mut entries = Vec::new();
        for index in 0..self.size {
            let id = self.get(index).ok_or(BitStorageError::Index)?;
            let entry = match by_id.entry(id) {
                std::collections::hash_map::Entry::Occupied(slot) => {
                    let entry: &mut BlockCountingEntry<'_, T> = &mut entries[*slot.get()];
                    entry
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    let state = palette
                        .get(id as usize)
                        .ok_or(BitStorageError::MissingPaletteEntry(id))?;
                    slot.insert(entries.len());
                    entries.push(BlockCountingEntry {
                        count: 0,
                        state,
                        coords: state.randomly_ticks().then(Vec::new),
                    });
                    entries.last_mut().ok_or(BitStorageError::Layout)?
                }
            };
            entry.count += 1;
            if let Some(coords) = &mut entry.coords {
                coords.push(index as u16);
            }
        }
        Ok(entries)
    }
}

pub trait BlockCountingChunkSection {
    fn has_special_colliding_blocks(&self) -> bool;
    fn ticking_block_list(&self) -> &[u16];
}

#[derive(Debug, Default)]
pub struct SectionCounts {
    pub non_empty: usize,
    pub fluids: usize,
    pub ticking_fluids: usize,
    pub special_colliding: usize,
    ticking_blocks: Vec<u16>,
}
impl SectionCounts {
    pub fn recalculate<T: CountedBlock>(
        storage: &BitStorage,
        palette: &[T],
    ) -> Result<Self, BitStorageError> {
        let mut result = Self::default();
        for entry in storage.count_blocks(palette)? {
            if entry.state.is_air() {
                continue;
            }
            result.non_empty += entry.count;
            if entry.state.special_collision() {
                result.special_colliding += entry.count;
            }
            if let Some(coords) = entry.coords {
                result.ticking_blocks.extend(coords);
            }
            if entry.state.has_fluid() {
                result.fluids += entry.count;
                if entry.state.fluid_randomly_ticks() {
                    result.ticking_fluids += entry.count;
                }
            }
        }
        Ok(result)
    }
    pub fn update<T: CountedBlock>(
        &mut self,
        index: u16,
        old: &T,
        new: &T,
        client: bool,
    ) -> Result<(), BitStorageError> {
        if index >= 4096 {
            return Err(BitStorageError::Index);
        }
        fn adjust(count: &mut usize, old: bool, new: bool) {
            match (old, new) {
                (true, false) => *count = count.saturating_sub(1),
                (false, true) => *count = count.saturating_add(1),
                _ => {}
            }
        }
        adjust(&mut self.non_empty, !old.is_air(), !new.is_air());
        adjust(
            &mut self.fluids,
            !old.is_air() && old.has_fluid(),
            !new.is_air() && new.has_fluid(),
        );
        adjust(
            &mut self.ticking_fluids,
            !old.is_air() && old.has_fluid() && old.fluid_randomly_ticks(),
            !new.is_air() && new.has_fluid() && new.fluid_randomly_ticks(),
        );
        if client {
            if new.special_collision() {
                self.special_colliding = 1;
            }
            return Ok(());
        }
        adjust(
            &mut self.special_colliding,
            old.special_collision(),
            new.special_collision(),
        );
        match (old.randomly_ticks(), new.randomly_ticks()) {
            (true, false) => {
                if let Some(i) = self.ticking_blocks.iter().position(|&old| index == old) {
                    self.ticking_blocks.swap_remove(i);
                }
            }
            (false, true) => self.ticking_blocks.push(index),
            _ => {}
        }
        Ok(())
    }
}
impl BlockCountingChunkSection for SectionCounts {
    fn has_special_colliding_blocks(&self) -> bool {
        self.special_colliding != 0
    }
    fn ticking_block_list(&self) -> &[u16] {
        &self.ticking_blocks
    }
}

pub trait PropertyAccess<T> {
    fn id(&self) -> u32;
    fn id_for(&self, value: &T) -> Option<usize>;
    fn by_id(&self, id: usize) -> Option<&T>;
    fn set_by_id(&mut self, values: Vec<T>);
    fn ensure_by_id(&mut self);
}
#[derive(Debug, Clone)]
pub struct Property<T> {
    pub id: u32,
    values: Vec<T>,
}
impl<T> Property<T> {
    pub fn new(id: u32, values: Vec<T>) -> Self {
        Self { id, values }
    }
    pub fn cardinality(&self) -> usize {
        self.values.len()
    }
}
impl<T: Eq> PropertyAccess<T> for Property<T> {
    fn id(&self) -> u32 {
        self.id
    }
    fn id_for(&self, value: &T) -> Option<usize> {
        self.values.iter().position(|v| v == value)
    }
    fn by_id(&self, id: usize) -> Option<&T> {
        self.values.get(id)
    }
    fn set_by_id(&mut self, values: Vec<T>) {
        self.values = values;
    }
    fn ensure_by_id(&mut self) {}
}

#[derive(Debug)]
pub struct ZeroCollidingReferenceStateTable<S> {
    properties: Vec<u32>,
    indexers: BTreeMap<u32, (usize, usize)>,
    len: usize,
    states: Option<Vec<S>>,
}
impl<S> ZeroCollidingReferenceStateTable<S> {
    pub fn new(properties: &[(u32, usize)]) -> Option<Self> {
        let mut sorted = properties.to_vec();
        sorted.sort_unstable_by_key(|p| p.0);
        let mut indexers = BTreeMap::new();
        let mut len = 1usize;
        for (property, count) in sorted {
            if count == 0 || indexers.insert(property, (len, count)).is_some() {
                return None;
            }
            len = len.checked_mul(count)?;
        }
        Some(Self {
            properties: properties.iter().map(|p| p.0).collect(),
            indexers,
            len,
            states: None,
        })
    }
    pub fn properties(&self) -> &[u32] {
        &self.properties
    }
    pub fn is_singleton_state(&self) -> bool {
        self.properties.is_empty()
    }
    pub fn has_property(&self, property: u32) -> bool {
        self.indexers.contains_key(&property)
    }
    pub fn is_loaded(&self) -> bool {
        self.states.is_some()
    }
    pub fn index(&self, values: &[(u32, usize)]) -> Option<usize> {
        let mut seen = std::collections::HashSet::new();
        values.iter().try_fold(0, |sum, &(id, digit)| {
            let &(multiple, radix) = self.indexers.get(&id)?;
            (digit < radix && seen.insert(id)).then(|| sum + digit * multiple)
        })
    }
    pub fn load(&mut self, mut states: Vec<(usize, S)>) -> bool {
        if self.is_loaded() || states.len() != self.len {
            return false;
        }
        states.sort_unstable_by_key(|state| state.0);
        if states.iter().enumerate().any(|(i, state)| i != state.0) {
            return false;
        }
        self.states = Some(states.into_iter().map(|(_, state)| state).collect());
        true
    }
    pub fn get<'a, T>(&self, index: usize, property: &'a impl PropertyAccess<T>) -> Option<&'a T> {
        let (multiple, radix) = self.indexers.get(&property.id())?;
        (index < self.len).then_some(())?;
        property.by_id(index / multiple % radix)
    }
    pub fn set<T>(&self, index: usize, property: &impl PropertyAccess<T>, value: &T) -> Option<&S> {
        let (multiple, radix) = self.indexers.get(&property.id())?;
        let value = property.id_for(value)?;
        if value >= *radix || index >= self.len {
            return None;
        }
        let target = index - (index / multiple % radix) * multiple + value * multiple;
        self.states.as_ref()?.get(target)
    }
    pub fn try_set<'a, T>(
        &'a self,
        index: usize,
        property: &impl PropertyAccess<T>,
        value: &T,
        default: &'a S,
    ) -> Option<&'a S> {
        if self.has_property(property.id()) {
            self.set(index, property, value)
        } else {
            Some(default)
        }
    }
}

pub trait ChunkGenMaterialRuleContext<C> {
    fn set_density_buffer_allocator(&mut self, allocator: C);
    fn remove_density_buffer_allocator(&mut self) -> Option<C>;
}

#[derive(Debug, Clone)]
pub struct ExplosionBlockCache<B, F, S> {
    pub key: i64,
    pub immutable_pos: BlockPos,
    pub block_state: B,
    pub fluid_state: F,
    pub resistance: f32,
    pub out_of_world: bool,
    pub should_explode: Option<bool>,
    pub cached_collision_shape: Option<S>,
}

pub trait CollisionDirection {
    fn unique_id(&self) -> i32;
}
pub fn hashed_direction_id(id: i32) -> i32 {
    let mut value = id as u32;
    value ^= value >> 16;
    value = value.wrapping_mul(0x85eb_ca6b);
    value ^= value >> 13;
    value = value.wrapping_mul(0xc2b2_ae35);
    (value ^ (value >> 16)) as i32
}
pub trait CollisionBlockState<W, S> {
    fn occludes_full_block(&self) -> bool;
    fn empty_context_collision_shape(&self) -> bool;
    fn has_cache(&self) -> bool;
    fn unique_ids(&self) -> [i32; 2];
    fn constant_collision_shape(&self) -> Option<&S>;
    fn collision_shape(&self, world: &W, pos: BlockPos) -> S;
    fn empty_collision_shape(&self) -> bool;
    fn exceeds_cube(&self) -> bool;
    fn special_collision(&self) -> bool;
}
pub trait GetBlockChunk<B> {
    type Fluid;
    fn block_state(&self, pos: BlockPos) -> Option<&B>;
    fn fluid_state(&self, pos: BlockPos) -> Option<&Self::Fluid>;
}

pub struct ExternalChunkStreamMarker<R>(pub R);
impl<R: Read> Read for ExternalChunkStreamMarker<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}

pub struct CopyingInputStream<R> {
    pub reference: R,
    copy: Vec<u8>,
}
impl<R> CopyingInputStream<R> {
    pub fn new(reference: R) -> Self {
        Self {
            reference,
            copy: Vec::new(),
        }
    }
    pub fn copy(&self) -> &[u8] {
        &self.copy
    }
}
impl<R: Read> Read for CopyingInputStream<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let size = self.reference.read(bytes)?;
        let bytes = bytes.get(..size).ok_or(io::ErrorKind::InvalidData)?;
        self.copy.extend_from_slice(bytes);
        Ok(size)
    }
}
pub struct CopyingOutputStream<W> {
    pub reference: W,
    copy: Vec<u8>,
}
impl<W> CopyingOutputStream<W> {
    pub fn new(reference: W) -> Self {
        Self {
            reference,
            copy: Vec::new(),
        }
    }
    pub fn copy(&self) -> &[u8] {
        &self.copy
    }
}
impl<W: Write> Write for CopyingOutputStream<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let size = self.reference.write(bytes)?;
        let bytes = bytes.get(..size).ok_or(io::ErrorKind::InvalidData)?;
        self.copy.extend_from_slice(bytes);
        Ok(size)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.reference.flush()
    }
}

pub trait InternIdentifier {
    fn intern(&self, pool: &IdentifierPool) -> Arc<str>;
}
#[derive(Default)]
pub struct IdentifierPool(Mutex<HashMap<String, Weak<str>>>);
impl IdentifierPool {
    pub fn prune(&self) {
        lock(&self.0).retain(|_, value| value.strong_count() != 0);
    }
}
impl InternIdentifier for str {
    fn intern(&self, pool: &IdentifierPool) -> Arc<str> {
        let mut pool = lock(&pool.0);
        if let Some(existing) = pool.get(self).and_then(Weak::upgrade) {
            return existing;
        }
        let value: Arc<str> = self.into();
        pool.insert(self.into(), Arc::downgrade(&value));
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Block(bool);
    impl CountedBlock for Block {
        fn is_air(&self) -> bool {
            !self.0
        }
        fn randomly_ticks(&self) -> bool {
            self.0
        }
        fn has_fluid(&self) -> bool {
            self.0
        }
        fn fluid_randomly_ticks(&self) -> bool {
            self.0
        }
        fn special_collision(&self) -> bool {
            self.0
        }
    }
    #[test]
    fn count_padding_and_ticking_coordinates() {
        let mut storage = BitStorage::new(5, 13, vec![0, 0]).unwrap();
        storage.set(0, 1).unwrap();
        storage.set(12, 1).unwrap();
        assert_eq!(storage.set(13, 1), Err(BitStorageError::Index));
        let counts = SectionCounts::recalculate(&storage, &[Block(false), Block(true)]).unwrap();
        assert_eq!(counts.non_empty, 2);
        assert_eq!(counts.ticking_fluids, 2);
        assert_eq!(counts.ticking_block_list(), &[0, 12]);
        assert!(counts.has_special_colliding_blocks());
        assert_eq!(
            BitStorage::new(0, 4096, vec![])
                .unwrap()
                .count_blocks(&[Block(true)])
                .unwrap()[0]
                .count,
            4096
        );
    }
    #[test]
    fn mixed_radix_table_validates_full_population() {
        let mut table = ZeroCollidingReferenceStateTable::new(&[(9, 3), (2, 2)]).unwrap();
        let property = Property::new(9, vec!["low", "medium", "high"]);
        let index = table.index(&[(9, 1), (2, 1)]).unwrap();
        assert_eq!(index, 3);
        assert!(!table.load(vec![(0, 1); 6]));
        assert!(table.load((0..6).rev().map(|i| (i, i)).collect()));
        assert_eq!(table.get(index, &property), Some(&"medium"));
        assert_eq!(table.set(index, &property, &"high"), Some(&5));
        assert_eq!(table.set(6, &property, &"high"), None);
    }
    #[test]
    fn copies_and_interns() {
        let mut input = CopyingInputStream::new(ExternalChunkStreamMarker(&b"abc"[..]));
        let mut output = CopyingOutputStream::new(Vec::new());
        io::copy(&mut input, &mut output).unwrap();
        assert_eq!(input.copy(), output.copy());
        assert_eq!(output.copy(), b"abc");
        let pool = IdentifierPool::default();
        assert!(Arc::ptr_eq(
            &"minecraft:stone".intern(&pool),
            &"minecraft:stone".intern(&pool)
        ));
    }
}
