use super::{BlockState, ChunkError};
use crate::nbt::{Compound, NbtString, Tag};

// SimpleBitStorage never splits a value across two longs. The unused high
// bits of each long are padding, which is retained on unmodified input.
pub(super) fn word_count(bits: u32, count: usize) -> usize {
    if bits == 0 {
        0
    } else {
        count.div_ceil(64 / bits as usize)
    }
}

pub(super) fn read(words: &[i64], bits: u32, index: usize) -> usize {
    if bits == 0 {
        return 0;
    }
    let per_word = 64 / bits as usize;
    let shift = (index % per_word) * bits as usize;
    ((words[index / per_word] as u64 >> shift) & ((1 << bits) - 1)) as usize
}

pub(super) fn write(words: &mut [i64], bits: u32, index: usize, value: usize) {
    if bits == 0 {
        debug_assert_eq!(value, 0);
        return;
    }
    let per_word = 64 / bits as usize;
    let shift = (index % per_word) * bits as usize;
    let mask = ((1u64 << bits) - 1) << shift;
    let slot = &mut words[index / per_word];
    *slot = ((*slot as u64 & !mask) | ((value as u64) << shift)) as i64;
}

pub(super) trait Entry: Clone + Eq {
    const COUNT: usize;
    const MIN_BITS: u32;
    const LOCAL_BITS: u32;
    const NAME: &'static str;
    fn decode(value: Tag) -> Result<Self, ChunkError>;
    fn encode(self) -> Tag;

    fn bits(size: usize) -> u32 {
        if size == 1 {
            0
        } else {
            (usize::BITS - (size - 1).leading_zeros()).max(Self::MIN_BITS)
        }
    }
}

impl Entry for BlockState {
    const COUNT: usize = 4096;
    const MIN_BITS: u32 = 4;
    const LOCAL_BITS: u32 = 8;
    const NAME: &'static str = "block_states";

    fn decode(value: Tag) -> Result<Self, ChunkError> {
        match value {
            Tag::String(name) => Ok(Self::new(name)),
            Tag::Compound(data) => Self::from_nbt(data),
            _ => Err(ChunkError::InvalidField("block_states.palette[]")),
        }
    }

    fn encode(self) -> Tag {
        self.into_tag()
    }
}

impl Entry for NbtString {
    const COUNT: usize = 64;
    const MIN_BITS: u32 = 1;
    const LOCAL_BITS: u32 = 3;
    const NAME: &'static str = "biomes";

    fn decode(value: Tag) -> Result<Self, ChunkError> {
        match value {
            Tag::String(name) => Ok(name),
            _ => Err(ChunkError::InvalidField("biomes.palette[]")),
        }
    }

    fn encode(self) -> Tag {
        Tag::String(self)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Palette<T> {
    extra: Compound,
    entries: Vec<T>,
    bits: u32,
    words: Vec<i64>,
    edited: bool,
}

impl<T: Entry> Palette<T> {
    pub(super) fn single(entry: T) -> Self {
        Self {
            extra: Compound::new(),
            entries: vec![entry],
            bits: 0,
            words: Vec::new(),
            edited: false,
        }
    }

    /// A generated section has stable runtime IDs. Build its local table
    /// once in first-use order, then pack with the final width in one pass.
    pub(super) fn indexed<const N: usize>(
        ids: &[u32; N],
        mut resolve: impl FnMut(u32) -> Option<T>,
    ) -> Result<Self, ChunkError> {
        if N != T::COUNT {
            return Err(ChunkError::DataLength {
                field: T::NAME,
                expected: T::COUNT,
                actual: N,
            });
        }
        let mut entries = Vec::new();
        let mut local = [0u16; N];
        let mut lookup = std::collections::HashMap::new();
        let mut last = None;
        for (index, &id) in ids.iter().enumerate() {
            if let Some((prev, value)) = last
                && prev == id
            {
                local[index] = value;
                continue;
            }
            let value = match lookup.entry(id) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let next = entries.len() as u16;
                    entries.push(resolve(id).ok_or(ChunkError::PaletteIndex {
                        field: T::NAME,
                        index,
                        value: id as usize,
                    })?);
                    e.insert(next);
                    next
                }
            };
            local[index] = value;
            last = Some((id, value));
        }
        let bits = T::bits(entries.len());
        let mut words = vec![0; word_count(bits, N)];
        if bits > 0 {
            for (i, value) in local.into_iter().enumerate() {
                write(&mut words, bits, i, usize::from(value));
            }
        }
        Ok(Self {
            extra: Compound::new(),
            entries,
            bits,
            words,
            edited: false,
        })
    }

