//! Stage every document and derived setting before publishing a live snapshot.

use super::{CanvasConfig, DimensionConfig, PaperConfig, invalid, read_optional};
use crate::paper_config_runtime::{
    configuration::{GLOBAL_CONFIG_FILE, WORLD_DEFAULTS_FILE, WorldContext},
    migrations::ServerProperties as PaperProperties,
    serializers::{Identifier, Registries, RegistryKind},
};
use crate::paper_server_runtime::antixray::ChunkPacketBlockControllerAntiXray;
use crate::properties::ServerProperties;
use crate::registry::RegistrySnapshot;
use crate::tick::TickRate;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

/// Canvas documents may omit the version (the upstream unversioned schema).
pub const CANVAS_CONFIG_VERSION: u64 = 1;

/// A fixed set of mounted worlds and the registry used by their packet encoder.
pub struct ConfigReloader {
    root: PathBuf,
    worlds: Vec<WorldContext>,
    registry: Option<Arc<RegistrySnapshot>>,
    properties: ServerProperties,
}

pub struct LiveServerConfig {
    reloader: ConfigReloader,
    reload: Mutex<()>,
    active: RwLock<Arc<LiveServerSnapshot>>,
}

pub struct LiveServerSnapshot {
    pub config: CanvasConfig,
    pub dimensions: BTreeMap<String, LiveDimensionConfig>,
    pub autosave_interval: Option<Duration>,
    pub watchdog_timeout: Option<Duration>,
}

pub struct LiveDimensionConfig {
    pub config: DimensionConfig,
    pub anti_xray: Option<Arc<ChunkPacketBlockControllerAntiXray>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigChange<T> {
    pub previous: T,
    pub current: T,
}

pub struct ConfigReloadReport {
    pub default_tick_rate: Option<ConfigChange<f32>>,
    pub overloaded_log_millis: Option<ConfigChange<i64>>,
    pub autosave_interval: Option<ConfigChange<Option<Duration>>>,
    pub console_strip_ansi: Option<ConfigChange<bool>>,
    pub watchdog_timeout_seconds: Option<ConfigChange<Option<f64>>>,
    /// Worlds whose effective Anti-Xray settings changed.
    pub anti_xray_changed: Vec<String>,
    /// The published generation, including rebuilt controllers for all worlds.
    pub snapshot: Arc<LiveServerSnapshot>,
}

impl ConfigReloader {
    pub fn new(
        root: impl Into<PathBuf>,
        worlds: impl IntoIterator<Item = WorldContext>,
        registry: Arc<RegistrySnapshot>,
        properties: ServerProperties,
    ) -> Self {
        Self {
            root: root.into(),
            worlds: worlds.into_iter().collect(),
            registry: Some(registry),
            properties,
        }
    }

    /// The status listener has no mounted worlds or block registry.
    pub fn status_only(root: impl Into<PathBuf>, properties: ServerProperties) -> Self {
        Self {
            root: root.into(),
            worlds: Vec::new(),
            registry: None,
            properties,
        }
    }

    pub fn load(self) -> io::Result<LiveServerConfig> {
        let active = Arc::new(self.stage()?);
        Ok(LiveServerConfig {
            reloader: self,
            reload: Mutex::new(()),
            active: RwLock::new(active),
        })
    }

