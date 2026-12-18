use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::hash::Hash;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeatureCycle {
    pub involved_sources: Vec<usize>,
}

impl fmt::Display for FeatureCycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Feature order cycle found")?;
        if !self.involved_sources.is_empty() {
            write!(f, ", involved sources: {:?}", self.involved_sources)?;
        }
        Ok(())
    }
}

impl std::error::Error for FeatureCycle {}

#[derive(Clone, Debug)]
pub struct StepFeatureData<F> {
    features: Vec<F>,
    index: HashMap<F, usize>,
}

impl<F: Eq + Hash> StepFeatureData<F> {
    pub fn features(&self) -> &[F] {
        &self.features
    }
    pub fn index_of(&self, feature: &F) -> Option<usize> {
        self.index.get(feature).copied()
    }
}

pub struct FeatureSorter;

impl FeatureSorter {
    /// A feature key must identify one registered feature instance.
    pub fn build_features_per_step<F: Clone + Eq + Hash>(
        sources: &[Vec<Vec<F>>],
        reduce_error: bool,
    ) -> Result<Vec<StepFeatureData<F>>, FeatureCycle> {
        let source_indices: Vec<_> = (0..sources.len()).collect();
        match sort(sources, &source_indices) {
            Some(steps) => Ok(steps),
            None if reduce_error => {
                let mut remaining = source_indices;
                loop {
                    let previous_len = remaining.len();
                    let mut i = 0;
                    while i < remaining.len() {
                        let removed = remaining.remove(i);
                        if sort(sources, &remaining).is_some() {
                            remaining.insert(i, removed);
                            i += 1;
                        }
                    }
                    if remaining.len() == previous_len {
                        break;
                    }
                }
                Err(FeatureCycle {
                    involved_sources: remaining,
                })
            }
            None => Err(FeatureCycle {
                involved_sources: vec![],
            }),
        }
    }
}

type Node = (usize, usize);

fn sort<F: Clone + Eq + Hash>(
    sources: &[Vec<Vec<F>>],
    indices: &[usize],
) -> Option<Vec<StepFeatureData<F>>> {
    let mut ids = HashMap::new();
    let mut features = Vec::new();
    let mut edges: BTreeMap<Node, BTreeSet<Node>> = BTreeMap::new();
    let mut step_count = 0;
    for &i in indices {
        let source = sources.get(i)?;
        step_count = step_count.max(source.len());
        let mut previous = None;
        for (step, entry) in source.iter().enumerate() {
            for feature in entry {
                let id = *ids.entry(feature).or_insert_with(|| {
                    features.push(feature);
                    features.len() - 1
                });
                let node = (step, id);
                edges.entry(node).or_default();
                if let Some(parent) = previous {
                    edges.entry(parent).or_default().insert(node);
                }
                previous = Some(node);
            }
        }
    }

    // Iterative postorder DFS preserves the sorted Java visitation order.
    let mut discovered = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    let mut postorder = Vec::with_capacity(edges.len());
    let mut stack = Vec::new();
    for (&root, adjacent) in &edges {
        if discovered.contains(&root) {
            continue;
        }
        visiting.insert(root);
        stack.push((root, adjacent.iter()));
        while let Some((node, successors)) = stack.last_mut() {
            if let Some(&child) = successors.next() {
                if discovered.contains(&child) {
                    continue;
                }
                if !visiting.insert(child) {
                    return None;
                }
                stack.push((child, edges.get(&child)?.iter()));
            } else {
                let node = *node;
                stack.pop();
                visiting.remove(&node);
                discovered.insert(node);
                postorder.push(node);
            }
        }
    }

    let mut steps: Vec<_> = (0..step_count)
        .map(|_| StepFeatureData {
            features: Vec::new(),
            index: HashMap::new(),
        })
        .collect();
    for (step, id) in postorder.into_iter().rev() {
        let slot = steps.get_mut(step)?;
        let feature = *features.get(id)?;
        slot.index.insert(feature.clone(), slot.features.len());
        slot.features.push(feature.clone());
    }
    Some(steps)
}
