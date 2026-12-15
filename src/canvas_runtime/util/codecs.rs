//! Canvas wire conversions for primitives, atomics, UUIDs, and bounding boxes.

use super::super::lock;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

pub struct Codec<Wire, Value> {
    pub decode: fn(Wire) -> Value,
    pub encode: fn(&Value) -> Wire,
}

pub const ATOMIC_INTEGER: Codec<i32, AtomicI32> = Codec {
    decode: AtomicI32::new,
    encode: |value| value.load(SeqCst),
};

pub const ATOMIC_LONG: Codec<i64, AtomicI64> = Codec {
    decode: AtomicI64::new,
    encode: |value| value.load(SeqCst),
};

pub const ATOMIC_BOOLEAN: Codec<bool, AtomicBool> = Codec {
    decode: AtomicBool::new,
    encode: |value| value.load(SeqCst),
};

#[derive(Debug)]
pub struct AtomicDouble(AtomicU64);

impl AtomicDouble {
    pub fn new(value: f64) -> Self {
        Self(AtomicU64::new(value.to_bits()))
    }
    pub fn load(&self) -> f64 {
        f64::from_bits(self.0.load(SeqCst))
    }
    pub fn store(&self, value: f64) {
        self.0.store(value.to_bits(), SeqCst);
    }
}

pub const ATOMIC_DOUBLE: Codec<f64, AtomicDouble> = Codec {
    decode: AtomicDouble::new,
    encode: AtomicDouble::load,
};

pub const ATOMIC_INTEGER_ARRAY: Codec<Vec<i32>, Vec<AtomicI32>> = Codec {
    decode: |values| values.into_iter().map(AtomicI32::new).collect(),
    encode: |values| values.iter().map(|value| value.load(SeqCst)).collect(),
};

pub const ATOMIC_LONG_ARRAY: Codec<Vec<i64>, Vec<AtomicI64>> = Codec {
    decode: |values| values.into_iter().map(AtomicI64::new).collect(),
    encode: |values| values.iter().map(|value| value.load(SeqCst)).collect(),
};

pub fn copy_on_write_array_list_codec<T: Clone>() -> Codec<Vec<T>, Arc<Vec<T>>> {
    Codec {
        decode: Arc::new,
        encode: |value| value.as_ref().clone(),
    }
}

pub fn atomic_reference_codec<T: Clone>() -> Codec<T, Mutex<T>> {
    Codec {
        decode: Mutex::new,
        encode: |value| lock(value).clone(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodecError(pub &'static str);

impl fmt::Display for CodecError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.0)
    }
}

impl std::error::Error for CodecError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Uuid(pub u128);

impl std::str::FromStr for Uuid {
    type Err = CodecError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let bad_uuid = CodecError("invalid UUID");
        if input.len() > 36 {
            return Err(bad_uuid);
        }
        let mut groups = input.split('-');
        let mut value = 0;
        for width in [32, 16, 16, 16, 48] {
            let group = groups.next().ok_or(bad_uuid)?;
            let part = u128::from_str_radix(group, 16).map_err(|_| bad_uuid)?;
            value = (value << width) | (part & ((1 << width) - 1));
        }
        if groups.next().is_some() {
            return Err(bad_uuid);
        }
        Ok(Self(value))
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0;
        write!(
            out,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            value >> 96,
            (value >> 80) as u16,
            (value >> 64) as u16,
            (value >> 48) as u16,
            value & 0xffff_ffff_ffff
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn decode(values: &[f64]) -> Result<Self, CodecError> {
        let &[x1, y1, z1, x2, y2, z2] = values else {
            return Err(CodecError("expected six AABB coordinates"));
        };
        let a = [x1, y1, z1];
        let b = [x2, y2, z2];
        let select = |i: usize, choose: fn(f64, f64) -> f64| {
            if a[i].is_nan() || b[i].is_nan() {
                f64::NAN
            } else {
                choose(a[i], b[i])
            }
        };
        Ok(Self {
            min: std::array::from_fn(|i| {
                select(i, |a, b| if a.total_cmp(&b).is_le() { a } else { b })
            }),
            max: std::array::from_fn(|i| {
                select(i, |a, b| if a.total_cmp(&b).is_ge() { a } else { b })
            }),
        })
    }

    pub fn encode(self) -> [f64; 6] {
        let [x1, y1, z1] = self.min;
        let [x2, y2, z2] = self.max;
        [x1, y1, z1, x2, y2, z2]
    }
}
