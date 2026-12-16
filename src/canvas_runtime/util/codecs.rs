//! Canvas wire conversions for primitives, atomics, UUIDs, and bounding boxes.

use super::super::lock;
pub use crate::phys::Aabb;
use std::borrow::Cow;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError<T = ()> {
    pub message: Cow<'static, str>,
    pub partial: Option<T>,
}

impl<T> CodecError<T> {
    pub fn new(message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            message: message.into(),
            partial: None,
        }
    }

    fn map_partial<U>(self, convert: impl FnOnce(T) -> U) -> CodecError<U> {
        CodecError {
            message: self.message,
            partial: self.partial.map(convert),
        }
    }
}

impl<T> fmt::Display for CodecError<T> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.message)
    }
}

impl<T: fmt::Debug> std::error::Error for CodecError<T> {}

pub type CodecResult<T> = Result<T, CodecError<T>>;

pub trait ValueCodec {
    type Wire;
    type Value;

    fn decode(&self, wire: Self::Wire) -> CodecResult<Self::Value>;
    fn encode(&self, value: &Self::Value) -> CodecResult<Self::Wire>;
}

impl<W, V> ValueCodec for Codec<W, V> {
    type Wire = W;
    type Value = V;

    fn decode(&self, wire: W) -> CodecResult<V> {
        Ok((self.decode)(wire))
    }

    fn encode(&self, value: &V) -> CodecResult<W> {
        Ok((self.encode)(value))
    }
}

pub struct FallibleCodec<W, V> {
    pub decode: fn(W) -> CodecResult<V>,
    pub encode: fn(&V) -> W,
}

impl<W, V> ValueCodec for FallibleCodec<W, V> {
    type Wire = W;
    type Value = V;

    fn decode(&self, wire: W) -> CodecResult<V> {
        (self.decode)(wire)
    }

    fn encode(&self, value: &V) -> CodecResult<W> {
        Ok((self.encode)(value))
    }
}

#[derive(Debug)]
pub struct CopyOnWriteArrayList<T>(Mutex<Arc<Vec<T>>>);

impl<T> CopyOnWriteArrayList<T> {
    pub fn new(values: Vec<T>) -> Self {
        Self(Mutex::new(Arc::new(values)))
    }

    pub fn snapshot(&self) -> Arc<Vec<T>> {
        Arc::clone(&lock(&self.0))
    }

    pub fn update<R>(&self, update: impl FnOnce(&mut Vec<T>) -> R) -> R
    where
        T: Clone,
    {
        let mut current = lock(&self.0);
        let mut next = current.as_ref().clone();
        let result = update(&mut next);
        *current = Arc::new(next);
        result
    }
}

pub fn copy_on_write_array_list_codec<T, C: ValueCodec<Value = Vec<T>>>(
    inner: C,
) -> impl ValueCodec<Wire = C::Wire, Value = CopyOnWriteArrayList<T>> {
    struct ListCodec<C>(C);

    impl<T, C: ValueCodec<Value = Vec<T>>> ValueCodec for ListCodec<C> {
        type Wire = C::Wire;
        type Value = CopyOnWriteArrayList<T>;

        fn decode(&self, wire: C::Wire) -> CodecResult<Self::Value> {
            self.0
                .decode(wire)
                .map(CopyOnWriteArrayList::new)
                .map_err(|error| error.map_partial(CopyOnWriteArrayList::new))
        }

        fn encode(&self, value: &Self::Value) -> CodecResult<C::Wire> {
            self.0.encode(&value.snapshot())
        }
    }

    ListCodec(inner)
}

#[derive(Debug)]
pub struct AtomicReference<T>(Mutex<Arc<T>>);

impl<T> AtomicReference<T> {
    pub fn new(value: T) -> Self {
        Self(Mutex::new(Arc::new(value)))
    }

    pub fn get(&self) -> Arc<T> {
        Arc::clone(&lock(&self.0))
    }

    pub fn set(&self, value: T) {
        *lock(&self.0) = Arc::new(value);
    }
}

