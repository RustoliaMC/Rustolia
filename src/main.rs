mod console;
use rustolia::data::DataKey;
use rustolia::region::ChunkPos;
use rustolia::scheduler::Scheduler;
use rustolia::status::serve_connection;
use rustolia::storage::{Compression, RegionFile, flat_chunk, write_new_chunks};
use rustolia::tick::Action;
use rustolia::ticket::MAX_TICKET_LEVEL;
use std::error::Error;
use std::ffi::OsString;
use std::net::{Ipv4Addr, TcpListener};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

const USAGE: &str = "Rustolia | Canvas 26.3 port in progress

  rustolia                                  Start the server in the current directory
  rustolia server [root] [--no-plugins | --plugins <path>...]   Start the server (root defaults to .)
  rustolia preflight-plugins <path>...           Validate local plugin JARs or directories
  rustolia play [dir] [port] [config-root]   Local flat world or copy (run/flat, 25565)
  rustolia terrain <dir> <seed> [port] [config-root]   Local overworld preview
  rustolia copy-world <source> <new-dir>    Stage a separate Java save for local play
  rustolia upgrade-world <dir>             Upgrade an offline Java world save
  rustolia migrate-ground <copy-dir>       Migrate a legacy copied-world item and XP file
  rustolia import-player <copy-dir> <offline|online> <uuid> <name>    Import one copied profile
  rustolia level <dir>            Inspect Java level metadata and dimensions read-only
  rustolia flat <dir> <x> <z>      Create a new flat test region at chunk X, Z
  rustolia generate <dir> <x> <z> <seed> [preset]   Write one partial terrain chunk
  rustolia inspect <dir> <x> <z>   Read one chunk in an Anvil region directory
  rustolia demo            Run a two-region scheduling scenario
  rustolia runtime [ticks] Run until Enter or a positive number of global ticks
  rustolia serve [path]    Start the runtime and status listener using server.properties
  rustolia status [port]   Listen on 127.0.0.1 for server list pings (default 25565)

