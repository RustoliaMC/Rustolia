//! The provider presence and classpath graph is independent of the load-order graph.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use super::metadata::{DependencyPhase, LoadOrder, PluginKind, PluginMeta};

#[derive(Clone, Debug, Default)]
pub struct DependencyContext(Arc<DependencyGraph>);

#[derive(Clone, Debug, Default)]
struct DependencyGraph {
    present: HashSet<String>,
    edges: HashMap<String, Vec<String>>,
}

impl DependencyContext {
    pub fn new<'a>(
        phase: DependencyPhase,
        plugins: impl IntoIterator<Item = &'a PluginMeta>,
    ) -> Self {
        let mut context = DependencyGraph::default();
        for plugin in plugins {
            context.present.insert(plugin.name().to_owned());
            context.present.extend(plugin.provides.iter().cloned());
            let edges = context.edges.entry(plugin.name().to_owned()).or_default();
            edges.extend(plugin.provides.iter().cloned());
            edges.extend(
                plugin
                    .dependencies(phase)
                    .iter()
                    // BootstrapMetaDependencyTree includes every declared bootstrap dependency.
                    .filter(|dependency| {
                        phase == DependencyPhase::Bootstrap || dependency.join_classpath
                    })
                    .map(|dependency| dependency.name.clone()),
            );
        }
        Self(Arc::new(context))
    }

    pub fn has_dependency(&self, name: &str) -> bool {
        self.0.present.contains(name)
    }

    pub fn is_transitive_dependency(&self, plugin: &PluginMeta, dependency: &PluginMeta) -> bool {
        let mut visited = HashSet::new();
        let mut pending = vec![plugin.name()];
        while let Some(name) = pending.pop() {
            if !visited.insert(name) {
                continue;
            }
            if name == dependency.name() || dependency.provides.iter().any(|alias| alias == name) {
                return self.has_dependency(plugin.name());
            }
            pending.extend(
                self.0
                    .edges
                    .get(name)
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            );
        }
        false
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LoadingStrategy {
    #[default]
    Modern,
    Legacy,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CyclePolicy {
    /// Match LoadOrderTree's recovery by removing a closing edge and retrying.
    #[default]
    Paper,
    Reject,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DependencyCycle {
    /// The first identifier also appears at the end.
    pub identifiers: Vec<String>,
}

impl std::fmt::Display for DependencyCycle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "circular plugin loading: {}",
            self.identifiers.join(" -> ")
        )
    }
}
impl std::error::Error for DependencyCycle {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Rejection {
    Duplicate {
        plugin: String,
    },
    Missing {
        plugin: String,
        dependencies: Vec<String>,
    },
    Circular {
        plugin: String,
    },
}

#[derive(Debug)]
pub struct LoadPlan<'a> {
    pub ordered: Vec<&'a PluginMeta>,
    pub rejected: Vec<Rejection>,
    pub recovered_cycles: Vec<DependencyCycle>,
    pub context: DependencyContext,
}

pub fn resolve<'a>(
    candidates: &[&'a PluginMeta],
    existing: &[&PluginMeta],
    phase: DependencyPhase,
    strategy: LoadingStrategy,
    cycle_policy: CyclePolicy,
) -> Result<LoadPlan<'a>, DependencyCycle> {
    let last: HashMap<_, _> = candidates
        .iter()
        .enumerate()
        .map(|(index, meta)| (meta.name(), index))
        .collect();
    let registered: HashSet<_> = existing
        .iter()
        .flat_map(|meta| {
            std::iter::once(meta.name()).chain(meta.provides.iter().map(String::as_str))
        })
        .collect();
    let mut rejected = Vec::new();
    let mut pending = Vec::new();
    for (index, &meta) in candidates.iter().enumerate() {
        if last.get(meta.name()) != Some(&index) || registered.contains(meta.name()) {
            rejected.push(Rejection::Duplicate {
                plugin: meta.name().to_owned(),
            });
        } else {
            pending.push(meta);
        }
    }
    let legacy = strategy == LoadingStrategy::Legacy && phase == DependencyPhase::Server;
    let context = loop {
        let context = DependencyContext::new(
            phase,
            existing.iter().copied().chain(pending.iter().copied()),
        );
        let previous = pending.len();
        pending.retain(|meta| {
            let missing: Vec<_> = meta
                .dependencies(phase)
                .iter()
                .filter(|dep| {
                    dep.required
                        && (!legacy || dep.join_classpath)
                        && !context.has_dependency(&dep.name)
                })
                .map(|dep| dep.name.clone())
                .collect();
            if missing.is_empty() {
                true
            } else {
                rejected.push(Rejection::Missing {
                    plugin: meta.name().to_owned(),
                    dependencies: missing,
                });
                false
            }
        });
        if pending.len() == previous {
            break context;
        }
    };

    if legacy {
        return resolve_legacy(pending, existing, context, rejected, cycle_policy);
    }

    let mut by_name = HashMap::new();
    for &meta in &pending {
        by_name.insert(meta.name(), meta);
        for alias in &meta.provides {
            by_name.entry(alias).or_insert(meta);
        }
    }
    let mut graph = OrderGraph::default();
    for &meta in &pending {
        let name = meta.name();
        for dependency in meta.dependencies(phase) {
            let target = dependency.name.as_str();
            let Some(other) = by_name.get(target) else {
                continue;
            };
            match dependency.load {
                LoadOrder::After => graph.edge(target, name),
                LoadOrder::Before => {
                    // Spigot gives a reciprocal declaration to the other provider.
                    let redundant = meta.kind() == PluginKind::Spigot
                        && (other.name() == name
                            || other
                                .dependencies(phase)
                                .iter()
                                .any(|dep| dep.join_classpath && dep.name == name));
                    if !redundant {
                        graph.edge(name, target);
                    }
                }
                LoadOrder::Omit => {}
            }
        }
        graph.node(name);
        for alias in &meta.provides {
            graph.edge(alias, name);
        }
    }
    let mut recovered_cycles = Vec::new();
    let order = match graph.sort() {
        Some(order) => order,
        None => {
            if cycle_policy == CyclePolicy::Reject {
                return Err(graph.cycle().unwrap_or_default());
            }
            recovered_cycles = graph.remove_cycle_edges();
            graph
                .sort()
                .ok_or_else(|| graph.cycle().unwrap_or_default())?
        }
    };
    let mut emitted = HashSet::new();
    let ordered = order
        .into_iter()
        .rev()
        .filter_map(|index| by_name.get(graph.nodes[index]).copied())
        .filter(|meta| emitted.insert(meta.name()))
        .collect();
    Ok(LoadPlan {
        ordered,
        rejected,
        recovered_cycles,
        context,
    })
}

