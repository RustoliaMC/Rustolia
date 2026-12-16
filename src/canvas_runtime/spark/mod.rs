//! Canvas's Spark platform, lifecycle, and telemetry adapters.

pub mod plugin;
pub mod provider;

use super::threadedregions::profiler::RegionThreadDumper;
use super::threadedregions::scheduler::SchedulerCallbacks;
use plugin::{FoliaTickHook, FoliaTickReporter};
use provider::{
    FoliaClassSourceLookup, FoliaPlayerPingProvider, FoliaServerConfigProvider,
    FoliaWorldInfoProvider, WorldInfoHost,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoliaPlatformInfo {
    pub brand: String,
    pub version: String,
    pub minecraft_version: String,
}

impl FoliaPlatformInfo {
    pub const NAME: &str = "Folia";
    pub const TYPE: &str = "SERVER";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceMetadata {
    pub name: String,
    pub version: String,
    pub authors: Vec<String>,
    pub description: Option<String>,
}

impl SourceMetadata {
    pub fn authors_line(&self) -> String {
        self.authors.join(", ")
    }
}

pub type SparkTask = Box<dyn FnOnce() + Send>;

pub trait SparkPlatform {
    type Sender;
    type Class;
    type TickStatistics;

    fn enable(&mut self);
    fn disable(&mut self);
    fn execute_command(&self, sender: &Self::Sender, args: &[String]);
    fn tab_complete(&self, sender: &Self::Sender, args: &[String]) -> Vec<String>;
    fn has_permission(&self, sender: &Self::Sender) -> bool;
    fn permissions(&self) -> Vec<String>;
    fn online_senders(&self) -> Vec<Self::Sender>;
    fn console_sender(&self) -> Self::Sender;
    fn on_tick_start(&self);
    fn on_tick_end(&self, duration: f64);
    /// Scheduler callbacks and the host's ID for the thread delivering this tick.
    fn tick_callback_context(&self) -> Option<(&dyn SchedulerCallbacks, u64)> {
        None
    }
    fn execute_async(&self, task: SparkTask);
    fn execute_sync(&self, task: SparkTask);
    fn find_class(&self, class_name: &str) -> Option<Self::Class>;
    fn known_sources(&self) -> Vec<SourceMetadata>;
    fn tick_statistics(&self) -> Self::TickStatistics;
    fn log(&self, level: &str, message: &str, error: Option<&(dyn std::error::Error + 'static)>);
}

pub struct FoliaSparkPlugin<P> {
    platform: P,
    info: FoliaPlatformInfo,
    directory: PathBuf,
    thread_dumper: RegionThreadDumper,
    tick_hook: FoliaTickHook,
    tick_reporter: FoliaTickReporter,
}

impl<P: SparkPlatform> FoliaSparkPlugin<P> {
    pub const VERSION: &str = "1.10.172";
    pub const COMMAND_NAME: &str = "spark";

    pub fn create(platform: P, info: FoliaPlatformInfo, plugins_folder: &Path) -> Self {
        Self {
            platform,
            info,
            directory: plugins_folder.join(Self::COMMAND_NAME),
            thread_dumper: RegionThreadDumper::default(),
            tick_hook: FoliaTickHook::default(),
            tick_reporter: FoliaTickReporter::default(),
        }
    }

    pub fn enable(&mut self) {
        self.platform.enable();
    }
    pub fn disable(&mut self) {
        self.platform.disable();
    }
    pub fn plugin_directory(&self) -> &Path {
        &self.directory
    }
    pub fn platform_info(&self) -> &FoliaPlatformInfo {
        &self.info
    }
    pub fn default_thread_dumper(&self) -> &RegionThreadDumper {
        &self.thread_dumper
    }
    pub fn command_senders(&self) -> impl Iterator<Item = P::Sender> + use<P> {
        self.platform
            .online_senders()
            .into_iter()
            .chain(std::iter::once(self.platform.console_sender()))
    }

    pub fn execute_command(&self, sender: &P::Sender, args: &[String]) {
        self.platform.execute_command(sender, args);
    }
    pub fn tab_complete(&self, sender: &P::Sender, args: &[String]) -> Vec<String> {
        self.platform.tab_complete(sender, args)
    }
    pub fn has_permission(&self, sender: &P::Sender) -> bool {
        self.platform.has_permission(sender)
    }
    pub fn permissions(&self) -> Vec<String> {
        self.platform.permissions()
    }
    pub fn on_server_tick_start(&self) {
        if let Some((callbacks, thread_id)) = self.platform.tick_callback_context() {
            self.tick_hook.on_tick(
                callbacks,
                thread_id,
                std::thread::current().name().unwrap_or_default(),
            );
        }
        self.platform.on_tick_start();
    }
    pub fn on_server_tick_end(&self, duration: f64) {
        if let Some((callbacks, thread_id)) = self.platform.tick_callback_context() {
            self.tick_reporter.on_tick(
                callbacks,
                thread_id,
                std::thread::current().name().unwrap_or_default(),
                duration,
            );
        }
        self.platform.on_tick_end(duration);
    }
    pub fn tick_hook(&self) -> &FoliaTickHook {
        &self.tick_hook
    }
    pub fn tick_reporter(&self) -> &FoliaTickReporter {
        &self.tick_reporter
    }
    pub fn execute_async(&self, task: SparkTask) {
        self.platform.execute_async(task);
    }
    pub fn execute_sync(&self, task: SparkTask) {
        self.platform.execute_sync(task);
    }
    pub fn create_tick_statistics(&self) -> P::TickStatistics {
        self.platform.tick_statistics()
    }
    pub fn create_class_source_lookup(&self) -> FoliaClassSourceLookup {
        FoliaClassSourceLookup
    }
    pub fn create_player_ping_provider(&self) -> FoliaPlayerPingProvider {
        FoliaPlayerPingProvider
    }
    pub fn create_server_config_provider(&self) -> FoliaServerConfigProvider {
        FoliaServerConfigProvider::default()
    }
    pub fn create_world_info_provider(
        &self,
        host: Arc<dyn WorldInfoHost>,
    ) -> FoliaWorldInfoProvider {
        FoliaWorldInfoProvider::new(host)
    }
    pub fn find_class(&self, name: &str) -> Option<P::Class> {
        self.platform.find_class(name)
    }
    pub fn known_sources(&self) -> Vec<SourceMetadata> {
        self.platform.known_sources()
    }
    pub fn register_api<T>(&self, _api: &T) {}
    pub fn log(
        &self,
        level: &str,
        message: &str,
        error: Option<&(dyn std::error::Error + 'static)>,
    ) {
        self.platform.log(level, message, error);
    }
}
