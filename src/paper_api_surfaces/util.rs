use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundsError {
    pub field: String,
}

pub struct BoundChecker;

impl BoundChecker {
    pub fn require_range(value: i32, field: &str, min: i32, max: i32) -> Result<i32, BoundsError> {
        (min..=max)
            .contains(&value)
            .then_some(value)
            .ok_or_else(|| BoundsError {
                field: field.into(),
            })
    }
    pub fn require_non_negative(value: i32, field: &str) -> Result<i32, BoundsError> {
        Self::require_range(value, field, 0, i32::MAX)
    }
    pub fn require_positive(value: i32, field: &str) -> Result<i32, BoundsError> {
        Self::require_range(value, field, 1, i32::MAX)
    }
    pub fn require_float_range(
        value: f32,
        field: &str,
        min: f32,
        max: f32,
    ) -> Result<f32, BoundsError> {
        fn java_cmp(left: f32, right: f32) -> std::cmp::Ordering {
            let left = if left.is_nan() { f32::NAN } else { left };
            let right = if right.is_nan() { f32::NAN } else { right };
            left.total_cmp(&right)
        }
        (!java_cmp(value, min).is_lt() && !java_cmp(value, max).is_gt())
            .then_some(value)
            .ok_or_else(|| BoundsError {
                field: field.into(),
            })
    }
    pub fn require_non_negative_float(value: f32, field: &str) -> Result<f32, BoundsError> {
        Self::require_float_range(value, field, 0.0, f32::MAX)
    }
    pub fn require_positive_float(value: f32, field: &str) -> Result<f32, BoundsError> {
        Self::require_float_range(value, field, f32::from_bits(1), f32::MAX)
    }
}

/// A Java manifest reader. The host supplies the manifest resource associated with a class.
pub struct JarManifests;
impl JarManifests {
    pub fn manifest(
        resource: impl FnOnce() -> io::Result<Option<Vec<u8>>>,
    ) -> Option<BTreeMap<String, String>> {
        Self::main_attributes(&resource().ok()??).ok()
    }

