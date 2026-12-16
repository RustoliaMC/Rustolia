mod assets;
mod host;

use rustolia::bstats::{BStatsHandle, Snapshot};
use rustolia::commands::data;
use rustolia::config::{ConfigReloadReport, ConfigReloader, LiveServerConfig};
use rustolia::holder::ChunkStatus;
use rustolia::play::{DedicatedWorld, LocalServer, Operators, PlaySettings};
use rustolia::plugin_host::{SidecarLaunchSpec, preflight_server_plugins};
use rustolia::properties::ServerProperties;
use rustolia::queue::Priority;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::scheduler::{ChunkTarget, Scheduler, SchedulerPolicy};
use rustolia::server::Server;
use rustolia::tick::{Action, TickRate};
use std::error::Error;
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

pub fn serve(path: &Path) -> Result<(), Box<dyn Error>> {
    let properties = ServerProperties::load(path)?;
    let address = if properties.server_ip.is_empty() {
        "0.0.0.0"
    } else {
        &properties.server_ip
    };
    let listener = TcpListener::bind((address, properties.port()?))?;
    let root = path.parent().unwrap_or_else(|| Path::new("."));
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

/// Run the playable server, with status and login sharing one listener.
pub fn server(root: &Path, plugins: Option<&[PathBuf]>) -> Result<(), Box<dyn Error>> {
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
        eula_env(|name| std::env::var(name).ok()),
    )?;
    let plugin_dir = root.join("plugins");
    std::fs::create_dir_all(&plugin_dir)?;
    let auto = [plugin_dir];
    let mut canvas = rustolia::config::CanvasConfig::load(root)?;
    let output = clean_dedicated_logs(root, &canvas)?;
    let properties = server_properties(root, output)?;
    if let Some(paths) = plugins {
        let plugins = if paths.is_empty() { &auto } else { paths };
        let plan = preflight_server_plugins(plugins).map_err(|error| error.to_string())?;
        if let Some(spec) = SidecarLaunchSpec::build(root, &plan)? {
            let mut command = spec.command();
            command
                .env("RUSTOLIA_PLUGIN_SERVER_ROOT", root.canonicalize()?)
                .env("RUSTOLIA_PLUGIN_LEVEL_NAME", &properties.level_name);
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
    let registry = registry()?;
    let world = DedicatedWorld::resolve(root, &properties)?;
    let directory = world.directory();
    canvas.apply_dimension(directory)?;
    let autosave = canvas.autosave_interval()?;
    let mut settings = configured(root, directory, &properties, &canvas)?;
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
    output.line("Loading world ", format_args!("{}", directory.display()));
    let server = LocalServer::with_properties(world, registry, settings)?;
    let result = std::thread::scope(|scope| {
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
        let result = host::run(&server, autosave, &canvas.server.autosave, output);
        if let Some(metrics) = metrics {
            metrics.shutdown();
        }
        result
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
    let input = play_console(&server, io::stdin().lock(), config_root.is_some(), output);
    Ok(input.and(server.shutdown())?)
}

// Only the trusted host's stdin reaches this dispatcher. In particular,
// save-all must never be added to the local player's command tree.
fn play_console(
    server: &rustolia::play::LocalServer,
    input: impl BufRead,
    configured: bool,
    mut output: ConsoleOutput,
) -> io::Result<()> {
    for line in input.lines() {
        if dispatch(server, &line?, configured, None, &mut output)? {
            break;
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
            | "tm",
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
        _ => {
            println!(
                "list [uuids] | kick <targets> [reason] | transfer <hostname> [port] [players] | say <message> | status | version | setidletimeout <minutes> | save-on | save-off | save-all [flush] | stop"
            );
            println!(
                "tick query [target] | tick rate <tps> | tick pause|play|walk <target> | tick sprint <ticks> <target>"
            );
            println!("target = global | server | <block-x> <block-z> | chunk <x> <z>");
            println!(
                "gamemode <mode> <targets> | defaultgamemode <mode> | place <feature|jigsaw|structure|template> ... | particle <name> [pos] [delta speed count] [force|normal] [viewers] | random <value|roll|reset> ... | worldborder <get|set|add|center|damage|warning> ... | tag <targets> <add|remove|list> [name] | kill [targets] | posteffect <add|remove|list|clear> <players> [posteffect] | waypoint <list|modify> ... | ride <target> <mount <vehicle>|dismount> | rotate <target> <yaw pitch|facing ...> | spectate <target> <player> | swing <targets> [mainhand|offhand] [animation] [duration] | damage <target> <amount> [damageType] [at <location>|by <entity> [from <cause>]] | difficulty [peaceful|easy|normal|hard] | summon <entity> [x y z [nbt]] | tp <player> <destination|x y z> | execute [as <player>|at <player>|in <dimension>] ... run <tp|spawnpoint|setworldspawn|forceload|fill|fillbiome|clone> ... | spawnpoint <player|@a> [x y z [yaw pitch]] | setworldspawn [x y z [yaw pitch]] | clone [from <dimension>] <begin> <end> [to <dimension>] <destination> [strict] [replace|masked|filtered <filter>] [force|move|normal] | fill <from> <to> <block> [replace [filter]|keep|outline|hollow|strict] | fillbiome <from> <to> <biome> [replace <filter>] | forceload <add|remove|query> [x z [x z]] | forceload remove all | spreadplayers <x> <z> <spreadDistance> <maxRange> [under <maxHeight>] <respectTeams> <targets> | effect <give|clear> <player|@a> ... | enchant <player> <enchantment> [level] | experience <add|set|query> <player> ... | xp <add|set|query> <player> ... | clear <player> [item] [maxCount] | give <player> <item> [count] | seed | locate structure <structure> | locate biome <biome> | time query <time|gametime|day> | time set <time> | stopwatch <create|query|restart|remove> <id> [scale] | team <list|add|remove|join|leave|modify> ... | bossbar <add|remove|list|set|get> ... | scoreboard <objectives|players> ... | regionbar <tps_bar|ram_bar> <players> [action_bar|boss_bar] | trigger <objective> [add|set <value>] | gamerule <rule> [value] | weather <clear|rain|thunder> [duration]"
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
