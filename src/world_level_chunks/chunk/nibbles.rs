//! Packed light levels and carved-column recording.

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DataLayer {
    data: Option<Box<[u8; Self::SIZE]>>,
    default_value: i32,
}

impl DataLayer {
    pub const LAYER_COUNT: usize = 16;
    pub const LAYER_SIZE: usize = 128;
    pub const SIZE: usize = 2048;

    pub fn new(default_value: i32) -> Self {
        Self {
            data: None,
            default_value,
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            data: Some(Box::new(bytes.try_into().ok()?)),
            default_value: 0,
        })
    }

    fn index(x: usize, y: usize, z: usize) -> Option<usize> {
        (x < 16 && y < 16 && z < 16).then_some((y << 8) | (z << 4) | x)
    }

    fn get_index(&self, i: usize) -> i32 {
        self.data.as_ref().map_or(self.default_value, |data| {
            i32::from((data[i >> 1] >> ((i & 1) * 4)) & 15)
        })
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<i32> {
        Some(self.get_index(Self::index(x, y, z)?))
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, value: i32) -> bool {
        let Some(i) = Self::index(x, y, z) else {
            return false;
        };
        let shift = (i & 1) * 4;
        let byte = &mut self.data_mut()[i >> 1];
        *byte = (*byte & !(15 << shift)) | (((value as u8) & 15) << shift);
        true
    }

    pub fn fill(&mut self, value: i32) {
        self.default_value = value;
        self.data = None;
    }

    pub fn data_mut(&mut self) -> &mut [u8; Self::SIZE] {
        let value = self.default_value as u8;
        self.data
            .get_or_insert_with(|| Box::new([value | (value << 4); Self::SIZE]))
    }

    pub fn is_definitely_homogenous(&self) -> bool {
        self.data.is_none()
    }

    pub fn is_definitely_filled_with(&self, value: i32) -> bool {
        self.is_definitely_homogenous() && self.default_value == value
    }

    pub fn is_empty(&self) -> bool {
        self.is_definitely_filled_with(0)
    }

    /// Canvas's debug formatter always displays indices 0 through 255.
    pub fn layer_to_string(&self, _layer: usize) -> String {
        let mut output = String::new();
        for i in 0..256 {
            use std::fmt::Write;
            let _ = write!(output, "{:x}", self.get_index(i));
            if i & 15 == 15 {
                output.push('\n');
            }
        }
        output
    }
}

impl std::fmt::Display for DataLayer {
    fn fmt(&self, writer: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for i in 0..4096 {
            write!(writer, "{:x}", self.get_index(i))?;
            if i & 15 == 15 {
                writeln!(writer)?;
            }
            if i & 255 == 255 {
                writeln!(writer)?;
            }
        }
        Ok(())
    }
}

pub trait CarverOutput {
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
    fn carve(&mut self, x: usize, y: i32, z: usize) -> bool;
}

#[derive(Clone, Debug)]
pub struct CarvingMask {
    min_y: i32,
    max_y: i32,
    height: usize,
    words: Vec<u64>,
}

impl CarvingMask {
    pub fn new(min_y: i32, max_y: i32) -> Option<Self> {
        if min_y > max_y {
            return None;
        }
        let height = usize::try_from(i64::from(max_y) - i64::from(min_y) + 1).ok()?;
        // Canvas uses signed 32-bit indices into its BitSet.
        let bits = height.checked_mul(256)?;
        if bits > i32::MAX as usize {
            return None;
        }
        Some(Self {
            min_y,
            max_y,
            height,
            words: Vec::new(),
        })
    }

    fn index(&self, x: usize, y: i32, z: usize) -> Option<usize> {
        (x < 16 && z < 16 && (self.min_y..=self.max_y).contains(&y))
            .then(|| (i64::from(y) - i64::from(self.min_y)) as usize + (z + (x << 4)) * self.height)
    }

    pub fn contains(&self, x: usize, y: i32, z: usize) -> bool {
        self.index(x, y, z).is_some_and(|i| {
            self.words
                .get(i / 64)
                .is_some_and(|w| w & (1 << (i % 64)) != 0)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn visit(&self, mut visit_column: impl FnMut(usize, usize, i32, i32)) {
        let mut run = None;
        for (word_index, &bits) in self.words.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let i = word_index * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let column = i / self.height;
                let y = (i64::from(self.min_y) + (i % self.height) as i64) as i32;
                if let Some((previous_column, bottom, top)) = run {
                    if previous_column == column && i32::checked_add(top, 1) == Some(y) {
                        run = Some((column, bottom, y));
                        continue;
                    }
                    visit_column(previous_column >> 4, previous_column & 15, bottom, top);
                }
                run = Some((column, y, y));
            }
        }
        if let Some((column, bottom, top)) = run {
            visit_column(column >> 4, column & 15, bottom, top);
        }
    }
}

impl CarverOutput for CarvingMask {
    fn min_y(&self) -> i32 {
        self.min_y
    }
    fn max_y(&self) -> i32 {
        self.max_y
    }

    fn carve(&mut self, x: usize, y: i32, z: usize) -> bool {
        let Some(i) = self.index(x, y, z) else {
            return false;
        };
        if i / 64 >= self.words.len() {
            self.words.resize(i / 64 + 1, 0);
        }
        self.words[i / 64] |= 1 << (i % 64);
        true
    }
}
