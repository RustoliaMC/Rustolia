use super::DataComponentGetter;
use crate::nbt::Tag;
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

type ComponentIndex = Vec<(Tag, Vec<usize>)>;

/// Cache a snapshot of each component's value groups on first use.
pub struct DataComponentLookup<T> {
    elements: Vec<T>,
    cache: RwLock<HashMap<String, Arc<ComponentIndex>>>,
}

impl<T: DataComponentGetter> DataComponentLookup<T> {
    pub fn new(elements: impl IntoIterator<Item = T>) -> Self {
        Self {
            elements: elements.into_iter().collect(),
            cache: RwLock::default(),
        }
    }

    fn index(&self, key: &str) -> Arc<ComponentIndex> {
        if let Some(index) = self.cache.read().expect("component lookup lock").get(key) {
            return index.clone();
        }
        let mut groups = ComponentIndex::new();
        for (index, element) in self.elements.iter().enumerate() {
            let Some(value) = element.get(key) else {
                continue;
            };
            if let Some((_, indices)) = groups
                .iter_mut()
                .find(|(group, _)| super::types::same_value(key, Some(group), Some(value)))
            {
                indices.push(index);
            } else {
                groups.push((value.clone(), vec![index]));
            }
        }
        self.cache
            .write()
            .expect("component lookup lock")
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(groups))
            .clone()
    }

    pub fn find_matching<'a>(
        &'a self,
        key: &str,
        mut test: impl FnMut(&Tag) -> bool + 'a,
    ) -> impl Iterator<Item = &'a T> + 'a {
        let index = self.index(key);
        let mut group = 0;
        let mut member = 0;
        std::iter::from_fn(move || {
            loop {
                let (value, indices) = index.get(group)?;
                let Some(&index) = indices.get(member) else {
                    group += 1;
                    member = 0;
                    continue;
                };
                member += 1;
                if test(value) {
                    return Some(&self.elements[index]);
                }
            }
        })
    }

    pub fn find_all(&self, key: &str, value: &Tag) -> Vec<&T> {
        self.index(key)
            .iter()
            .find(|(candidate, _)| super::types::same_value(key, Some(candidate), Some(value)))
            .into_iter()
            .flat_map(|(_, indices)| indices.iter().map(|&index| &self.elements[index]))
            .collect()
    }

    pub fn with_component(&self, key: &str) -> impl Iterator<Item = &T> {
        self.find_matching(key, |_| true)
    }
}
