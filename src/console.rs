// Console output is mirrored to logs/latest.log once it has been opened.
// These shadow the std macros for this module and its children.
macro_rules! println {
    () => {{
        rustolia::util_runtime::eventlog::log_line("");
        std::println!()
    }};
    ($($arg:tt)*) => {{
        let line = format!($($arg)*);
        rustolia::util_runtime::eventlog::log_line(&line);
        std::println!("{line}")
    }};
}

macro_rules! eprintln {
    () => {{
        rustolia::util_runtime::eventlog::log_line("");
        std::eprintln!()
    }};
    ($($arg:tt)*) => {{
        let line = format!($($arg)*);
        rustolia::util_runtime::eventlog::log_line(&line);
        std::eprintln!("{line}")
    }};
}

mod assets;
mod host;

use rustolia::bstats::{BStatsHandle, Snapshot};
use rustolia::commands::data;
use rustolia::config::{ConfigReloadReport, ConfigReloader, LiveServerConfig};
use rustolia::dataconverter_core::versions::MIN_VERSION;
use rustolia::holder::ChunkStatus;
use rustolia::level::{Compatibility, LevelMetadata, LevelSave, upgrade_world_save};
use rustolia::play::{DedicatedWorld, LocalServer, Operators, PlaySettings};
use rustolia::plugin_host::{SidecarLaunchSpec, preflight_server_plugins};
use rustolia::properties::ServerProperties;
use rustolia::protocol::proxy::ProxyForwarding;
use rustolia::queue::Priority;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::scheduler::{ChunkTarget, Scheduler, SchedulerPolicy};
use rustolia::server::Server;
use rustolia::tick::{Action, TickRate};
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, BufRead, IsTerminal};
use std::net::TcpListener;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct ConsoleOutput {
    strip: bool,
}

impl ConsoleOutput {
    fn new(configured: bool, terminal: bool) -> Self {
        Self {
            strip: configured || !terminal,
        }
    }

    fn format(self, prefix: &str, suffix: fmt::Arguments<'_>) -> String {
        if self.strip {
            format!(
                "{prefix}{}",
                rustolia::craftbukkit_misc::strip_ansi::strip_ansi(&suffix.to_string())
            )
        } else {
            format!("{prefix}{suffix}")
        }
    }

    fn line(self, prefix: &str, suffix: fmt::Arguments<'_>) {
        println!("{}", self.format(prefix, suffix));
    }

    fn error(self, prefix: &str, suffix: fmt::Arguments<'_>) {
        eprintln!("{}", self.format(prefix, suffix));
    }

    fn config_reloaded(&mut self, report: ConfigReloadReport) {
        *self = Self::new(
            report.snapshot.config.console_strip_ansi,
            io::stdout().is_terminal(),
        );
        let mut changes = Vec::new();
        if let Some(change) = report.default_tick_rate {
            changes.push(format!(
                "default-tick-rate {} → {}",
                change.previous, change.current
            ));
        }
        if let Some(change) = report.overloaded_log_millis {
            changes.push(format!(
                "overloaded-log-millis {} → {}",
                change.previous, change.current
            ));
        }
        if let Some(change) = report.console_strip_ansi {
            changes.push(format!(
                "strip-ansi {} → {}",
                change.previous, change.current
            ));
        }
        if !report.anti_xray_changed.is_empty() {
            changes.push(format!(
                "Anti-Xray updated for {}",
                report.anti_xray_changed.join(", ")
            ));
        }
        if report.autosave_interval.is_some() {
            changes.push("autosave-frequency changed (restart required)".into());
        }
        if report.watchdog_timeout_seconds.is_some() {
            changes.push("watchdog timeout changed (restart required)".into());
        }
        if changes.is_empty() {
            self.line(
                "",
                format_args!("Reloaded configuration. No operational settings changed."),
            );
        } else {
            self.line(
                "Reloaded configuration. ",
                format_args!("{}", changes.join(", ")),
            );
        }
    }
}

/// Open `<root>/logs/latest.log`, archiving the previous run's log. A
/// read-only or full disk only disables file logging.
fn open_server_log(root: &Path) {
    if let Err(error) = rustolia::util_runtime::eventlog::init_server_log(root) {
        std::eprintln!("Could not open logs/latest.log: {error}");
    }
}

pub fn serve(path: &Path) -> Result<(), Box<dyn Error>> {
    let properties = ServerProperties::load(path)?;
    let address = if properties.server_ip.is_empty() {
        "0.0.0.0"
    } else {
        &properties.server_ip
    };
    let listener = TcpListener::bind((address, properties.port()?))?;
    let root = path.parent().unwrap_or_else(|| Path::new("."));
    open_server_log(root);
    let live_config = ConfigReloader::status_only(root, properties.clone()).load()?;
    let snapshot = live_config.snapshot();
    let config = &snapshot.config;
    let mut output = ConsoleOutput::new(config.console_strip_ansi, io::stdout().is_terminal());
    let mut scheduler = Scheduler::default();
    scheduler.set_rate(TickRate::from_config(
        config.server.region_scheduler.default_tick_rate,
    )?);
    scheduler.set_overloaded_log_millis(config.server.region_scheduler.overloaded_log_millis)?;
    let server = Server::start_with_policy(
        listener,
        &properties,
        scheduler,
        NonZeroUsize::new(2).unwrap(),
        SchedulerPolicy::from_config(config)?,
    )?;
    println!(
        "Rustolia 26.3 | status only | {} | type help for commands",
        server.address()
    );
    for line in io::stdin().lock().lines() {
        let line = line?;
        rustolia::util_runtime::eventlog::log_line(&format!("Console command: {line}"));
        let command: Vec<_> = line
            .trim()
            .trim_start_matches('/')
            .split_whitespace()
            .collect();
        if command == ["stop"] || server.handle().is_stopped() {
            break;
        }
        if let Err(error) = run(&server, path, &command, &live_config, &mut output) {
            output.error("Command failed: ", format_args!("{error}"));
        }
    }
    let stats = server.shutdown()?;
    println!(
        "Stopped after {} global ticks and {} region ticks.",
        stats.global_ticks, stats.region_ticks
    );
    Ok(())
}

