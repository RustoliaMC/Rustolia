//! Versioned and unversioned transformations of Paper configuration trees.

use super::{
    ConfigError, FINAL_LEGACY_VERSION, LEGACY_VERSION_FIELD, Node, Result, VERSION_FIELD,
    migration_paths::{LEGACY_GLOBAL_MOVES, LEGACY_WORLD_MOVES, REMOVED_GLOBAL, REMOVED_WORLD},
    packet_ids::V30_UPGRADE,
    serializers::{Component, MOB_CATEGORIES, Registries, RegistryKind},
};
use std::collections::BTreeMap;

pub const GLOBAL_VERSION: i32 = 31;
pub const WORLD_VERSION: i32 = 31;
pub type ServerProperties = BTreeMap<String, String>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub original_version: Option<i32>,
    pub applied: Vec<i32>,
    pub newer_version: bool,
}

fn checked_version(node: &Node, key: &str) -> Result<Option<i32>> {
    node.get(&[key])
        .map(|value| {
            value.as_i32().ok_or_else(|| {
                ConfigError::new("Expected a 32-bit configuration version").at(&[key])
            })
        })
        .transpose()
}

fn modern_report(node: &mut Node, current: i32) -> Result<MigrationReport> {
    if node.as_map().is_none() {
        return Err(ConfigError::new("Expected a configuration map at the root"));
    }
    let original_version = checked_version(node, VERSION_FIELD)?;
    if original_version.is_none() {
        node.set(&[VERSION_FIELD], current.into());
    }
    Ok(MigrationReport {
        original_version,
        newer_version: original_version.is_some_and(|version| version > current),
        applied: Vec::new(),
    })
}

fn step(
    report: &mut MigrationReport,
    root: &mut Node,
    version: i32,
    apply: impl FnOnce(&mut Node),
) {
    if report
        .original_version
        .is_some_and(|original| original < version)
    {
        apply(root);
        root.set(&[VERSION_FIELD], version.into());
        report.applied.push(version);
    }
}

pub fn migrate_global(
    root: &mut Node,
    properties: &mut ServerProperties,
) -> Result<MigrationReport> {
    let mut report = modern_report(root, GLOBAL_VERSION)?;
    for path in REMOVED_GLOBAL {
        root.take(path);
    }
    step(&mut report, root, 29, |root| global_v29(root, properties));
    step(&mut report, root, 30, global_v30);
    step(&mut report, root, 31, |root| global_v31(root, properties));
    Ok(report)
}

pub fn global_v29(root: &mut Node, properties: &mut ServerProperties) {
    if let Some(value) = root.take(&["logging", "log-player-ip-addresses"]) {
        let fallback = properties
            .get("log-ips")
            .is_none_or(|value| value.eq_ignore_ascii_case("true"));
        properties.insert(
            "log-ips".to_owned(),
            value.as_bool().unwrap_or(fallback).to_string(),
        );
    }
}

pub fn global_v30(root: &mut Node) {
    const OVERRIDES: &[&str] = &["packet-limiter", "overrides"];
    for key in child_keys(root, OVERRIDES) {
        if let Ok(index) = V30_UPGRADE.binary_search_by_key(&key.as_str(), |(name, _)| *name) {
            root.move_path(
                &[OVERRIDES[0], OVERRIDES[1], &key],
                &[OVERRIDES[0], OVERRIDES[1], V30_UPGRADE[index].1],
            );
        }
    }
}

pub fn global_v31(root: &mut Node, properties: &mut ServerProperties) {
    if let Some(property) = properties.remove("allow-nether") {
        root.set(&["misc", "enable-nether"], Node::Bool(property == "true"));
    }
}

pub fn migrate_world(root: &mut Node) -> Result<MigrationReport> {
    let mut report = modern_report(root, WORLD_VERSION)?;
    for path in REMOVED_WORLD {
        root.take(path);
    }
    split_item_frame_interval(root);
    step(&mut report, root, 29, world_v29);
    step(&mut report, root, 30, world_v30);
    // The pinned world class declares version 31. Its builder registers only 29 and 30.
    Ok(report)
}

pub fn world_v29(root: &mut Node) {
    for path in [
        ["fixes", "falling-block-height-nerf"],
        ["fixes", "tnt-entity-height-nerf"],
        ["environment", "nether-ceiling-void-damage-height"],
    ] {
        if root
            .get(&path)
            .is_some_and(|value| value.as_i32().unwrap_or(0) == 0)
        {
            root.set(&path, "disabled".into());
        }
    }
}

pub fn world_v30(root: &mut Node) {
    root.move_path(
        &[
            "entities",
            "spawning",
            "filter-nbt-data-from-spawn-eggs-and-related",
        ],
        &[
            "entities",
            "spawning",
            "filter-bad-tile-entity-nbt-from-falling-blocks",
        ],
    );
}

