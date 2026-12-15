//! Schema registration, Either, and dynamic serialization values.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L, R> Either<L, R> {
    pub fn left(&self) -> Option<&L> {
        match self {
            Self::Left(value) => Some(value),
            Self::Right(_) => None,
        }
    }

    pub fn right(&self) -> Option<&R> {
        match self {
            Self::Left(_) => None,
            Self::Right(value) => Some(value),
        }
    }

    pub fn map<T>(self, left: impl FnOnce(L) -> T, right: impl FnOnce(R) -> T) -> T {
        match self {
            Self::Left(value) => left(value),
            Self::Right(value) => right(value),
        }
    }

    pub fn map_both<A, B>(
        self,
        left: impl FnOnce(L) -> A,
        right: impl FnOnce(R) -> B,
    ) -> Either<A, B> {
        self.map(
            |value| Either::Left(left(value)),
            |value| Either::Right(right(value)),
        )
    }

    pub fn map_left<A>(self, f: impl FnOnce(L) -> A) -> Either<A, R> {
        self.map_both(f, std::convert::identity)
    }

    pub fn map_right<B>(self, f: impl FnOnce(R) -> B) -> Either<L, B> {
        self.map_both(std::convert::identity, f)
    }

    pub fn if_left(self, f: impl FnOnce(&L)) -> Self {
        if let Some(value) = self.left() {
            f(value);
        }
        self
    }

    pub fn if_right(self, f: impl FnOnce(&R)) -> Self {
        if let Some(value) = self.right() {
            f(value);
        }
        self
    }

    pub fn swap(self) -> Either<R, L> {
        self.map(Either::Right, Either::Left)
    }

    pub fn flat_map<A>(self, f: impl FnOnce(L) -> Either<A, R>) -> Either<A, R> {
        self.map(f, Either::Right)
    }

    pub fn into_result(self) -> Result<L, R> {
        self.map(Ok, Err)
    }

    pub fn or_throw(self) -> L
    where
        R: fmt::Display,
    {
        self.map(std::convert::identity, |error| panic!("{error}"))
    }

    pub fn traverse<A, E>(self, f: impl FnOnce(L) -> Result<A, E>) -> Result<Either<A, R>, E> {
        self.map(
            |value| f(value).map(Either::Left),
            |value| Ok(Either::Right(value)),
        )
    }
}

impl<T> Either<T, T> {
    pub fn unwrap(self) -> T {
        self.map(std::convert::identity, std::convert::identity)
    }
}

impl<R, F> Either<F, R> {
    pub fn lift<A1, T>(self, a: Either<A1, R>) -> Either<T, R>
    where
        F: FnOnce(A1) -> T,
    {
        self.flat_map(|f| a.map_left(f))
    }
}

impl<R, F> Either<F, R> {
    pub fn lift2<A, B, T>(self, a: Either<A, R>, b: Either<B, R>) -> Either<T, R>
    where
        F: FnOnce(A, B) -> T,
    {
        self.flat_map(|f| a.flat_map(|a| b.map_left(|b| f(a, b))))
    }
}