fn run(
    server: &Server,
    path: &Path,
    command: &[&str],
    config: &LiveServerConfig,
    output: &mut ConsoleOutput,
) -> Result<(), Box<dyn Error>> {
    let live = server.handle();
    if host::scheduler_command(&live, command, *output) {
        return Ok(());
    }
    match command {
        [] => {}
        ["stats"] => output.line("", format_args!("{:?}", live.stats())),
        ["reload-status"] => {
            server.reload_status(&ServerProperties::load(path)?)?;
            println!("Reloaded server list settings.");
        }
        ["reload-config"] => {
            let report = config.reload()?;
            if let Some(change) = report.default_tick_rate {
                live.set_rate(TickRate::new(change.current)?)?;
            }
            if let Some(change) = report.overloaded_log_millis {
                live.set_overloaded_log_millis(change.current as u64)?;
            }
            output.config_reloaded(report);
        }
        ["rate", rate] => live.set_rate(TickRate::new(rate.parse()?)?)?,
        [action @ ("pause" | "play")] => {
            live.global_control()
                .ok_or("stopped")?
                .post(if *action == "pause" {
                    Action::Pause
                } else {
                    Action::Play
                })?
        }
        ["chunk", action, x, z] => {
            let pos = ChunkPos::new(x.parse()?, z.parse()?);
            match *action {
                "load" => println!("Owner #{}", live.load(pos)?),
                "unload" => live.unload(pos)?,
                "state" => println!("{:?}", live.chunk_state(pos)),
                "request" => live.schedule_chunk(
                    pos,
                    ChunkTarget::Generation(ChunkStatus::Full),
                    true,
                    Priority::Normal,
                    {
                        let output = *output;
                        move |state| {
                            output.line("", format_args!("Chunk {pos:?} reached {state:?}"))
                        }
                    },
                )?,
                "pause" | "play" => {
                    live.control(pos)
                        .ok_or("no owner")?
                        .post(if *action == "pause" {
                            Action::Pause
                        } else {
                            Action::Play
                        })?
                }
                _ => return Err("unknown chunk operation".into()),
            }
        }
        _ => println!(
            "stats | rate <tps> | pause | play | workers <count> | profiler (spark) | reload-status | reload-config | chunk <load|request|state|pause|play|unload> <x> <z> | stop"
        ),
    }
    Ok(())
}

// Only generate a properties file for a new installation. Reading an existing
// file must never replace comments, overrides or an operator's credentials.
fn server_properties(root: &Path, output: ConsoleOutput) -> io::Result<ServerProperties> {
    use std::io::Write;
    let path = root.join("server.properties");
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => return ServerProperties::load(path),
        Ok(_) => return Err(io::Error::other("expected a regular server.properties")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let properties = ServerProperties::from_bytes(
        b"server-ip=\nonline-mode=true\nwhite-list=false\nmotd=Rustolia\n",
    )?;
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    file.write_all(&properties.to_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(&path).map_err(|e| e.error)?;
    output.line("Created ", format_args!("{}", path.display()));
    Ok(properties)
}

const EULA_TEMPLATE: &str = "# By changing the setting below to TRUE you are indicating your agreement to our EULA (https://aka.ms/MinecraftEULA).\neula=false\n";

fn eula_env(get: impl Fn(&str) -> Option<String>) -> bool {
    ["RUSTOLIA_EULA_AGREE", "EULA"]
        .into_iter()
        .filter_map(get)
        .any(|value| value.eq_ignore_ascii_case("true"))
}

fn eula_agreed(contents: &str) -> bool {
    contents
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with(['#', '!']))
        .filter_map(|line| {
            let (key, value) = line
                .find(['=', ':', ' ', '\t', '\x0c'])
                .map_or((line, ""), |index| line.split_at(index));
            let value = value.trim_start();
            let value = value.strip_prefix(['=', ':']).unwrap_or(value);
            (key == "eula").then(|| value.trim())
        })
        .next_back()
        .is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

fn check_eula(root: &Path, require_file: bool, accepted: bool) -> io::Result<()> {
    use std::io::Write;

    if accepted {
        return Ok(());
    }
    let path = root.join("eula.txt");
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !require_file {
                return Ok(());
            }
            let mut file = tempfile::NamedTempFile::new_in(root)?;
            file.write_all(EULA_TEMPLATE.as_bytes())?;
            match file.persist_noclobber(&path) {
                Ok(_) => String::new(),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    std::fs::read_to_string(&path)?
                }
                Err(error) => return Err(error.error),
            }
        }
        Err(error) => return Err(error),
    };
    if eula_agreed(&contents) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "You need to agree to the EULA in order to run the server. Go to eula.txt for more info. ({})",
            path.display()
        )))
    }
}

