//! Paper documents and the operations driven by the combined configuration.

use super::{CanvasConfig, ConfigDocument, WorldConfig, invalid, read_optional};
use crate::canvas_runtime::{
    threadedregions::{
        AffinityConfig, SchedulerBackend, SchedulerKind, SchedulerRegistry, SchedulerSetup,
    },
    world::chunk_system::ChunkSystemPools,
};
use crate::canvas_vendor_api::{
    api::{WorldUnloadAsyncEvent, WorldUnloadHandlers, WorldUnloadResult},
    simd::{OutputTooShort, VectorMapPalette},
};
use crate::craftbukkit_misc::strip_ansi::StripAnsiConverter;
use crate::moonrise_paper::region::RegionizedTaskQueue;
use crate::paper_config_runtime::{
    ConfigError, GlobalConfiguration, Node, PaperConfigurations, VERSION_FIELD, WorldConfiguration,
    configuration::{
        GLOBAL_CONFIG_FILE, GlobalRuntimeSettings, Loaded, WORLD_CONFIG_FILE, WORLD_DEFAULTS_FILE,
        WorldContext,
    },
    mapping::{ConfigurationPart, SpigotWorldSettings},
    migrations::ServerProperties,
    serializers::{Registries, engine_mode},
    types::EngineMode as ConfigEngineMode,
};
use crate::paper_server_runtime::antixray::{
    AntiXrayConfig, BlockKind, ChunkPacketBlockControllerAntiXray, EngineMode, HidePresets,
    StatePhysics,
};
use crate::server_services::watchdog::{ServerWatchdog, WatchdogHost};
use std::{io, num::NonZeroUsize, path::Path, sync::Arc, time::Duration};

#[derive(Clone, Debug)]
pub struct PaperDocument<T> {
    pub loaded: Loaded<T>,
    source: String,
}

impl<T> PaperDocument<T> {
    pub fn original_yaml(&self) -> &str {
        &self.source
    }
}

#[derive(Clone, Debug)]
pub struct PaperConfig {
    pub global: PaperDocument<GlobalConfiguration>,
    pub world_defaults: PaperDocument<WorldConfiguration>,
    loader: PaperConfigurations,
}

impl Default for PaperConfig {
    fn default() -> Self {
        Self::from_yaml(
            "",
            "",
            Registries::default(),
            &mut ServerProperties::new(),
            None,
        )
        .expect("built-in Paper defaults are valid")
    }
}

impl PaperConfig {
    pub(crate) fn load(directory: &Path) -> io::Result<Self> {
        Self::from_yaml(
            &read_optional(&directory.join(GLOBAL_CONFIG_FILE))?,
            &read_optional(&directory.join(WORLD_DEFAULTS_FILE))?,
            Registries::default(),
            &mut ServerProperties::new(),
            None,
        )
    }

    pub fn from_yaml(
        global: &str,
        world_defaults: &str,
        registries: Registries,
        properties: &mut ServerProperties,
        velocity_secret: Option<&str>,
    ) -> io::Result<Self> {
        let loader = PaperConfigurations::new("", registries);
        let mut next_properties = properties.clone();
        let global = read_document(
            global,
            GLOBAL_CONFIG_FILE,
            GlobalConfiguration::CURRENT_VERSION,
            |node| loader.read_global(node, &mut next_properties, velocity_secret),
        )?;
        if let Some(value) = global.loaded.document.get(&["watchdog", "timeout-seconds"])
            && !matches!(value, Node::Integer(seconds) if (0..=i64::from(i32::MAX)).contains(seconds))
        {
            return Err(invalid(
                "paper-global.yml: watchdog.timeout-seconds must be a nonnegative integer",
            ));
        }
        let world_defaults = read_document(
            world_defaults,
            WORLD_DEFAULTS_FILE,
            WorldConfiguration::CURRENT_VERSION,
            |node| loader.read_world_defaults(node, SpigotWorldSettings::default()),
        )?;
        *properties = next_properties;
        Ok(Self {
            global,
            world_defaults,
            loader,
        })
    }