    pub fn main_attributes(bytes: &[u8]) -> io::Result<BTreeMap<String, String>> {
        fn malformed() -> io::Error {
            io::Error::new(io::ErrorKind::InvalidData, "invalid manifest attribute")
        }
        let mut text = Vec::new();
        let mut fields = BTreeMap::new();
        let mut lines = bytes.split(|byte| *byte == b'\n').peekable();
        while let Some(line) = lines.next() {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.is_empty() {
                break;
            }
            let colon = line
                .iter()
                .position(|&byte| byte == b':')
                .ok_or_else(malformed)?;
            let name = std::str::from_utf8(&line[..colon]).map_err(|_| malformed())?;
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            {
                return Err(malformed());
            }
            let value = line[colon + 1..].strip_prefix(b" ").ok_or_else(malformed)?;
            text.clear();
            text.extend(value);
            while let Some(continuation) = lines.next_if(|line| line.starts_with(b" ")) {
                text.extend(&continuation.strip_suffix(b"\r").unwrap_or(continuation)[1..]);
            }
            let value = std::str::from_utf8(&text).map_err(|_| malformed())?;
            fields.insert(name.to_ascii_lowercase(), value.to_owned());
        }
        Ok(fields)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tick;

impl Tick {
    pub const MILLIS: i64 = 50;
    pub const DURATION: Duration = Duration::from_millis(Self::MILLIS as u64);
    pub const INSTANCE: Self = Self;
    pub fn of(ticks: i64) -> i128 {
        i128::from(ticks) * i128::from(Self::MILLIS) * 1_000_000
    }
    pub fn from_duration_nanos(self, nanoseconds: i128) -> Option<i32> {
        i32::try_from((nanoseconds / 1_000_000).div_euclid(i128::from(Self::MILLIS))).ok()
    }
    pub fn between_millis(self, start: i64, end: i64) -> Option<i64> {
        i64::try_from((i128::from(end) - i128::from(start)) / i128::from(Self::MILLIS)).ok()
    }
    pub fn add_to_nanos(self, time: i128, ticks: i64) -> Option<i128> {
        time.checked_add(Self::of(ticks))
    }
    pub const fn is_duration_estimated(self) -> bool {
        false
    }
    pub const fn is_date_based(self) -> bool {
        false
    }
    pub const fn is_time_based(self) -> bool {
        true
    }
}

pub struct TransformingRandomAccessList<'a, F, To, From> {
    backing: &'a mut Vec<F>,
    to_view: To,
    from_view: From,
}
impl<'a, F, T, To, From> TransformingRandomAccessList<'a, F, To, From>
where
    To: Fn(&F) -> T,
    From: Fn(T) -> F,
{
    pub fn new(backing: &'a mut Vec<F>, to_view: To, from_view: From) -> Self {
        Self {
            backing,
            to_view,
            from_view,
        }
    }
    pub fn clear(&mut self) {
        self.backing.clear();
    }
    pub fn get(&self, index: usize) -> Option<T> {
        self.backing.get(index).map(&self.to_view)
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = T> + ExactSizeIterator + '_ {
        self.backing.iter().map(&self.to_view)
    }
    pub fn len(&self) -> usize {
        self.backing.len()
    }
    pub fn is_empty(&self) -> bool {
        self.backing.is_empty()
    }
    pub fn remove_if(&mut self, predicate: impl Fn(&T) -> bool) -> bool {
        let length = self.backing.len();
        self.backing
            .retain(|item| !predicate(&(self.to_view)(item)));
        length != self.backing.len()
    }
    pub fn remove(&mut self, index: usize) -> Option<T> {
        (index < self.len()).then(|| (self.to_view)(&self.backing.remove(index)))
    }
    pub fn set(&mut self, index: usize, value: T) -> Option<T> {
        let old = std::mem::replace(self.backing.get_mut(index)?, (self.from_view)(value));
        Some((self.to_view)(&old))
    }
    pub fn add(&mut self, index: usize, value: T) -> Result<(), T> {
        if index > self.len() {
            return Err(value);
        }
        self.backing.insert(index, (self.from_view)(value));
        Ok(())
    }
    pub fn list_iterator(
        &mut self,
        index: usize,
    ) -> Option<TransformedListIterator<'_, 'a, F, To, From>> {
        (index <= self.len()).then_some(TransformedListIterator {
            list: self,
            index,
            last: None,
        })
    }
}

pub struct TransformedListIterator<'view, 'data, F, To, From> {
    list: &'view mut TransformingRandomAccessList<'data, F, To, From>,
    index: usize,
    last: Option<usize>,
}

impl<F, T, To, From> TransformedListIterator<'_, '_, F, To, From>
where
    To: Fn(&F) -> T,
    From: Fn(T) -> F,
{
    pub fn next_index(&self) -> usize {
        self.index
    }
    pub fn previous_index(&self) -> Option<usize> {
        self.index.checked_sub(1)
    }
    pub fn previous(&mut self) -> Option<T> {
        let index = self.previous_index()?;
        let value = self.list.get(index)?;
        self.index = index;
        self.last = Some(index);
        Some(value)
    }
    pub fn set(&mut self, value: T) -> Option<T> {
        self.list.set(self.last?, value)
    }
    pub fn add(&mut self, value: T) -> Result<(), T> {
        self.list.add(self.index, value)?;
        self.index += 1;
        self.last = None;
        Ok(())
    }
    pub fn remove(&mut self) -> Option<T> {
        let last = self.last.take()?;
        if last < self.index {
            self.index -= 1;
        }
        self.list.remove(last)
    }
}

impl<F, T, To, From> Iterator for TransformedListIterator<'_, '_, F, To, From>
where
    To: Fn(&F) -> T,
    From: Fn(T) -> F,
{
    type Item = T;
    fn next(&mut self) -> Option<T> {
        let value = self.list.get(self.index)?;
        self.last = Some(self.index);
        self.index += 1;
        Some(value)
    }
}
