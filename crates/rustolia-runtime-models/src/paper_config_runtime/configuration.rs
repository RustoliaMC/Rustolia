use super::{
    ConfigError, Node, Result, VERSION_FIELD,
    defaults::{GLOBAL, WORLD},
    mapping::{ConfigurationPart, SpigotInitializer, SpigotWorldSettings},
    migrations::{self, LegacyConfiguration, MigrationReport, ServerProperties},
    schema,
    serializers::{Identifier, Registries},
    tree::{ConfigurationLoader, Map},
    types::{
        ArrowDespawnRate, AutosavePeriod, DespawnRange, Duration, IntOr, ResolvedDespawnRange,
    },
};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

pub const CONFIG_DIR: &str = "config";
pub const GLOBAL_CONFIG_FILE: &str = "paper-global.yml";
pub const WORLD_DEFAULTS_FILE: &str = "paper-world-defaults.yml";
pub const WORLD_CONFIG_FILE: &str = "paper-world.yml";
pub const WORLD_DEFAULTS_KEY: &str = "configurations:__world_defaults__";

const GLOBAL_HEADER: &str = "This is the global configuration file for Paper.
As you can see, there's a lot to configure. Some options may impact gameplay, so use
with caution, and make sure you know what each option does before configuring.

If you need help with the configuration or have any questions related to Paper,
join us in our Discord or check the docs page.

The world configuration options have been moved inside
their respective world folder. The files are named paper-world.yml

File Reference: https://docs.papermc.io/paper/reference/global-configuration/
Docs: https://docs.papermc.io/
Discord: https://discord.gg/papermc
Website: https://papermc.io/";

const WORLD_DEFAULTS_HEADER: &str = "This is the world defaults configuration file for Paper.
As you can see, there's a lot to configure. Some options may impact gameplay, so use
with caution, and make sure you know what each option does before configuring.

If you need help with the configuration or have any questions related to Paper,
join us in our Discord or check the docs page.

Configuration options here apply to all worlds, unless you specify overrides inside
the world-specific config file inside each world folder.

File Reference: https://docs.papermc.io/paper/reference/world-configuration/
Docs: https://docs.papermc.io/
Discord: https://discord.gg/papermc
Website: https://papermc.io/";

const WORLD_HEADER: &str = "This is a world configuration file for Paper.
This file may start empty but can be filled with settings to override ones in the config/paper-world-defaults.yml

For more information, see https://docs.papermc.io/paper/reference/configuration/#per-world-configuration";

const ITEM_OBFUSCATION: &[&str] = &["anticheat", "obfuscation", "items"];

#[derive(Debug, Clone, PartialEq)]
pub struct GlobalConfiguration(Node);

impl ConfigurationPart for GlobalConfiguration {
    fn node(&self) -> &Node {
        &self.0
    }
}