pub fn split_item_frame_interval(root: &mut Node) {
    if let Some(value) = root.take(&["maps", "item-frame-cursor-update-interval"]) {
        let interval = value.as_i32().unwrap_or(0);
        let (pixels, cursors) = if interval > 0 {
            (interval.into(), interval.saturating_mul(5).into())
        } else {
            ("disabled".into(), "disabled".into())
        };
        root.set(&["maps", "item-frame-map-update-interval"], pixels);
        root.set(&["maps", "item-frame-map-cursor-update-interval"], cursors);
    }
}

pub fn generate_feature_seeds(
    world: &mut Node,
    defaults: &Node,
    registries: &Registries,
    mut seed: impl FnMut() -> Result<i64>,
) -> Result<usize> {
    if !defaults
        .get(&["feature-seeds", "generate-random-seeds-for-all"])
        .and_then(Node::as_bool)
        .unwrap_or(false)
    {
        return Ok(0);
    }
    let path = &["feature-seeds", "features"];
    let mut seeds = BTreeMap::new();
    if let Some(existing) = world.get(path).and_then(Node::as_map) {
        for (key, value) in existing {
            if let (Ok(id), Some(value)) = (
                registries.resolve(RegistryKind::Feature, key),
                value.as_i64(),
            ) {
                seeds.insert(id.to_string(), Node::Integer(value));
            }
        }
    }
    let mut generated = 0;
    for key in registries.entries(RegistryKind::Feature) {
        if let std::collections::btree_map::Entry::Vacant(entry) = seeds.entry(key.to_string()) {
            entry.insert(Node::Integer(seed()?));
            generated += 1;
        }
    }
    if generated != 0 {
        world.set(path, Node::Map(seeds));
    }
    Ok(generated)
}

fn child_keys(node: &Node, path: &[&str]) -> Vec<String> {
    node.get(path)
        .and_then(Node::as_map)
        .into_iter()
        .flat_map(|map| map.keys().cloned())
        .collect()
}

fn moves(root: &mut Node, paths: &[(&[&str], &[&str])]) {
    for (from, to) in paths {
        root.move_path(from, to);
    }
}

fn old_int(node: &Node, path: &[&str], fallback: i32) -> i32 {
    node.get(path).and_then(Node::as_i32).unwrap_or(fallback)
}

fn old_bool(node: &Node, path: &[&str], fallback: bool) -> bool {
    node.get(path).and_then(Node::as_bool).unwrap_or(fallback)
}

fn replace_when(root: &mut Node, path: &[&str], expected: f64, new: Node) {
    if root.get(path).and_then(Node::as_f64) == Some(expected) {
        root.set(path, new);
    }
}

