//! Aikar counters, loading maps, a one-entry MRU cache and JSON report values.

use std::{collections::HashMap, hash::Hash, sync::Arc};

#[derive(Clone, Debug)]
pub struct Counter<K>(HashMap<K, i64>);

impl<K> Default for Counter<K> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Eq + Hash> Counter<K> {
    pub fn count(&self, key: &K) -> i64 {
        self.0.get(key).copied().unwrap_or(0)
    }
    pub fn increment(&mut self, key: K, amount: i64) -> i64 {
        let count = self.0.entry(key).or_default();
        *count = count.wrapping_add(amount);
        *count
    }
    pub fn decrement(&mut self, key: K, amount: i64) -> i64 {
        self.increment(key, amount.wrapping_neg())
    }
    pub fn counts(&self) -> &HashMap<K, i64> {
        &self.0
    }
}

#[derive(Clone)]
pub struct LoadingMap<K, V, F> {
    values: HashMap<K, V>,
    loader: F,
}

impl<K: Eq + Hash + Clone, V, F: FnMut(&K) -> Option<V>> LoadingMap<K, V, F> {
    pub fn new(values: HashMap<K, V>, loader: F) -> Self {
        Self { values, loader }
    }
    pub fn with_capacity(capacity: usize, loader: F) -> Self {
        Self::new(HashMap::with_capacity(capacity), loader)
    }
    pub fn get(&mut self, key: &K) -> Option<&V> {
        use std::collections::hash_map::Entry;
        match self.values.entry(key.clone()) {
            Entry::Occupied(entry) => Some(entry.into_mut()),
            Entry::Vacant(entry) => {
                let value = (self.loader)(entry.key())?;
                Some(entry.insert(value))
            }
        }
    }
    pub fn values(&self) -> &HashMap<K, V> {
        &self.values
    }
    pub fn values_mut(&mut self) -> &mut HashMap<K, V> {
        &mut self.values
    }
}

#[derive(Clone)]
pub struct LoadingIntMap<V, F> {
    values: HashMap<i32, V>,
    loader: F,
}

impl<V, F: FnMut(i32) -> Option<V>> LoadingIntMap<V, F> {
    pub fn new(loader: F) -> Self {
        Self::with_capacity(0, loader)
    }
    pub fn with_capacity(capacity: usize, loader: F) -> Self {
        Self {
            values: HashMap::with_capacity(capacity),
            loader,
        }
    }
    pub fn get(&mut self, key: i32) -> Option<&mut V> {
        use std::collections::hash_map::Entry;
        match self.values.entry(key) {
            Entry::Occupied(entry) => Some(entry.into_mut()),
            Entry::Vacant(entry) => {
                let value = (self.loader)(key)?;
                Some(entry.insert(value))
            }
        }
    }
    pub fn values(&self) -> &HashMap<i32, V> {
        &self.values
    }
    pub fn values_mut(&mut self) -> &mut HashMap<i32, V> {
        &mut self.values
    }
}

/// Backing map and its most recently retrieved value. The cache shares values with the map.
pub struct MruMapCache<K, V> {
    values: HashMap<K, Arc<V>>,
    recent: Option<(K, Arc<V>)>,
}

impl<K: Eq + Hash + Clone, V> MruMapCache<K, V> {
    pub fn new(values: HashMap<K, Arc<V>>) -> Self {
        Self {
            values,
            recent: None,
        }
    }
    pub fn get(&mut self, key: &K) -> Option<Arc<V>> {
        if let Some((cached_key, value)) = &self.recent
            && cached_key == key
        {
            return Some(Arc::clone(value));
        }
        let value = Arc::clone(self.values.get(key)?);
        self.recent = Some((key.clone(), Arc::clone(&value)));
        Some(value)
    }
    pub fn insert(&mut self, key: K, value: Arc<V>) -> Option<Arc<V>> {
        self.recent = None;
        self.values.insert(key, value)
    }
    pub fn remove(&mut self, key: &K) -> Option<Arc<V>> {
        self.recent = None;
        self.values.remove(key)
    }
    pub fn values(&self) -> &HashMap<K, Arc<V>> {
        &self.values
    }
    pub fn values_mut(&mut self) -> &mut HashMap<K, Arc<V>> {
        self.recent = None;
        &mut self.values
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Integer(i64),
    Number(f64),
    String(String),
    Array(Vec<Self>),
    Object(JsonObject),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JsonObject(Vec<JsonPair>);

pub type JsonPair = (String, JsonValue);

impl JsonObject {
    pub fn entries(&self) -> &[JsonPair] {
        &self.0
    }
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        self.0.iter().find(|pair| pair.0 == key).map(|pair| &pair.1)
    }
}

pub struct JsonUtil;

impl JsonUtil {
    pub fn pair(key: impl ToString, value: JsonValue) -> JsonPair {
        (key.to_string(), value)
    }
    pub fn create_object(data: impl IntoIterator<Item = JsonPair>) -> JsonObject {
        let mut result = JsonObject::default();
        Self::append_object_data(&mut result, data);
        result
    }
    pub fn append_object_data(object: &mut JsonObject, data: impl IntoIterator<Item = JsonPair>) {
        for (key, value) in data {
            if let Some(pair) = object.0.iter_mut().find(|pair| pair.0 == key) {
                pair.1 = value;
            } else {
                object.0.push((key, value));
            }
        }
    }
    pub fn to_array(data: impl IntoIterator<Item = JsonValue>) -> Vec<JsonValue> {
        data.into_iter().collect()
    }
    pub fn to_array_mapper<T>(
        items: impl IntoIterator<Item = T>,
        map: impl FnMut(T) -> Option<JsonValue>,
    ) -> Vec<JsonValue> {
        items.into_iter().filter_map(map).collect()
    }
    pub fn to_object_mapper<T>(
        items: impl IntoIterator<Item = T>,
        map: impl FnMut(T) -> Option<JsonPair>,
    ) -> JsonObject {
        Self::create_object(items.into_iter().filter_map(map))
    }
}
