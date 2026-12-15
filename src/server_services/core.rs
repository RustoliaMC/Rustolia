//! Bootstrap, command input, server metadata, and diagnostic utilities.

use super::{
    players::{CachedProfileResolver, CachedUserNameToIdResolver, ProfileRepository},
    query_gs4::{PluginInformation, QueryResponse, QueryType},
    rcon::RconConsoleSource,
};
use std::{
    collections::{BTreeSet, VecDeque},
    error::Error,
    fmt::{self, Write as _},
    io::{self, Write},
    net::{IpAddr, ToSocketAddrs},
    panic::Location,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub type ServiceError = Box<dyn Error + Send + Sync>;

#[derive(Default)]
pub struct Bootstrap {
    outcome: OnceLock<Result<Duration, String>>,
}

pub trait BootstrapHost {
    fn enter_bootstrappers(&mut self) -> Result<(), String>;
    fn registries_available(&self) -> bool;
    fn load_global_configuration(&mut self) -> Result<(), String>;
    fn bootstrap_fire(&mut self);
    fn player_entity_registered(&self) -> bool;
    fn bootstrap_selectors(&mut self);
    fn bootstrap_dispenser(&mut self);
    fn bootstrap_cauldron(&mut self);
    fn bootstrap_registries(&mut self) -> Result<(), String>;
    fn validate_creative_tabs(&mut self) -> Result<(), String>;
    fn validate_loot_contexts(&mut self) -> Result<(), String>;
    fn wrap_streams(&mut self);
    fn register_legacy_block(
        &mut self,
        id: i32,
        name: &str,
        old_name: &str,
        property: (&str, &str),
    );
    fn register_legacy_item(&mut self, id: i32, name: &str);
    fn register_legacy_spawn_egg(&mut self, id: i32, name: &str);
    fn missing_translations(&self) -> BTreeSet<String> {
        BTreeSet::new()
    }
    fn report_missing_translation(&self, identifier: &str) {
        eprintln!("Missing translations: {identifier}");
    }
    fn validate_commands(&self) -> Result<(), String>;
    fn validate_default_attributes(&self) -> Result<(), String>;
}

impl Bootstrap {
    pub fn bootstrap(&self, host: &mut impl BootstrapHost) -> Result<Duration, String> {
        self.outcome
            .get_or_init(|| {
                let start = Instant::now();
                host.enter_bootstrappers()?;
                if !host.registries_available() {
                    return Err("Unable to load registries".into());
                }
                host.load_global_configuration()?;
                host.bootstrap_fire();
                if !host.player_entity_registered() {
                    return Err("Failed loading EntityTypes".into());
                }
                host.bootstrap_selectors();
                host.bootstrap_dispenser();
                host.bootstrap_cauldron();
                host.bootstrap_registries()?;
                host.validate_creative_tabs()?;
                host.validate_loot_contexts()?;
                host.wrap_streams();
                let duration = start.elapsed();
                for rotation in 0..=15 {
                    host.register_legacy_block(
                        1008 + rotation,
                        "minecraft:oak_sign",
                        "minecraft:standing_sign",
                        ("rotation", &rotation.to_string()),
                    );
                }
                host.register_legacy_block(
                    1440,
                    "minecraft:portal",
                    "minecraft:portal",
                    ("axis", "x"),
                );
                for (id, name) in LEGACY_ITEMS {
                    host.register_legacy_item(*id, &format!("minecraft:{name}"));
                }
                host.register_legacy_spawn_egg(23, "Arrow");
                Ok(duration)
            })
            .clone()
    }

    pub fn check_called(&self, location: impl FnOnce() -> String) -> Result<(), String> {
        match self.outcome.get() {
            Some(Ok(_)) => Ok(()),
            Some(Err(error)) => Err(error.clone()),
            None => Err(format!("Not bootstrapped (called from {})", location())),
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        self.outcome
            .get()
            .and_then(|result| result.as_ref().ok())
            .copied()
    }

    pub fn missing_translations<'a>(
        descriptions: impl IntoIterator<Item = (&'a str, &'a str)>,
        has_translation: impl Fn(&str) -> bool,
    ) -> BTreeSet<&'a str> {
        descriptions
            .into_iter()
            .filter_map(|(translation, report_id)| {
                (!has_translation(translation)).then_some(report_id)
            })
            .collect()
    }

    pub fn validate(&self, host: &impl BootstrapHost, development: bool) -> Result<(), String> {
        self.check_called(|| "validate".into())?;
        if development {
            for identifier in host.missing_translations() {
                host.report_missing_translation(&identifier);
            }
            host.validate_commands()?;
        }
        host.validate_default_attributes()
    }

    pub fn real_stdout_println(line: &str) -> io::Result<()> {
        writeln!(io::stdout().lock(), "{line}")
    }
    pub fn shutdown_stdout() -> io::Result<()> {
        io::stdout().flush()
    }
}