struct ServerArgs<'a> {
    root: &'a Path,
    plugins: Option<Vec<PathBuf>>,
    accept_eula: bool,
    force_upgrade: bool,
}

impl<'a> ServerArgs<'a> {
    fn parse(mut args: &'a [OsString]) -> Result<Self, &'static str> {
        const USAGE: &str = "Usage: rustolia server [root] [--accept-eula] [--force-upgrade] [--no-plugins | --plugins <path>...]";
        let mut root = Path::new(".");
        if let Some((first, rest)) = args.split_first()
            && !first.to_string_lossy().starts_with('-')
        {
            root = Path::new(first);
            args = rest;
        }
        let mut paths = Vec::new();
        let mut disabled = false;
        let mut accept_eula = false;
        let mut force_upgrade = false;
        while let Some((flag, rest)) = args.split_first() {
            args = rest;
            match flag.to_str() {
                Some("--accept-eula") => accept_eula = true,
                Some("--force-upgrade") => force_upgrade = true,
                Some("--no-plugins") => disabled = true,
                Some("--plugins") => {
                    let count = rest
                        .iter()
                        .take_while(|arg| !arg.to_string_lossy().starts_with('-'))
                        .count();
                    if count == 0 {
                        return Err(USAGE);
                    }
                    paths.extend(rest[..count].iter().map(PathBuf::from));
                    args = &rest[count..];
                }
                _ => return Err(USAGE),
            }
        }
        if disabled && !paths.is_empty() {
            return Err(USAGE);
        }
        Ok(Self {
            root,
            plugins: (!disabled).then_some(paths),
            accept_eula,
            force_upgrade,
        })
    }
}

fn check_startup_worlds(
    primary: &Path,
    force_upgrade: bool,
    output: ConsoleOutput,
) -> io::Result<()> {
    let mut upgrades = Vec::new();
    let mut inspect = |directory: &Path| -> io::Result<()> {
        if let Some(metadata) = startup_upgrade(directory, force_upgrade)? {
            upgrades.push((directory.to_owned(), metadata));
        }
        Ok(())
    };
    inspect(primary)?;
    for suffix in ["_nether", "_the_end"] {
        let mut name = primary
            .file_name()
            .expect("validated level-name")
            .to_owned();
        name.push(suffix);
        inspect(&primary.with_file_name(name))?;
    }
    for (directory, metadata) in upgrades {
        output.line(
            "",
            format_args!(
                "Upgrading world \"{}\" from DataVersion {} to Minecraft 26.3 (DataVersion {}) with a transactional .upgrade-backup.",
                directory.display(),
                metadata.data_version,
                rustolia::chunk::DATA_VERSION
            ),
        );
        upgrade_world_save(&directory).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Cannot upgrade world \"{}\": {error}", directory.display()),
            )
        })?;
    }
    Ok(())
}

fn startup_upgrade(directory: &Path, force_upgrade: bool) -> io::Result<Option<LevelMetadata>> {
    if !directory.join("level.dat").try_exists()?
        && !directory.join("level.dat_old").try_exists()?
    {
        return Ok(None);
    }
    let metadata = LevelSave::inspect(directory)
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Cannot inspect world \"{}\": {error}", directory.display()),
            )
        })?
        .metadata;
    match metadata.compatibility() {
        Compatibility::Current => Ok(None),
        Compatibility::Older if metadata.data_version >= MIN_VERSION => {
            if force_upgrade {
                return Ok(Some(metadata));
            }
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "World \"{}\" is Older (Minecraft {}, DataVersion {}). Restart with --force-upgrade or RUSTOLIA_FORCE_UPGRADE=true, or run rustolia upgrade-world \"{}\".",
                    directory.display(),
                    metadata.version_name,
                    metadata.data_version,
                    directory.display(),
                ),
            ))
        }
        _ => metadata.require_current().map(|()| None).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Cannot start world \"{}\": {error}", directory.display()),
            )
        }),
    }
}

