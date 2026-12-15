use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackedBitStorageError {
    InvalidWidth(u32),
    SizeOverflow,
    AllocationFailed,
    WrongWordCount { expected: usize, actual: usize },
    IndexOutOfBounds { index: usize, len: usize },
    ValueOutOfRange { value: i32, bits: u32 },
}

impl fmt::Display for PackedBitStorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::InvalidWidth(bits) => write!(f, "bit width {bits} is outside 1..=32"),
            Self::SizeOverflow => f.write_str("packed bit count overflows usize"),
            Self::AllocationFailed => f.write_str("could not allocate packed storage"),
            Self::WrongWordCount { expected, actual } => {
                write!(f, "expected {expected} words, got {actual}")
            }
            Self::IndexOutOfBounds { index, len } => {
                write!(f, "index {index} is out of bounds for {len} entries")
            }
            Self::ValueOutOfRange { value, bits } => {
                write!(
                    f,
                    "value {value} is outside the nonnegative range for {bits} bits"
                )
            }
        }
    }
}

impl std::error::Error for PackedBitStorageError {}

/// A contiguous bit stream ordered from the least significant bit of each word.
/// Entries can straddle two words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedBitStorage {
    words: Vec<u64>,
    bits: u32,
    len: usize,
    mask: u64,
}

impl PackedBitStorage {
    pub fn new(bits: u32, len: usize) -> Result<Self, PackedBitStorageError> {
        let word_count = Self::word_count(bits, len)?;
        let mut words = Vec::new();
        words
            .try_reserve_exact(word_count)
            .map_err(|_| PackedBitStorageError::AllocationFailed)?;
        words.resize(word_count, 0);
        Self::from_raw(bits, len, words)
    }

    /// Loads the bit patterns of Java's `long[]`, including any unused padding bits.
    pub fn from_raw(bits: u32, len: usize, words: Vec<u64>) -> Result<Self, PackedBitStorageError> {
        let expected = Self::word_count(bits, len)?;
        if words.len() != expected {
            return Err(PackedBitStorageError::WrongWordCount {
                expected,
                actual: words.len(),
            });
        }
        Ok(Self {
            words,
            bits,
            len,
            mask: (1_u64 << bits) - 1,
        })
    }

    fn word_count(bits: u32, len: usize) -> Result<usize, PackedBitStorageError> {
        if !(1..=32).contains(&bits) {
            return Err(PackedBitStorageError::InvalidWidth(bits));
        }
        len.checked_mul(bits as usize)
            .map(|bits| bits.div_ceil(64))
            .ok_or(PackedBitStorageError::SizeOverflow)
    }

    pub fn bits(&self) -> u32 {
        self.bits
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn raw(&self) -> &[u64] {
        &self.words
    }
    pub fn raw_mut(&mut self) -> &mut [u64] {
        &mut self.words
    }
    pub fn into_raw(self) -> Vec<u64> {
        self.words
    }

    fn location(&self, index: usize) -> Result<(usize, u32), PackedBitStorageError> {
        if index >= self.len {
            return Err(PackedBitStorageError::IndexOutOfBounds {
                index,
                len: self.len,
            });
        }
        let bit = index * self.bits as usize;
        Ok((bit / 64, (bit % 64) as u32))
    }

    /// Reads a Java `int`. With a 32-bit width, raw words may yield negative values.
    pub fn get(&self, index: usize) -> Result<i32, PackedBitStorageError> {
        let (word, offset) = self.location(index)?;
        let mut value = self.words[word] >> offset;
        if offset + self.bits > 64 {
            value |= self.words[word + 1] << (64 - offset);
        }
        Ok((value & self.mask) as i32)
    }

    /// Stores a nonnegative Java `int` that fits the configured width.
    pub fn set(&mut self, index: usize, value: i32) -> Result<(), PackedBitStorageError> {
        let (word, offset) = self.location(index)?;
        if value < 0 || u64::from(value as u32) > self.mask {
            return Err(PackedBitStorageError::ValueOutOfRange {
                value,
                bits: self.bits,
            });
        }
        let value = value as u64;
        self.words[word] = (self.words[word] & !(self.mask << offset)) | (value << offset);
        if offset + self.bits > 64 {
            let shift = 64 - offset;
            self.words[word + 1] =
                (self.words[word + 1] & !(self.mask >> shift)) | (value >> shift);
        }
        Ok(())
    }
}