    pub(super) fn take_from(section: &mut Compound) -> Result<Option<Self>, ChunkError> {
        let Some(tag) = section.get_mut(T::NAME) else {
            return Ok(None);
        };
        let Tag::Compound(container) = tag else {
            return Err(ChunkError::InvalidField(T::NAME));
        };
        // Leave key positions intact so the encoder can put moved values
        // back in their original order without copying large NBT arrays.
        let mut extra = std::mem::take(container);
        let Some(Tag::List(raw)) = extra.get_mut("palette") else {
            return Err(ChunkError::InvalidField("palette"));
        };
        let count = raw.len();
        if !(1..=T::COUNT).contains(&count) {
            return Err(ChunkError::PaletteSize {
                field: T::NAME,
                count,
            });
        }
        let entries = std::mem::take(raw)
            .into_iter()
            .map(T::decode)
            .collect::<Result<_, _>>()?;
        let bits = T::bits(count);
        let words = match extra.get_mut("data") {
            // Canvas PalettedContainer.unpack uses ZeroBitStorage whenever a
            // palette has a single entry, ignoring any legacy data LongArray.
            Some(Tag::LongArray(_)) if bits == 0 => Vec::new(),
            Some(Tag::LongArray(values)) => std::mem::take(values),
            None => Vec::new(),
            _ => return Err(ChunkError::InvalidField("data")),
        };
        let bits = Self::disk_bits(&words, bits, count)?;
        Ok(Some(Self {
            extra,
            entries,
            bits,
            words,
            edited: false,
        }))
    }

    fn disk_bits(words: &[i64], minimum: u32, count: usize) -> Result<u32, ChunkError> {
        let expected = word_count(minimum, T::COUNT);
        let validate = |bits| {
            if bits != 0 && count != (1usize << bits) {
                for index in 0..T::COUNT {
                    let value = read(words, bits, index);
                    if value >= count {
                        return Err(ChunkError::PaletteIndex {
                            field: T::NAME,
                            index,
                            value,
                        });
                    }
                }
            }
            Ok(bits)
        };
        if words.len() == expected {
            return validate(minimum);
        }
        // Wider configurations can share a word count. Use the first
        // matching width whose indices all fit the palette.
        let mut widths =
            (minimum + 1..=15).filter(|&bits| word_count(bits, T::COUNT) == words.len());
        let first = widths.next().ok_or(ChunkError::DataLength {
            field: T::NAME,
            expected,
            actual: words.len(),
        })?;
        validate(first).or_else(|error| widths.find_map(|bits| validate(bits).ok()).ok_or(error))
    }

    pub(super) fn entries(&self) -> &[T] {
        &self.entries
    }

    pub(super) fn storage(&self) -> (u32, &[i64]) {
        (self.bits, &self.words)
    }

    pub(super) fn palette_id(&self, index: usize) -> Option<usize> {
        (index < T::COUNT).then(|| read(&self.words, self.bits, index))
    }

    pub(super) fn get(&self, index: usize) -> &T {
        &self.entries[read(&self.words, self.bits, index)]
    }

    // Like PalettedContainer.Data.copyFrom, renumber old IDs in order of
    // first occurrence when resizing. Drop unused IDs when saving edits.
    fn repack(&mut self, resizing: Option<u32>) {
        let mut remap = vec![usize::MAX; self.entries.len()];
        let mut order = Vec::new();
        for index in 0..T::COUNT {
            let old = read(&self.words, self.bits, index);
            if remap[old] == usize::MAX {
                remap[old] = order.len();
                order.push(old);
            }
        }
        let bits = resizing.unwrap_or_else(|| T::bits(order.len()));
        // Moonrise's local palette fast path keeps the existing ID order
        // when no entries are unused and the width already matches.
        if resizing.is_none()
            && self.bits <= T::LOCAL_BITS
            && bits == self.bits
            && order.len() == self.entries.len()
        {
            return;
        }
        let mut words = vec![0; word_count(bits, T::COUNT)];
        for index in 0..T::COUNT {
            let old = read(&self.words, self.bits, index);
            write(&mut words, bits, index, remap[old]);
        }
        let mut old: Vec<_> = std::mem::take(&mut self.entries)
            .into_iter()
            .map(Some)
            .collect();
        self.entries = order
            .into_iter()
            .map(|id| old[id].take().unwrap())
            .collect();
        self.words = words;
        self.bits = bits;
    }

    pub(super) fn set(&mut self, index: usize, entry: &T) {
        if self.get(index) == entry {
            return;
        }
        self.edited = true;
        let id = if let Some(id) = self.entries.iter().position(|v| v == entry) {
            id
        } else {
            if self.entries.len() == T::COUNT {
                // A completely distinct palette can replace the one index
                // being overwritten without allocating another ID.
                self.repack(None);
                if self.entries.len() == T::COUNT {
                    let old = read(&self.words, self.bits, index);
                    self.entries[old] = entry.clone();
                    return;
                }
            }
            let bits = T::bits(self.entries.len() + 1);
            if bits > self.bits {
                self.repack(Some(bits));
            }
            self.entries.push(entry.clone());
            self.entries.len() - 1
        };
        write(&mut self.words, self.bits, index, id);
    }

    pub(super) fn store(mut self, section: &mut Compound) {
        if self.edited {
            self.repack(None);
        }
        self.extra.insert(
            "palette",
            Tag::List(self.entries.into_iter().map(T::encode).collect()),
        );
        if !self.words.is_empty() {
            self.extra.insert("data", Tag::LongArray(self.words));
        } else if self.edited {
            self.extra.remove("data");
        }
        section.insert(T::NAME, Tag::Compound(self.extra));
    }
}
