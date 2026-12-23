//! Read the inherited Spigot and Paper settings for each dimension. Leave the
//! originals intact, including legacy Bukkit names and unrelated sections.
use super::{Value, invalid, read_optional};
use crate::drops::DropSettings;
use std::io;
use std::path::Path;

fn document(path: &Path) -> io::Result<Value> {
    let source = read_optional(path)?;
    let yaml = source.trim_start_matches('\u{feff}');
    if yaml
        .lines()
        .map(str::trim)
        .all(|line| line.is_empty() || line.starts_with('#'))
    {
        return Ok(Value::Null);
    }
    let options = serde_saphyr::options! {
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
        strict_booleans: true,
    };
    let value: Value = serde_saphyr::from_str_with_options(yaml, options)
        .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    if !value.is_object() {
        return Err(invalid(format!("{}: expected a mapping", path.display())));
    }
    Ok(value)
}

impl super::CanvasConfig {
    pub(crate) fn enabled_dimensions(&self, root: &Path) -> io::Result<[bool; 2]> {
        let nether = self
            .paper
            .global
            .loaded
            .document
            .get(&["misc", "enable-nether"])
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        let end = document(&root.join("bukkit.yml"))?["settings"]["allow-end"]
            .as_bool()
            .unwrap_or(true);
        Ok([nether, end])
    }
}

// Keep the native NaturalSpawner order, followed by the ambient category.
pub(crate) const DEFAULT_SPAWN_CAPS: [i32; 7] = [70, 10, 5, 5, 5, 20, 15];

pub(crate) const DEFAULT_SPAWN_TICKS: [i32; 7] = [1, 400, 1, 1, 1, 1, 1];

pub(crate) fn spawn_caps(root: &Path) -> io::Result<([i32; 7], [i32; 7])> {
    let config = document(&root.join("bukkit.yml"))?;
    let keys = [
        "monsters",
        "animals",
        "axolotls",
        "water-underground-creature",
        "water-animals",
        "water-ambient",
        "ambient",
    ];
    let periods = [
        "monster-spawns",
        "animal-spawns",
        "axolotl-spawns",
        "water-underground-creature-spawns",
        "water-spawns",
        "water-ambient-spawns",
        "ambient-spawns",
    ];
    let array = |section: &str, fields: [&str; 7], defaults: [i32; 7]| {
        std::array::from_fn(|i| {
            config[section][fields[i]]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(defaults[i])
        })
    };
    Ok((
        array("spawn-limits", keys, DEFAULT_SPAWN_CAPS),
        array("ticks-per", periods, DEFAULT_SPAWN_TICKS),
    ))
}

/// GlobalConfiguration.ChunkLoadingBasic/Advanced defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkDelivery {
    pub auto_distance: bool,
    pub send_rate: f64,
    pub load_rate: f64,
    pub generate_rate: f64,
    pub concurrent_loads: i32,
    pub concurrent_generates: i32,
}

impl Default for ChunkDelivery {
    fn default() -> Self {
        Self {
            auto_distance: true,
            send_rate: 75.0,
            load_rate: 100.0,
            generate_rate: -1.0,
            concurrent_loads: 0,
            concurrent_generates: 0,
        }
    }
}

impl ChunkDelivery {
    pub(crate) fn load(root: &Path) -> io::Result<Self> {
        let mut result = Self::default();
        let path = root.join("config/paper-global.yml");
        let paper = document(&path)?;
        if let Some(v) = paper.pointer("/chunk-loading-advanced/auto-config-send-distance") {
            result.auto_distance = v.as_bool().ok_or_else(|| {
                invalid(format!(
                    "{}: expected a boolean at chunk-loading-advanced.auto-config-send-distance",
                    path.display()
                ))
            })?;
        }
        for (name, field) in [
            ("send", &mut result.send_rate),
            ("load", &mut result.load_rate),
            ("generate", &mut result.generate_rate),
        ] {
            let key = format!("/chunk-loading-basic/player-max-chunk-{name}-rate");
            let Some(v) = paper.pointer(&key) else {
                continue;
            };
            let rate = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| invalid(format!(
                "{}: expected a finite number at chunk-loading-basic.player-max-chunk-{name}-rate", path.display()
            )))?;
            *field = if rate <= 0. {
                10_000.
            } else {
                rate.clamp(1., 10_000.)
            };
        }
        for (name, field) in [
            ("loads", &mut result.concurrent_loads),
            ("generates", &mut result.concurrent_generates),
        ] {
            let key = format!("/chunk-loading-advanced/player-max-concurrent-chunk-{name}");
            let Some(v) = paper.pointer(&key) else {
                continue;
            };
            *field = v.as_i64().and_then(|n| n.try_into().ok()).ok_or_else(|| invalid(format!(
                "{}: expected an integer at chunk-loading-advanced.player-max-concurrent-chunk-{name}", path.display()
            )))?;
        }
        Ok(result)
    }
}