    pub(super) fn resolve_world(
        &self,
        context: &WorldContext,
    ) -> io::Result<PaperDocument<WorldConfiguration>> {
        let source = read_optional(&context.directory.join(WORLD_CONFIG_FILE))?;
        read_document(
            &source,
            WORLD_CONFIG_FILE,
            WorldConfiguration::CURRENT_VERSION,
            |node| {
                self.loader
                    .read_world(node, &self.world_defaults.loaded.document, context, || {
                        let mut bytes = [0; 8];
                        getrandom::fill(&mut bytes)
                            .map_err(|error| ConfigError::new(error.to_string()))?;
                        Ok(i64::from_ne_bytes(bytes))
                    })
            },
        )
    }

    pub(crate) fn anti_xray_for_world(
        &self,
        context: &WorldContext,
    ) -> io::Result<AntiXraySettings> {
        let paper = self.resolve_world(context)?;
        Ok(AntiXraySettings::from_world(&paper.loaded.configuration))
    }
}

fn read_document<T>(
    source: &str,
    name: &str,
    current_version: i32,
    load: impl FnOnce(Option<Node>) -> crate::paper_config_runtime::Result<Loaded<T>>,
) -> io::Result<PaperDocument<T>> {
    let label = |error: ConfigError| invalid(format!("{name}: {error}"));
    let node = if source.is_empty() {
        None
    } else {
        let options = serde_saphyr::options! {
            duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        };
        let yaml = source.trim_start_matches('\u{feff}');
        let parsed: Node = serde_saphyr::from_str_with_options(yaml, options)
            .map_err(|error| invalid(format!("{name}: {error}")))?;
        Some(match parsed {
            Node::Null
                if yaml.lines().map(str::trim).all(|line| {
                    line.is_empty() || line.starts_with('#') || matches!(line, "---" | "...")
                }) =>
            {
                Node::map()
            }
            node @ Node::Map(_) => node,
            _ => return Err(invalid(format!("{name}: expected a YAML mapping"))),
        })
    };
    if let Some(version) = node.as_ref().and_then(|node| node.get(&[VERSION_FIELD]))
        && !matches!(version, Node::Integer(value) if (0..=i64::from(current_version)).contains(value))
    {
        return Err(invalid(format!(
            "{name}: {VERSION_FIELD} must be an integer between 0 and {current_version}"
        )));
    }
    Ok(PaperDocument {
        loaded: load(node).map_err(label)?,
        source: source.to_owned(),
    })
}

#[derive(Clone, Debug)]
pub struct DimensionConfig {
    pub canvas: ConfigDocument<WorldConfig>,
    pub paper: PaperDocument<WorldConfiguration>,
    pub anti_xray: AntiXraySettings,
}

impl CanvasConfig {
    /// Resolve both world files against the common defaults for each dimension.
    pub fn resolve_dimension(&self, context: &WorldContext) -> io::Result<DimensionConfig> {
        let canvas = self.for_dimension(&context.directory)?;
        let paper = self.paper.resolve_world(context)?;
        let anti_xray = AntiXraySettings::from_world(&paper.loaded.configuration);
        Ok(DimensionConfig {
            canvas,
            paper,
            anti_xray,
        })
    }

    pub fn moonrise(&self) -> MoonriseSettings {
        let paper = self.paper.global.loaded.configuration.runtime_settings();
        let affinity = &self.server.region_scheduler.affinity_scheduler;
        MoonriseSettings {
            scheduler: match paper.region_scheduler.as_str() {
                "EDF" => SchedulerKind::Edf,
                "WORK_STEALING" => SchedulerKind::WorkStealing,
                _ => SchedulerKind::Affinity,
            },
            affinity: AffinityConfig {
                run_tasks_buffer_millis: affinity.run_tasks_buffer_millis,
                steal_threshold_millis: affinity.steal_threshold_millis as u64,
                cpu_affinity: affinity.enable_affinity_scheduler_cpu_affinity,
            },
            paper,
        }
    }

    pub fn watchdog(&self, properties: &crate::properties::ServerProperties) -> WatchdogSettings {
        let global = &self.paper.global.loaded.configuration;
        let millis = |key| {
            global
                .setting(&["watchdog", key])
                .and_then(Node::as_i32)
                .unwrap_or_default()
        };
        WatchdogSettings {
            max_tick_time: self.watchdog_timeout(properties),
            early_warning_delay: Duration::from_millis(millis("early-warning-delay").max(0) as u64),
            early_warning_every: u64::try_from(millis("early-warning-every"))
                .ok()
                .filter(|&period| period > 0)
                .map(Duration::from_millis),
        }
    }