/// Run the playable server, with status and login sharing one listener.
pub fn server(args: &[OsString]) -> Result<(), Box<dyn Error>> {
    let ServerArgs {
        root,
        plugins,
        accept_eula,
        force_upgrade,
    } = ServerArgs::parse(args)?;
    std::fs::create_dir_all(root)?;
    if !root.symlink_metadata()?.is_dir() {
        return Err("expected a local server directory".into());
    }
    for marker in [
        "level.dat",
        "level.dat_old",
        "rustolia.flat",
        "rustolia.terrain",
        "rustolia.copy",
    ] {
        if root.join(marker).try_exists()? {
            return Err("pass the parent server directory, not the world directory".into());
        }
    }
    // Existing automation launches with piped or closed stdin and no EULA file.
    check_eula(
        root,
        io::stdin().is_terminal(),
        accept_eula || eula_env(|name| std::env::var(name).ok()),
    )?;
    let plugin_dir = root.join("plugins");
    std::fs::create_dir_all(&plugin_dir)?;
    let auto = [plugin_dir];
    let mut canvas = rustolia::config::CanvasConfig::load(root)?;
    let output = clean_dedicated_logs(root, &canvas)?;
    let properties = server_properties(root, output)?;
    let world = DedicatedWorld::resolve(root, &properties)?;
    let force_upgrade = force_upgrade
        || std::env::var("RUSTOLIA_FORCE_UPGRADE")
            .is_ok_and(|value| value.eq_ignore_ascii_case("true"));
    check_startup_worlds(world.directory(), force_upgrade, output)?;
    if let Some(paths) = plugins.as_deref() {
        let plugins = if paths.is_empty() { &auto } else { paths };
        let plan = preflight_server_plugins(plugins).map_err(|error| error.to_string())?;
        if let Some(spec) = SidecarLaunchSpec::build(root, &plan)? {
            let mut command = spec.command();
            command
                .env("RUSTOLIA_PLUGIN_SERVER_ROOT", root.canonicalize()?)
                .env("RUSTOLIA_PLUGIN_LEVEL_NAME", &properties.level_name);
            if rustolia::rust_plugins::has_components(root)? {
                return Ok(rustolia::rust_plugins::run_mixed_console(command)?);
            }
            // The adapter owns the server listener and the console. On Unix,
            // keep the same PID so signals reach the launcher and then Java.
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                return Err(format!("Cannot start plugin sidecar: {}", command.exec()).into());
            }
            #[cfg(not(unix))]
            {
                let status = command.status()?;
                return if status.success() {
                    Ok(())
                } else {
                    Err(format!("Plugin sidecar exited with {status}").into())
                };
            }
        }
    }
    open_server_log(root);
    let registry = registry()?;
    let directory = world.directory();
    canvas.apply_dimension(directory)?;
    let autosave = canvas.autosave_interval()?;
    let mut settings = configured(root, directory, &properties, &canvas)?;
    settings.rust_plugins_enabled = plugins.is_some();
    settings.proxy_forwarding = ProxyForwarding::load(root)?;
    assets::load(&mut settings, &registry, true)?;
    let mode = if properties.online_mode {
        "online"
    } else {
        "offline"
    };
    let policy = if properties.white_list {
        "whitelist on"
    } else {
        "whitelist off"
    };
    let interval = autosave.map_or_else(|| "off".to_owned(), |span| format!("{span:?}"));
    println!("Rustolia 26.3 | {mode} | {policy} | autosave {interval}");
    match &settings.proxy_forwarding {
        ProxyForwarding::None => {}
        ProxyForwarding::Velocity { .. } => {
            output.line("Proxy forwarding: ", format_args!("Velocity (modern)"));
        }
        ProxyForwarding::BungeeCord => {
            output.line("Proxy forwarding: ", format_args!("BungeeCord (legacy)"));
            output.error(
                "Warning: ",
                format_args!("Restrict backend access to the trusted BungeeCord proxy"),
            );
        }
    }
    if properties.online_mode && settings.proxy_forwarding != ProxyForwarding::None {
        output.error(
            "Warning: ",
            format_args!(
                "Proxy forwarding handles login authentication; set backend online-mode=false"
            ),
        );
    }
    output.line("Loading world ", format_args!("{}", directory.display()));
    let server = LocalServer::with_properties(world, registry, settings)?;
    let (server, result) =
        server.with_player_saves(canvas.server.autosave.autosave_pearls, |server| {
            std::thread::scope(|scope| {
                let metrics = match BStatsHandle::start(scope, root, || Snapshot {
                    players: server.players().len(),
                    online_mode: properties.online_mode,
                    scheduler_policy: server.world_access().scheduler().policy(),
                }) {
                    Ok(metrics) => metrics,
                    Err(error) => {
                        output.error("Could not start bStats: ", format_args!("{error}"));
                        None
                    }
                };
                let result = host::run(server, autosave, &canvas.server.autosave, output);
                let result = match result {
                    Err(error)
                        if server.shutdown_requested()
                            && error.to_string() == "region executor stopped" =>
                    {
                        Ok(())
                    }
                    result => result,
                };
                if let Some(metrics) = metrics {
                    metrics.shutdown();
                }
                result
            })
        });
    println!("Stopping server and saving players and world");
    server.shutdown()?;
    result?;
    Ok(())
}

fn clean_dedicated_logs(
    root: &Path,
    canvas: &rustolia::config::CanvasConfig,
) -> io::Result<ConsoleOutput> {
    let output = ConsoleOutput::new(canvas.console_strip_ansi, io::stdout().is_terminal());
    let cleaned = rustolia::config::clean_startup_logs(root, canvas)?;
    for warning in cleaned.warnings {
        output.error("", format_args!("{warning}"));
    }
    if cleaned.removed > 0 {
        output.line(
            "",
            format_args!("Log cleaner removed {} old log files", cleaned.removed),
        );
    }
    Ok(output)
}

fn registry() -> io::Result<Arc<RegistrySnapshot>> {
    let path = rustolia::assets_path::resolve(VANILLA_SNAPSHOT);
    RegistrySnapshot::load(&path).map(Arc::new).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "Cannot load {} ({e}). Install the vanilla data or run scripts/start-rustolia.sh.",
                path.display()
            ),
        )
    })
}

fn configured(
    root: &Path,
    directory: &Path,
    properties: &ServerProperties,
    canvas: &rustolia::config::CanvasConfig,
) -> io::Result<PlaySettings> {
    let mut settings = PlaySettings::from_config_at(properties, canvas, root)?;
    settings.config_root = Some(root.to_path_buf());
    settings.apply_overworld_settings(root, directory, &properties.level_name)?;
    Ok(settings)
}