impl Default for GlobalConfiguration {
    fn default() -> Self {
        let mut values = schema::defaults(GLOBAL);
        values.take(ITEM_OBFUSCATION);
        Self(values)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalRuntimeSettings {
    pub io_threads: i32,
    pub worker_threads: i32,
    pub chat_core_threads: i32,
    pub chat_max_threads: i32,
    pub region_threads: i32,
    pub region_grid_exponent: i32,
    pub region_scheduler: String,
}

impl GlobalConfiguration {
    pub const CURRENT_VERSION: i32 = migrations::GLOBAL_VERSION;

    pub fn version(&self) -> i32 {
        integer(&self.0, &[VERSION_FIELD], Self::CURRENT_VERSION)
    }

    pub fn max_player_auto_save_per_tick(&self) -> i32 {
        let section = "player-auto-save";
        let configured = integer(&self.0, &[section, "max-per-tick"], -1);
        if configured >= 0 {
            return configured;
        }
        let rate = integer(&self.0, &[section, "rate"], -1);
        if rate == 1 || rate > 100 { 10 } else { 20 }
    }

    pub fn runtime_settings(&self) -> GlobalRuntimeSettings {
        let core = integer(
            &self.0,
            &["misc", "chat-threads", "chat-executor-core-size"],
            -1,
        )
        .max(0);
        let max = integer(
            &self.0,
            &["misc", "chat-threads", "chat-executor-max-size"],
            -1,
        );
        GlobalRuntimeSettings {
            io_threads: integer(&self.0, &["chunk-system", "io-threads"], -1),
            worker_threads: integer(&self.0, &["chunk-system", "worker-threads"], -1),
            chat_core_threads: core,
            chat_max_threads: if max <= 0 { i32::MAX } else { max.max(core) },
            region_threads: integer(&self.0, &["threaded-regions", "threads"], -1),
            region_grid_exponent: integer(&self.0, &["threaded-regions", "grid-exponent"], 4)
                .clamp(0, 31),
            region_scheduler: self
                .setting(&["threaded-regions", "scheduler"])
                .and_then(Node::as_str)
                .unwrap_or("AFFINITY")
                .to_owned(),
        }
    }

    pub fn packet_limit(&self, packet_id: Option<&str>) -> Option<PacketLimit> {
        let node = match packet_id {
            Some(packet_id) => self.setting(&["packet-limiter", "overrides", packet_id]),
            None => self.setting(&["packet-limiter", "all-packets"]),
        }?;
        Some(PacketLimit {
            interval: node.get(&["interval"])?.as_f64()?,
            max_packet_rate: node.get(&["max-packet-rate"])?.as_f64()?,
            action: if node.get(&["action"]).and_then(Node::as_str) == Some("DROP") {
                PacketViolation::Drop
            } else {
                PacketViolation::Kick
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketViolation {
    Kick,
    Drop,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PacketLimit {
    pub interval: f64,
    pub max_packet_rate: f64,
    pub action: PacketViolation,
}

impl PacketLimit {
    pub fn enabled(self) -> bool {
        self.interval > 0.0 && self.max_packet_rate > 0.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PaperServerConfiguration<'a> {
    pub global: &'a GlobalConfiguration,
    pub server_online_mode: bool,
    pub spigot_bungee: bool,
}

impl PaperServerConfiguration<'_> {
    pub fn is_proxy_online_mode(self) -> bool {
        self.server_online_mode
            || (self.spigot_bungee
                && boolean(
                    self.global.node(),
                    &["proxies", "bungee-cord", "online-mode"],
                    true,
                ))
            || (self.velocity_enabled()
                && boolean(
                    self.global.node(),
                    &["proxies", "velocity", "online-mode"],
                    true,
                ))
    }

    pub fn is_proxy_enabled(self) -> bool {
        self.spigot_bungee || self.velocity_enabled()
    }

    fn velocity_enabled(self) -> bool {
        boolean(
            self.global.node(),
            &["proxies", "velocity", "enabled"],
            false,
        )
    }
}

/// Paper world configuration and resolved values. The despawn, vertical
/// tracking, arrow lifetime, autosave, entity save limit, unload delay, and
/// feature seed accessors are available for configuration compatibility.
/// The native server does not enforce these settings.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldConfiguration {
    values: Node,
    world_key: String,
    spigot: SpigotWorldSettings,
    despawn_ranges: BTreeMap<String, (ResolvedDespawnRange, ResolvedDespawnRange)>,
}

#[test]
fn compatibility_settings_resolve_per_world_and_preserve_sparse_overrides() {
    use super::{serializers::RegistryKind, types::DespawnShape};

    let mut registries = Registries::default();
    let feature = "minecraft:ore".parse::<Identifier>().unwrap();
    registries.replace(RegistryKind::Feature, [feature.clone()]);
    let configs = PaperConfigurations::new("config", registries);
    let defaults = serde_saphyr::from_str(
        "chunks:\n  auto-save-interval: 120\n  delay-chunk-unloads-by: 3s\n",
    )
    .unwrap();
    let defaults = configs
        .read_world_defaults(Some(defaults), SpigotWorldSettings::default())
        .unwrap();
    let world: Node = serde_saphyr::from_str(
        "_version: 31
chunks:
  entity-per-chunk-save-limit:
    arrow: 4
entities:
  tracking-range-y:
    monster: 33
  spawning:
    creative-arrow-despawn-rate: 30
    non-player-arrow-despawn-rate: 60
    despawn-ranges:
      monster:
        hard: 96
feature-seeds:
  features:
    ore: 73
",
    )
    .unwrap();
    let context = WorldContext {
        directory: PathBuf::from("world"),
        key: "minecraft:overworld".parse().unwrap(),
        spigot: SpigotWorldSettings::default(),
    };
    let loaded = configs
        .read_world(Some(world.clone()), &defaults.document, &context, || {
            panic!("an explicit feature seed requires no random draw")
        })
        .unwrap();
    let config = loaded.configuration;
    assert_eq!(loaded.document, world);
    assert_eq!(config.autosave_period(6000).unwrap(), 120);
    assert_eq!(config.chunk_unload_delay_ticks().unwrap(), 60);
    assert_eq!(
        config.entity_per_chunk_save_limit(&"arrow".parse().unwrap()),
        4
    );
    assert_eq!(config.tracking_range_y(TrackingCategory::Monster, 48), 33);
    assert_eq!(config.arrow_despawn_rate(true).unwrap(), 30);
    assert_eq!(config.arrow_despawn_rate(false).unwrap(), 60);
    assert_eq!(config.feature_seed(&feature), 73);
    let hard = config.despawn_range("monster", true).unwrap();
    assert!(!hard.should_despawn(DespawnShape::Ellipsoid, 95.0f64.powi(2), 0., 0., 0.));
    assert!(hard.should_despawn(DespawnShape::Ellipsoid, 97.0f64.powi(2), 0., 0., 0.));
}

impl Default for WorldConfiguration {
    fn default() -> Self {
        let values = schema::defaults(WORLD);
        Self {
            despawn_ranges: precompute_despawn_ranges(&values).unwrap_or_default(),
            values,
            world_key: WORLD_DEFAULTS_KEY.to_owned(),
            spigot: SpigotWorldSettings::default(),
        }
    }
}

impl ConfigurationPart for WorldConfiguration {
    fn node(&self) -> &Node {
        &self.values
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackingCategory {
    EnderDragon,
    Display,
    Player,
    Misc,
    Animal,
    Monster,
    Other,
}

impl WorldConfiguration {
    pub const CURRENT_VERSION: i32 = migrations::WORLD_VERSION;

    pub fn world_key(&self) -> &str {
        &self.world_key
    }
    pub fn is_default(&self) -> bool {
        self.world_key == WORLD_DEFAULTS_KEY
    }
    pub fn version(&self) -> i32 {
        integer(&self.values, &[VERSION_FIELD], Self::CURRENT_VERSION)
    }

    pub fn autosave_period(&self, server_autosave_period: i32) -> Result<i32> {
        let default = Node::from("default");
        let node = self
            .setting(&["chunks", "auto-save-interval"])
            .unwrap_or(&default);
        Ok(AutosavePeriod::parse(node)?.value(server_autosave_period))
    }

    pub fn arrow_despawn_rate(&self, creative: bool) -> Result<i32> {
        let key = if creative {
            "creative-arrow-despawn-rate"
        } else {
            "non-player-arrow-despawn-rate"
        };
        let default = Node::from("default");
        let node = self
            .setting(&["entities", "spawning", key])
            .unwrap_or(&default);
        Ok(ArrowDespawnRate::parse(node)?.value(self.spigot.arrow_despawn_rate))
    }

    pub fn entity_per_chunk_save_limit(&self, entity_id: &Identifier) -> i32 {
        integer(
            &self.values,
            &[
                "chunks",
                "entity-per-chunk-save-limit",
                &entity_id.serialize(true),
            ],
            -1,
        )
    }

    pub fn feature_seed(&self, id: &Identifier) -> i64 {
        self.setting(&["feature-seeds", "features", &id.to_string()])
            .and_then(Node::as_i64)
            .unwrap_or(-1)
    }

    pub fn chunk_unload_delay_ticks(&self) -> Result<i64> {
        let node = self
            .setting(&["chunks", "delay-chunk-unloads-by"])
            .ok_or_else(|| ConfigError::new("Missing chunk unload delay"))?;
        Ok(Duration::from_node(node)?.ticks())
    }

    pub fn despawn_range(&self, category: &str, hard: bool) -> Option<ResolvedDespawnRange> {
        self.despawn_ranges
            .get(category)
            .map(|ranges| if hard { ranges.0 } else { ranges.1 })
    }

    pub fn tracking_range_y(&self, category: TrackingCategory, fallback: i32) -> i32 {
        let key = match category {
            TrackingCategory::EnderDragon => return -1,
            TrackingCategory::Display => "display",
            TrackingCategory::Player => "player",
            TrackingCategory::Misc => "misc",
            TrackingCategory::Animal => "animal",
            TrackingCategory::Monster => "monster",
            TrackingCategory::Other => "other",
        };
        self.setting(&["entities", "tracking-range-y", key])
            .and_then(|node| IntOr::<false>::parse(node, false).ok())
            .map_or(fallback, |value| value.or(fallback))
    }
}

fn integer(node: &Node, path: &[&str], default: i32) -> i32 {
    node.get(path).and_then(Node::as_i32).unwrap_or(default)
}

fn boolean(node: &Node, path: &[&str], default: bool) -> bool {
    node.get(path).and_then(Node::as_bool).unwrap_or(default)
}

fn precompute_despawn_ranges(
    values: &Node,
) -> Result<BTreeMap<String, (ResolvedDespawnRange, ResolvedDespawnRange)>> {
    let Some(ranges) = values
        .get(&["entities", "spawning", "despawn-ranges"])
        .and_then(Node::as_map)
    else {
        return Ok(BTreeMap::new());
    };
    ranges
        .iter()
        .map(|(category, pair)| {
            let range = |key, default| {
                pair.get(&[key])
                    .ok_or_else(|| ConfigError::new("Expected a despawn range"))
                    .and_then(DespawnRange::parse)
                    .and_then(|range| range.resolve(default, category))
                    .map_err(|error| {
                        error.at(&["entities", "spawning", "despawn-ranges", category, key])
                    })
            };
            let hard = if category == "water_ambient" { 64 } else { 128 };
            Ok((category.clone(), (range("hard", hard)?, range("soft", 32)?)))
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Loaded<T> {
    pub configuration: T,
    /// Backing document for this file. World documents contain only world-specific settings.
    pub document: Node,
    pub migration: MigrationReport,
    pub warnings: Vec<ConfigError>,
    pub first_start: bool,
}

#[derive(Debug, Clone)]
pub struct WorldContext {
    pub directory: PathBuf,
    pub key: Identifier,
    pub spigot: SpigotWorldSettings,
}

#[derive(Debug, Clone)]
pub struct PaperConfigurations {
    directory: PathBuf,
    pub registries: Registries,
}

impl PaperConfigurations {
    pub fn new(directory: impl Into<PathBuf>, registries: Registries) -> Self {
        Self {
            directory: directory.into(),
            registries,
        }
    }

    pub fn read_global(
        &self,
        source: Option<Node>,
        properties: &mut ServerProperties,
        velocity_secret: Option<&str>,
    ) -> Result<Loaded<GlobalConfiguration>> {
        let first_start = source.is_none();
        let mut source = source.unwrap_or_else(Node::map);
        let mut migrated_properties = properties.clone();
        let report = migrations::migrate_global(&mut source, &mut migrated_properties)?;
        let mut mapped = schema::apply(GLOBAL, &source, &self.registries, true)?;
        // Paper leaves the deepest obfuscation object uninitialized when its section is virtual.
        if source.get(ITEM_OBFUSCATION).is_none() {
            mapped.values.take(ITEM_OBFUSCATION);
            mapped.document.take(ITEM_OBFUSCATION);
        }
        if boolean(&mapped.values, &["proxies", "velocity", "enabled"], false) {
            if let Some(secret) = velocity_secret.filter(|value| !value.is_empty()) {
                mapped
                    .values
                    .set(&["proxies", "velocity", "secret"], secret.into());
                mapped
                    .document
                    .set(&["proxies", "velocity", "secret"], secret.into());
            }
            if mapped
                .values
                .get(&["proxies", "velocity", "secret"])
                .and_then(Node::as_str)
                .is_none_or(str::is_empty)
            {
                mapped
                    .values
                    .set(&["proxies", "velocity", "enabled"], Node::Bool(false));
                mapped
                    .document
                    .set(&["proxies", "velocity", "enabled"], Node::Bool(false));
                mapped.warnings.push(
                    ConfigError::new(
                        "Velocity is enabled, but no secret key was specified. Disabling velocity.",
                    )
                    .at(&["proxies", "velocity"]),
                );
            }
        }
        *properties = migrated_properties;
        Ok(Loaded {
            configuration: GlobalConfiguration(mapped.values),
            document: mapped.document,
            migration: report,
            warnings: mapped.warnings,
            first_start,
        })
    }

    pub fn read_world_defaults(
        &self,
        source: Option<Node>,
        spigot: SpigotWorldSettings,
    ) -> Result<Loaded<WorldConfiguration>> {
        let first_start = source.is_none();
        let mut source = source.unwrap_or_else(Node::map);
        let report = migrations::migrate_world(&mut source)?;
        self.map_world(
            source,
            None,
            WORLD_DEFAULTS_KEY.to_owned(),
            spigot,
            report,
            first_start,
        )
    }

    pub fn read_world(
        &self,
        source: Option<Node>,
        defaults: &Node,
        context: &WorldContext,
        seed: impl FnMut() -> Result<i64>,
    ) -> Result<Loaded<WorldConfiguration>> {
        if context.key.to_string() == WORLD_DEFAULTS_KEY {
            return Err(ConfigError::new(
                "Cannot create a world map with the defaults context",
            ));
        }
        let first_start = source.is_none();
        let mut source = source.unwrap_or_else(Node::map);
        let report = migrations::migrate_world(&mut source)?;
        migrations::generate_feature_seeds(&mut source, defaults, &self.registries, seed)?;
        self.map_world(
            source,
            Some(defaults),
            context.key.to_string(),
            context.spigot,
            report,
            first_start,
        )
    }

    fn map_world(
        &self,
        mut source: Node,
        defaults: Option<&Node>,
        world_key: String,
        spigot: SpigotWorldSettings,
        migration: MigrationReport,
        first_start: bool,
    ) -> Result<Loaded<WorldConfiguration>> {
        let original = source.clone();
        if let Some(defaults) = defaults {
            source.inherit(defaults);
        }
        SpigotInitializer::MaxEntityCollisions.apply(
            &mut source,
            &["collisions", "max-entity-collisions"],
            spigot,
        );
        let mut mapped = schema::apply(WORLD, &source, &self.registries, defaults.is_none())?;
        let forced = &["chunks", "prevent-moving-into-unloaded-chunks"];
        mapped.values.set(forced, Node::Bool(true));
        if defaults.is_none() {
            mapped.document.set(forced, Node::Bool(true));
            for path in [
                &["feature-seeds", "features"][..],
                &["chunks", "entity-per-chunk-save-limit"][..],
                &["entities", "spawning", "alt-item-despawn-rate", "items"][..],
                &["entities", "spawning", "despawn-time"][..],
            ] {
                if mapped
                    .values
                    .get(path)
                    .and_then(Node::as_map)
                    .is_some_and(Map::is_empty)
                {
                    mapped.document.take(path);
                }
            }
        }
        let despawn_ranges = precompute_despawn_ranges(&mapped.values)?;
        Ok(Loaded {
            configuration: WorldConfiguration {
                values: mapped.values,
                world_key,
                spigot,
                despawn_ranges,
            },
            document: if defaults.is_none() {
                mapped.document
            } else {
                original
            },
            migration,
            warnings: mapped.warnings,
            first_start,
        })
    }

    pub fn load_global(
        &self,
        properties: &mut ServerProperties,
        velocity_secret: Option<&str>,
    ) -> Result<Loaded<GlobalConfiguration>> {
        let loader = ConfigurationLoader {
            header: Some(GLOBAL_HEADER),
        };
        let path = self.directory.join(GLOBAL_CONFIG_FILE);
        let mut migrated = properties.clone();
        let mut loaded = self.read_global(loader.load(&path)?, &mut migrated, velocity_secret)?;
        save_loaded(loader, &path, &mut loaded)?;
        *properties = migrated;
        Ok(loaded)
    }

    pub fn load_world_defaults(
        &self,
        spigot: SpigotWorldSettings,
    ) -> Result<Loaded<WorldConfiguration>> {
        let loader = ConfigurationLoader {
            header: Some(WORLD_DEFAULTS_HEADER),
        };
        let path = self.directory.join(WORLD_DEFAULTS_FILE);
        let mut loaded = self.read_world_defaults(loader.load(&path)?, spigot)?;
        save_loaded(loader, &path, &mut loaded)?;
        Ok(loaded)
    }

    pub fn load_world(&self, context: &WorldContext) -> Result<Loaded<WorldConfiguration>> {
        let header = format!("{WORLD_HEADER}\n\nWorld: {}", context.key);
        let loader = ConfigurationLoader {
            header: Some(&header),
        };
        let defaults = self.directory.join(WORLD_DEFAULTS_FILE);
        let defaults = loader
            .load(&defaults)?
            .ok_or_else(|| ConfigError::new("World defaults configuration file does not exist"))?;
        let path = context.directory.join(WORLD_CONFIG_FILE);
        let mut loaded = self.read_world(loader.load(&path)?, &defaults, context, || {
            let mut bytes = [0; 8];
            getrandom::fill(&mut bytes).map_err(|error| ConfigError::new(error.to_string()))?;
            Ok(i64::from_ne_bytes(bytes))
        })?;
        save_loaded(loader, &path, &mut loaded)?;
        Ok(loaded)
    }

    pub fn reload(
        &self,
        properties: &mut ServerProperties,
        velocity_secret: Option<&str>,
        defaults_spigot: SpigotWorldSettings,
        worlds: &[WorldContext],
    ) -> Result<LoadedConfigurations> {
        let global = self.load_global(properties, velocity_secret)?;
        let defaults = self.load_world_defaults(defaults_spigot)?;
        let worlds = worlds
            .iter()
            .map(|context| self.load_world(context))
            .collect::<Result<Vec<_>>>()?;
        Ok(LoadedConfigurations {
            global,
            defaults,
            worlds,
        })
    }

    /// Convert the legacy file once and retain a backup before removing the original.
    pub fn setup_legacy(
        &self,
        legacy_path: &Path,
        world_folder: &Path,
        spigot_path: &Path,
        legacy_material: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<LegacyConfiguration>> {
        let loader = ConfigurationLoader::default();
        let Some(paper) = loader.load(legacy_path)? else {
            fs::create_dir_all(&self.directory).map_err(io_error)?;
            return Ok(None);
        };
        let spigot = loader.load(spigot_path)?.unwrap_or_else(Node::map);
        let result = migrations::split_legacy(paper, spigot, &self.registries, legacy_material)?;
        for name in result.worlds.keys() {
            let mut parts = Path::new(name).components();
            if !matches!(
                (parts.next(), parts.next()),
                (Some(Component::Normal(_)), None)
            ) {
                return Err(ConfigError::new(format!(
                    "Invalid legacy world directory {name}"
                )));
            }
        }
        let filename = legacy_path
            .file_name()
            .ok_or_else(|| ConfigError::new("Missing legacy file name"))?;
        let is_symlink = fs::symlink_metadata(legacy_path)
            .map_err(io_error)?
            .is_symlink();
        let backup_dir = self.directory.join("legacy-backup");
        fs::create_dir_all(&backup_dir).map_err(io_error)?;
        let mut backup_name = filename.to_os_string();
        backup_name.push(".old");
        fs::copy(legacy_path, backup_dir.join(backup_name)).map_err(io_error)?;
        loader.save(spigot_path, &result.spigot)?;
        loader.save(&self.directory.join(GLOBAL_CONFIG_FILE), &result.global)?;
        loader.save(
            &self.directory.join(WORLD_DEFAULTS_FILE),
            &result.world_defaults,
        )?;
        for (name, world) in &result.worlds {
            loader.save(&world_folder.join(name).join(WORLD_CONFIG_FILE), world)?;
        }
        let mut notice = filename.to_os_string();
        notice.push("-README.txt");
        let target = fs::canonicalize(legacy_path).map_err(io_error)?;
        let notice = target.with_file_name(notice);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(notice)
        {
            Ok(mut file) => {
                use io::Write;
                writeln!(
                    file,
                    "Paper configuration moved to {}.",
                    self.directory.display()
                )
                .map_err(io_error)?;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(error)),
        }
        if is_symlink {
            fs::remove_file(target).map_err(io_error)?;
        }
        fs::remove_file(legacy_path).map_err(io_error)?;
        Ok(Some(result))
    }
}

#[derive(Debug, Clone)]
pub struct LoadedConfigurations {
    pub global: Loaded<GlobalConfiguration>,
    pub defaults: Loaded<WorldConfiguration>,
    pub worlds: Vec<Loaded<WorldConfiguration>>,
}

fn save_loaded<T>(
    loader: ConfigurationLoader<'_>,
    path: &Path,
    loaded: &mut Loaded<T>,
) -> Result<()> {
    match loader.save_io(path, &loaded.document) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            loaded.warnings.push(
                ConfigError::new(format!("Could not persist configuration: {error}"))
                    .at(&[&path.to_string_lossy()]),
            );
            Ok(())
        }
        Err(error) => Err(io_error(error).at(&[&path.to_string_lossy()])),
    }
}

fn io_error(error: io::Error) -> ConfigError {
    ConfigError::new(error.to_string())
}

pub fn legacy_config_snapshot(
    global: &Node,
    defaults: &Node,
    worlds: impl IntoIterator<Item = (String, Node)>,
) -> Node {
    let mut snapshot = global.clone();
    let mut section: Map = worlds.into_iter().collect();
    section.insert("__defaults__".to_owned(), defaults.clone());
    snapshot.set(&["__________WORLDS__________"], Node::Map(section));
    snapshot
}