#[derive(Clone, Debug, Default)]
pub struct StatSettings {
    pub disable_player_saving: bool,
    pub disable_saving: bool,
    pub disable_advancement_saving: bool,
    pub disabled_advancements: Vec<String>,
    pub forced: std::collections::BTreeMap<String, i32>,
}

impl StatSettings {
    pub(crate) fn load(root: &Path) -> io::Result<Self> {
        let config = document(&root.join("spigot.yml"))?;
        let stats = &config["stats"];
        let mut settings = Self {
            disable_player_saving: config["players"]["disable-saving"]
                .as_bool()
                .unwrap_or(false),
            disable_saving: stats["disable-saving"].as_bool().unwrap_or(false),
            disable_advancement_saving: config["advancements"]["disable-saving"]
                .as_bool()
                .unwrap_or(false),
            disabled_advancements: config["advancements"]["disabled"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect(),
            ..Default::default()
        };
        if let Some(fields) = stats["forced-stats"].as_object() {
            for (name, value) in fields {
                if let Some(count) = value.as_i64().and_then(|v| i32::try_from(v).ok()) {
                    let id = if name.contains(':') {
                        name.clone()
                    } else {
                        format!("minecraft:{name}")
                    };
                    settings.forced.insert(id, count);
                }
            }
        }
        Ok(settings)
    }
}

pub(crate) fn time_affects_all_worlds(root: &Path) -> io::Result<bool> {
    let path = root.join("config/paper-global.yml");
    let paper = document(&path)?;
    match paper.pointer("/time/affects-all-worlds") {
        None => Ok(false),
        Some(value) => value.as_bool().ok_or_else(|| {
            invalid(format!(
                "{}: expected a boolean at time.affects-all-worlds",
                path.display()
            ))
        }),
    }
}

/// WorldConfiguration.Maps defaults. None means that a framed map only
/// receives its initial update for that channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSettings {
    pub cursor_limit: usize,
    pub treasure_maps: bool,
    pub find_discovered_villager: bool,
    pub find_discovered_loot: bool,
    pub find_discovered_camp_loot: bool,
    pub pixel_interval: Option<i32>,
    pub decoration_interval: Option<i32>,
}

impl Default for MapSettings {
    fn default() -> Self {
        Self {
            cursor_limit: 128,
            treasure_maps: true,
            find_discovered_villager: false,
            find_discovered_loot: true,
            find_discovered_camp_loot: false,
            pixel_interval: Some(10),
            decoration_interval: Some(50),
        }
    }
}

impl MapSettings {
    fn apply(&mut self, paper: &Value, path: &Path) -> io::Result<()> {
        let Some(maps) = paper.get("maps") else {
            return Ok(());
        };
        if let Some(value) = maps.get("item-frame-cursor-limit") {
            let n = value
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| {
                    invalid(format!(
                        "{}: expected an integer at maps.item-frame-cursor-limit",
                        path.display()
                    ))
                })?;
            self.cursor_limit = n.max(0) as usize;
        }
        for (key, option) in [
            ("item-frame-map-update-interval", &mut self.pixel_interval),
            (
                "item-frame-map-cursor-update-interval",
                &mut self.decoration_interval,
            ),
        ] {
            if let Some(value) = maps.get(key) {
                *option = if value
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("disabled"))
                {
                    None
                } else {
                    Some(
                        value
                            .as_i64()
                            .and_then(|v| i32::try_from(v).ok())
                            .filter(|v| *v > 0)
                            .ok_or_else(|| {
                                invalid(format!(
                                    "{}: expected a positive interval or disabled at maps.{key}",
                                    path.display()
                                ))
                            })?,
                    )
                };
            }
        }
        Ok(())
    }
}

/// Paper uses signed tick intervals and keeps the chance increment in
/// percentage points. The initial chance roll is inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WanderingTrader {
    pub spawn_minute_length: i32,
    pub spawn_day_length: i32,
    pub spawn_chance_failure_increment: i32,
    pub spawn_chance_min: i32,
    pub spawn_chance_max: i32,
}

impl Default for WanderingTrader {
    fn default() -> Self {
        Self {
            spawn_minute_length: 1200,
            spawn_day_length: 24000,
            spawn_chance_failure_increment: 25,
            spawn_chance_min: 25,
            spawn_chance_max: 75,
        }
    }
}

