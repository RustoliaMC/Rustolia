//! A Stat's two IDs belong to different registries. Stat.buildName uses
//! dots in each identifier and separates the type from the target by ':'.
use super::{RegistrySnapshot, Table};
use std::collections::BTreeMap;
use std::sync::Arc;

const TYPES: &str = "minecraft:stat_type";

pub(crate) fn statistic_target(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "minecraft:custom" => "minecraft:custom_stat",
        "minecraft:mined" => "minecraft:block",
        "minecraft:crafted"
        | "minecraft:used"
        | "minecraft:broken"
        | "minecraft:picked_up"
        | "minecraft:dropped" => "minecraft:item",
        "minecraft:killed" | "minecraft:killed_by" => "minecraft:entity_type",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) struct StatId(u32, u32);

// Share the immutable tables with the scoreboard without copying the
// registry names or retaining the rest of the world snapshot.
#[derive(Clone, Default)]
pub(crate) struct StatRegistry(Arc<BTreeMap<String, Table>>);

impl RegistrySnapshot {
    #[cfg(test)]
    pub(crate) fn test_custom_stat_registry(name: &str) -> Self {
        let mut registry = super::terrain_registry(&[]);
        Arc::make_mut(&mut registry.tables).insert(
            TYPES.into(),
            Table {
                entries: vec!["minecraft:custom".into()],
                ids: [("minecraft:custom".into(), 0)].into(),
            },
        );
        Arc::make_mut(&mut registry.tables).insert(
            "minecraft:custom_stat".into(),
            Table {
                entries: vec![name.into()],
                ids: [(name.into(), 0)].into(),
            },
        );
        registry
    }

    pub(crate) fn statistics(&self) -> StatRegistry {
        StatRegistry(self.tables.clone())
    }

    pub(crate) fn statistic_criteria(&self) -> &[String] {
        self.stat_names.get_or_init(|| {
            let mut names = Vec::new();
            for kind in self.entries(TYPES).unwrap_or_default() {
                if let Some(keys) = statistic_target(kind).and_then(|table| self.entries(table)) {
                    names.extend(keys.iter().map(|key| criterion(kind, key)));
                }
            }
            // Identifiers contain only lowercase ASCII. This is also
            // Brigadier's case-insensitive ordering for this subset.
            names.sort_unstable();
            names
        })
    }
}

fn criterion(kind: &str, key: &str) -> String {
    format!("{}:{}", kind.replace(':', "."), key.replace(':', "."))
}

// Identifier.bySeparator uses the default namespace for both "jump" and
// ".jump". Later dots in a path remain literal.
fn identifier(raw: &str) -> String {
    match raw.split_once('.') {
        Some(("", path)) => format!("minecraft:{path}"),
        Some((ns, path)) => format!("{ns}:{path}"),
        None => format!("minecraft:{raw}"),
    }
}

impl StatRegistry {
    pub(crate) fn id(&self, kind: &str, key: &str) -> Option<StatId> {
        Some(StatId(
            *self.0.get(TYPES)?.ids.get(kind)?,
            *self.0.get(statistic_target(kind)?)?.ids.get(key)?,
        ))
    }

    pub(crate) fn parse(&self, name: &str) -> Option<StatId> {
        let (kind, key) = name.split_once(':')?;
        self.id(&identifier(kind), &identifier(key))
    }

    pub(crate) fn name(&self, id: StatId) -> Option<String> {
        let kind = self.0.get(TYPES)?.entries.get(id.0 as usize)?;
        let key = self
            .0
            .get(statistic_target(kind)?)?
            .entries
            .get(id.1 as usize)?;
        Some(criterion(kind, key))
    }
}
