//! Canvas's Spark platform, lifecycle, and telemetry adapters.

pub mod plugin;
pub mod provider;

use super::threadedregions::profiler::RegionThreadDumper;
use super::threadedregions::scheduler::SchedulerCallbacks;
use crate::config::CanvasConfig;
use crate::scheduler::TickWorld;
use crate::scheduler::profiler::{RegionProfiler, SparkTickScope};
use plugin::{FoliaTickHook, FoliaTickReporter, FoliaTickStatistics, TpsWindow, is_profiling_tick};
use provider::{
    FoliaClassSourceLookup, FoliaPlayerPingProvider, FoliaServerConfigProvider,
    FoliaWorldInfoProvider, PlayerPingHost, WorldInfoHost,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformType {
    Server,
}

impl PlatformType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Server => "SERVER",
        }
    }
}

pub trait FoliaServerInfo {
    fn get_name(&self) -> &str;
    fn get_version(&self) -> &str;
    fn get_minecraft_version(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoliaPlatformInfo {
    pub brand: String,
    pub version: String,
    pub minecraft_version: String,
}

impl FoliaPlatformInfo {
    pub const NAME: &str = "Folia";
    pub const TYPE: &str = PlatformType::Server.name();
    pub const SPARK_VERSION: &str = "1.10.172";

    pub fn from_server(server: &(impl FoliaServerInfo + ?Sized)) -> Self {
        Self {
            brand: server.get_name().into(),
            version: server.get_version().into(),
            minecraft_version: server.get_minecraft_version().into(),
        }
    }

    pub fn bind<S: FoliaServerInfo + ?Sized>(server: &S) -> FoliaPlatformInfoRef<'_, S> {
        FoliaPlatformInfoRef { server }
    }

    pub const fn get_type(&self) -> PlatformType {
        PlatformType::Server
    }

    pub const fn get_name(&self) -> &'static str {
        Self::NAME
    }

    pub fn get_brand(&self) -> &str {
        &self.brand
    }

    pub fn get_version(&self) -> &str {
        &self.version
    }

    pub fn get_minecraft_version(&self) -> &str {
        &self.minecraft_version
    }

    pub const fn get_spark_version(&self) -> &'static str {
        Self::SPARK_VERSION
    }
}

impl FoliaServerInfo for FoliaPlatformInfo {
    fn get_name(&self) -> &str {
        self.get_brand()
    }

    fn get_version(&self) -> &str {
        FoliaPlatformInfo::get_version(self)
    }

    fn get_minecraft_version(&self) -> &str {
        FoliaPlatformInfo::get_minecraft_version(self)
    }
}

/// The Java record delegates to the server on every read. The borrowed
/// adapter preserves that behavior when the host exposes live metadata.
pub struct FoliaPlatformInfoRef<'a, S: ?Sized> {
    server: &'a S,
}