pub fn play(
    directory: &Path,
    port: u16,
    config_root: Option<&Path>,
    terrain_seed: Option<i64>,
) -> Result<(), Box<dyn Error>> {
    let registry = registry()?;
    let (mut settings, strip_ansi) = match config_root {
        Some(root) => {
            if !root.is_dir() {
                return Err("expected a configuration directory".into());
            }
            let properties = ServerProperties::load(root.join("server.properties"))?;
            let canvas = rustolia::config::CanvasConfig::load(root)?;
            let mut settings = configured(root, directory, &properties, &canvas)?;
            settings.operators = Some(Arc::new(Operators::load(
                root,
                properties.op_permission_level,
            )?));
            (settings, canvas.console_strip_ansi)
        }
        None => (PlaySettings::default(), false),
    };
    let output = ConsoleOutput::new(strip_ansi, io::stdout().is_terminal());
    settings.terrain_seed = terrain_seed;
    assets::load(&mut settings, &registry, false)?;
    let mode = if settings.verifier.is_some() {
        "online"
    } else {
        "offline"
    };
    let server = LocalServer::with_settings(directory, port, registry, settings)?;
    output.line(
        "",
        format_args!(
            "Rustolia 26.3 | {mode} local test | {} | {} | type help for commands",
            server.address(),
            directory.display()
        ),
    );
    let (server, input) = server.with_player_saves(true, |server| {
        play_console(server, config_root.is_some(), output)
    });
    Ok(input.and(server.shutdown())?)
}

// Only the trusted host's stdin reaches this dispatcher.
fn play_console(
    server: &LocalServer,
    configured: bool,
    mut output: ConsoleOutput,
) -> io::Result<()> {
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    use std::time::Duration;
    let (sender, input) = sync_channel(1);
    std::thread::Builder::new()
        .name("rustolia-stdin".into())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        })?;
    while !server.shutdown_requested() {
        match input.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                let line = line?;
                rustolia::util_runtime::eventlog::log_line(&format!("Console command: {line}"));
                if dispatch(server, &line, configured, None, &mut output)? {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => server.check_health().or_else(|error| {
                if server.shutdown_requested() && error.to_string() == "region executor stopped" {
                    Ok(())
                } else {
                    Err(error)
                }
            })?,
        }
    }
    Ok(())
}