    fn stage(&self) -> io::Result<LiveServerSnapshot> {
        let directory = self.root.join("config");
        let read = |name| read_optional(&directory.join(name));
        let mut config = CanvasConfig::from_yaml_with_validation(
            &read("canvas-server.yml")?,
            &read("canvas-worlds.yml")?,
            true,
        )?;
        TickRate::new(config.server.region_scheduler.default_tick_rate).map_err(invalid)?;
        let autosave_interval = config.autosave_interval()?;
        config.worlds.validate_dimension()?;

        let mut registries = Registries::default();
        if let Some(registry) = &self.registry {
            let blocks = registry
                .block_states()
                .iter()
                .map(|state| state.name.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            let blocks = blocks
                .into_iter()
                .map(str::parse::<Identifier>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(invalid)?;
            registries.replace(RegistryKind::Block, blocks);
        }
        config.paper = PaperConfig::from_yaml(
            &read(GLOBAL_CONFIG_FILE)?,
            &read(WORLD_DEFAULTS_FILE)?,
            registries,
            &mut PaperProperties::new(),
            None,
        )?;
        let watchdog_timeout = config.watchdog(&self.properties).max_tick_time;

        let defaults =
            super::AntiXraySettings::from_world(&config.paper.world_defaults.loaded.configuration);
        validate_anti_xray(&defaults, Path::new(WORLD_DEFAULTS_FILE))?;
        let mut dimensions = BTreeMap::new();
        for context in &self.worlds {
            let canvas = config.patch_with_validation(
                &read_optional(&context.directory.join("canvas-patch.yml"))?,
                true,
            )?;
            let paper = config.paper.resolve_world(context)?;
            let anti_xray = super::AntiXraySettings::from_world(&paper.loaded.configuration);
            validate_anti_xray(&anti_xray, &context.directory.join("paper-world.yml"))?;
            let registry = self
                .registry
                .as_ref()
                .expect("mounted worlds have a registry");
            let controller = anti_xray.registry_controller(registry)?.map(Arc::new);
            let key = context.key.to_string();
            if dimensions
                .insert(
                    key.clone(),
                    LiveDimensionConfig {
                        config: DimensionConfig {
                            canvas,
                            paper,
                            anti_xray,
                        },
                        anti_xray: controller,
                    },
                )
                .is_some()
            {
                return Err(invalid(format!("duplicate world configuration for {key}")));
            }
        }
        Ok(LiveServerSnapshot {
            config,
            dimensions,
            autosave_interval,
            watchdog_timeout,
        })
    }
}

fn validate_anti_xray(settings: &super::AntiXraySettings, file: &Path) -> io::Result<()> {
    if settings.update_radius < 0 {
        return Err(invalid(format!(
            "{}: Anti-Xray update-radius must be nonnegative",
            file.display()
        )));
    }
    Ok(())
}

impl LiveServerConfig {
    pub fn snapshot(&self) -> Arc<LiveServerSnapshot> {
        self.active.read().unwrap().clone()
    }

    /// Failed reloads leave the previously published Arc and every derived value intact.
    pub fn reload(&self) -> io::Result<ConfigReloadReport> {
        let _reload = self.reload.lock().unwrap();
        let next = Arc::new(self.reloader.stage()?);
        let previous = self.snapshot();
        let old = &previous.config.server.region_scheduler;
        let new = &next.config.server.region_scheduler;
        let seconds = |duration: Option<Duration>| duration.map(|value| value.as_secs_f64());
        let report = ConfigReloadReport {
            default_tick_rate: changed(old.default_tick_rate, new.default_tick_rate),
            overloaded_log_millis: changed(old.overloaded_log_millis, new.overloaded_log_millis),
            autosave_interval: changed(previous.autosave_interval, next.autosave_interval),
            console_strip_ansi: changed(
                previous.config.console_strip_ansi,
                next.config.console_strip_ansi,
            ),
            watchdog_timeout_seconds: changed(
                seconds(previous.watchdog_timeout),
                seconds(next.watchdog_timeout),
            ),
            anti_xray_changed: next
                .dimensions
                .iter()
                .filter_map(|(key, world)| {
                    (previous.dimensions[key].config.anti_xray != world.config.anti_xray)
                        .then_some(key.clone())
                })
                .collect(),
            snapshot: next.clone(),
        };
        *self.active.write().unwrap() = next;
        Ok(report)
    }
}

fn changed<T: PartialEq>(previous: T, current: T) -> Option<ConfigChange<T>> {
    (previous != current).then_some(ConfigChange { previous, current })
}