    fn watchdog_timeout(
        &self,
        properties: &crate::properties::ServerProperties,
    ) -> Option<Duration> {
        let configured = self
            .paper
            .global
            .loaded
            .document
            .get(&["watchdog", "timeout-seconds"])
            .and_then(Node::as_i32);
        match configured {
            Some(seconds) => (seconds > 0).then(|| Duration::from_secs(seconds as u64)),
            None => (properties.max_tick_time > 0)
                .then(|| Duration::from_millis(properties.max_tick_time as u64)),
        }
    }

    /// Append console output, preserving any prefix already formatted by the caller.
    pub fn format_console(&self, message: &str, output: &mut String) {
        if self.console_strip_ansi {
            let converter = StripAnsiConverter::new(&[()], |_| {
                |text: &&str, output: &mut String| output.push_str(text)
            })
            .expect("a single formatter option");
            converter.format(&message, output);
        } else {
            output.push_str(message);
        }
    }

    pub fn match_map_colors(
        &self,
        argb: &[u32],
        colors: &mut [i8],
        lanes: NonZeroUsize,
    ) -> Result<(), OutputTooShort> {
        VectorMapPalette::match_color_vectorized(argb, colors, lanes)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MoonriseSettings {
    pub paper: GlobalRuntimeSettings,
    pub scheduler: SchedulerKind,
    pub affinity: AffinityConfig,
}

impl MoonriseSettings {
    pub fn region_tasks(&self) -> RegionizedTaskQueue {
        RegionizedTaskQueue::new(self.paper.region_grid_exponent as u32)
            .expect("Paper clamps the grid exponent to 0..=31")
    }

    pub fn chunk_pools(&self, cores: usize) -> io::Result<ChunkSystemPools> {
        ChunkSystemPools::from_config(
            cores,
            self.paper.worker_threads.max(0) as usize,
            None,
            self.paper.io_threads.max(0) as usize,
        )
    }

    pub fn region_scheduler<S: SchedulerBackend>(
        &self,
        automatic_threads: NonZeroUsize,
        numa_nodes: Option<NonZeroUsize>,
        profiler_disabled: bool,
        make: impl FnOnce(SchedulerSetup) -> io::Result<S>,
    ) -> io::Result<SchedulerRegistry<S>> {
        let threads = usize::try_from(self.paper.region_threads)
            .ok()
            .filter(|&threads| threads > 0)
            .unwrap_or(automatic_threads.get());
        SchedulerRegistry::create(
            self.scheduler,
            threads,
            numa_nodes.map(NonZeroUsize::get),
            self.affinity,
            profiler_disabled,
            make,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchdogSettings {
    pub max_tick_time: Option<Duration>,
    pub early_warning_delay: Duration,
    pub early_warning_every: Option<Duration>,
}

impl WatchdogSettings {
    pub fn start(self, host: Arc<dyn WatchdogHost>) -> io::Result<Option<ServerWatchdog>> {
        self.max_tick_time
            .map(|limit| ServerWatchdog::start(host, limit))
            .transpose()
    }

    /// Check the Paper warning cadence with the server's monotonic clock.
    /// The caller records the returned timestamp when it emits a warning.
    pub fn warning_due(self, tick_started_ns: i64, last_warning_ns: Option<i64>) -> Option<i64> {
        self.warning_due_at(
            crate::util_core::time::time_source(),
            tick_started_ns,
            last_warning_ns,
        )
    }

    pub fn warning_due_at(
        self,
        clock: impl crate::util_core::time::TimeSource,
        tick_started_ns: i64,
        last_warning_ns: Option<i64>,
    ) -> Option<i64> {
        let period = self.early_warning_every?;
        let limit = self.max_tick_time?;
        let now = clock.nanos();
        let elapsed = |since| Duration::from_nanos(now.saturating_sub(since).max(0) as u64);
        let stalled = elapsed(tick_started_ns);
        (stalled >= self.early_warning_delay
            && stalled < limit
            && last_warning_ns.is_none_or(|last| elapsed(last) >= period))
        .then_some(now)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldUnloadState {
    pub unloading: bool,
    pub overworld: bool,
    pub shutting_down: bool,
    pub players_joining: bool,
    pub players_present: bool,
}

impl WorldUnloadState {
    /// Run on the global region while holding the host's world lifecycle guard.
    /// The callback owns region shutdown, saving, and removal from the host.
    pub fn unload<W>(
        self,
        world: W,
        handlers: &WorldUnloadHandlers<W>,
        unload: impl FnOnce(W) -> WorldUnloadResult,
    ) -> WorldUnloadResult
    where
        W: Clone,
    {
        use WorldUnloadResult::*;
        if self.unloading {
            return FailAlreadyUnloading;
        }
        if self.overworld {
            return FailIsOverworld;
        }
        if self.shutting_down {
            return FailIsShutdown;
        }
        if self.players_joining {
            return FailPlayersJoining;
        }
        if self.players_present {
            return FailPlayersPresent;
        }
        let mut event = WorldUnloadAsyncEvent::new(world.clone());
        handlers.dispatch(&mut event);
        if event.is_cancelled() {
            FailUnloadEvent
        } else {
            unload(world)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntiXraySettings {
    pub enabled: bool,
    pub mode: EngineMode,
    pub max_block_height: i32,
    pub update_radius: i32,
    pub lava_obscures: bool,
    pub use_permission: bool,
    pub hidden_blocks: Vec<String>,
    pub replacement_blocks: Vec<String>,
}

impl AntiXraySettings {
    pub fn from_world(world: &WorldConfiguration) -> Self {
        let field = |key| {
            world
                .setting(&["anticheat", "anti-xray", key])
                .expect("Paper supplies every Anti-Xray setting")
        };
        let blocks = |key| {
            field(key)
                .as_list()
                .expect("Paper validates block lists")
                .iter()
                .filter_map(Node::as_str)
                .map(|name| {
                    if name.contains(':') {
                        name.to_owned()
                    } else {
                        format!("minecraft:{name}")
                    }
                })
                .collect()
        };
        let mode = match engine_mode(field("engine-mode")).expect("Paper validates engine modes") {
            ConfigEngineMode::Hide => EngineMode::Hide,
            ConfigEngineMode::Obfuscate => EngineMode::Obfuscate,
            ConfigEngineMode::ObfuscateLayer => EngineMode::ObfuscateLayer,
        };
        Self {
            enabled: field("enabled").as_bool().unwrap_or_default(),
            mode,
            max_block_height: field("max-block-height").as_i32().unwrap_or_default(),
            update_radius: field("update-radius").as_i32().unwrap_or_default(),
            lava_obscures: field("lava-obscures").as_bool().unwrap_or_default(),
            use_permission: field("use-permission").as_bool().unwrap_or_default(),
            hidden_blocks: blocks("hidden-blocks"),
            replacement_blocks: blocks("replacement-blocks"),
        }
    }

    /// Build a controller against the same state IDs used by the wire encoder.
    pub fn controller<'a>(
        &self,
        resolve: impl Fn(&str) -> io::Result<BlockKind<'a>>,
        physics: impl IntoIterator<Item = StatePhysics>,
    ) -> io::Result<Option<ChunkPacketBlockControllerAntiXray>> {
        if !self.enabled {
            return Ok(None);
        }
        let hidden = self
            .hidden_blocks
            .iter()
            .map(|name| resolve(name))
            .collect::<io::Result<Vec<_>>>()?;
        let replacement = if self.mode == EngineMode::Hide {
            Vec::new()
        } else {
            self.replacement_blocks
                .iter()
                .map(|name| resolve(name))
                .collect::<io::Result<Vec<_>>>()?
        };
        let mut hide_presets = HidePresets {
            stone: 0,
            deepslate: 0,
            netherrack: 0,
            end_stone: 0,
        };
        let mut diamond_ore = 0;
        if self.mode == EngineMode::Hide {
            hide_presets = HidePresets {
                stone: resolve("minecraft:stone")?.default,
                deepslate: resolve("minecraft:deepslate")?.default,
                netherrack: resolve("minecraft:netherrack")?.default,
                end_stone: resolve("minecraft:end_stone")?.default,
            };
        } else if hidden.iter().all(|block| block.entity_block) {
            diamond_ore = resolve("minecraft:diamond_ore")?.default;
        }
        Ok(Some(ChunkPacketBlockControllerAntiXray::new(
            AntiXrayConfig {
                mode: self.mode,
                max_block_height: self.max_block_height,
                update_radius: self.update_radius,
                use_permission: self.use_permission,
                lava_obscures: self.lava_obscures,
                hidden: &hidden,
                replacement: &replacement,
                hide_presets,
                diamond_ore,
            },
            physics,
        )))
    }
}
