//! Local and registry-backed palettes, with Canvas's padded long-array format.

use std::{collections::HashMap, fmt, hash::Hash, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MissingPaletteEntryException(pub usize);

impl fmt::Display for MissingPaletteEntryException {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "missing palette entry {}", self.0)
    }
}

impl std::error::Error for MissingPaletteEntryException {}

pub trait PaletteResize<T> {
    fn on_resize(&mut self, bits: u8, value: T) -> Result<usize, PaletteError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteError {
    Missing(MissingPaletteEntryException),
    Resize(u8),
    UnknownRegistryValue,
    InvalidStorage,
}

fn capacity(bits: u8) -> usize {
    1usize.checked_shl(u32::from(bits)).unwrap_or(usize::MAX)
}

fn bits_for(count: usize) -> u8 {
    (usize::BITS - count.saturating_sub(1).leading_zeros()) as u8
}

#[derive(Clone, Debug, Default)]
pub struct SingleValuePalette<T>(Option<T>);

impl<T: PartialEq> SingleValuePalette<T> {
    pub fn new(value: Option<T>) -> Self {
        Self(value)
    }

    pub fn id_for(&mut self, value: T) -> Result<usize, PaletteError> {
        match &self.0 {
            Some(current) if *current != value => Err(PaletteError::Resize(1)),
            Some(_) => Ok(0),
            None => {
                self.0 = Some(value);
                Ok(0)
            }
        }
    }

    pub fn value_for(&self, id: usize) -> Result<&T, MissingPaletteEntryException> {
        if id == 0
            && let Some(value) = &self.0
        {
            return Ok(value);
        }
        Err(MissingPaletteEntryException(id))
    }

    pub fn entries(&self) -> &[T] {
        self.0.as_slice()
    }
}

#[derive(Clone, Debug)]
pub struct LinearPalette<T> {
    bits: u8,
    entries: Vec<T>,
}

impl<T: PartialEq> LinearPalette<T> {
    pub fn new(bits: u8, entries: Vec<T>) -> Result<Self, PaletteError> {
        if entries.len() > capacity(bits) {
            return Err(PaletteError::InvalidStorage);
        }
        Ok(Self { bits, entries })
    }

    pub fn id_for(&mut self, value: T) -> Result<usize, PaletteError> {
        if let Some(id) = self.entries.iter().position(|entry| *entry == value) {
            return Ok(id);
        }
        let id = self.entries.len();
        if id >= capacity(self.bits) {
            return Err(PaletteError::Resize(self.bits + 1));
        }
        self.entries.push(value);
        Ok(id)
    }

    pub fn value_for(&self, id: usize) -> Result<&T, MissingPaletteEntryException> {
        self.entries.get(id).ok_or(MissingPaletteEntryException(id))
    }

    pub fn entries(&self) -> &[T] {
        &self.entries
    }
}

#[derive(Clone, Debug)]
pub struct HashMapPalette<T> {
    bits: u8,
    entries: Vec<T>,
    ids: HashMap<T, usize>,
}

impl<T: Clone + Eq + Hash> HashMapPalette<T> {
    pub fn new(bits: u8, entries: Vec<T>) -> Result<Self, PaletteError> {
        if entries.len() > capacity(bits) {
            return Err(PaletteError::InvalidStorage);
        }
        let ids = entries
            .iter()
            .cloned()
            .enumerate()
            .map(|(id, value)| (value, id))
            .collect();
        Ok(Self { bits, entries, ids })
    }

    pub fn id_for(&mut self, value: T) -> Result<usize, PaletteError> {
        if let Some(&id) = self.ids.get(&value) {
            return Ok(id);
        }
        let id = self.entries.len();
        if id >= capacity(self.bits) {
            return Err(PaletteError::Resize(self.bits + 1));
        }
        self.entries.push(value.clone());
        self.ids.insert(value, id);
        Ok(id)
    }

    pub fn value_for(&self, id: usize) -> Result<&T, MissingPaletteEntryException> {
        self.entries.get(id).ok_or(MissingPaletteEntryException(id))
    }

    pub fn entries(&self) -> &[T] {
        &self.entries
    }
}

#[derive(Clone, Debug)]
pub struct GlobalPalette<T>(Arc<HashMapPalette<T>>);

impl<T: Clone + Eq + Hash> GlobalPalette<T> {
    pub fn new(registry: Vec<T>) -> Self {
        let ids = registry
            .iter()
            .cloned()
            .enumerate()
            .map(|(id, value)| (value, id))
            .collect();
        Self(Arc::new(HashMapPalette {
            bits: bits_for(registry.len()),
            entries: registry,
            ids,
        }))
    }

    /// Canvas uses the registry's zero slot for unknown values.
    pub fn id_for(&self, value: &T) -> usize {
        self.0.ids.get(value).copied().unwrap_or(0)
    }