impl<S: FoliaServerInfo + ?Sized> FoliaPlatformInfoRef<'_, S> {
    pub const fn server(&self) -> &S {
        self.server
    }

    pub const fn get_type(&self) -> PlatformType {
        PlatformType::Server
    }

    pub const fn get_name(&self) -> &'static str {
        FoliaPlatformInfo::NAME
    }

    pub fn get_brand(&self) -> &str {
        self.server.get_name()
    }

    pub fn get_version(&self) -> &str {
        self.server.get_version()
    }

    pub fn get_minecraft_version(&self) -> &str {
        self.server.get_minecraft_version()
    }

    pub const fn get_spark_version(&self) -> &'static str {
        FoliaPlatformInfo::SPARK_VERSION
    }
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

    /// Wrap a server sender as Spark's command sender when the host uses
    /// distinct native and adapter representations.
    fn wrap_command_sender(&self, _sender: &Self::Sender) -> Option<Self::Sender> {
        None
    }

    fn server_info(&self) -> Option<&dyn FoliaServerInfo> {
        None
    }

    fn world_info_host(&self) -> Option<Arc<dyn WorldInfoHost>> {
        None
    }

    fn canvas_config(&self) -> Option<&CanvasConfig> {
        None
    }

    fn online_player_pings(&self) -> Vec<(String, i32)> {
        Vec::new()
    }

    /// Compatibility hooks for platform implementations. A server tick is
    /// delivered through the plugin's shared Folia hooks.
    fn on_tick_start(&self) {}
    fn on_tick_end(&self, _duration: f64) {}
    /// Scheduler callbacks and the host's ID for the thread delivering this tick.
    fn tick_callback_context(&self) -> Option<(&dyn SchedulerCallbacks, u64)> {
        None
    }
    fn execute_async(&self, task: SparkTask);
    fn execute_sync(&self, task: SparkTask);
    fn find_class(&self, class_name: &str) -> Option<Self::Class>;

    fn try_find_class(
        &self,
        class_name: &str,
    ) -> Result<Option<Self::Class>, Box<dyn std::error::Error + Send + Sync>> {
        Ok(self.find_class(class_name))
    }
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
    pub const VERSION: &str = FoliaPlatformInfo::SPARK_VERSION;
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
    pub const fn version(&self) -> &'static str {
        Self::VERSION
    }

    pub const fn command_name(&self) -> &'static str {
        Self::COMMAND_NAME
    }

    pub fn get_platform_info(&self) -> FoliaPlatformInfoRef<'_, dyn FoliaServerInfo + '_> {
        let server = self.platform.server_info().unwrap_or(&self.info);
        FoliaPlatformInfo::bind(server)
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
    pub fn command_senders(&self) -> impl Iterator<Item = P::Sender> + use<'_, P> {
        self.platform
            .online_senders()
            .into_iter()
            .chain(std::iter::once(self.platform.console_sender()))
            .map(|sender| self.platform.wrap_command_sender(&sender).unwrap_or(sender))
    }

    pub fn execute_command(&self, sender: &P::Sender, args: &[String]) {
        let wrapped = self.platform.wrap_command_sender(sender);
        self.platform
            .execute_command(wrapped.as_ref().unwrap_or(sender), args);
    }
    pub fn tab_complete(&self, sender: &P::Sender, args: &[String]) -> Vec<String> {
        let wrapped = self.platform.wrap_command_sender(sender);
        self.platform
            .tab_complete(wrapped.as_ref().unwrap_or(sender), args)
    }
    pub fn has_permission(&self, sender: &P::Sender) -> bool {
        let wrapped = self.platform.wrap_command_sender(sender);
        self.platform
            .has_permission(wrapped.as_ref().unwrap_or(sender))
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
    }

    /// Bracket a tick on its owning runner. A tick that starts on the
    /// profiling runner still reports its end if the profiling link changes.
    pub fn with_server_tick<T>(&self, tick: impl FnOnce() -> T) -> T {
        let monitored =
            self.platform
                .tick_callback_context()
                .is_some_and(|(callbacks, thread_id)| {
                    is_profiling_tick(
                        callbacks,
                        thread_id,
                        std::thread::current().name().unwrap_or_default(),
                    )
                });
        if !monitored {
            return tick();
        }
        self.tick_hook.notify();
        let start = Instant::now();
        let result = tick();
        self.tick_reporter
            .notify(start.elapsed().as_secs_f64() * 1000.0);
        result
    }
    pub fn tick_hook(&self) -> &FoliaTickHook {
        &self.tick_hook
    }
    pub fn tick_reporter(&self) -> &FoliaTickReporter {
        &self.tick_reporter
    }
    pub fn create_tick_hook(&self) -> &FoliaTickHook {
        self.tick_hook()
    }

    pub fn create_tick_reporter(&self) -> &FoliaTickReporter {
        self.tick_reporter()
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
    pub fn create_tick_statistics_with_metrics(
        &self,
        world: &TickWorld,
        scope: SparkTickScope,
        global: impl FnMut(TpsWindow) -> Option<f64>,
    ) -> FoliaTickStatistics {
        RegionProfiler::default().tick_statistics(world, scope, global)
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
    pub fn effective_canvas_server_config(&self) -> std::io::Result<Option<serde_json::Value>> {
        self.platform
            .canvas_config()
            .map(|config| {
                self.create_server_config_provider()
                    .effective_canvas_server(config)
            })
            .transpose()
    }
    pub fn create_world_info_provider(
        &self,
        host: Arc<dyn WorldInfoHost>,
    ) -> FoliaWorldInfoProvider {
        FoliaWorldInfoProvider::new(host)
    }
    pub fn create_bound_world_info_provider(&self) -> Option<FoliaWorldInfoProvider> {
        self.platform
            .world_info_host()
            .map(FoliaWorldInfoProvider::new)
    }

    pub fn poll_online_player_pings(&self) -> Result<Box<[(String, i32)]>, String> {
        self.create_player_ping_provider().poll_online(self)
    }

    pub fn find_class(&self, name: &str) -> Option<P::Class> {
        catch_unwind(AssertUnwindSafe(|| self.platform.try_find_class(name)))
            .ok()?
            .ok()
            .flatten()
    }

    pub fn create_class_finder(&self) -> impl Fn(&str) -> Option<P::Class> + use<'_, P> {
        |name| self.find_class(name)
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

impl<P: SparkPlatform> PlayerPingHost for FoliaSparkPlugin<P> {
    fn online_players(&self) -> impl IntoIterator<Item = (String, i32)> {
        self.platform.online_player_pings()
    }
}

#[cfg(test)]
mod platform_info_tests {
    use super::*;
    use std::cell::Cell;

    struct Server {
        brand: Cell<&'static str>,
        version: Cell<&'static str>,
        minecraft: Cell<&'static str>,
    }

    impl FoliaServerInfo for Server {
        fn get_name(&self) -> &str {
            self.brand.get()
        }

        fn get_version(&self) -> &str {
            self.version.get()
        }

        fn get_minecraft_version(&self) -> &str {
            self.minecraft.get()
        }
    }

    #[test]
    fn folia_platform_info_reports_server_values_and_fixed_spark_identity() {
        let server = Server {
            brand: Cell::new("Canvas"),
            version: Cell::new("Canvas-42"),
            minecraft: Cell::new("26.3"),
        };
        let info = FoliaPlatformInfo::from_server(&server);
        assert_eq!(info.get_type(), PlatformType::Server);
        assert_eq!(info.get_type().name(), "SERVER");
        assert_eq!(info.get_name(), "Folia");
        assert_eq!(info.get_brand(), "Canvas");
        assert_eq!(info.get_version(), "Canvas-42");
        assert_eq!(info.get_minecraft_version(), "26.3");
        assert_eq!(info.get_spark_version(), "1.10.172");
    }

    #[test]
    fn folia_record_adapter_reads_the_same_live_server_on_each_call() {
        let server = Server {
            brand: Cell::new("Canvas"),
            version: Cell::new("Canvas-42"),
            minecraft: Cell::new("26.3"),
        };
        let bound = FoliaPlatformInfo::bind(&server as &dyn FoliaServerInfo);
        let owned = FoliaPlatformInfo::from_server(&server);
        assert!(std::ptr::eq(
            bound.server(),
            &server as &dyn FoliaServerInfo
        ));
        assert_eq!(bound.get_type(), PlatformType::Server);
        assert_eq!(bound.get_name(), "Folia");
        assert_eq!(bound.get_version(), "Canvas-42");
        server.brand.set("Canvas dev");
        server.version.set("Canvas-43");
        server.minecraft.set("26.3.1");
        assert_eq!(bound.get_brand(), "Canvas dev");
        assert_eq!(bound.get_version(), "Canvas-43");
        assert_eq!(bound.get_minecraft_version(), "26.3.1");
        assert_eq!(bound.get_spark_version(), owned.get_spark_version());
        assert_eq!(owned.get_version(), "Canvas-42");
    }
}

#[cfg(test)]
mod wiring_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::Mutex;

    struct ProfileCallbacks;

    impl SchedulerCallbacks for ProfileCallbacks {
        fn is_region_profiling(&self) -> bool {
            true
        }

        fn is_profiling_thread(&self, thread_id: u64, _: &str) -> bool {
            thread_id == 8
        }
    }

    #[derive(Default)]
    struct Host {
        events: RefCell<Vec<String>>,
        asynchronous: RefCell<Vec<SparkTask>>,
        synchronous: RefCell<Vec<SparkTask>>,
        owner: Cell<u64>,
        brand: Cell<&'static str>,
    }

    impl Host {
        fn record(&self, name: impl Into<String>) {
            self.events.borrow_mut().push(name.into());
        }
    }

    impl FoliaServerInfo for Host {
        fn get_name(&self) -> &str {
            self.brand.get()
        }
        fn get_version(&self) -> &str {
            "Canvas-test"
        }
        fn get_minecraft_version(&self) -> &str {
            "26.3"
        }
    }

    impl SparkPlatform for Host {
        type Sender = String;
        type Class = String;
        type TickStatistics = FoliaTickStatistics;

        fn enable(&mut self) {
            self.record("enable");
        }
        fn disable(&mut self) {
            self.record("disable");
        }

        fn execute_command(&self, sender: &String, args: &[String]) {
            self.record(format!("execute:{sender}:{}", args.join(" ")));
        }

        fn tab_complete(&self, sender: &String, args: &[String]) -> Vec<String> {
            self.record(format!("suggest:{sender}:{}", args.join(" ")));
            vec!["start".into(), "stop".into()]
        }

        fn has_permission(&self, sender: &String) -> bool {
            self.record(format!("permission:{sender}"));
            sender == "spark:operator"
        }

        fn permissions(&self) -> Vec<String> {
            vec!["spark".into(), "spark.profiler".into()]
        }
        fn online_senders(&self) -> Vec<String> {
            vec!["operator".into(), "guest".into()]
        }
        fn console_sender(&self) -> String {
            "console".into()
        }

        fn wrap_command_sender(&self, sender: &String) -> Option<String> {
            self.record(format!("wrap:{sender}"));
            Some(format!("spark:{sender}"))
        }

        fn server_info(&self) -> Option<&dyn FoliaServerInfo> {
            Some(self)
        }

        fn online_player_pings(&self) -> Vec<(String, i32)> {
            vec![("operator".to_owned(), 10), ("guest".to_owned(), 41)]
        }

        fn on_tick_start(&self) {
            panic!("duplicate platform callback");
        }
        fn on_tick_end(&self, _: f64) {
            panic!("duplicate platform callback");
        }

        fn tick_callback_context(&self) -> Option<(&dyn SchedulerCallbacks, u64)> {
            let owner = self.owner.get();
            (owner != 0).then_some((&ProfileCallbacks as &dyn SchedulerCallbacks, owner))
        }

        fn execute_async(&self, task: SparkTask) {
            self.record("schedule async");
            self.asynchronous.borrow_mut().push(task);
        }

        fn execute_sync(&self, task: SparkTask) {
            self.record("schedule sync");
            self.synchronous.borrow_mut().push(task);
        }

        fn find_class(&self, class_name: &str) -> Option<String> {
            match class_name {
                "exists" => Some(class_name.into()),
                "panics" => panic!("class lookup failed"),
                _ => None,
            }
        }

        fn try_find_class(
            &self,
            class_name: &str,
        ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
            if class_name == "error" {
                return Err(std::io::Error::other("lookup error").into());
            }
            Ok(self.find_class(class_name))
        }

        fn known_sources(&self) -> Vec<SourceMetadata> {
            vec![SourceMetadata {
                name: "example".into(),
                version: "1".into(),
                authors: vec!["Alex".into(), "Sam".into()],
                description: None,
            }]
        }

        fn tick_statistics(&self) -> FoliaTickStatistics {
            FoliaTickStatistics::for_handle(20.0, |_| -> Option<f64> { None })
        }

        fn log(
            &self,
            level: &str,
            message: &str,
            error: Option<&(dyn std::error::Error + 'static)>,
        ) {
            self.record(format!("{level}:{message}:{}", error.is_some()));
        }
    }

    fn plugin() -> FoliaSparkPlugin<Host> {
        FoliaSparkPlugin::create(
            Host::default(),
            FoliaPlatformInfo {
                brand: "snapshot".into(),
                version: "old".into(),
                minecraft_version: "26.3".into(),
            },
            Path::new("plugins"),
        )
    }

    #[test]
    fn lifecycle_and_sender_adapter_delegate_in_canvas_order() {
        let mut plugin = plugin();
        plugin.enable();
        let operator = "operator".to_owned();
        let guest = "guest".to_owned();
        plugin.execute_command(&operator, &["profiler".into(), "start".into()]);
        assert_eq!(
            plugin.tab_complete(&guest, &["st".into()]),
            ["start", "stop"]
        );
        assert!(plugin.has_permission(&operator));
        assert!(!plugin.has_permission(&guest));
        assert_eq!(plugin.permissions(), ["spark", "spark.profiler"]);
        let senders = plugin.command_senders().collect::<Vec<_>>();
        assert_eq!(senders, ["spark:operator", "spark:guest", "spark:console"]);
        plugin.disable();
        assert_eq!(
            *plugin.platform.events.borrow(),
            [
                "enable",
                "wrap:operator",
                "execute:spark:operator:profiler start",
                "wrap:guest",
                "suggest:spark:guest:st",
                "wrap:operator",
                "permission:spark:operator",
                "wrap:guest",
                "permission:spark:guest",
                "wrap:operator",
                "wrap:guest",
                "wrap:console",
                "disable",
            ]
        );
    }

    #[test]
    fn platform_providers_report_live_metadata_and_fail_closed_on_class_lookup() {
        let plugin = plugin();
        let info = plugin.get_platform_info();
        plugin.platform.brand.set("Canvas-live");
        assert_eq!(info.get_brand(), "Canvas-live");
        assert_eq!(plugin.get_platform_info().get_version(), "Canvas-test");
        assert_eq!(plugin.platform_info().get_brand(), "snapshot");
        assert_eq!(plugin.version(), "1.10.172");
        assert_eq!(plugin.command_name(), "spark");
        assert_eq!(
            plugin.plugin_directory(),
            Path::new("plugins").join("spark")
        );
        assert_eq!(plugin.known_sources()[0].authors_line(), "Alex, Sam");
        assert_eq!(
            *plugin.poll_online_player_pings().unwrap(),
            [("operator".to_owned(), 10), ("guest".to_owned(), 41)]
        );
        assert!(plugin.create_bound_world_info_provider().is_none());

        let find = plugin.create_class_finder();
        assert_eq!(find("exists").as_deref(), Some("exists"));
        assert_eq!(find("missing"), None);
        assert_eq!(find("error"), None);
        assert_eq!(find("panics"), None);
        plugin.register_api(&());
        plugin.log("INFO", "first", None::<&(dyn std::error::Error + 'static)>);
        plugin.log("WARNING", "second", Some(&std::io::Error::other("cause")));
        assert_eq!(
            *plugin.platform.events.borrow(),
            ["INFO:first:false", "WARNING:second:true"]
        );
    }

    #[test]
    fn shared_hooks_only_publish_ticks_from_the_profiling_runner() {
        let plugin = plugin();
        assert!(std::ptr::eq(plugin.tick_hook(), plugin.create_tick_hook()));
        assert!(std::ptr::eq(
            plugin.tick_reporter(),
            plugin.create_tick_reporter()
        ));
        let observed = Arc::new(Mutex::new(Vec::new()));
        let starts = Arc::clone(&observed);
        plugin
            .create_tick_hook()
            .add_callback(Arc::new(move |tick| {
                starts.lock().unwrap().push(format!("start:{tick}"))
            }));
        let finishes = Arc::clone(&observed);
        plugin
            .create_tick_reporter()
            .add_callback(Arc::new(move |ms| {
                finishes.lock().unwrap().push(format!("end:{ms}"))
            }));
        for owner in [0, 7, 8, 8] {
            plugin.platform.owner.set(owner);
            plugin.on_server_tick_start();
            plugin.on_server_tick_end(2.5);
        }
        assert_eq!(
            *observed.lock().unwrap(),
            ["start:0", "end:2.5", "start:1", "end:2.5"]
        );
        assert_eq!(plugin.tick_hook().current_tick(), 2);
    }

    #[test]
    fn scoped_tick_reports_the_end_after_a_profiling_link_change() {
        let plugin = plugin();
        let events = Arc::new(Mutex::new(Vec::new()));
        let starts = events.clone();
        let ends = events.clone();
        plugin
            .tick_hook()
            .add_callback(Arc::new(move |_| starts.lock().unwrap().push("start")));
        plugin.tick_reporter().add_callback(Arc::new(move |ms| {
            assert!(ms.is_finite() && ms >= 0.0);
            ends.lock().unwrap().push("end");
        }));
        plugin.platform.owner.set(8);
        let result = plugin.with_server_tick(|| {
            events.lock().unwrap().push("tick");
            plugin.platform.owner.set(7);
            42
        });
        plugin.with_server_tick(|| events.lock().unwrap().push("other tick"));
        assert_eq!(result, 42);
        assert_eq!(
            *events.lock().unwrap(),
            ["start", "tick", "end", "other tick"]
        );
    }

    #[test]
    fn sync_and_async_tasks_run_only_when_the_host_scheduler_delivers_them() {
        let plugin = plugin();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let asynchronous = Arc::clone(&observed);
        plugin.execute_async(Box::new(move || asynchronous.lock().unwrap().push("async")));
        let synchronous = Arc::clone(&observed);
        plugin.execute_sync(Box::new(move || synchronous.lock().unwrap().push("sync")));
        assert!(observed.lock().unwrap().is_empty());
        assert_eq!(
            *plugin.platform.events.borrow(),
            ["schedule async", "schedule sync"]
        );
        let sync = plugin.platform.synchronous.borrow_mut().pop().unwrap();
        let asynchronous = plugin.platform.asynchronous.borrow_mut().pop().unwrap();
        sync();
        asynchronous();
        assert_eq!(*observed.lock().unwrap(), ["sync", "async"]);
    }
}