fn resolve_legacy<'a>(
    mut pending: Vec<&'a PluginMeta>,
    existing: &[&PluginMeta],
    mut context: DependencyContext,
    mut rejected: Vec<Rejection>,
    cycle_policy: CyclePolicy,
) -> Result<LoadPlan<'a>, DependencyCycle> {
    let mut providers = HashMap::new();
    for meta in &pending {
        providers.insert(meta.name(), meta.name());
        for alias in &meta.provides {
            providers.insert(alias, meta.name());
        }
    }
    for meta in &pending {
        providers.insert(meta.name(), meta.name());
    }
    let mut available: HashSet<_> = existing
        .iter()
        .flat_map(|meta| {
            std::iter::once(meta.name()).chain(meta.provides.iter().map(String::as_str))
        })
        .collect();
    let mut still_pending: HashSet<_> = pending.iter().map(|meta| meta.name()).collect();
    let mut load_before = HashMap::<&str, Vec<&str>>::new();
    let graph = Arc::make_mut(&mut context.0);
    for meta in &pending {
        for dep in meta
            .dependencies(DependencyPhase::Server)
            .iter()
            .filter(|dep| dep.load == LoadOrder::After)
        {
            load_before.entry(&dep.name).or_default().push(meta.name());
            graph
                .edges
                .entry(dep.name.clone())
                .or_default()
                .push(meta.name().to_owned());
        }
    }
    let mut ordered = Vec::new();
    while !pending.is_empty() {
        let ready = |meta: &PluginMeta, honor_soft: bool| {
            let waiting = |name: &str| {
                providers
                    .get(name)
                    .is_some_and(|provider| still_pending.contains(provider))
            };
            meta.dependencies(DependencyPhase::Server)
                .iter()
                .all(|dep| {
                    !dep.join_classpath
                        || if dep.required {
                            available.contains(dep.name.as_str())
                        } else {
                            !honor_soft || !waiting(&dep.name)
                        }
                })
                && (!honor_soft
                    || load_before
                        .get(meta.name())
                        .into_iter()
                        .flatten()
                        .all(|name| !waiting(name)))
        };
        let selected = pending
            .iter()
            .position(|meta| ready(meta, true))
            .or_else(|| pending.iter().position(|meta| ready(meta, false)));
        let Some(index) = selected else {
            if cycle_policy == CyclePolicy::Reject {
                let mut hard = OrderGraph::default();
                for meta in &pending {
                    for dep in meta
                        .dependencies(DependencyPhase::Server)
                        .iter()
                        .filter(|dep| dep.required && dep.join_classpath)
                    {
                        if let Some(&provider) = providers.get(dep.name.as_str())
                            && still_pending.contains(provider)
                        {
                            hard.edge(meta.name(), provider);
                        }
                    }
                }
                return Err(hard.cycle().unwrap_or_default());
            }
            rejected.extend(pending.into_iter().map(|meta| Rejection::Circular {
                plugin: meta.name().to_owned(),
            }));
            break;
        };
        let meta = pending.remove(index);
        still_pending.remove(meta.name());
        available.insert(meta.name());
        available.extend(meta.provides.iter().map(String::as_str));
        ordered.push(meta);
    }
    Ok(LoadPlan {
        ordered,
        rejected,
        recovered_cycles: Vec::new(),
        context,
    })
}

