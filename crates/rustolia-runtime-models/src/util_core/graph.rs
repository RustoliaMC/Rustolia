//! Iterative graph traversal and cycle-avoiding dependency ordering.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

pub fn depth_first_search<K: Clone + Eq + Hash>(
    edges: &HashMap<K, Vec<K>>,
    discovered: &mut HashSet<K>,
    visiting: &mut HashSet<K>,
    mut reverse_topological_order: impl FnMut(&K),
    root: &K,
) -> bool {
    let mut stack = vec![(root, false)];
    while let Some((node, exiting)) = stack.pop() {
        if exiting {
            visiting.remove(node);
            discovered.insert(node.clone());
            reverse_topological_order(node);
        } else if !discovered.contains(node) {
            if !visiting.insert(node.clone()) {
                return true;
            }
            stack.push((node, true));
            if let Some(dependencies) = edges.get(node) {
                stack.extend(
                    dependencies
                        .iter()
                        .rev()
                        .map(|dependency| (dependency, false)),
                );
            }
        }
    }
    false
}

pub trait DependencyEntry<K> {
    fn required_dependencies(&self) -> impl IntoIterator<Item = K>;
    fn optional_dependencies(&self) -> impl IntoIterator<Item = K>;
}

pub struct DependencySorter<K, V> {
    entries: Vec<(K, V)>,
}

impl<K, V> Default for DependencySorter<K, V> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<K: Clone + Eq + Hash, V: DependencyEntry<K>> DependencySorter<K, V> {
    pub fn add_entry(&mut self, id: K, value: V) -> &mut Self {
        if let Some((_, previous)) = self.entries.iter_mut().find(|(key, _)| key == &id) {
            *previous = value;
        } else {
            self.entries.push((id, value));
        }
        self
    }

    pub fn order_by_dependencies(&self, mut output: impl FnMut(&K, &V)) {
        let mut edges = HashMap::<K, Vec<K>>::new();
        let mut add_edge = |from: &K, to: K| {
            let mut stack = vec![&to];
            let mut visited = HashSet::new();
            while let Some(node) = stack.pop() {
                if node == from {
                    return;
                }
                if visited.insert(node) {
                    stack.extend(edges.get(node).into_iter().flatten());
                }
            }
            let list = edges.entry(from.clone()).or_default();
            if !list.contains(&to) {
                list.push(to);
            }
        };
        for (id, value) in &self.entries {
            for dependency in value.required_dependencies() {
                add_edge(id, dependency);
            }
        }
        for (id, value) in &self.entries {
            for dependency in value.optional_dependencies() {
                add_edge(id, dependency);
            }
        }
        let entries: HashMap<_, _> = self
            .entries
            .iter()
            .map(|(key, value)| (key, value))
            .collect();
        let mut discovered = HashSet::new();
        let mut visiting = HashSet::new();
        for (id, _) in &self.entries {
            depth_first_search(
                &edges,
                &mut discovered,
                &mut visiting,
                |key| {
                    if let Some(value) = entries.get(key) {
                        output(key, value);
                    }
                },
                id,
            );
        }
    }
}