const LEGACY_ITEMS: &[(i32, &str)] = &[
    (409, "prismarine_shard"),
    (410, "prismarine_crystals"),
    (411, "rabbit"),
    (412, "cooked_rabbit"),
    (413, "rabbit_stew"),
    (414, "rabbit_foot"),
    (415, "rabbit_hide"),
    (416, "armor_stand"),
    (423, "mutton"),
    (424, "cooked_mutton"),
    (425, "banner"),
    (426, "end_crystal"),
    (427, "spruce_door"),
    (428, "birch_door"),
    (429, "jungle_door"),
    (430, "acacia_door"),
    (431, "dark_oak_door"),
    (432, "chorus_fruit"),
    (433, "chorus_fruit_popped"),
    (434, "beetroot"),
    (435, "beetroot_seeds"),
    (436, "beetroot_soup"),
    (437, "dragon_breath"),
    (438, "splash_potion"),
    (439, "spectral_arrow"),
    (440, "tipped_arrow"),
    (441, "lingering_potion"),
    (442, "shield"),
    (443, "elytra"),
    (444, "spruce_boat"),
    (445, "birch_boat"),
    (446, "jungle_boat"),
    (447, "acacia_boat"),
    (448, "dark_oak_boat"),
    (449, "totem_of_undying"),
    (450, "shulker_shell"),
    (452, "iron_nugget"),
    (453, "knowledge_book"),
];

#[derive(Clone, Debug)]
pub struct ConsoleInput<S> {
    pub msg: String,
    pub source: S,
}

pub struct LoggedPrintStream<W, L> {
    name: String,
    output: W,
    log: L,
}
impl<W: Write, L: FnMut(&str)> LoggedPrintStream<W, L> {
    pub fn new(name: impl Into<String>, output: W, log: L) -> Self {
        Self {
            name: name.into(),
            output,
            log,
        }
    }
    pub fn println(&mut self, value: Option<&dyn fmt::Display>) {
        let value = value
            .map(ToString::to_string)
            .unwrap_or_else(|| "null".into());
        (self.log)(&format!("[{}]: {value}", self.name));
    }
}
impl<W: Write, L> Write for LoggedPrintStream<W, L> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.output.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