fn legacy_global(root: &mut Node, spigot: &mut Node, version: i32) {
    if version < 11 {
        root.move_path(
            &["settings", "play-in-use-item-spam-threshold"],
            &["settings", "incoming-packet-spam-threshold"],
        );
    }
    if version < 14 {
        replace_when(
            root,
            &["settings", "spam-limiter", "tab-spam-increment"],
            10.0,
            2.into(),
        );
    }
    if version < 15 && root.get(&["settings"]).is_some() {
        root.set(&["settings", "async-chunks", "threads"], (-1).into());
    }
    if version < 21 {
        root.move_path(
            &["use-display-name-in-quit-message"],
            &["settings", "use-display-name-in-quit-message"],
        );
    }
    if version < 23 {
        replace_when(
            root,
            &["settings", "chunk-loading", "global-max-chunk-load-rate"],
            300.0,
            Node::Float(-1.0),
        );
    }
    if version < 25 {
        replace_when(
            root,
            &["settings", "chunk-loading", "player-max-concurrent-loads"],
            4.0,
            Node::Float(20.0),
        );
    }
    if let Some(value) = root.take(&["settings", "async-chunks", "load-threads"])
        && root.get(&["settings", "async-chunks", "threads"]).is_none()
    {
        root.set(
            &["settings", "async-chunks", "threads"],
            value.as_i32().unwrap_or(0).into(),
        );
    }
    for key in ["generation", "enabled", "thread-per-world-generation"] {
        root.take(&["settings", "async-chunks", key]);
    }
    root.move_path(
        &["allow-perm-block-break-exploits"],
        &[
            "settings",
            "unsupported-settings",
            "allow-permanent-block-break-exploits",
        ],
    );
    root.move_path(
        &["settings", "unsupported-settings", "allow-tnt-duplication"],
        &[
            "settings",
            "unsupported-settings",
            "allow-piston-duplication",
        ],
    );
    if let Some(Node::Bool(value)) = root.take(&["settings", "save-player-data"]) {
        spigot.set(&["players", "disable-saving"], Node::Bool(!value));
    }
    if let Some(Node::Bool(false)) = root.take(&["settings", "log-named-entity-deaths"]) {
        spigot.set(&["settings", "log-named-deaths"], Node::Bool(false));
    }
    if let Some(settings) = root.take(&["settings"]) {
        root.inherit(&settings);
    }
    if version <= FINAL_LEGACY_VERSION {
        root.take(&["verbose"]);
        for key in [
            "allow-headless-pistons-readme",
            "allow-permanent-block-break-exploits-readme",
            "allow-piston-duplication-readme",
        ] {
            root.take(&["unsupported-settings", key]);
        }
        root.move_path(
            &["packet-limiter", "limits", "all"],
            &["packet-limiter", "all-packets"],
        );
        root.move_path(
            &["packet-limiter", "limits"],
            &["packet-limiter", "overrides"],
        );
        root.move_path(
            &["packet-limiter", "overrides", "PacketPlayInAutoRecipe"],
            &[
                "packet-limiter",
                "overrides",
                "ServerboundPlaceRecipePacket",
            ],
        );
        moves(root, LEGACY_GLOBAL_MOVES);
        root.move_path(&["loggers"], &["logging"]);
        for (path, translatable, vanilla) in [
            (
                &["messages", "kick", "authentication-servers-down"][..],
                "<lang:multiplayer.disconnect.authservers_down>",
                "",
            ),
            (
                &["messages", "kick", "flying-player"][..],
                "<lang:multiplayer.disconnect.flying>",
                "Flying is not enabled on this server",
            ),
            (
                &["messages", "kick", "flying-vehicle"][..],
                "<lang:multiplayer.disconnect.flying>",
                "Flying is not enabled on this server",
            ),
            (
                &["packet-limiter", "kick-message"][..],
                "<red><lang:disconnect.exceeded_packet_rate>",
                "&cSent too many packets",
            ),
            (&["messages", "kick", "connection-throttle"][..], "", ""),
            (&["messages", "no-permission"][..], "", ""),
        ] {
            if let Some(text) = root.get(path).and_then(Node::scalar_text) {
                let converted = if !translatable.is_empty()
                    && (text == vanilla || (vanilla.is_empty() && text.trim().is_empty()))
                {
                    translatable.to_owned()
                } else {
                    Component::from_legacy(&text).0
                };
                root.set(path, Node::String(converted));
            }
        }
    }
    finish_legacy(root, version);
}

fn finish_legacy(root: &mut Node, version: i32) {
    root.take(&[LEGACY_VERSION_FIELD]);
    root.set(
        &[VERSION_FIELD],
        (FINAL_LEGACY_VERSION + 1).max(version).into(),
    );
}