    pub fn value_for(&self, id: usize) -> Result<&T, MissingPaletteEntryException> {
        self.0.value_for(id)
    }

    pub fn entries(&self) -> &[T] {
        self.0.entries()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Configuration {
    Single,
    Linear(u8),
    HashMap(u8),
    Global { memory: u8, storage: u8 },
}

impl Configuration {
    pub fn bits_in_memory(self) -> u8 {
        match self {
            Self::Single => 0,
            Self::Linear(n) | Self::HashMap(n) => n,
            Self::Global { memory, .. } => memory,
        }
    }
    pub fn bits_in_storage(self) -> u8 {
        match self {
            Self::Global { storage, .. } => storage,
            other => other.bits_in_memory(),
        }
    }
    pub fn always_repack(self) -> bool {
        matches!(self, Self::Global { .. })
    }
}

#[derive(Clone, Debug)]
pub struct Strategy<T> {
    axis_bits: u8,
    global: GlobalPalette<T>,
}

impl<T: Clone + Eq + Hash> Strategy<T> {
    pub fn for_block_states(registry: Vec<T>) -> Self {
        Self {
            axis_bits: 4,
            global: GlobalPalette::new(registry),
        }
    }
    pub fn for_biomes(registry: Vec<T>) -> Self {
        Self {
            axis_bits: 2,
            global: GlobalPalette::new(registry),
        }
    }
    pub fn global_palette(&self) -> &GlobalPalette<T> {
        &self.global
    }
    pub fn entry_count(&self) -> usize {
        1 << (self.axis_bits * 3)
    }

    pub fn index(&self, x: usize, y: usize, z: usize) -> Option<usize> {
        let limit = 1 << self.axis_bits;
        (x < limit && y < limit && z < limit)
            .then(|| ((y << self.axis_bits) | z) << self.axis_bits | x)
    }

    pub fn configuration(&self, bits: u8) -> Configuration {
        match (self.axis_bits, bits) {
            (_, 0) => Configuration::Single,
            (4, 1..=4) => Configuration::Linear(4),
            (4, 5..=8) => Configuration::HashMap(bits),
            (2, 1..=3) => Configuration::Linear(bits),
            _ => Configuration::Global {
                memory: bits_for(self.global.entries().len()),
                storage: bits,
            },
        }
    }

    pub fn configuration_for_size(&self, size: usize) -> Configuration {
        self.configuration(bits_for(size))
    }
}

#[derive(Clone, Debug)]
enum Palette<T> {
    Single(SingleValuePalette<T>),
    Linear(LinearPalette<T>),
    HashMap(HashMapPalette<T>),
    Global(GlobalPalette<T>),
}

impl<T: Clone + Eq + Hash> Palette<T> {
    fn id_for(&mut self, value: T) -> Result<usize, PaletteError> {
        match self {
            Self::Single(p) => p.id_for(value),
            Self::Linear(p) => p.id_for(value),
            Self::HashMap(p) => p.id_for(value),
            Self::Global(p) => Ok(p.id_for(&value)),
        }
    }
    fn value_for(&self, id: usize) -> Result<&T, MissingPaletteEntryException> {
        match self {
            Self::Single(p) => p.value_for(id),
            Self::Linear(p) => p.value_for(id),
            Self::HashMap(p) => p.value_for(id),
            Self::Global(p) => p.value_for(id),
        }
    }
    fn entries(&self) -> &[T] {
        match self {
            Self::Single(p) => p.entries(),
            Self::Linear(p) => p.entries(),
            Self::HashMap(p) => p.entries(),
            Self::Global(p) => p.entries(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PalettedContainer<T> {
    strategy: Strategy<T>,
    configuration: Configuration,
    palette: Palette<T>,
    indices: Vec<usize>,
}

impl<T: Clone + Eq + Hash> PalettedContainer<T> {
    pub fn new(strategy: Strategy<T>, initial: T) -> Self {
        Self {
            indices: vec![0; strategy.entry_count()],
            strategy,
            configuration: Configuration::Single,
            palette: Palette::Single(SingleValuePalette::new(Some(initial))),
        }
    }

    pub fn configuration(&self) -> Configuration {
        self.configuration
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.palette.value_for(*self.indices.get(index)?).ok()
    }

    pub fn set(&mut self, index: usize, value: T) -> Result<T, PaletteError> {
        let old = self
            .get(index)
            .ok_or(PaletteError::Missing(MissingPaletteEntryException(index)))?
            .clone();
        let id = match self.palette.id_for(value.clone()) {
            Err(PaletteError::Resize(bits)) => self.on_resize(bits, value)?,
            result => result?,
        };
        self.palette.value_for(id).map_err(PaletteError::Missing)?;
        self.indices[index] = id;
        Ok(old)
    }

    pub fn pack(&self) -> Result<(Vec<T>, Vec<u64>), PaletteError> {
        let mut local = HashMapPalette::new(usize::BITS as u8, Vec::new())?;
        let ids = self
            .indices
            .iter()
            .map(|&id| {
                let value = self.palette.value_for(id).map_err(PaletteError::Missing)?;
                local.id_for(value.clone())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let bits = self
            .strategy
            .configuration_for_size(local.entries.len())
            .bits_in_storage();
        if bits == 0 {
            return Ok((local.entries, Vec::new()));
        }
        // Canvas keeps the in-memory ID order when every entry is used
        // and the long-array layout is already the right width.
        let (entries, ids) = if self.palette.entries().len() == local.entries.len()
            && self.configuration.bits_in_memory() == bits
        {
            (self.palette.entries().to_vec(), self.indices.as_slice())
        } else {
            (local.entries, ids.as_slice())
        };
        let per_long = 64 / usize::from(bits);
        let words = ids
            .chunks(per_long)
            .map(|chunk| {
                chunk.iter().enumerate().fold(0, |word, (i, &id)| {
                    word | ((id as u64) << (i * usize::from(bits)))
                })
            })
            .collect();
        Ok((entries, words))
    }

    pub fn unpack(
        strategy: Strategy<T>,
        entries: Vec<T>,
        words: &[u64],
    ) -> Result<Self, PaletteError> {
        let initial = entries.first().ok_or(PaletteError::InvalidStorage)?.clone();
        let config = strategy.configuration_for_size(entries.len());
        let bits = usize::from(config.bits_in_storage());
        let mut result = Self::new(strategy, initial);
        if bits == 0 {
            return if words.is_empty() {
                Ok(result)
            } else {
                Err(PaletteError::InvalidStorage)
            };
        }
        let per_long = 64 / bits;
        if words.len() != result.indices.len().div_ceil(per_long) {
            return Err(PaletteError::InvalidStorage);
        }
        let mask = u64::MAX >> (64 - bits);
        let mut palette = config.create_palette(&result.strategy, entries.clone())?;
        let mut indices = Vec::with_capacity(result.indices.len());
        for index in 0..result.indices.len() {
            let id = ((words[index / per_long] >> ((index % per_long) * bits)) & mask) as usize;
            let value = entries
                .get(id)
                .ok_or(PaletteError::Missing(MissingPaletteEntryException(id)))?;
            let memory_id = if config.always_repack() {
                palette.id_for(value.clone())?
            } else {
                id
            };
            palette
                .value_for(memory_id)
                .map_err(PaletteError::Missing)?;
            indices.push(memory_id);
        }
        result.configuration = config;
        result.palette = palette;
        result.indices = indices;
        Ok(result)
    }
}

impl Configuration {
    fn create_palette<T: Clone + Eq + Hash>(
        self,
        strategy: &Strategy<T>,
        entries: Vec<T>,
    ) -> Result<Palette<T>, PaletteError> {
        Ok(match self {
            Self::Single if entries.len() <= 1 => {
                Palette::Single(SingleValuePalette::new(entries.into_iter().next()))
            }
            Self::Single => return Err(PaletteError::InvalidStorage),
            Self::Linear(bits) => Palette::Linear(LinearPalette::new(bits, entries)?),
            Self::HashMap(bits) => Palette::HashMap(HashMapPalette::new(bits, entries)?),
            Self::Global { .. } => Palette::Global(strategy.global.clone()),
        })
    }
}

impl<T: Clone + Eq + Hash> PaletteResize<T> for PalettedContainer<T> {
    fn on_resize(&mut self, bits: u8, value: T) -> Result<usize, PaletteError> {
        let config = self.strategy.configuration(bits);
        let mut palette = config.create_palette(&self.strategy, Vec::new())?;
        let indices = self
            .indices
            .iter()
            .map(|&id| {
                let value = self.palette.value_for(id).map_err(PaletteError::Missing)?;
                palette.id_for(value.clone())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let id = palette.id_for(value)?;
        palette.value_for(id).map_err(PaletteError::Missing)?;
        if let Some(&missing) = indices.iter().find(|&&i| palette.value_for(i).is_err()) {
            return Err(PaletteError::Missing(MissingPaletteEntryException(missing)));
        }
        self.configuration = config;
        self.palette = palette;
        self.indices = indices;
        Ok(id)
    }
}

pub struct PalettedContainerFactory<B, M> {
    pub block_states_strategy: Strategy<B>,
    pub default_block_state: B,
    pub biome_strategy: Strategy<M>,
    pub default_biome: M,
}

impl<B: Clone + Eq + Hash, M: Clone + Eq + Hash> PalettedContainerFactory<B, M> {
    pub fn create_for_block_states(&self) -> PalettedContainer<B> {
        PalettedContainer::new(
            self.block_states_strategy.clone(),
            self.default_block_state.clone(),
        )
    }
    pub fn create_for_biomes(&self) -> PalettedContainer<M> {
        PalettedContainer::new(self.biome_strategy.clone(), self.default_biome.clone())
    }
}
