//! Schema registration, Either, and dynamic serialization values.
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Either<L, R> {
    Left(L),
    Right(R),
}

impl<L: Hash, R: Hash> Hash for Either<L, R> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Left(value) => value.hash(state),
            Self::Right(value) => value.hash(state),
        }
    }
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
    fixer_versions: BTreeSet<i32>,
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
            fixer_versions: BTreeSet::new(),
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
        self.fixer_versions.insert(key);
        true
    }

    pub fn build(self) -> DataFixer<S, F> {
        DataFixer { builder: self }
    }

    pub fn build_optimized<E>(
        self,
        required: &BTreeSet<String>,
        types: impl Fn(&S) -> Vec<String>,
        rewrite: impl FnMut(&S, &str, i32, i32) -> Result<(), E>,
    ) -> Result<DataFixer<S, F>, E> {
        let fixer = self.build();
        fixer.optimize(required, types, rewrite)?;
        Ok(fixer)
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
        if from_version >= to_version {
            return Ok(value);
        }
        let from = version_key(from_version, 0);
        let baseline = self.builder.fixer_versions.range(..=from).next_back();
        for (key, fix) in &self.builder.fixes {
            if baseline.is_none_or(|baseline| baseline < key) && *key / 10 <= to_version {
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
        let mut count = 0;
        for key in self
            .builder
            .fixer_versions
            .range(self.builder.min_precache..)
        {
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

impl Value {
    fn into_list(self) -> Option<Vec<Self>> {
        Some(match self {
            Self::List(values) => values,
            Self::Bytes(values) => values
                .into_iter()
                .map(|n| Self::Number(Number::Byte(n)))
                .collect(),
            Self::Ints(values) => values
                .into_iter()
                .map(|n| Self::Number(Number::Int(n)))
                .collect(),
            Self::Longs(values) => values
                .into_iter()
                .map(|n| Self::Number(Number::Long(n)))
                .collect(),
            _ => return None,
        })
    }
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

    fn convert_to<P: DynamicOps>(&self, out_ops: &P, input: &Self::Value) -> P::Value {
        out_ops.pack(self.unpack(input))
    }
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
        self.cast_typed(ops).map(Self::value)
    }

    pub fn cast_typed(&self, ops: &O) -> DynamicResult<O, &Self> {
        if &self.ops == ops {
            Ok(self)
        } else {
            Err(DataError::new("Dynamic type doesn't match"))
        }
    }

    pub fn convert<P: DynamicOps + 'static>(&self, ops: P) -> Dynamic<P>
    where
        O: 'static,
        O::Value: 'static,
        P::Value: 'static,
    {
        let value = if (&ops as &dyn Any).downcast_ref::<O>() == Some(&self.ops) {
            (&self.value as &dyn Any)
                .downcast_ref::<P::Value>()
                .expect("equal ops have the same value type")
                .clone()
        } else {
            self.ops.convert_to(&ops, &self.value)
        };
        Dynamic::new(ops, value)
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
        let values = self
            .tree()
            .into_list()
            .ok_or_else(|| DataError::new("Not a list"))?;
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
        let values = self.as_map()?;
        if values
            .iter()
            .enumerate()
            .any(|(index, (key, _))| values[..index].iter().any(|(previous, _)| key == previous))
        {
            return Err(DataError::new("Multiple entries with the same key"));
        }
        Ok(values)
    }

    pub fn as_map(&self) -> DynamicResult<O, DynamicMap<O>> {
        let Value::Map(values) = self.tree() else {
            return Err(DataError::new("Not a map"));
        };
        Ok(values
            .into_iter()
            .map(|(key, value)| (self.with_tree(key), self.with_tree(value)))
            .collect())
    }

    pub fn get(&self, key: &str) -> DynamicResult<O, Self> {
        self.lookup(&Value::String(key.into()), || {
            format!("key missing: {key} in {:?}", self.tree())
        })
        .map(|value| self.with_tree(value))
    }

    pub fn get_generic(&self, key: &O::Value) -> DynamicResult<O, O::Value> {
        let key = self.ops.unpack(key);
        self.lookup(&key, || {
            format!("No element {key:?} in the map {:?}", self.tree())
        })
        .map(|value| self.ops.pack(value))
    }

    pub fn get_element(&self, key: &str) -> DynamicResult<O, O::Value> {
        self.get_element_generic(&self.ops.pack(Value::String(key.into())))
    }

    pub fn get_element_generic(&self, key: &O::Value) -> DynamicResult<O, O::Value> {
        self.get_generic(key)
    }

    fn lookup(&self, key: &Value, missing: impl FnOnce() -> String) -> DynamicResult<O, Value> {
        self.get_map_values()?
            .into_iter()
            .find(|(candidate, _)| candidate.tree() == *key)
            .map(|(_, value)| value.tree())
            .ok_or_else(|| DataError::new(missing()))
    }

    pub fn merge(&self, value: &Self) -> DynamicResult<O, Self> {
        value.cast(&self.ops)?;
        let value = value.tree();
        let merged = match (self.tree(), value) {
            (Value::Empty, value) => Value::List(vec![value]),
            (Value::Bytes(mut values), Value::Number(Number::Byte(value))) => {
                values.push(value);
                Value::Bytes(values)
            }
            (Value::Ints(mut values), Value::Number(Number::Int(value))) => {
                values.push(value);
                Value::Ints(values)
            }
            (Value::Longs(mut values), Value::Number(Number::Long(value))) => {
                values.push(value);
                Value::Longs(values)
            }
            (list, value) => {
                let mut list = list.into_list().ok_or_else(|| DataError {
                    message: "Not a list".into(),
                    partial: Some(self.clone()),
                })?;
                list.push(value);
                Value::List(list)
            }
        };
        Ok(self.with_tree(merged))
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
        let value = self
            .get_element(key)
            .ok()
            .map(|value| f(Self::new(self.ops.clone(), value)));
        self.set_field_if_present(key, value.as_ref())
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
            let key = key.tree();
            if result.iter().any(|(previous, _)| previous == &key) {
                return Err(DataError::new("Multiple entries with the same key"));
            }
            result.push((key, value.tree()));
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
    fn either_only_invokes_the_selected_branch() {
        let mut called = Vec::new();
        let left = Either::<i32, i32>::Left(9)
            .if_right(|_| panic!("right callback"))
            .if_left(|value| called.push(*value));
        assert_eq!(left.left(), Some(&9));
        assert_eq!(left.right(), None);
        assert_eq!(left.map(|value| value, |_| panic!("right map")), 9);
        let right = left
            .swap()
            .if_left(|_| panic!("left callback"))
            .if_right(|value| called.push(-value));
        assert_eq!(
            right
                .map_left(|_| panic!("left map"))
                .map_right(|v| v + 1)
                .unwrap(),
            10
        );
        assert_eq!(right.to_string(), "Right[9]");
        assert_eq!(called, [9, -9]);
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
    fn optimized_build_deduplicates_versions_and_propagates_rewrite_failure() {
        let mut builder = DataFixerBuilder::new(20, Some(10));
        builder.insert_schema(100, "older");
        builder.insert_schema(125, "newer");
        assert_eq!(
            builder.add_schema(9, 0, |key, parent| {
                assert_eq!((key, parent), (90, Some(&"older")));
                "earliest"
            }),
            &"earliest"
        );
        builder.add_fixer(125, "first");
        builder.add_fixer(100, "second");
        builder.add_fixer(125, "third");
        let required = BTreeSet::from(["level".into()]);
        let mut seen = Vec::new();
        let optimized = builder
            .clone()
            .build_optimized(
                &required,
                |_| vec!["level".into(), "chunk".into()],
                |schema, _, from, to| {
                    seen.push((*schema, from, to));
                    Ok::<(), &str>(())
                },
            )
            .unwrap();
        assert_eq!(seen, [("older", 10, 20), ("newer", 12, 20)]);
        assert_eq!(
            optimized.update(Vec::new(), 8, 12, |fix, mut value| {
                value.push(*fix);
                Ok::<_, ()>(value)
            }),
            Ok(vec!["first", "second", "third"])
        );
        let error = builder.build_optimized(
            &required,
            |_| vec!["level".into()],
            |_, _, _, _| Err("rewrite failed"),
        );
        assert_eq!(error.err(), Some("rewrite failed"));
    }

    #[test]
    fn dynamic_map_list_and_missing_keys() {
        let empty = Dynamic::empty(ValueOps);
        let number = empty.with_tree(Value::Number(Number::Long(7)));
        let input = empty.set("a", &number).unwrap();
        assert_eq!(
            input.get("missing").unwrap_err().message,
            "key missing: missing in Map([(String(\"a\"), Number(Long(7)))])"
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

    #[test]
    fn dynamic_rejects_duplicate_map_keys_and_preserves_array_merges() {
        let value = |value| Dynamic::from_tree(ValueOps, value);
        let key = Value::String("key".into());
        let invalid = value(Value::Map(vec![
            (key.clone(), Value::Empty),
            (key, Value::Bool(true)),
        ]));
        assert_eq!(invalid.as_map().unwrap().len(), 2);
        assert!(invalid.get_map_values().is_err());
        assert!(invalid.get("key").is_err());
        assert_eq!(
            invalid.update_map_values(|_, _| panic!("invalid input map")),
            Ok(invalid)
        );
        let array = value(Value::Ints(vec![1, 2]));
        let third = value(Value::Number(Number::Int(3)));
        assert_eq!(
            array.merge(&third).unwrap().value(),
            &Value::Ints(vec![1, 2, 3])
        );
        assert!(
            array
                .merge(&value(Value::Bool(false)))
                .unwrap()
                .as_ints()
                .is_err()
        );
        assert_eq!(
            array.merge_entry(&third, &third).unwrap_err().partial,
            Some(array)
        );
    }

    #[test]
    fn dynamic_convert_and_cast_preserve_the_original_for_equal_ops() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        struct TaggedOps(u8);

        impl DynamicOps for TaggedOps {
            type Value = (Value, u8);

            fn unpack(&self, value: &Self::Value) -> Value {
                value.0.clone()
            }

            fn pack(&self, value: Value) -> Self::Value {
                (value, self.0)
            }
        }

        let input = Dynamic::new(TaggedOps(1), (Value::Bool(true), 9));
        assert!(std::ptr::eq(
            input.cast_typed(&TaggedOps(1)).unwrap(),
            &input
        ));
        assert_eq!(input.convert(TaggedOps(1)), input);
        assert_eq!(input.convert(TaggedOps(2)).value(), &(Value::Bool(true), 2));
        assert_eq!(input.convert(ValueOps).value(), &Value::Bool(true));
        assert_eq!(
            input.cast(&TaggedOps(2)).unwrap_err().message,
            "Dynamic type doesn't match"
        );
        assert!(input.merge(&Dynamic::empty(TaggedOps(2))).is_err());
        assert_eq!(
            input.decode(|ops, value| Ok::<_, ()>((ops.0, value.clone()))),
            Ok((1, (Value::Bool(true), 9)))
        );
    }
}