pub fn atomic_reference_codec<C: ValueCodec>(
    inner: C,
) -> impl ValueCodec<Wire = C::Wire, Value = AtomicReference<C::Value>> {
    struct ReferenceCodec<C>(C);

    impl<C: ValueCodec> ValueCodec for ReferenceCodec<C> {
        type Wire = C::Wire;
        type Value = AtomicReference<C::Value>;

        fn decode(&self, wire: C::Wire) -> CodecResult<Self::Value> {
            self.0
                .decode(wire)
                .map(AtomicReference::new)
                .map_err(|error| error.map_partial(AtomicReference::new))
        }

        fn encode(&self, value: &Self::Value) -> CodecResult<C::Wire> {
            self.0.encode(&value.get())
        }
    }

    ReferenceCodec(inner)
}

pub const UUID_CODEC: FallibleCodec<String, Uuid> = FallibleCodec {
    decode: |wire| wire.parse(),
    encode: Uuid::to_string,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Uuid(pub u128);

impl std::str::FromStr for Uuid {
    type Err = CodecError<Self>;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.encode_utf16().count() > 36 {
            return Err(CodecError::new("UUID string too large"));
        }
        let mut groups = input.split('-');
        let parts = std::array::from_fn::<_, 5, _>(|_| groups.next());
        let [Some(a), Some(b), Some(c), Some(d), Some(e)] = parts else {
            return Err(CodecError::new(format!("Invalid UUID string: {input}")));
        };
        if groups.next().is_some() {
            return Err(CodecError::new(format!("Invalid UUID string: {input}")));
        }

        let mut value = 0;
        for (group, width) in [a, b, c, d, e].into_iter().zip([32, 16, 16, 16, 48]) {
            let part = parse_uuid_group(group).map_err(CodecError::new)?;
            value = (value << width) | (u128::from(part) & ((1 << width) - 1));
        }
        Ok(Self(value))
    }
}

fn parse_uuid_group(group: &str) -> Result<u64, String> {
    if group.is_empty() {
        return Err(r#"For input string: "" under radix 16"#.into());
    }

    let mut value = 0_u64;
    let mut units = group.encode_utf16().enumerate().peekable();
    if units.peek() == Some(&(0, u16::from(b'+'))) {
        units.next();
        if units.peek().is_none() {
            return Err(format!("Error at index 1 in: \"{group}\""));
        }
    }

    for (index, unit) in units {
        let digit = match unit {
            0x0041..=0x0046 => Some(unit - 0x0041 + 10),
            0x0061..=0x0066 => Some(unit - 0x0061 + 10),
            0xff21..=0xff26 => Some(unit - 0xff21 + 10),
            0xff41..=0xff46 => Some(unit - 0xff41 + 10),
            _ => super::java_decimal_digit(unit),
        };
        value = digit
            .and_then(|digit| value.checked_mul(16)?.checked_add(u64::from(digit)))
            .filter(|value| i64::try_from(*value).is_ok())
            .ok_or_else(|| format!("Error at index {index} in: \"{group}\""))?;
    }
    Ok(value)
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

pub const AABB_CODEC: FallibleCodec<Vec<f64>, Aabb> = FallibleCodec {
    decode: |wire| Aabb::decode(&wire),
    encode: |aabb| aabb.encode().to_vec(),
};

impl Aabb {
    pub fn decode(values: &[f64]) -> CodecResult<Self> {
        const MESSAGE: &str = "Input is not a list of 6 elements";
        let Some((coordinates, extra)) = values.split_first_chunk::<6>() else {
            return Err(CodecError::new(MESSAGE));
        };
        let [x1, y1, z1, x2, y2, z2] = *coordinates;
        let aabb = Self::new([x1, y1, z1], [x2, y2, z2]);
        if extra.is_empty() {
            Ok(aabb)
        } else {
            Err(CodecError {
                message: MESSAGE.into(),
                partial: Some(aabb),
            })
        }
    }

    pub fn encode(self) -> [f64; 6] {
        let [x1, y1, z1] = self.min;
        let [x2, y2, z2] = self.max;
        [x1, y1, z1, x2, y2, z2]
    }
}