fn legacy_world(
    root: &mut Node,
    version: i32,
    registries: &Registries,
    legacy_material: impl Fn(&str) -> Option<String>,
) -> Result<()> {
    if version < 13 {
        root.move_path(
            &["enable-old-tnt-cannon-behaviors"],
            &["prevent-tnt-from-moving-in-water"],
        );
    }
    if version < 16
        && let Some(value) = root.take(&["use-chunk-inhabited-timer"])
    {
        root.set(
            &["fixed-chunk-inhabited-time"],
            if value.as_bool().unwrap_or(true) {
                -1
            } else {
                0
            }
            .into(),
        );
    }
    if version < 18
        && let Some(value) = root.take(&["nether-ceiling-void-damage"])
    {
        root.set(
            &["nether-ceiling-void-damage-height"],
            if value.as_bool().unwrap_or(false) {
                128
            } else {
                0
            }
            .into(),
        );
    }
    if version < 19
        && let Some(mut node) = root.take(&["anti-xray", "replacement-blocks"])
    {
        if let Node::List(list) = &mut node
            && let Some(block) = list
                .iter_mut()
                .find(|block| block.as_str() == Some("planks"))
        {
            *block = "oak_planks".into();
        }
        root.set(&["anti-xray", "replacement-blocks"], node);
    }
    if version < 20 {
        root.move_path(
            &["baby-zombie-movement-speed"],
            &["baby-zombie-movement-modifier"],
        );
    }
    if version < 22 && root.get(&["per-player-mob-spawns"]).is_some() {
        root.set(&["per-player-mob-spawns"], Node::Bool(true));
    }
    if version < 24 {
        for (from, to) in [
            ("monsters", "monster"),
            ("animals", "creature"),
            ("water-animals", "water_creature"),
            ("water-ambient", "water_ambient"),
        ] {
            root.move_path(&["spawn-limits", from], &["spawn-limits", to]);
        }
        for (key, default) in [("soft", 32), ("hard", 128)] {
            let distance = old_int(root, &["despawn-ranges", key], default);
            root.take(&["despawn-ranges", key]);
            if distance != default {
                for category in MOB_CATEGORIES {
                    root.set(&["despawn-ranges", category, key], distance.into());
                }
            }
        }
    }
    if version < 27
        && let Some(value) = root.take(&["use-faster-eigencraft-redstone"])
    {
        root.set(
            &["redstone-implementation"],
            if value.as_bool().unwrap_or(false) {
                "EIGENCRAFT"
            } else {
                "VANILLA"
            }
            .into(),
        );
    }
    let items = &["alt-item-despawn-rate", "items"];
    if let Some(old_items) = root.get(items).and_then(Node::as_map) {
        let mut fixed = BTreeMap::new();
        for (key, value) in old_items {
            let resolved = registries
                .resolve(RegistryKind::Item, &key.to_ascii_lowercase())
                .ok()
                .map(|id| id.path().to_owned())
                .or_else(|| legacy_material(key));
            if let Some(item) = resolved {
                fixed.insert(item, value.as_i32().unwrap_or(0).into());
            } else if version < 26 {
                return Err(ConfigError::new(format!("Unknown legacy material {key}")).at(items));
            }
        }
        root.set(items, Node::Map(fixed));
    }
    let treasure = &["treasure-maps-return-already-discovered"];
    if root.get(treasure).is_some() {
        let previous = old_bool(root, treasure, false);
        root.take(treasure);
        for key in ["villager-trade", "loot-tables"] {
            root.set(
                &["treasure-maps-find-already-discovered", key],
                Node::Bool(previous),
            );
        }
    }
    if version <= FINAL_LEGACY_VERSION {
        root.take(&["verbose"]);
        root.move_path(
            &["slime-spawn-height", "swamp-biome"],
            &["slime-spawn-height", "surface-biome"],
        );
        moves(root, LEGACY_WORLD_MOVES);
        for (from, to) in [("MaximumTicks", "maximum"), ("MinimumTicks", "minimum")] {
            root.move_path(&["fishing-time-range", from], &["fishing-time-range", to]);
        }
        root.move_path(
            &["generator-settings", "flat-bedrock"],
            &["environment", "generate-flat-bedrock"],
        );
        root.take(&["generator-settings"]);
        for key in child_keys(root, &["game-mechanics"]) {
            root.move_path(&["game-mechanics", &key], &["misc", &key]);
        }
        root.take(&["game-mechanics"]);
        for key in child_keys(root, &["feature-seeds"]) {
            if key != "generate-random-seeds-for-all" {
                root.move_path(
                    &["feature-seeds", &key],
                    &["feature-seeds", "features", &key],
                );
            }
        }
        if let Some(mode) = root
            .take(&["duplicate-uuid-resolver"])
            .and_then(|node| node.scalar_text())
        {
            let mode = match mode.as_str() {
                "regen" | "regenerate" | "saferegen" | "saferegenerate" => "SAFE_REGEN",
                "remove" | "delete" => "DELETE",
                "silent" | "nothing" => "NOTHING",
                _ => "WARN",
            };
            root.set(
                &["entities", "spawning", "duplicate-uuid", "mode"],
                mode.into(),
            );
        }
        root.move_path(
            &["redstone-implementation"],
            &["misc", "redstone-implementation"],
        );
        if root
            .get(&["misc", "redstone-implementation"])
            .and_then(Node::as_str)
            .is_some_and(|value| value.eq_ignore_ascii_case("alternate-current"))
        {
            root.set(
                &["misc", "redstone-implementation"],
                "alternate_current".into(),
            );
        }
    }
    finish_legacy(root, version);
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegacyConfiguration {
    pub global: Node,
    pub world_defaults: Node,
    pub worlds: BTreeMap<String, Node>,
    pub spigot: Node,
}

pub fn split_legacy(
    mut paper: Node,
    mut spigot: Node,
    registries: &Registries,
    legacy_material: impl Fn(&str) -> Option<String>,
) -> Result<LegacyConfiguration> {
    let version = checked_version(&paper, LEGACY_VERSION_FIELD)?.unwrap_or(0);
    let Some(Node::Map(mut worlds)) = paper.take(&["world-settings"]) else {
        return Err(ConfigError::new("Expected legacy world settings").at(&["world-settings"]));
    };
    let Some(mut world_defaults @ Node::Map(_)) = worlds.remove("default") else {
        return Err(
            ConfigError::new("Expected legacy world defaults").at(&["world-settings", "default"])
        );
    };
    legacy_global(&mut paper, &mut spigot, version);
    legacy_world(&mut world_defaults, version, registries, &legacy_material)?;
    for (name, world) in &mut worlds {
        legacy_world(world, version, registries, &legacy_material)
            .map_err(|e| e.at(&["world-settings", name]))?;
    }
    Ok(LegacyConfiguration {
        global: paper,
        world_defaults,
        worlds,
        spigot,
    })
}