#[derive(Default)]
struct OrderGraph<'a> {
    nodes: Vec<&'a str>,
    indices: HashMap<&'a str, usize>,
    edges: Vec<Vec<usize>>,
}

impl<'a> OrderGraph<'a> {
    fn node(&mut self, name: &'a str) -> usize {
        *self.indices.entry(name).or_insert_with(|| {
            let index = self.nodes.len();
            self.nodes.push(name);
            self.edges.push(Vec::new());
            index
        })
    }

    fn edge(&mut self, from: &'a str, to: &'a str) {
        let from = self.node(from);
        let to = self.node(to);
        self.connect(from, to);
    }

    fn connect(&mut self, from: usize, to: usize) {
        if !self.edges[from].contains(&to) {
            self.edges[from].push(to);
        }
    }

    /// JohnsonSimpleCycles visits cyclic components in node order and removes
    /// the edges that close paths back to the component's first node.
    fn remove_cycle_edges(&mut self) -> Vec<DependencyCycle> {
        let mut incoming = vec![Vec::new(); self.nodes.len()];
        for (from, targets) in self.edges.iter().enumerate() {
            for &to in targets {
                incoming[to].push(from);
            }
        }
        let mut cycles = Vec::new();
        let mut blocked = vec![false; self.nodes.len()];
        let mut reaches_root = vec![usize::MAX; self.nodes.len()];
        for root in 0..self.nodes.len() {
            // In the subgraph starting at root, only predecessors of root
            // can belong to a cycle found during this iteration.
            let mut pending = vec![root];
            while let Some(node) = pending.pop() {
                if reaches_root[node] != root {
                    reaches_root[node] = root;
                    pending.extend(incoming[node].iter().copied().filter(|&from| from >= root));
                }
            }
            let successors = &self.edges[root];
            if !successors.iter().any(|&to| reaches_root[to] == root) {
                continue;
            }
            for &to in successors.iter().filter(|&&to| reaches_root[to] == root) {
                blocked[to] = false;
            }
            blocked[root] = true;
            let mut closing = Vec::new();
            let mut stack = vec![(root, 0)];
            while let Some((from, next)) = stack.last_mut() {
                let Some(&to) = self.edges[*from].get(*next) else {
                    stack.pop();
                    continue;
                };
                *next += 1;
                if reaches_root[to] != root {
                    continue;
                }
                if to == root {
                    closing.push(*from);
                    cycles.push(self.describe_cycle(&stack, root));
                } else if !blocked[to] {
                    blocked[to] = true;
                    stack.push((to, 0));
                }
            }
            for from in closing {
                self.edges[from].retain(|&to| to != root);
            }
            // Removed edges point to root, which subsequent subgraphs exclude.
        }
        cycles
    }

    fn describe_cycle(&self, stack: &[(usize, usize)], start: usize) -> DependencyCycle {
        let identifiers = stack
            .iter()
            .map(|&(index, _)| self.nodes[index].to_owned())
            .chain(std::iter::once(self.nodes[start].to_owned()))
            .collect();
        DependencyCycle { identifiers }
    }

    fn sort(&self) -> Option<Vec<usize>> {
        let mut degrees = vec![0; self.nodes.len()];
        for &target in self.edges.iter().flatten() {
            degrees[target] += 1;
        }
        let mut roots: VecDeque<_> = (0..degrees.len())
            .filter(|&index| degrees[index] == 0)
            .collect();
        let mut order = Vec::new();
        while let Some(node) = roots.pop_front() {
            order.push(node);
            for &target in &self.edges[node] {
                degrees[target] -= 1;
                if degrees[target] == 0 {
                    roots.push_back(target);
                }
            }
        }
        (order.len() == self.nodes.len()).then_some(order)
    }

    fn cycle(&self) -> Option<DependencyCycle> {
        let mut visited = vec![false; self.nodes.len()];
        let mut active = vec![None; self.nodes.len()];
        for root in 0..self.nodes.len() {
            if visited[root] {
                continue;
            }
            let mut stack = vec![(root, 0)];
            visited[root] = true;
            active[root] = Some(0);
            while let Some((node, next)) = stack.last_mut() {
                let from = *node;
                let Some(&to) = self.edges[from].get(*next) else {
                    active[from] = None;
                    stack.pop();
                    continue;
                };
                *next += 1;
                if let Some(start) = active[to] {
                    return Some(self.describe_cycle(&stack[start..], to));
                }
                if !visited[to] {
                    active[to] = Some(stack.len());
                    visited[to] = true;
                    stack.push((to, 0));
                }
            }
        }
        None
    }
}