impl WanderingTrader {
    fn apply(&mut self, paper: &Value, path: &Path) -> io::Result<()> {
        let Some(trader) = paper.pointer("/entities/spawning/wandering-trader") else {
            return Ok(());
        };
        for (name, field) in [
            ("spawn-minute-length", &mut self.spawn_minute_length),
            ("spawn-day-length", &mut self.spawn_day_length),
            (
                "spawn-chance-failure-increment",
                &mut self.spawn_chance_failure_increment,
            ),
            ("spawn-chance-min", &mut self.spawn_chance_min),
            ("spawn-chance-max", &mut self.spawn_chance_max),
        ] {
            if let Some(value) = trader.get(name) {
                *field = value
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or_else(|| {
                        invalid(format!(
                            "{}: expected an integer at entities.spawning.wandering-trader.{name}",
                            path.display()
                        ))
                    })?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillagerPatrols {
    pub disable: bool,
    pub spawn_chance: f64,
    pub delay_per_player: bool,
    pub delay_ticks: i32,
    pub start_per_player: bool,
    pub start_day: i32,
}

impl Default for PillagerPatrols {
    fn default() -> Self {
        Self {
            disable: false,
            spawn_chance: 0.2,
            delay_per_player: false,
            delay_ticks: 12_000,
            start_per_player: false,
            start_day: 5,
        }
    }
}

impl PillagerPatrols {
    fn apply(&mut self, paper: &Value, path: &Path) -> io::Result<()> {
        let Some(patrols) = paper.pointer("/entities/behavior/pillager-patrols") else {
            return Ok(());
        };
        let expected = |key, kind| invalid(format!(
            "{}: expected {kind} at entities.behavior.pillager-patrols{key}",
            path.display()
        ));
        for (key, field) in [
            ("/disable", &mut self.disable),
            ("/spawn-delay/per-player", &mut self.delay_per_player),
            ("/start/per-player", &mut self.start_per_player),
        ] {
            if let Some(value) = patrols.pointer(key) {
                *field = value.as_bool().ok_or_else(|| expected(key, "a boolean"))?;
            }
        }
        for (key, field) in [
            ("/spawn-delay/ticks", &mut self.delay_ticks),
            ("/start/day", &mut self.start_day),
        ] {
            if let Some(value) = patrols.pointer(key) {
                *field = value.as_i64().and_then(|n| i32::try_from(n).ok())
                    .ok_or_else(|| expected(key, "an integer"))?;
            }
        }
        if let Some(value) = patrols.get("spawn-chance") {
            self.spawn_chance = value.as_f64().filter(|n| n.is_finite())
                .ok_or_else(|| expected("/spawn-chance", "a finite number"))?;
        }
        Ok(())
    }
}

/// WorldConfiguration.Environment. The destination determines both
/// radii, but the origin enables the special Nether lookup scaling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortalSettings {
    pub search_radius: i32,
    pub create_radius: i32,
    pub scale_search: bool,
    pub nether_ceiling: Option<i32>,
}

impl Default for PortalSettings {
    fn default() -> Self {
        Self {
            search_radius: 128,
            create_radius: 16,
            scale_search: true,
            nether_ceiling: None,
        }
    }
}

impl PortalSettings {
    fn apply(&mut self, paper: &Value, path: &Path) -> io::Result<()> {
        let Some(env) = paper.get("environment") else {
            return Ok(());
        };
        let number = |key: &str, value: &Value| {
            value
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or_else(|| {
                    invalid(format!(
                        "{}: expected integer at environment.{key}",
                        path.display()
                    ))
                })
        };
        for (key, field) in [
            ("portal-search-radius", &mut self.search_radius),
            ("portal-create-radius", &mut self.create_radius),
        ] {
            if let Some(value) = env.get(key) {
                *field = number(key, value)?;
            }
        }
        let key = "portal-search-vanilla-dimension-scaling";
        if let Some(value) = env.get(key) {
            self.scale_search = value.as_bool().ok_or_else(|| {
                invalid(format!(
                    "{}: expected boolean at environment.{key}",
                    path.display()
                ))
            })?;
        }
        let key = "nether-ceiling-void-damage-height";
        if let Some(value) = env.get(key) {
            self.nether_ceiling = if value
                .as_str()
                .is_some_and(|v| v.eq_ignore_ascii_case("disabled"))
            {
                None
            } else {
                Some(number(key, value)?)
            };
        }
        Ok(())
    }

    pub(crate) fn ceiling(self, dimension: crate::level::BuiltinDimension) -> Option<i32> {
        self.nether_ceiling
            .filter(|_| dimension == crate::level::BuiltinDimension::Nether)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Phantoms {
    pub skip_creative: bool,
    pub insomniacs_only: bool,
    pub insomnia_ticks: i32,
    pub min_seconds: i32,
    pub max_seconds: i32,
}

impl Default for Phantoms {
    fn default() -> Self {
        Self {
            skip_creative: true,
            insomniacs_only: true,
            insomnia_ticks: 72_000,
            min_seconds: 60,
            max_seconds: 119,
        }
    }
}

impl Phantoms {
    fn apply(&mut self, paper: &Value, path: &Path) -> io::Result<()> {
        let Some(settings) = paper.pointer("/entities/behavior") else {
            return Ok(());
        };
        for (name, field) in [
            ("player-insomnia-start-ticks", &mut self.insomnia_ticks),
            ("phantoms-spawn-attempt-min-seconds", &mut self.min_seconds),
            ("phantoms-spawn-attempt-max-seconds", &mut self.max_seconds),
        ] {
            if let Some(value) = settings.get(name) {
                *field = value
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or_else(|| {
                        invalid(format!("{}: expected integer at {name}", path.display()))
                    })?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TntSettings {
    /// Zero and negative values disable the regional limit.
    pub max_per_tick: i32,
    pub prevent_moving_in_water: bool,
    pub height_limit: Option<i32>,
}

impl Default for TntSettings {
    fn default() -> Self {
        Self {
            max_per_tick: 100,
            prevent_moving_in_water: false,
            height_limit: None,
        }
    }
}

pub(crate) struct LevelSettings {
    pub tnt: TntSettings,
    pub phantoms: Phantoms,
    pub wandering_trader: WanderingTrader,
    pub pillager_patrols: PillagerPatrols,
    pub hanging_tick_frequency: u32,
    pub maps: MapSettings,
    pub portals: PortalSettings,
    pub tracking: super::TrackingRanges,
    pub thunder_chance: i32,
    pub skeleton_horse_chance: f64,
    pub baby_zombie_movement_modifier: f64,
    pub zombie_villager_infection_chance: Option<f64>,
    pub zombie_aggressive_towards_villager: bool,
    pub enable_zombie_pigmen_portal_spawns: bool,
    pub nerf_pigmen_from_nether_portals: bool,
    pub mob_spawn_range: i8,
    pub monster_spawn_max_light_level: Option<u8>,
    pub disable_chest_cat_detection: bool,
    pub hoppers: crate::hopper::Settings,
    pub disable_creeper_lingering_effect: bool,
    pub zombies_target_turtle_eggs: bool,
    pub piglins_guard_chests: bool,
    pub parrots_are_unaffected_by_player_movement: bool,
    pub drops: DropSettings,
    pub disable_end_credits: bool,
}

impl DropSettings {
    pub fn for_overworld(
        self,
        root: &Path,
        dimension: &Path,
        legacy_name: &str,
    ) -> io::Result<Self> {
        self.for_level(root, dimension, "minecraft:overworld", legacy_name)
            .map(|settings| settings.drops)
    }

    pub(crate) fn for_level(
        mut self,
        root: &Path,
        dimension: &Path,
        id: &str,
        legacy_name: &str,
    ) -> io::Result<LevelSettings> {
        let spigot = document(&root.join("spigot.yml"))?;
        let worlds = &spigot["world-settings"];
        let mut key = id;
        if spigot["config-version"].as_i64().unwrap_or(13) <= 12 && worlds[legacy_name].is_object()
        {
            key = legacy_name;
        }
        let mut tracking = super::TrackingRanges::default();
        let mut hanging_tick_frequency = 100;
        let mut hoppers = crate::hopper::Settings::default();
        let mut tnt = TntSettings::default();
        let mut thunder_chance = 100_000;
        let mut skeleton_horse_chance = 0.01;
        let mut enable_zombie_pigmen_portal_spawns = true;
        let mut mob_spawn_range = 8;
        let mut monster_spawn_max_light_level = None;
        let mut zombie_aggressive_towards_villager = true;
        for layer in [&worlds["default"], &worlds[key]] {
            tracking.spigot(layer);
            if let Some(limit) = layer["max-tnt-per-tick"].as_i64() {
                tnt.max_per_tick = limit as i32;
            }
            if let Some(value) = layer["hanging-tick-frequency"].as_i64() {
                hanging_tick_frequency = value.clamp(1, i64::from(i32::MAX)) as u32;
            }
            if let Some(delay) = layer["ticks-per"]["hopper-transfer"].as_i64() {
                hoppers.transfer = delay as i32;
            }
            if let Some(delay) = layer["ticks-per"]["hopper-check"].as_i64()
                && spigot["config-version"].as_i64().unwrap_or(13) >= 11
            {
                hoppers.check = delay as i32;
            }
            if let Some(amount) = layer["hopper-amount"].as_i64() {
                // Capped again by the selected source stack's actual count.
                hoppers.amount = amount.clamp(0, i64::from(u8::MAX)) as u8;
            }
            if let Some(allowed) = layer["zombie-aggressive-towards-villager"].as_bool() {
                zombie_aggressive_towards_villager = allowed;
            }
            if let Some(allowed) = layer["enable-zombie-pigmen-portal-spawns"].as_bool() {
                enable_zombie_pigmen_portal_spawns = allowed;
            }
            if let Some(chance) = layer["thunder-chance"].as_i64() {
                thunder_chance = chance as i32;
            }
            if let Some(range) = layer["mob-spawn-range"].as_i64() {
                // SpigotWorldConfig stores this setting in a signed byte.
                mob_spawn_range = range as i8;
            }
            if let Some(radius) = layer["merge-radius"]["item"].as_f64() {
                self.merge_radius = radius;
            }
            if let Some(rate) = layer["item-despawn-rate"].as_f64() {
                self.despawn_rate = rate as i32;
            }
        }
        if !self.merge_radius.is_finite() || self.merge_radius < 0.0 {
            return Err(invalid(
                "spigot.yml: expected a finite nonnegative item merge radius",
            ));
        }
        let mut maps = MapSettings::default();
        let mut portals = PortalSettings::default();
        let mut wandering_trader = WanderingTrader::default();
        let mut pillager_patrols = PillagerPatrols::default();
        let mut disable_end_credits = false;
        let mut disable_thunder = false;
        let mut baby_zombie_movement_modifier = 0.5;
        let mut zombie_villager_infection_chance = None;
        let mut nerf_pigmen_from_nether_portals = false;
        let mut disable_chest_cat_detection = false;
        let mut disable_creeper_lingering_effect = false;
        let mut zombies_target_turtle_eggs = true;
        let mut piglins_guard_chests = true;
        let mut parrots_are_unaffected_by_player_movement = false;
        let mut phantoms = Phantoms::default();
        for path in [
            root.join("config/paper-world-defaults.yml"),
            dimension.join("paper-world.yml"),
        ] {
            let paper = document(&path)?;
            maps.apply(&paper, &path)?;
            portals.apply(&paper, &path)?;
            wandering_trader.apply(&paper, &path)?;
            pillager_patrols.apply(&paper, &path)?;
            phantoms.apply(&paper, &path)?;
            tracking.paper(&paper, &path)?;
            if let Some(value) = paper.pointer("/fixes/tnt-entity-height-nerf") {
                tnt.height_limit = if value
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("disabled"))
                {
                    None
                } else {
                    Some(value.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| {
                        invalid(format!("{}: expected integer or disabled at fixes.tnt-entity-height-nerf", path.display()))
                    })?)
                };
            }
            let light = "/entities/spawning/monster-spawn-max-light-level";
            if let Some(v) = paper.pointer(light) {
                // Paper uses @BelowZeroToEmpty IntOr.Default. A dimension
                // override can restore its own limit after a global setting.
                monster_spawn_max_light_level = if v
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("default"))
                {
                    None
                } else {
                    let value = v
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .or_else(|| v.as_str()?.parse::<i32>().ok())
                        .ok_or_else(|| {
                            invalid(format!(
                                "{}: expected an integer or default at {light}",
                                path.display()
                            ))
                        })?;
                    (value >= 0).then_some(value.min(15) as u8)
                };
            }
            let trap = "/entities/spawning/skeleton-horse-thunder-spawn-chance";
            if let Some(value) = paper.pointer(trap) {
                skeleton_horse_chance = if value
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("default"))
                {
                    0.01
                } else {
                    value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                        invalid(format!(
                            "{}: expected a finite chance or default at {trap}",
                            path.display()
                        ))
                    })?
                };
            }
            let chance = "/entities/behavior/zombie-villager-infection-chance";
            if let Some(value) = paper.pointer(chance) {
                zombie_villager_infection_chance = if value
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case("default"))
                {
                    None
                } else {
                    Some(value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                        invalid(format!(
                            "{}: expected a finite percentage or default at {chance}",
                            path.display()
                        ))
                    })?)
                };
            }
            let loot = "/environment/treasure-maps/find-already-discovered/loot-tables";
            if let Some(value) = paper.pointer(loot) {
                // "default" defers to each ExplorationMapFunction. Camps skip
                // discovered starts while ruins and shipwrecks allow them.
                let discovered = if value.as_str() == Some("default") {
                    None
                } else {
                    Some(value.as_bool().ok_or_else(|| {
                        invalid(format!(
                            "{}: expected a boolean or default at {loot}",
                            path.display()
                        ))
                    })?)
                };
                maps.find_discovered_loot = discovered.unwrap_or(true);
                maps.find_discovered_camp_loot = discovered.unwrap_or(false);
            }
            let speed = "/entities/behavior/baby-zombie-movement-modifier";
            if let Some(value) = paper.pointer(speed) {
                baby_zombie_movement_modifier = value
                    .as_f64()
                    .filter(|speed| speed.is_finite())
                    .ok_or_else(|| {
                        invalid(format!(
                            "{}: expected a finite number at {speed}",
                            path.display()
                        ))
                    })?;
            }
            for (key, option) in [
                ("/misc/disable-end-credits", &mut disable_end_credits),
                ("/environment/disable-thunder", &mut disable_thunder),
                (
                    "/environment/treasure-maps/enabled",
                    &mut maps.treasure_maps,
                ),
                (
                    "/environment/treasure-maps/find-already-discovered/villager-trade",
                    &mut maps.find_discovered_villager,
                ),
                (
                    "/entities/behavior/nerf-pigmen-from-nether-portals",
                    &mut nerf_pigmen_from_nether_portals,
                ),
                (
                    "/entities/behavior/disable-chest-cat-detection",
                    &mut disable_chest_cat_detection,
                ),
                (
                    "/hopper/cooldown-when-full",
                    &mut hoppers.cooldown_when_full,
                ),
                (
                    "/fixes/prevent-tnt-from-moving-in-water",
                    &mut tnt.prevent_moving_in_water,
                ),
                (
                    "/hopper/disable-move-event",
                    &mut hoppers.disable_move_event,
                ),
                (
                    "/hopper/ignore-occluding-blocks",
                    &mut hoppers.ignore_occluding_blocks,
                ),
                (
                    "/entities/behavior/disable-creeper-lingering-effect",
                    &mut disable_creeper_lingering_effect,
                ),
                (
                    "/entities/behavior/zombies-target-turtle-eggs",
                    &mut zombies_target_turtle_eggs,
                ),
                (
                    "/entities/behavior/piglins-guard-chests",
                    &mut piglins_guard_chests,
                ),
                (
                    "/entities/behavior/parrots-are-unaffected-by-player-movement",
                    &mut parrots_are_unaffected_by_player_movement,
                ),
                (
                    "/entities/behavior/phantoms-do-not-spawn-on-creative-players",
                    &mut phantoms.skip_creative,
                ),
                (
                    "/entities/behavior/phantoms-only-attack-insomniacs",
                    &mut phantoms.insomniacs_only,
                ),
                (
                    "/entities/behavior/only-merge-items-horizontally",
                    &mut self.only_merge_horizontally,
                ),
                (
                    "/fixes/fix-items-merging-through-walls",
                    &mut self.fix_items_merging_through_walls,
                ),
            ] {
                if let Some(value) = paper.pointer(key) {
                    *option = value.as_bool().ok_or_else(|| {
                        invalid(format!("{}: expected a boolean at {key}", path.display()))
                    })?;
                }
            }
        }
        Ok(LevelSettings {
            tnt,
            wandering_trader,
            pillager_patrols,
            hanging_tick_frequency,
            maps,
            portals,
            tracking,
            drops: self,
            thunder_chance: if disable_thunder { 0 } else { thunder_chance },
            skeleton_horse_chance,
            baby_zombie_movement_modifier,
            zombie_villager_infection_chance,
            zombie_aggressive_towards_villager,
            enable_zombie_pigmen_portal_spawns,
            nerf_pigmen_from_nether_portals,
            mob_spawn_range,
            monster_spawn_max_light_level,
            disable_chest_cat_detection,
            hoppers,
            disable_creeper_lingering_effect,
            zombies_target_turtle_eggs,
            piglins_guard_chests,
            parrots_are_unaffected_by_player_movement,
            phantoms,
            disable_end_credits,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn end_credits_follow_paper_defaults_and_dimension_override() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let end = root.join("the_end");
        let settings =
            || DropSettings::default().for_level(root, &end, "minecraft:the_end", "world_the_end");
        assert!(!settings()?.disable_end_credits);
        fs::create_dir(&end)?;
        fs::create_dir(root.join("config"))?;
        fs::write(
            root.join("config/paper-world-defaults.yml"),
            "misc: {disable-end-credits: true}",
        )?;
        assert!(settings()?.disable_end_credits);
        let path = end.join("paper-world.yml");
        fs::write(&path, "misc: {disable-end-credits: false}")?;
        assert!(!settings()?.disable_end_credits);
        fs::write(&path, "misc: {disable-end-credits: 1}")?;
        assert!(settings().is_err());
        Ok(())
    }

    #[test]
    fn item_policies_overlay_per_field_and_do_not_change_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dim = root.join("world");
        let base = DropSettings {
            always_wait_for_merge: true,
            ..Default::default()
        };
        assert_eq!(base.for_overworld(root, &dim, "world").unwrap(), base);
        fs::create_dir(&dim).unwrap();
        fs::create_dir(root.join("config")).unwrap();
        let spigot = "config-version: 12\nworld-settings:\n  default:\n    merge-radius: { item: 2.5 }\n  world:\n    item-despawn-rate: 122\n  minecraft:overworld:\n    item-despawn-rate: 433\n";
        fs::write(root.join("spigot.yml"), spigot).unwrap();
        fs::write(root.join("config/paper-world-defaults.yml"), "entities:\n  behavior:\n    only-merge-items-horizontally: true\nfixes: { fix-items-merging-through-walls: false }\n").unwrap();
        fs::write(
            dim.join("paper-world.yml"),
            "fixes: { fix-items-merging-through-walls: true }\n",
        )
        .unwrap();
        let resolved = base.for_overworld(root, &dim, "world").unwrap();
        assert_eq!(
            resolved,
            DropSettings {
                merge_radius: 2.5,
                despawn_rate: 122,
                fix_items_merging_through_walls: true,
                only_merge_horizontally: true,
                ..base
            }
        );
        assert_eq!(fs::read_to_string(root.join("spigot.yml")).unwrap(), spigot);
        assert_eq!(
            base.for_overworld(root, &dim, "other")
                .unwrap()
                .despawn_rate,
            433
        );
        fs::write(
            dim.join("paper-world.yml"),
            "fixes: { fix-items-merging-through-walls: 10 }",
        )
        .unwrap();
        assert!(base.for_overworld(root, &dim, "world").is_err());
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EnvironmentSettings {
    pub void_damage: f32,
    pub void_offset: f64,
    pub fire_tick_delay: i32,
    pub max_fluid_ticks: usize,
    pub max_block_ticks: usize,
    pub disable_ice_and_snow: bool,
    pub disable_explosion_knockback: bool,
    pub optimize_explosions: bool,
    pub flat_bedrock: bool,
    pub water_over_lava_delay: i32,
    pub locate_outside_border: bool,
    pub allow_using_signs_inside_spawn_protection: bool,
}

impl Default for EnvironmentSettings {
    fn default() -> Self {
        Self {
            void_damage: 4.,
            void_offset: -64.,
            fire_tick_delay: 30,
            max_fluid_ticks: 65_536,
            max_block_ticks: 65_536,
            disable_ice_and_snow: false,
            disable_explosion_knockback: false,
            optimize_explosions: false,
            flat_bedrock: false,
            water_over_lava_delay: 5,
            locate_outside_border: false,
            allow_using_signs_inside_spawn_protection: false,
        }
    }
}

impl EnvironmentSettings {
    pub(crate) fn fire_delay(self, vanilla_delay: u8) -> i32 {
        self.fire_tick_delay + i32::from(vanilla_delay - 30)
    }

    pub(crate) fn structure_border(
        self,
        border: crate::level::BorderState,
    ) -> crate::level::BorderState {
        if self.locate_outside_border {
            crate::level::BorderState {
                center_x: 0.,
                center_z: 0.,
                size: 60_000_000.,
                ..border
            }
        } else {
            border
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CommandBlockPermissions {
    pub level: u8,
    pub force_level: bool,
}

impl Default for CommandBlockPermissions {
    fn default() -> Self {
        Self {
            level: 2,
            force_level: true,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LootableSettings {
    pub auto_replenish: bool,
    pub restrict_reloot: bool,
    pub reset_seed: bool,
    pub max_refills: i64,
    pub refresh_min: i64,
    pub refresh_max: i64,
    pub reloot_time: Option<i64>,
    pub retain_shulker_table: bool,
}

impl Default for LootableSettings {
    fn default() -> Self {
        Self {
            auto_replenish: false,
            restrict_reloot: true,
            reset_seed: true,
            max_refills: -1,
            refresh_min: 43_200_000,
            refresh_max: 172_800_000,
            reloot_time: None,
            retain_shulker_table: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct GameplaySettings {
    pub environment: EnvironmentSettings,
    pub command_blocks: CommandBlockPermissions,
    pub lootables: LootableSettings,
}

impl GameplaySettings {
    pub(crate) fn load(
        paper: Option<&super::PaperConfig>,
        directory: &Path,
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<Self> {
        use crate::paper_config_runtime::{
            Node,
            configuration::{WORLD_CONFIG_FILE, WorldContext},
            mapping::ConfigurationPart,
        };
        let defaults;
        let paper = match paper {
            Some(paper) => paper,
            None if directory.join(WORLD_CONFIG_FILE).try_exists()? => {
                defaults = super::PaperConfig::default();
                &defaults
            }
            None => return Ok(Self::default()),
        };
        let world = paper.resolve_world(&WorldContext {
            directory: directory.to_owned(),
            key: dimension
                .id()
                .parse()
                .expect("built-in dimension identifier"),
            spigot: Default::default(),
        })?;
        let world = &world.loaded.configuration;
        let value = |section, field| world.setting(&[section, field]);
        let env = |field| value("environment", field);
        let command = |field| value("command-blocks", field);
        let loot = |field| value("lootables", field);
        let duration = |field| {
            loot(field)
                .and_then(Node::as_str)
                .filter(|text| !text.eq_ignore_ascii_case("disabled"))
                .and_then(|text| crate::paper_config_runtime::types::Duration::of(text).ok())
                .map(|duration| duration.seconds().max(0) * 1000)
        };
        let mut settings = Self::default();
        let e = &mut settings.environment;
        e.allow_using_signs_inside_spawn_protection =
            value("spawn", "allow-using-signs-inside-spawn-protection")
                .and_then(Node::as_bool)
                .unwrap_or(false);
        if let Some(amount) = env("void-damage-amount") {
            e.void_damage = amount.as_f64().unwrap_or(0.).max(0.) as f32;
        }
        e.void_offset = env("void-damage-min-build-height-offset")
            .and_then(Node::as_f64)
            .unwrap_or(e.void_offset);
        e.fire_tick_delay = env("fire-tick-delay")
            .and_then(Node::as_i64)
            .map_or(e.fire_tick_delay, |n| {
                n.clamp(0, i64::from(i32::MAX) - 9) as i32
            });
        e.max_fluid_ticks = env("max-fluid-ticks")
            .and_then(Node::as_i64)
            .map_or(e.max_fluid_ticks, |n| n.max(0) as usize);
        e.max_block_ticks = env("max-block-ticks")
            .and_then(Node::as_i64)
            .map_or(e.max_block_ticks, |n| n.max(0) as usize);
        e.disable_ice_and_snow = env("disable-ice-and-snow")
            .and_then(Node::as_bool)
            .unwrap_or(e.disable_ice_and_snow);
        e.disable_explosion_knockback = env("disable-explosion-knockback")
            .and_then(Node::as_bool)
            .unwrap_or(e.disable_explosion_knockback);
        e.optimize_explosions = env("optimize-explosions")
            .and_then(Node::as_bool)
            .unwrap_or(e.optimize_explosions);
        e.flat_bedrock = env("generate-flat-bedrock")
            .and_then(Node::as_bool)
            .unwrap_or(e.flat_bedrock);
        e.water_over_lava_delay = env("water-over-lava-flow-speed")
            .and_then(Node::as_i64)
            .map_or(e.water_over_lava_delay, |n| {
                n.clamp(0, i64::from(i32::MAX)) as i32
            });
        e.locate_outside_border = env("locate-structures-outside-world-border")
            .and_then(Node::as_bool)
            .unwrap_or(e.locate_outside_border);
        settings.command_blocks.level = command("permissions-level")
            .and_then(Node::as_i64)
            .unwrap_or(2)
            .clamp(0, 4) as u8;
        settings.command_blocks.force_level = command("force-follow-perm-level")
            .and_then(Node::as_bool)
            .unwrap_or(true);
        let l = &mut settings.lootables;
        l.auto_replenish = loot("auto-replenish")
            .and_then(Node::as_bool)
            .unwrap_or(l.auto_replenish);
        l.restrict_reloot = loot("restrict-player-reloot")
            .and_then(Node::as_bool)
            .unwrap_or(l.restrict_reloot);
        l.reset_seed = loot("reset-seed-on-fill")
            .and_then(Node::as_bool)
            .unwrap_or(l.reset_seed);
        l.max_refills = loot("max-refills")
            .and_then(Node::as_i64)
            .unwrap_or(l.max_refills);
        l.refresh_min = duration("refresh-min").unwrap_or(l.refresh_min);
        l.refresh_max = duration("refresh-max")
            .unwrap_or(l.refresh_max)
            .max(l.refresh_min);
        l.reloot_time = duration("restrict-player-reloot-time");
        l.retain_shulker_table = loot("retain-unlooted-shulker-box-loot-table-on-non-player-break")
            .and_then(Node::as_bool)
            .unwrap_or(l.retain_shulker_table);
        Ok(settings)
    }
}

#[test]
fn environment_overrides_inherit_world_defaults_and_support_disabled_void_damage() -> io::Result<()>
{
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("paper-world.yml"),
        "environment: {void-damage-amount: disabled, max-block-ticks: 0, disable-ice-and-snow: true}\n",
    )?;
    let paper = super::PaperConfig::from_yaml(
        "",
        "environment: {void-damage-amount: 9, void-damage-min-build-height-offset: -20, fire-tick-delay: 300, max-fluid-ticks: 1, max-block-ticks: 2, water-over-lava-flow-speed: 9}",
        Default::default(),
        &mut crate::paper_config_runtime::migrations::ServerProperties::new(),
        None,
    )?;
    let settings = GameplaySettings::load(
        Some(&paper),
        dir.path(),
        crate::level::BuiltinDimension::Overworld,
    )?
    .environment;
    assert_eq!(settings.void_damage, 0.);
    assert_eq!(settings.void_offset, -20.);
    assert_eq!(settings.fire_tick_delay, 300);
    assert_eq!(settings.max_fluid_ticks, 1);
    assert_eq!(settings.max_block_ticks, 0);
    assert_eq!(settings.water_over_lava_delay, 9);
    assert!(settings.disable_ice_and_snow);
    Ok(())
}
