use super::dynamic::{lookup, namespaced};
use super::{Dynamic as D, FixOptions, MapTag, Node, tables};

fn legacy_stat(key: &str) -> Option<(&'static str, String)> {
    if tables::SKIPPED_STATS.contains(&key) {
        return None;
    }
    if let Some(&(_, id)) = tables::CUSTOM_STATS.iter().find(|&&(old, _)| old == key) {
        return Some(("minecraft:custom", id.into()));
    }
    let split = key.match_indices('.').nth(1)?.0;
    let (prefix, id) = key.split_at(split);
    let id = id.strip_prefix('.')?.replace('.', ":");
    if prefix == "stat.mineBlock" {
        return Some((
            "minecraft:mined",
            lookup(&id, tables::FLATTENED_STAT_BLOCKS).into(),
        ));
    }
    if let Some(&(_, category)) = tables::ITEM_STATS.iter().find(|&&(old, _)| old == prefix) {
        return Some((category, lookup(&id, tables::FLATTENED_STAT_ITEMS).into()));
    }
    let &(_, category) = tables::ENTITY_STATS
        .iter()
        .find(|&&(old, _)| old == prefix)?;
    Some((category, lookup(&id, tables::STAT_ENTITIES).into()))
}

fn dotted(id: &str) -> String {
    let valid = |s: &str, slash| {
        s.bytes().all(|c| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || b"_.-".contains(&c)
                || slash && c == b'/'
        })
    };
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    if valid(namespace, false) && valid(path, true) {
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        format!("{namespace}.{path}")
    } else {
        id.into()
    }
}

pub(super) fn count(node: Node, tag: &mut D) {
    if node == Node::Objective {
        tag.update("CriteriaName", |criterion| {
            criterion.edit_string(|old| {
                if tables::SPECIAL_OBJECTIVE_CRITERIA.contains(&old) {
                    return old.into();
                }
                legacy_stat(old).map_or_else(
                    || "dummy".into(),
                    |(category, id)| format!("{}:{}", dotted(category), dotted(&id)),
                )
            })
        });
        return;
    }
    let mut stats = MapTag::new();
    if let Some(old) = tag.as_map() {
        for (key, value) in old {
            if value.as_f64().is_some()
                && let Some((category, id)) = legacy_stat(key)
            {
                stats
                    .entry(category.into())
                    .or_insert_with(D::empty_map)
                    .set(&namespaced(&id), value.clone());
            }
        }
    }
    *tag = D::compound([("stats", D::Compound(stats))]);
}

pub(super) fn rename(node: Node, tag: &mut D, opts: &FixOptions<'_>) {
    let defaults = [
        ("minecraft:swim_one_cm", "minecraft:walk_on_water_one_cm"),
        ("minecraft:dive_one_cm", "minecraft:walk_under_water_one_cm"),
        ("minecraft:play_one_minute", "minecraft:play_time"),
    ];
    if node == Node::Stats {
        tag.update("stats", |stats| {
            stats.update("minecraft:custom", |custom| {
                custom.rewrite_keys(|key| opts.rename(&namespaced(key), &defaults).into());
            })
        });
    } else {
        tag.update("CriteriaType", |criterion| {
            if criterion.string("type") == "minecraft:custom" {
                criterion.update("id", |id| {
                    id.edit_string(|old| opts.rename(&namespaced(old), &defaults).into())
                });
            }
        });
        tag.update("CriteriaName", |criterion| {
            criterion.edit_string(|old| {
                let Some(id) = old.strip_prefix("minecraft.custom:") else {
                    return old.into();
                };
                let id = id.replacen('.', ":", 1);
                format!(
                    "minecraft.custom:{}",
                    dotted(&opts.rename(&namespaced(&id), &defaults))
                )
            })
        });
    }
}