fn dispatch(
    server: &LocalServer,
    line: &str,
    configured: bool,
    autosave_pearls: Option<bool>,
    output: &mut ConsoleOutput,
) -> io::Result<bool> {
    let max_players = server.max_players();
    let line = line.trim();
    let line = line.strip_prefix('/').unwrap_or(line);
    let edited;
    let line = if let Some(plugins) = server.rust_plugins() {
        let Some(command) = plugins.console_event(line) else {
            return Ok(false);
        };
        edited = command;
        let line = edited.trim();
        line.strip_prefix('/').unwrap_or(line)
    } else {
        line
    };
    if line == "data" || line.starts_with("data ") {
        match server.storage_command(line) {
            Ok(message) => output.line("", format_args!("{message}")),
            Err(error) => output.error("World command failed: ", format_args!("{error}")),
        }
        return Ok(false);
    }
    let command: Vec<_> = line.split_whitespace().collect();
    if host::live_command(server, &command, output) {
        return Ok(false);
    }
    match command.as_slice() {
        ["stop"] => return Ok(true),
        [] => (),
        ["plugins" | "pl" | "bukkit:plugins" | "bukkit:pl"] => {
            let listing = server.rust_plugins().map_or_else(
                || "Rust plugins (0):".into(),
                rustolia::rust_plugins::WasmPluginManager::listing,
            );
            output.line("", format_args!("{listing}"));
        }
        ["status"] => output.line("", format_args!("{}", server.runtime_summary())),
        ["say", message @ ..] if !message.is_empty() => {
            let text = message.join(" ");
            match server.say(&text) {
                Ok(()) => output.line("[Server] ", format_args!("{text}")),
                Err(error) => output.error("Broadcast failed: ", format_args!("{error}")),
            }
        }
        ["transfer", ..] | ["kick" | "ban" | "pardon" | "op" | "deop", _, ..]
            if command[0] == "transfer" || command[1].starts_with('@') =>
        {
            match server.world_command(line) {
                Ok(message) => output.line("", format_args!("{message}")),
                Err(error) => output.error("Command failed: ", format_args!("{error}")),
            }
        }
        ["whitelist", "add" | "remove", name, ..] if name.starts_with('@') => {
            match server.world_command(line) {
                Ok(message) => output.line("", format_args!("{message}")),
                Err(error) => output.error("Whitelist change failed: ", format_args!("{error}")),
            }
        }
        ["kick", player, reason @ ..] => match server.kick(player, &reason.join(" ")) {
            Ok(true) => output.line("Kicked ", format_args!("{player}")),
            Ok(false) => println!("Player is not online"),
            Err(error) => output.error("Kick failed: ", format_args!("{error}")),
        },
        [
            "setidletimeout"
            | "save-on"
            | "save-off"
            | "version"
            | "ban-ip"
            | "pardon-ip"
            | "gamemode"
            | "defaultgamemode"
            | "particle"
            | "random"
            | "worldborder"
            | "tag"
            | "kill"
            | "damage"
            | "ride"
            | "rotate"
            | "spectate"
            | "swing"
            | "posteffect"
            | "waypoint"
            | "canvas"
            | "canvas:regionbar"
            | "regionbar"
            | "canvas:tick"
            | "canvas:mobcaps"
            | "mobcaps"
            | "setmaxplayers"
            | "canvas:setmaxplayers"
            | "worlddistance"
            | "canvas:worlddistance"
            | "weather"
            | "time"
            | "gamerule"
            | "seed"
            | "setblock"
            | "locate"
            | "summon"
            | "stopwatch"
            | "difficulty"
            | "bossbar"
            | "team"
            | "spawnpoint"
            | "scoreboard"
            | "setworldspawn"
            | "effect"
            | "enchant"
            | "experience"
            | "xp"
            | "clear"
            | "give"
            | "loot"
            | "item"
            | "attribute"
            | "trigger"
            | "tp"
            | "teleport"
            | "execute"
            | "spreadplayers"
            | "fill"
            | "fillbiome"
            | "place"
            | "forceload"
            | "clone"
            | "datapack"
            | "reload"
            | "function"
            | "advancement"
            | "raid"
            | "recipe"
            | "playsound"
            | "stopsound"
            | "tellraw"
            | "title"
            | "msg"
            | "tell"
            | "w"
            | "me"
            | "teammsg"
            | "tm"
            | "tps"
            | "schedule"
            | "return"
            | "dialog"
            | "fetchprofile"
            | "debug"
            | "perf"
            | "test",
            ..,
        ] => match server.world_command(line) {
            Ok(message) if message.is_empty() => {}
            Ok(message) => output.line("", format_args!("{message}")),
            Err(error) => output.error("World command failed: ", format_args!("{error}")),
        },
        ["tick", args @ ..] => match server.tick_command(args) {
            Ok(message) => output.line("", format_args!("{message}")),
            Err(error) => output.error("Tick command failed: ", format_args!("{error}")),
        },
        ["whitelist", args @ ..] if server.has_admission() => {
            match server.whitelist_command(args) {
                Ok(message) => output.line("", format_args!("{message}")),
                Err(error) => output.error("Whitelist change failed: ", format_args!("{error}")),
            }
        }
        ["ban" | "banlist" | "pardon", ..] if server.has_admission() => {
            match server.ban_command(&command) {
                Ok(message) => output.line("", format_args!("{message}")),
                Err(error) => output.error("Ban command failed: ", format_args!("{error}")),
            }
        }
        ["list"] | ["list", "uuids"] => {
            let names = server
                .players()
                .into_iter()
                .map(|player| {
                    if command.len() == 1 {
                        return player.name;
                    }
                    format!("{} ({})", player.name, player.uuid_string())
                })
                .collect::<Vec<_>>();
            output.line(
                "",
                format_args!(
                    "There are {} of a max of {max_players} players online: {}",
                    names.len(),
                    names.join(", ")
                ),
            );
        }
        ["save-all"] | ["save-all", "flush"] => {
            println!("Saving the game (this may take a moment!)");
            let flush = command.len() == 2;
            let result = match autosave_pearls {
                Some(enabled) => server.save_all_console(flush, enabled),
                None => server.save_all(flush),
            };
            match result {
                Ok(()) => println!("Saved the game"),
                Err(error) => output.error("Saving failed: ", format_args!("{error}")),
            }
        }
        [action @ ("op" | "deop"), name] if configured => {
            let grant = *action == "op";
            match server.set_operator(name, grant) {
                Ok(Some(name)) if grant => {
                    output.line("Made ", format_args!("{name} a server operator"))
                }
                Ok(Some(name)) => {
                    output.line("Made ", format_args!("{name} no longer a server operator"))
                }
                Ok(None) if grant => {
                    println!("Nothing changed. The player is already an operator")
                }
                Ok(None) => println!("Nothing changed. The player is not an operator"),
                Err(error) => output.error("Operator change failed: ", format_args!("{error}")),
            }
        }
        _ if server
            .rust_plugins()
            .is_some_and(|plugins| plugins.console_command(line)) => {}
        _ => {
            println!(
                "plugins | list [uuids] | kick <targets> [reason] | transfer <hostname> [port] [players] | say <message> | status | version | setidletimeout <minutes> | save-on | save-off | save-all [flush] | stop"
            );
            println!(
                "tick query [target] | tick rate <tps> | tick pause|play|walk <target> | tick sprint <ticks> <target> | tick freeze|unsuspend [target] | tick step [<ticks>|stop] [target]"
            );
            println!("target = global | server | <block-x> <block-z> | chunk <x> <z>");
            println!(
                "gamemode <mode> <targets> | defaultgamemode <mode> | place <feature|jigsaw|structure|template> ... | particle <name> [pos] [delta speed count] [force|normal] [viewers] | random <value|roll|reset> ... | worldborder <get|set|add|center|damage|warning> ... | tag <targets> <add|remove|list> [name] | kill [targets] | posteffect <add|remove|list|clear> <players> [posteffect] | waypoint <list|modify> ... | ride <target> <mount <vehicle>|dismount> | rotate <target> <yaw pitch|facing ...> | spectate <target> <player> | swing <targets> [mainhand|offhand] [animation] [duration] | damage <target> <amount> [damageType] [at <location>|by <entity> [from <cause>]] | difficulty [peaceful|easy|normal|hard] | summon <entity> [x y z [nbt]] | tp <player> <destination|x y z> | execute [as <player>|at <player>|in <dimension>] ... run <tp|spawnpoint|setworldspawn|forceload|fill|fillbiome|clone> ... | spawnpoint <player|@a> [x y z [yaw pitch]] | setworldspawn [x y z [yaw pitch]] | clone [from <dimension>] <begin> <end> [to <dimension>] <destination> [strict] [replace|masked|filtered <filter>] [force|move|normal] | fill <from> <to> <block> [replace [filter]|keep|outline|hollow|strict|destroy] | fillbiome <from> <to> <biome> [replace <filter>] | forceload <add|remove|query> [x z [x z]] | forceload remove all | spreadplayers <x> <z> <spreadDistance> <maxRange> [under <maxHeight>] <respectTeams> <targets> | effect <give|clear> <player|@a> ... | enchant <player> <enchantment> [level] | experience <add|set|query> <player> ... | xp <add|set|query> <player> ... | clear <player> [item] [maxCount] | give <player> <item> [count] | seed | locate structure <structure> | locate biome <biome> | time query <time|gametime|day> | time set <time> | stopwatch <create|query|restart|remove> <id> [scale] | team <list|add|remove|join|leave|modify> ... | bossbar <add|remove|list|set|get> ... | scoreboard <objectives|players> ... | regionbar <tps_bar|ram_bar> <players> [action_bar|boss_bar] | trigger <objective> [add|set <value>] | gamerule <rule> [value] | weather <clear|rain|thunder> [duration]"
            );
            println!("{}", data::USAGE);
            println!("{}", rustolia::commands::item::USAGE);
            println!("{}", rustolia::commands::loot::USAGE);
            println!("{}", rustolia::commands::attribute::USAGE);
            println!("reload-config | datapack list [enabled] | datapack reload");
            println!("workers <count> | profiler (spark)");
            println!("recipe <give|take> <player|@a> <recipe|*>");
            println!("playsound <sound> <source> <targets> [x y z] [volume] [pitch] [minVolume]");
            println!("stopsound <targets> [source|*] [sound]");
            println!("msg|tell|w <player|@a> <message>");
            println!("tellraw <player|@a> <message>");
            println!("title <player|@a> <clear|reset|title|subtitle|actionbar|times> ...");
            println!(
                "advancement <grant|revoke> <player|@a> <only|from|until|through|everything> [advancement] [criterion]"
            );
            if configured {
                println!("op <player> | deop <player>");
            }
            if server.has_admission() {
                println!(
                    "ban <player> [uuid] [reason] | pardon <player> [uuid] | pardon <uuid> | ban-ip <target> [reason] | pardon-ip <ip> | banlist [players|ips]"
                );
                println!(
                    "whitelist list | whitelist on|off | whitelist reload | whitelist add|remove <player> [uuid]"
                );
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_flags_preserve_defaults_and_plugin_options() {
        let defaults = ServerArgs::parse(&[]).unwrap();
        assert_eq!(defaults.root, Path::new("."));
        assert_eq!(defaults.plugins, Some(Vec::new()));
        assert!(!defaults.accept_eula);
        assert!(!defaults.force_upgrade);

        let args = ["--accept-eula", "--force-upgrade", "--no-plugins"].map(OsString::from);
        let parsed = ServerArgs::parse(&args).unwrap();
        assert_eq!(parsed.root, Path::new("."));
        assert_eq!(parsed.plugins, None);
        assert!(parsed.accept_eula);
        assert!(parsed.force_upgrade);

        let args = [
            "instance",
            "--plugins",
            "one.jar",
            "two.jar",
            "--force-upgrade",
        ]
        .map(OsString::from);
        let parsed = ServerArgs::parse(&args).unwrap();
        assert_eq!(parsed.root, Path::new("instance"));
        assert_eq!(
            parsed.plugins,
            Some(vec!["one.jar".into(), "two.jar".into()])
        );
        assert!(!parsed.accept_eula);
        assert!(parsed.force_upgrade);
    }

    fn write_startup_level(directory: &Path, version: i32, version_name: &str) -> Vec<u8> {
        use rustolia::{nbt, storage::Compression};

        let data = nbt::snbt::compound(&format!(
            r#"{{Data:{{
                version:19133, DataVersion:{version}, Version:{{Id:{version},Name:"{version_name}",Series:"main"}},
                LevelName:"Startup test", RandomSeed:123L, generatorName:"default",
                generatorVersion:1, MapFeatures:1b, Time:100L, DayTime:184L,
                Difficulty:3b, DifficultyLocked:1b, SpawnX:3, SpawnY:65, SpawnZ:-9,
                GameRules:{{doFireTick:"false"}}
            }}}}"#,
        ))
        .unwrap();
        let bytes = Compression::Gzip
            .encode(&nbt::write_file(&data).unwrap())
            .unwrap();
        std::fs::create_dir(directory).unwrap();
        std::fs::write(directory.join("level.dat"), &bytes).unwrap();
        bytes
    }

    #[test]
    fn current_startup_world_is_untouched() {
        let root = tempfile::tempdir().unwrap();
        let world = root.path().join("world");
        let original = write_startup_level(&world, 5023, "26.3");
        let output = ConsoleOutput::new(false, false);
        check_startup_worlds(&world, false, output).unwrap();
        check_startup_worlds(&world, true, output).unwrap();
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), original);
        assert_eq!(std::fs::read_dir(&world).unwrap().count(), 1);
        assert!(!root.path().join("world.upgrade-backup").exists());
    }

    #[test]
    fn older_startup_world_requires_an_explicit_upgrade() {
        let root = tempfile::tempdir().unwrap();
        let world = root.path().join("world");
        let original = write_startup_level(&world, 99, "1.8.9");
        let error = check_startup_worlds(&world, false, ConsoleOutput::new(false, false))
            .unwrap_err()
            .to_string();
        for hint in [
            "Older",
            "1.8.9",
            "DataVersion 99",
            "--force-upgrade",
            "RUSTOLIA_FORCE_UPGRADE=true",
            "rustolia upgrade-world",
        ] {
            assert!(error.contains(hint), "{error}");
        }
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), original);
        assert!(!root.path().join("world.upgrade-backup").exists());
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn force_upgrade_converts_primary_and_split_worlds_with_backups() {
        let root = tempfile::tempdir().unwrap();
        let world = root.path().join("world");
        let originals = ["world", "world_nether", "world_the_end"].map(|name| {
            (
                name,
                write_startup_level(&root.path().join(name), 99, "1.8.9"),
            )
        });
        check_startup_worlds(&world, true, ConsoleOutput::new(false, false)).unwrap();
        for (name, original) in originals {
            let directory = root.path().join(name);
            let level = LevelSave::inspect(&directory).unwrap();
            assert_eq!(level.metadata.data_version, 5023);
            assert_eq!(level.metadata.compatibility(), Compatibility::Current);
            let backup = root.path().join(format!("{name}.upgrade-backup"));
            assert_eq!(std::fs::read(backup.join("level.dat")).unwrap(), original);
            assert!(!directory.join(".upgrade-ready").exists());
        }
    }

    #[test]
    fn force_upgrade_refuses_newer_worlds_before_converting_other_dimensions() {
        let root = tempfile::tempdir().unwrap();
        let world = root.path().join("world");
        let original = write_startup_level(&world, 99, "1.8.9");
        let end = root.path().join("world_the_end");
        let newer = write_startup_level(&end, 5024, "Future");
        let error = check_startup_worlds(&world, true, ConsoleOutput::new(false, false))
            .unwrap_err()
            .to_string();
        for hint in ["world_the_end", "Newer", "DataVersion 5024"] {
            assert!(error.contains(hint), "{error}");
        }
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), original);
        assert_eq!(std::fs::read(end.join("level.dat")).unwrap(), newer);
        assert!(!root.path().join("world.upgrade-backup").exists());
        assert!(!root.path().join("world_the_end.upgrade-backup").exists());
    }

    #[test]
    fn first_run_writes_eula_and_exits() {
        let root = tempfile::tempdir().unwrap();
        let error = check_eula(root.path(), true, false).unwrap_err();
        assert!(error.to_string().contains("Go to eula.txt for more info."));
        assert_eq!(
            std::fs::read_to_string(root.path().join("eula.txt")).unwrap(),
            EULA_TEMPLATE
        );
    }

    #[test]
    fn existing_eula_controls_startup_without_being_changed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("eula.txt");
        for (contents, agreed) in [
            ("eula=false\n", false),
            ("eula=true\n", true),
            ("  # eula=false\r\n ! comment\r\n\t eula : TrUe \r\n", true),
            ("eula=true\neula false\n", false),
            ("# eula=true\nother=true\n", false),
        ] {
            std::fs::write(&path, contents).unwrap();
            assert_eq!(check_eula(root.path(), true, false).is_ok(), agreed);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        }
    }

    #[test]
    fn acceptance_overrides_the_file() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("eula.txt");
        for name in ["RUSTOLIA_EULA_AGREE", "EULA"] {
            let accepted = eula_env(|key| (key == name).then(|| "TrUe".to_owned()));
            assert!(accepted);
            check_eula(root.path(), true, accepted).unwrap();
        }
        assert!(!path.exists());
        std::fs::write(&path, "eula=false\n").unwrap();
        assert!(check_eula(root.path(), true, true).is_ok());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "eula=false\n");
        assert!(!eula_env(|_| Some("false".to_owned())));
    }

    #[test]
    fn noninteractive_startup_allows_a_missing_file_but_honors_an_existing_one() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("eula.txt");
        check_eula(root.path(), false, false).unwrap();
        assert!(!path.exists());
        std::fs::write(&path, "eula=false\n").unwrap();
        assert!(check_eula(root.path(), false, false).is_err());
    }

    #[test]
    fn console_strips_only_the_appended_suffix_for_redirected_or_configured_output() {
        let canvas =
            rustolia::config::CanvasConfig::from_yaml("logs: {strip-ansi: true}", "").unwrap();
        let prefix = "\x1b[32m[Server] ";
        let message = "\x1b[31;1mhello\x1b[0m\x1b[27";
        for output in [
            ConsoleOutput::new(false, false),
            ConsoleOutput::new(canvas.console_strip_ansi, true),
        ] {
            assert_eq!(
                output.format(prefix, format_args!("{message}")),
                format!("{prefix}hello\x1b[27")
            );
        }
        assert_eq!(
            ConsoleOutput::new(false, true).format(prefix, format_args!("{message}")),
            format!("{prefix}{message}")
        );
    }
}