Play defaults to offline login. A config root enables server.properties online-mode.";

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|arg| arg.to_str()) {
        None if args.is_empty() => return server(&[]),
        Some("server") => return server(&args[1..]),
        Some("preflight-plugins") if args.len() >= 2 => {
            let paths: Vec<_> = args[1..].iter().map(PathBuf::from).collect();
            let plan = rustolia::plugin_host::preflight_server_plugins(&paths)
                .map_err(|error| error.to_string())?;
            println!("Validated {} plugin JARs", plan.ordered.len());
            for plugin in plan.ordered {
                println!(
                    "  {} {} ({})",
                    plugin.name,
                    plugin.version,
                    plugin.path.display()
                );
            }
            return Ok(());
        }
        _ => {}
    }
    let args = args
        .into_iter()
        .map(OsString::into_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "expected UTF-8 command arguments")?;
    match args.first().map(String::as_str) {
        Some("copy-world") if args.len() == 3 => {
            let copied = rustolia::level::copy_world(&args[1], &args[2])?;
            println!(
                "Staged {}. Use the parent directory for play.",
                copied.display()
            );
            Ok(())
        }
        Some("upgrade-world") if args.len() == 2 => {
            let level = rustolia::level::upgrade_world_save(&args[1])
                .map_err(|error| format!("Cannot upgrade world {:?}: {error}", args[1]))?;
            let source = level.upgrade_source().expect("upgrade records its source");
            println!(
                "Upgraded {:?} | {} | data version {}",
                level.name,
                source.file_name(),
                level.data_version
            );
            Ok(())
        }
        Some("migrate-ground") if args.len() == 2 => {
            use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
            let registry =
                RegistrySnapshot::load(rustolia::assets_path::resolve(VANILLA_SNAPSHOT))?;
            let count = rustolia::play::migrate_ground(&args[1], std::sync::Arc::new(registry))?;
            if count == 0 {
                println!("No legacy ground entities need migration.");
            } else {
                println!(
                    "Migrated {count} ground entities. Archived the original as rustolia.items.dat.migrated."
                );
            }
            Ok(())
        }
        Some("import-player") if args.len() == 5 => {
            use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
            let registry =
                RegistrySnapshot::load(rustolia::assets_path::resolve(VANILLA_SNAPSHOT))?;
            let path =
                rustolia::play::import_player(&args[1], &args[2], &args[3], &args[4], &registry)?;
            println!("Imported {} into {}", args[4], path.display());
            Ok(())
        }
        Some("level") if args.len() == 2 => {
            let level = rustolia::level::LevelSave::inspect(&args[1])?;
            if let Some(cause) = &level.primary_error {
                eprintln!("Cannot read level.dat ({cause}). Inspecting the backup.");
            }
            let meta = &level.metadata;
            println!(
                "{:?} | {} | data version {} | {:?} | locked {}",
                meta.name,
                level.source.file_name(),
                meta.data_version,
                meta.compatibility(),
                level.locked
            );
            println!(
                "Spawn {} {:?} | game time {}",
                meta.spawn.dimension, meta.spawn.pos, meta.game_time
            );
            for dim in &level.dimensions {
                println!("{} | {}", dim.id, dim.path.display());
                if let Some(gen_settings) = dim.world_gen_settings()? {
                    println!(
                        "  World generation version {} | structures {} | bonus chest {}",
                        gen_settings.data_version,
                        gen_settings.generate_structures,
                        gen_settings.bonus_chest
                    );
                }
                if let Some(overrides) = dim.level_overrides()? {
                    println!(
                        "  Spawn {:?} | game time {} | view distance {:?} | simulation distance {:?}",
                        overrides.spawn.pos,
                        overrides.game_time,
                        overrides.view_distance,
                        overrides.simulation_distance
                    );
                }
            }
            Ok(())
        }
        Some(command @ ("flat" | "inspect" | "generate"))
            if (command == "generate" && (5..=6).contains(&args.len()))
                || (command != "generate" && args.len() == 4) =>
        {
            let directory = std::path::Path::new(&args[1]);
            let pos = ChunkPos::new(args[2].parse()?, args[3].parse()?);
            if command != "inspect" {
                let chunk = if command == "generate" {
                    use rustolia::climate::BiomePreset;
                    use rustolia::generation::Generator;
                    use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
                    let preset = match args.get(5).map_or("overworld", String::as_str) {
                        "overworld" => BiomePreset::Overworld,
                        "nether" => BiomePreset::Nether,
                        "end" => BiomePreset::End,
                        "amplified" => BiomePreset::Amplified,
                        "large_biomes" => BiomePreset::LargeBiomes,
                        _ => {
                            return Err(
                                "expected overworld, nether, end, amplified or large_biomes".into(),
                            );
                        }
                    };
                    Generator::load(
                        std::sync::Arc::new(RegistrySnapshot::load(
                            rustolia::assets_path::resolve(VANILLA_SNAPSHOT),
                        )?),
                        preset,
                        args[4].parse()?,
                    )?
                    .with_latest()?
                    .generate(pos)?
                } else {
                    flat_chunk(pos)
                };
                std::fs::create_dir_all(directory)?;
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs() as u32;
                write_new_chunks(
                    directory,
                    pos.into(),
                    &[chunk],
                    Compression::Deflate,
                    timestamp,
                )?;
            }
            let mut region = RegionFile::open(directory, pos.into())?;
            let chunk = region.read_chunk(pos)?.ok_or("chunk absent")?;
            println!(
                "Chunk ({}, {}) | data version {} | {} | {} sections | {:?}",
                pos.x,
                pos.z,
                chunk.data_version(),
                chunk.status().to_string_lossy(),
                chunk.sections().len(),
                region.entry(pos)?.unwrap().compression
            );
            Ok(())
        }
        Some("play") if args.len() <= 4 => console::play(
            std::path::Path::new(args.get(1).map_or("run/flat", String::as_str)),
            args.get(2).map(|s| s.parse()).transpose()?.unwrap_or(25565),
            args.get(3).map(std::path::Path::new),
            None,
        ),
        Some("terrain") if (3..=5).contains(&args.len()) => console::play(
            std::path::Path::new(&args[1]),
            args.get(3).map(|s| s.parse()).transpose()?.unwrap_or(25565),
            args.get(4).map(std::path::Path::new),
            Some(args[2].parse()?),
        ),
        Some("serve") if args.len() <= 2 => console::serve(std::path::Path::new(
            args.get(1).map_or("server.properties", String::as_str),
        )),
        Some("demo") if args.len() == 1 => demo(),
        Some("runtime") if args.len() <= 2 => {
            let ticks = args.get(1).map(|s| s.parse()).transpose()?;
            runtime(ticks)
        }
        Some("status") if args.len() <= 2 => {
            let port = args.get(1).map(|s| s.parse()).transpose()?.unwrap_or(25565);
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
            println!(
                "Rustolia 26.3 | status only | {} | Ctrl+C to stop",
                listener.local_addr()?
            );
            for stream in listener.incoming() {
                if let Err(error) = serve_connection(stream?) {
                    eprintln!("Status request failed: {error}");
                }
            }
            Ok(())
        }
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn server(mut args: &[OsString]) -> Result<(), Box<dyn Error>> {
    const SERVER_USAGE: &str = "Usage: rustolia server [root] [--no-plugins | --plugins <path>...]";
    let mut root = Path::new(".");
    if let Some((first, rest)) = args.split_first()
        && !first.to_string_lossy().starts_with('-')
    {
        root = Path::new(first);
        args = rest;
    }
    let mut paths = Vec::new();
    let mut disabled = false;
    while let Some((flag, rest)) = args.split_first() {
        if flag == "--no-plugins" {
            disabled = true;
            args = rest;
            continue;
        }
        let count = rest
            .iter()
            .take_while(|arg| !arg.to_string_lossy().starts_with('-'))
            .count();
        if flag != "--plugins" || count == 0 {
            return Err(SERVER_USAGE.into());
        }
        paths.extend(rest[..count].iter().map(PathBuf::from));
        args = &rest[count..];
    }
    if disabled && !paths.is_empty() {
        return Err(SERVER_USAGE.into());
    }
    console::server(root, (!disabled).then_some(paths.as_slice()))
}

fn demo() -> Result<(), Box<dyn Error>> {
    let workers = NonZeroUsize::new(2).unwrap();
    let mut world = Scheduler::default();
    let west = ChunkPos::new(0, 0);
    let east = ChunkPos::new(96, 0);
    let bridge = ChunkPos::new(48, 0);

    let first = world.load(west)?;
    world.run_ticks(2, workers, |_| {});
    let second = world.load(east)?;
    println!("Two independent regions at 20 TPS with two tick workers");
    println!("West #{first} starts at tick 2. East #{second} starts at tick 0.");
    world.control(east).unwrap().post(Action::Pause)?;
    let (send, receive) = mpsc::channel();
    world.schedule(east, 4, None, move |_, tick| {
        send.send((tick.region, tick.number)).unwrap();
    })?;
    println!("Queued a task in the east with a four-tick delay.");
    world.run_ticks(1, workers, |tick| {
        println!(
            "  Region #{}  tick {}  game elements {}",
            tick.region,
            tick.number,
            if tick.runs_game_elements {
                "running"
            } else {
                "paused"
            }
        );
    });

    let merged = world.load(bridge)?;
    println!("Loaded the bridge at (48, 0). Both chunks now belong to region #{merged}.");
    world.unload(bridge)?;
    world.run_ticks(1, workers, |_| {});
    let left = world.regions().owner(west).unwrap();
    let right = world.regions().owner(east).unwrap();
    println!(
        "Removed the bridge. After tick 4 the new regions are west #{left} and east #{right}."
    );
    world.run_ticks(2, workers, |_| {});
    let (owner, number) = receive.try_recv()?;
    if (owner, number) != (right, 6) {
        return Err("task missed its owner or relative deadline".into());
    }
    println!(
        "The task ran in east #{owner} on tick {number}, exactly four ticks after scheduling."
    );
    Ok(())
}

/// Two pieces of per-chunk state follow their owners through a timed bridge.
fn runtime(limit: Option<i64>) -> Result<(), Box<dyn Error>> {
    if limit.is_some_and(|ticks| ticks <= 0) {
        return Err("global tick count must be positive".into());
    }
    let workers = NonZeroUsize::new(2).unwrap();
    let mut world = Scheduler::default();
    let west = ChunkPos::new(0, 0);
    let east = ChunkPos::new(96, 0);
    let bridge = ChunkPos::new(48, 0);
    let counters = DataKey::new(
        |_| Vec::<(ChunkPos, u64)>::new(),
        |from, into, _| into.extend(from),
        |from, children| {
            for (pos, count) in from {
                children
                    .at(pos)
                    .expect("permanent chunk")
                    .push((pos, count));
            }
        },
    );
    let left = world.load(west)?;
    world.load(east)?;
    // Initialize the payload before the global tick starts changing topology.
    world.run_ticks_with_data(1, workers, |tick, _, mut data| {
        let pos = if tick.region == left { west } else { east };
        data.get_or_create(&counters).push((pos, 0));
    });
    println!(
        "Two regions at 20 TPS. A temporary ticket connects them for six region ticks every second."
    );
    if limit.is_none() {
        println!("Press Enter to stop.");
    }
    let executor = world.start(
        workers,
        NonZeroUsize::new(1024).unwrap(),
        move |tick, _, mut data| {
            for (_, count) in data.get_or_create(&counters) {
                *count += 1;
            }
            if tick.number % 20 == 0 {
                for (pos, count) in data.get(&counters).unwrap() {
                    println!(
                        "  Region #{} has ticked chunk ({}, {}) {count} times",
                        tick.region, pos.x, pos.z
                    );
                }
            }
        },
        move |tick, live| {
            if tick.number % 20 == 3 {
                live.add_ticket(bridge, 0, MAX_TICKET_LEVEL, 6).unwrap();
            }
            if matches!(tick.number % 20, 1 | 5 | 12) {
                let a = live.owner(west).unwrap();
                let b = live.owner(east).unwrap();
                println!("Global tick {} | west #{a} | east #{b}", tick.number);
            }
            if limit == Some(tick.number) {
                live.request_stop();
            }
        },
    )?;
    if limit.is_none() {
        std::io::stdin().read_line(&mut String::new())?;
        executor.request_stop();
    }
    let stats = executor.join().map_err(|_| "tick worker failed")?;
    println!(
        "Stopped after {} global ticks and {} region ticks.",
        stats.global_ticks, stats.region_ticks
    );
    Ok(())
}