pub struct DebugLoggedPrintStream<W, L>(LoggedPrintStream<W, L>);
impl<W: Write, L: FnMut(&str)> DebugLoggedPrintStream<W, L> {
    pub fn new(name: impl Into<String>, output: W, log: L) -> Self {
        Self(LoggedPrintStream::new(name, output, log))
    }
    #[track_caller]
    pub fn println(&mut self, value: Option<&dyn fmt::Display>) {
        let location = Location::caller();
        let file = std::path::Path::new(location.file())
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(location.file());
        let value = value
            .map(ToString::to_string)
            .unwrap_or_else(|| "null".into());
        (self.0.log)(&format!(
            "[{}]@.({file}:{}): {value}",
            self.0.name,
            location.line()
        ));
    }
}
impl<W: Write, L> Write for DebugLoggedPrintStream<W, L> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[derive(Debug, Default)]
pub struct JsonExceptionEntry {
    pub filename: Option<String>,
    keys: VecDeque<String>,
}
impl JsonExceptionEntry {
    pub fn json_keys(&self) -> String {
        self.keys
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("->")
    }
}
impl fmt::Display for JsonExceptionEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.filename.as_deref().unwrap_or("(Unknown file)"))?;
        if !self.keys.is_empty() {
            write!(f, " {}", self.json_keys())?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct ChainedJsonException {
    message: String,
    entries: VecDeque<JsonExceptionEntry>,
    cause: Option<ServiceError>,
}
impl ChainedJsonException {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            entries: VecDeque::from([JsonExceptionEntry::default()]),
            cause: None,
        }
    }
    pub fn for_exception(cause: ServiceError) -> Self {
        match cause.downcast::<Self>() {
            Ok(existing) => *existing,
            Err(cause) => {
                let mut result = if cause
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
                {
                    Self::new("File not found")
                } else {
                    Self::new(cause.to_string())
                };
                result.cause = Some(cause);
                result
            }
        }
    }
    pub fn prepend_json_key(&mut self, key: impl Into<String>) {
        self.entries
            .front_mut()
            .unwrap()
            .keys
            .push_front(key.into());
    }
    pub fn set_filename_and_flush(&mut self, filename: impl Into<String>) {
        self.entries.front_mut().unwrap().filename = Some(filename.into());
        self.entries.push_front(JsonExceptionEntry::default());
    }
    pub fn entries(&self) -> &VecDeque<JsonExceptionEntry> {
        &self.entries
    }
}
impl fmt::Display for ChainedJsonException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Invalid {}: {}",
            self.entries.back().unwrap(),
            self.message
        )
    }
}
impl Error for ChainedJsonException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as &dyn Error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunningOnDifferentThreadException;
impl RunningOnDifferentThreadException {
    pub const RUNNING_ON_DIFFERENT_THREAD: Self = Self;
}
impl fmt::Display for RunningOnDifferentThreadException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("running on a different thread")
    }
}
impl Error for RunningOnDifferentThreadException {}

pub struct TickTask<F> {
    tick: i32,
    runnable: F,
}
impl<F: FnMut()> TickTask<F> {
    pub fn new(tick: i32, runnable: F) -> Self {
        Self { tick, runnable }
    }
    pub fn tick(&self) -> i32 {
        self.tick
    }
    pub fn run(&mut self) {
        (self.runnable)();
    }
}

#[derive(Default)]
pub struct RemoteProperties {
    pub rcon_ip: String,
    pub rcon_port: u16,
    pub rcon_password: zeroize::Zeroizing<String>,
    pub query_port: u16,
    pub query_plugins: bool,
}

impl From<&crate::properties::ServerProperties> for RemoteProperties {
    fn from(properties: &crate::properties::ServerProperties) -> Self {
        Self {
            rcon_ip: properties.rcon_ip.clone(),
            rcon_port: u16::try_from(properties.rcon_port).unwrap_or_default(),
            rcon_password: zeroize::Zeroizing::new(properties.rcon_password.clone()),
            query_port: u16::try_from(properties.query_port).unwrap_or_default(),
            query_plugins: properties
                .get("query-plugins")
                .is_none_or(|value| value.eq_ignore_ascii_case("true")),
        }
    }
}

/// Server metadata and command dispatch supplied by the dedicated runtime.
pub trait ServerInterface: Send + Sync {
    fn remote_properties(&self) -> RemoteProperties;
    fn server_ip(&self) -> &str;
    fn server_port(&self) -> u16;
    fn server_name(&self) -> &str;
    fn level_id_name(&self) -> &str;
    fn server_version(&self) -> &str;
    fn max_players(&self) -> i32;
    fn player_names(&self) -> Vec<String>;
    fn player_count(&self) -> i32 {
        self.player_names().len() as i32
    }
    fn motd(&self) -> &str {
        self.server_name()
    }
    fn plugin_names(&self) -> String {
        self.query_plugins()
            .into_iter()
            .map(|plugin| plugin.name)
            .collect::<Vec<_>>()
            .join("; ")
    }
    fn query_plugins(&self) -> Vec<PluginInformation> {
        Vec::new()
    }
    fn query_server_version(&self) -> String {
        self.server_version().to_owned()
    }
    fn local_query_host(&self) -> Option<String> {
        let host = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .ok()
            .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())?;
        (host.trim(), 0)
            .to_socket_addrs()
            .ok()?
            .next()
            .map(|address| address.ip().to_string())
    }
    fn on_query(&self, _kind: QueryType, _peer: IpAddr, _response: &mut QueryResponse) {}
    fn should_rcon_broadcast(&self) -> bool {
        true
    }
    fn respawn_position(&self) -> [i32; 3] {
        [0; 3]
    }
    fn run_command(&self, command: &str) -> Result<String, String>;
    fn run_rcon_command(
        &self,
        _source: &mut RconConsoleSource,
        command: &str,
    ) -> Result<String, String> {
        self.run_command(command)
    }
}