impl<L: fmt::Display, R: fmt::Display> fmt::Display for Either<L, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Left(value) => write!(f, "Left[{value}]"),
            Self::Right(value) => write!(f, "Right[{value}]"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DataFixerBuilder<S, F> {
    version: i32,
    min_precache: i32,
    schemas: BTreeMap<i32, S>,
    fixes: Vec<(i32, F)>,
}

impl<S, F> DataFixerBuilder<S, F> {
    pub fn new(version: i32, min_precache_version: Option<i32>) -> Self {
        Self {
            version,
            min_precache: version_key(
                min_precache_version.unwrap_or_else(|| version.wrapping_add(1)),
                0,
            ),
            schemas: BTreeMap::new(),
            fixes: Vec::new(),
        }
    }

    pub fn add_schema(
        &mut self,
        version: i32,
        sub_version: i32,
        factory: impl FnOnce(i32, Option<&S>) -> S,
    ) -> &S {
        let key = version_key(version, sub_version);
        let parent = self
            .schemas
            .range(..key)
            .next_back()
            .or_else(|| self.schemas.first_key_value());
        let schema = factory(key, parent.map(|(_, schema)| schema));
        self.schemas.insert(key, schema);
        &self.schemas[&key]
    }

    pub fn insert_schema(&mut self, key: i32, schema: S) -> Option<S> {
        self.schemas.insert(key, schema)
    }

    pub fn add_fixer(&mut self, key: i32, fix: F) -> bool {
        if key / 10 > self.version {
            return false;
        }
        self.fixes.push((key, fix));
        true
    }

    pub fn build(self) -> DataFixer<S, F> {
        DataFixer { builder: self }
    }
}

pub const fn version_key(version: i32, sub_version: i32) -> i32 {
    version.wrapping_mul(10).wrapping_add(sub_version)
}

pub struct DataFixer<S, F> {
    builder: DataFixerBuilder<S, F>,
}

impl<S, F> DataFixer<S, F> {
    pub fn schemas(&self) -> &BTreeMap<i32, S> {
        &self.builder.schemas
    }
    pub fn fixes(&self) -> &[(i32, F)] {
        &self.builder.fixes
    }

    pub fn schema(&self, key: i32) -> Option<&S> {
        self.builder
            .schemas
            .range(..=key)
            .next_back()
            .or_else(|| self.builder.schemas.first_key_value())
            .map(|(_, schema)| schema)
    }

    /// Apply registered rewrites in registration order and version bounds.
    pub fn update<T, E>(
        &self,
        mut value: T,
        from_version: i32,
        to_version: i32,
        mut apply: impl FnMut(&F, T) -> Result<T, E>,
    ) -> Result<T, E> {
        let Some(first) = self.builder.fixes.iter().map(|(key, _)| *key).min() else {
            return Ok(value);
        };
        if from_version >= to_version {
            return Ok(value);
        }
        let from = version_key(from_version, 0);
        let baseline = self
            .builder
            .fixes
            .iter()
            .map(|(key, _)| *key)
            .filter(|&key| key <= from)
            .max()
            .unwrap_or_else(|| first.wrapping_sub(1));
        for (key, fix) in &self.builder.fixes {
            if baseline < *key && *key / 10 <= to_version {
                value = apply(fix, value)?;
            }
        }
        Ok(value)
    }

    pub fn optimize<E>(
        &self,
        required: &BTreeSet<String>,
        types: impl Fn(&S) -> Vec<String>,
        mut rewrite: impl FnMut(&S, &str, i32, i32) -> Result<(), E>,
    ) -> Result<usize, E> {
        let keys: BTreeSet<_> = self.builder.fixes.iter().map(|(key, _)| *key).collect();
        let mut count = 0;
        for key in keys.range(self.builder.min_precache..) {
            let schema = &self.builder.schemas[key];
            for name in types(schema) {
                if required.contains(&name) {
                    rewrite(schema, &name, key / 10, self.builder.version)?;
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}

/// Numeric types retain their representation across dynamic operations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Number(Number),
    Bool(bool),
    String(String),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Bytes(Vec<i8>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct DataError<V> {
    pub message: String,
    pub partial: Option<V>,
}

impl<V> DataError<V> {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            partial: None,
        }
    }
}

pub trait DynamicOps: Clone + PartialEq {
    type Value: Clone + PartialEq;

    fn unpack(&self, value: &Self::Value) -> Value;
    fn pack(&self, value: Value) -> Self::Value;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValueOps;

impl DynamicOps for ValueOps {
    type Value = Value;
    fn unpack(&self, value: &Value) -> Value {
        value.clone()
    }
    fn pack(&self, value: Value) -> Value {
        value
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dynamic<O: DynamicOps = ValueOps> {
    ops: O,
    value: O::Value,
}

type DynamicResult<O, T> = Result<T, DataError<Dynamic<O>>>;
type DynamicMap<O> = Vec<(Dynamic<O>, Dynamic<O>)>;

impl<O: DynamicOps> Dynamic<O> {
    pub fn new(ops: O, value: O::Value) -> Self {
        Self { ops, value }
    }

    pub fn empty(ops: O) -> Self {
        Self::from_tree(ops, Value::Empty)
    }

    pub fn from_tree(ops: O, value: Value) -> Self {
        let value = ops.pack(value);
        Self::new(ops, value)
    }

    pub fn value(&self) -> &O::Value {
        &self.value
    }

    pub fn ops(&self) -> &O {
        &self.ops
    }

    pub fn map(self, f: impl FnOnce(O::Value) -> O::Value) -> Self {
        Self::new(self.ops, f(self.value))
    }

    pub fn cast(&self, ops: &O) -> DynamicResult<O, &O::Value> {
        if &self.ops == ops {
            Ok(&self.value)
        } else {
            Err(DataError::new("Dynamic type doesn't match"))
        }
    }

    pub fn convert<P: DynamicOps>(&self, ops: P) -> Dynamic<P> {
        Dynamic::from_tree(ops, self.tree())
    }

    pub fn into<T>(self, action: impl FnOnce(Self) -> T) -> T {
        action(self)
    }

    pub fn decode<T, E>(
        &self,
        decoder: impl FnOnce(&O, &O::Value) -> Result<(T, O::Value), E>,
    ) -> Result<(T, O::Value), E> {
        decoder(&self.ops, &self.value)
    }

    fn tree(&self) -> Value {
        self.ops.unpack(&self.value)
    }

    fn with_tree(&self, value: Value) -> Self {
        Self::from_tree(self.ops.clone(), value)
    }

    pub fn as_number(&self) -> DynamicResult<O, Number> {
        match self.tree() {
            Value::Number(value) => Ok(value),
            _ => Err(DataError::new("Not a number")),
        }
    }

    pub fn as_string(&self) -> DynamicResult<O, String> {
        match self.tree() {
            Value::String(value) => Ok(value),
            _ => Err(DataError::new("Not a string")),
        }
    }

    pub fn as_boolean(&self) -> DynamicResult<O, bool> {
        match self.tree() {
            Value::Bool(value) => Ok(value),
            Value::Number(Number::Byte(value)) => Ok(value != 0),
            _ => Err(DataError::new("Not a boolean")),
        }
    }

    pub fn as_stream(&self) -> DynamicResult<O, Vec<Self>> {
        let values = match self.tree() {
            Value::List(values) => values,
            Value::Bytes(values) => values
                .into_iter()
                .map(|n| Value::Number(Number::Byte(n)))
                .collect(),
            Value::Ints(values) => values
                .into_iter()
                .map(|n| Value::Number(Number::Int(n)))
                .collect(),
            Value::Longs(values) => values
                .into_iter()
                .map(|n| Value::Number(Number::Long(n)))
                .collect(),
            _ => return Err(DataError::new("Not a list")),
        };
        Ok(values
            .into_iter()
            .map(|value| self.with_tree(value))
            .collect())
    }

    pub fn as_bytes(&self) -> DynamicResult<O, Vec<i8>> {
        if let Value::Bytes(values) = self.tree() {
            return Ok(values);
        }
        self.as_stream()?
            .iter()
            .map(|item| item.as_number().map(|number| number.as_int() as i8))
            .collect()
    }

    pub fn as_ints(&self) -> DynamicResult<O, Vec<i32>> {
        if let Value::Ints(values) = self.tree() {
            return Ok(values);
        }
        self.as_stream()?
            .iter()
            .map(|item| item.as_number().map(Number::as_int))
            .collect()
    }

    pub fn as_longs(&self) -> DynamicResult<O, Vec<i64>> {
        if let Value::Longs(values) = self.tree() {
            return Ok(values);
        }
        self.as_stream()?
            .iter()
            .map(|item| item.as_number().map(Number::as_long))
            .collect()
    }

    pub fn get_map_values(&self) -> DynamicResult<O, DynamicMap<O>> {
        let Value::Map(values) = self.tree() else {
            return Err(DataError::new("Not a map"));
        };
        Ok(values
            .into_iter()
            .map(|(key, value)| (self.with_tree(key), self.with_tree(value)))
            .collect())
    }

    pub fn get(&self, key: &str) -> DynamicResult<O, Self> {
        self.lookup(&Value::String(key.into()))
            .map(|value| self.with_tree(value))
    }

    pub fn get_generic(&self, key: &O::Value) -> DynamicResult<O, O::Value> {
        self.lookup(&self.ops.unpack(key))
            .map(|value| self.ops.pack(value))
    }

    pub fn get_element(&self, key: &str) -> DynamicResult<O, O::Value> {
        self.get_generic(&self.ops.pack(Value::String(key.into())))
    }

    pub fn as_map(&self) -> DynamicResult<O, DynamicMap<O>> {
        self.get_map_values()
    }

    fn lookup(&self, key: &Value) -> DynamicResult<O, Value> {
        let Value::Map(values) = self.tree() else {
            return Err(DataError::new("Not a map"));
        };
        values
            .into_iter()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, value)| value)
            .ok_or_else(|| {
                DataError::new(match key {
                    Value::String(key) => format!("key missing: {key}"),
                    _ => format!("key missing: {key:?}"),
                })
            })
    }

    pub fn merge(&self, value: &Self) -> DynamicResult<O, Self> {
        value.cast(&self.ops)?;
        let mut list = match self.tree() {
            Value::Empty => Vec::new(),
            Value::List(values) => values,
            _ => {
                return Err(DataError {
                    message: "Not a list".into(),
                    partial: Some(self.clone()),
                });
            }
        };
        list.push(value.tree());
        Ok(self.with_tree(Value::List(list)))
    }

    pub fn merge_entry(&self, key: &Self, value: &Self) -> DynamicResult<O, Self> {
        key.cast(&self.ops)?;
        value.cast(&self.ops)?;
        let mut entries = match self.tree() {
            Value::Empty => Vec::new(),
            Value::Map(entries) => entries,
            _ => {
                return Err(DataError {
                    message: "Not a map".into(),
                    partial: Some(self.clone()),
                });
            }
        };
        put(&mut entries, key.tree(), value.tree());
        Ok(self.with_tree(Value::Map(entries)))
    }

    pub fn remove(&self, key: &str) -> Self {
        match self.tree() {
            Value::Map(mut values) => {
                values.retain(|(entry, _)| !matches!(entry, Value::String(name) if name == key));
                self.with_tree(Value::Map(values))
            }
            _ => self.clone(),
        }
    }

    pub fn set(&self, key: &str, value: &Self) -> DynamicResult<O, Self> {
        value.cast(&self.ops)?;
        Ok(self
            .merge_entry(&self.with_tree(Value::String(key.into())), value)
            .unwrap_or_else(|_| self.clone()))
    }

    pub fn update(&self, key: &str, f: impl FnOnce(Self) -> Self) -> DynamicResult<O, Self> {
        self.set_field_if_present(key, self.get(key).ok().map(f).as_ref())
    }

    pub fn update_generic(&self, key: &O::Value, f: impl FnOnce(O::Value) -> O::Value) -> Self {
        let Ok(value) = self.get_generic(key) else {
            return self.clone();
        };
        self.merge_entry(
            &Self::new(self.ops.clone(), key.clone()),
            &Self::new(self.ops.clone(), f(value)),
        )
        .unwrap_or_else(|_| self.clone())
    }

    pub fn update_map_values(
        &self,
        mut f: impl FnMut(Self, Self) -> (Self, Self),
    ) -> DynamicResult<O, Self> {
        let Ok(values) = self.get_map_values() else {
            return Ok(self.clone());
        };
        let mut result = Vec::with_capacity(values.len());
        for (key, value) in values {
            let (key, value) = f(key, value);
            key.cast(&self.ops)?;
            value.cast(&self.ops)?;
            put(&mut result, key.tree(), value.tree());
        }
        Ok(self.with_tree(Value::Map(result)))
    }

    pub fn set_field_if_present(
        &self,
        field: &str,
        value: Option<&Self>,
    ) -> DynamicResult<O, Self> {
        value.map_or_else(|| Ok(self.clone()), |value| self.set(field, value))
    }

    pub fn rename_field(&self, old: &str, new: &str) -> DynamicResult<O, Self> {
        self.rename_and_fix_field(old, new, std::convert::identity)
    }

    pub fn replace_field(
        &self,
        old: &str,
        new: &str,
        value: Option<&Self>,
    ) -> DynamicResult<O, Self> {
        self.remove(old).set_field_if_present(new, value)
    }

    pub fn rename_and_fix_field(
        &self,
        old: &str,
        new: &str,
        f: impl FnOnce(Self) -> Self,
    ) -> DynamicResult<O, Self> {
        self.replace_field(old, new, self.get(old).ok().map(f).as_ref())
    }

    pub fn copy_field(&self, source: &str, target: &Self, field: &str) -> DynamicResult<O, Self> {
        self.copy_and_fix_field(source, target, field, std::convert::identity)
    }

    pub fn copy_and_fix_field(
        &self,
        source: &str,
        target: &Self,
        field: &str,
        f: impl FnOnce(Self) -> Self,
    ) -> DynamicResult<O, Self> {
        target.set_field_if_present(field, self.get(source).ok().map(f).as_ref())
    }
}

impl Number {
    fn as_long(self) -> i64 {
        match self {
            Self::Byte(n) => n.into(),
            Self::Short(n) => n.into(),
            Self::Int(n) => n.into(),
            Self::Long(n) => n,
            Self::Float(n) => n as i64,
            Self::Double(n) => n as i64,
        }
    }

    fn as_int(self) -> i32 {
        match self {
            Self::Float(n) => n as i32,
            Self::Double(n) => n as i32,
            other => other.as_long() as i32,
        }
    }
}

fn put(entries: &mut Vec<(Value, Value)>, key: Value, value: Value) {
    if let Some((_, previous)) = entries.iter_mut().find(|(previous, _)| previous == &key) {
        *previous = value;
    } else {
        entries.push((key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_combinators_keep_first_right() {
        let value = Either::<i32, &str>::Left(3);
        assert_eq!(value.map_both(|n| n * 2, str::len).swap(), Either::Right(6));
        assert_eq!(
            value
                .flat_map(|_| Either::<i32, _>::Right("error"))
                .into_result(),
            Err("error")
        );
        assert_eq!(
            Either::Left(|a: i32, b| a + b).lift2(Either::Right("a"), Either::<i32, _>::Right("b")),
            Either::Right("a")
        );
        assert_eq!(value.traverse::<_, ()>(|n| Ok(n + 1)), Ok(Either::Left(4)));
    }

    #[test]
    fn schemas_and_selected_precache() {
        let mut builder = DataFixerBuilder::new(12, Some(11));
        builder.add_schema(10, 0, |key, parent| {
            assert!(parent.is_none());
            key
        });
        builder.add_schema(11, 2, |_, parent| parent.unwrap() + 1);
        assert!(builder.add_fixer(100, "old"));
        assert!(builder.add_fixer(112, "current"));
        assert!(!builder.add_fixer(130, "future"));
        let fixer = builder.build();
        assert_eq!(
            fixer.update(Vec::new(), 10, 11, |fix, mut value| {
                value.push(*fix);
                Ok::<_, ()>(value)
            }),
            Ok(vec!["current"])
        );
        assert_eq!(fixer.schema(110), Some(&100));
        assert_eq!(
            fixer.optimize(
                &BTreeSet::from(["chunk".into()]),
                |_| vec!["chunk".into(), "entity".into()],
                |schema, name, from, to| {
                    assert_eq!((*schema, name, from, to), (101, "chunk", 11, 12));
                    Ok::<_, ()>(())
                }
            ),
            Ok(1)
        );
    }

    #[test]
    fn dynamic_map_list_and_missing_keys() {
        let empty = Dynamic::empty(ValueOps);
        let number = empty.with_tree(Value::Number(Number::Long(7)));
        let input = empty.set("a", &number).unwrap();
        assert_eq!(
            input.get("missing").unwrap_err().message,
            "key missing: missing"
        );
        let updated = input
            .rename_and_fix_field("a", "b", |d| d.map(|_| Value::Ints(vec![1, 2])))
            .unwrap();
        assert!(updated.get("a").is_err());
        assert_eq!(updated.get("b").unwrap().as_longs(), Ok(vec![1, 2]));
        assert_eq!(
            updated
                .copy_field("b", &empty, "c")
                .unwrap()
                .get("c")
                .unwrap()
                .as_ints(),
            Ok(vec![1, 2])
        );
        assert_eq!(empty.merge(&number).unwrap().as_bytes(), Ok(vec![7]));
        assert_eq!(
            number.merge(&number).unwrap_err().partial,
            Some(number.clone())
        );
        assert_eq!(number.set("a", &number), Ok(number));
    }
}