pub type ProfileKeyValidator = dyn Fn(&[u8], &[u8]) -> bool + Send + Sync;
pub struct PaperServices<C, F> {
    pub configurations: C,
    pub filled_profile_cache: F,
}

pub struct Services<P = ()> {
    pub profile_repository: Arc<dyn ProfileRepository>,
    pub name_to_id_cache: Arc<CachedUserNameToIdResolver>,
    pub profile_resolver: CachedProfileResolver,
    pub session_service: Arc<dyn super::players::SessionService>,
    pub profile_key_validators: Vec<Arc<ProfileKeyValidator>>,
    pub paper: Option<P>,
}
impl<P> Services<P> {
    pub const USERID_CACHE_FILE: &str = "usercache.json";
    pub fn create(
        profile_repository: Arc<dyn ProfileRepository>,
        session_service: Arc<dyn super::players::SessionService>,
        profile_key_validators: Vec<Arc<ProfileKeyValidator>>,
        config: super::players::UserCacheConfig,
        paper: Option<P>,
    ) -> io::Result<Self> {
        let name_to_id_cache = Arc::new(CachedUserNameToIdResolver::open(
            Arc::clone(&profile_repository),
            config,
        )?);
        let profile_resolver =
            CachedProfileResolver::new(Arc::clone(&session_service), Arc::clone(&name_to_id_cache));
        Ok(Self {
            profile_repository,
            name_to_id_cache,
            profile_resolver,
            session_service,
            profile_key_validators,
            paper,
        })
    }

    pub fn can_validate_profile_keys(&self) -> bool {
        !self.profile_key_validators.is_empty()
    }
    pub fn profile_key_signature_validator(&self) -> Option<impl Fn(&[u8], &[u8]) -> bool + '_> {
        self.can_validate_profile_keys()
            .then_some(|payload: &[u8], signature: &[u8]| {
                self.profile_key_validators
                    .iter()
                    .any(|validate| validate(payload, signature))
            })
    }
}

#[derive(Default)]
pub struct SuppressedExceptionCollector(Mutex<ExceptionEntries>);
#[derive(Default)]
struct ExceptionEntries {
    latest: VecDeque<(i128, String, String, String)>,
    counts: VecDeque<((String, String), u64)>,
}
impl SuppressedExceptionCollector {
    pub fn add_entry<E: Error>(&self, location: &str, error: &E) {
        self.record(
            location,
            std::any::type_name::<E>(),
            &error.to_string(),
            SystemTime::now(),
        );
    }

    pub fn record(&self, location: &str, class: &str, message: &str, time: SystemTime) {
        let mut entries = self.0.lock().unwrap();
        if entries.latest.len() == 8 {
            entries.latest.pop_front();
        }
        entries.latest.push_back((
            unix_millis(time),
            location.into(),
            class.into(),
            message.into(),
        ));
        let key = (location.to_owned(), class.to_owned());
        let count = entries
            .counts
            .iter()
            .position(|(id, _)| *id == key)
            .and_then(|index| entries.counts.remove(index))
            .map_or(1, |(_, count)| count + 1);
        entries.counts.push_front((key, count));
    }

    pub fn dump(&self) -> String {
        self.dump_at(SystemTime::now())
    }
    pub fn dump_at(&self, time: SystemTime) -> String {
        let entries = self.0.lock().unwrap();
        if entries.latest.is_empty() {
            return "~~NONE~~".into();
        }
        let mut result = String::from("\n\t\tLatest entries:\n");
        let now = unix_millis(time);
        for (timestamp, location, class, message) in &entries.latest {
            let _ = writeln!(
                result,
                "\t\t\t{location}:{class}: {message} ({}ms ago)",
                now - timestamp
            );
        }
        result.push_str("\t\tEntry counts:\n");
        for ((location, class), count) in &entries.counts {
            let _ = writeln!(result, "\t\t\t{location}:{class} x {count}");
        }
        result
    }
}

pub(super) fn unix_millis(time: SystemTime) -> i128 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_millis() as i128,
        Err(error) => -(error.duration().as_millis() as i128),
    }
}
