//! Host controls reuse the player command grammar and the global tick owner.
use crate::commands::{Command, CommandKind, CommandSet};
use crate::play::LocalServer;
use crate::play::game::command::{
    advancement, data, datapack, execute, fill, forceload, functions, give_limit_error, mailbox,
    message, sounds, spawnpoint::Change,
};
use crate::weather::Weather;
use std::io;

impl LocalServer {
    pub(in crate::play) fn execute_console_command(
        worlds: &crate::play::dimensions::Worlds,
        roster: &crate::play::Roster,
        time: &super::Time,
        line: &str,
    ) -> io::Result<String> {
        ConsoleSource {
            world: worlds.primary(),
            worlds,
            roster,
            time,
            cart: None,
        }
        .command(line, &mut functions::Run::default())
    }

    // Match the dedicated console's region targets without retaining LocalServer.
    pub(in crate::play) fn execute_console_tick(
        worlds: &crate::play::dimensions::Worlds,
        args: &[&str],
        status: &dyn Fn() -> String,
    ) -> io::Result<String> {
        use crate::region::ChunkPos;
        use crate::tick::{Action, TickRate};
        const TICK_USAGE: &str = concat!(
            "tick query [target] | tick rate <tps> | tick pause|play|walk <target> | tick sprint <ticks> <target>\n",
            "target = global | server | <block-x> <block-z> | chunk <x> <z>"
        );

        fn invalid(message: &'static str) -> io::Error {
            io::Error::new(io::ErrorKind::InvalidInput, message)
        }

        fn target_chunk(args: &[&str]) -> io::Result<ChunkPos> {
            let coordinate = |value: &str| {
                value.parse::<i32>().map_err(|_| {
                    invalid("Console tick targets require absolute integer coordinates")
                })
            };
            match args {
                // RegionTickSubCommand takes block coordinates. A host has no
                // player-relative origin and can also name a chunk explicitly.
                [x, z] => Ok(ChunkPos::new(coordinate(x)? >> 4, coordinate(z)? >> 4)),
                [unit, x, z] if unit.eq_ignore_ascii_case("chunk") => {
                    Ok(ChunkPos::new(coordinate(x)?, coordinate(z)?))
                }
                _ => Err(invalid(TICK_USAGE)),
            }
        }

        let (action, target) = match args {
            ["query"] => return Ok(status()),
            ["rate", value] => {
                let rate = value
                    .parse::<f32>()
                    .ok()
                    .filter(|_| value.bytes().all(|c| c.is_ascii_digit() || c == b'.'))
                    .and_then(|tps| TickRate::new(tps).ok())
                    .ok_or_else(|| invalid("Tick rate must be between 0.01 and 10000 TPS"))?;
                for level in worlds.active_levels() {
                    level.world.live.set_rate(rate).map_err(io::Error::other)?;
                }
                return Ok(format!("Tick rate set to {} TPS", rate.tps()));
            }
            ["query", target @ ..] => (None, target),
            ["pause", target @ ..] => (Some(Action::Pause), target),
            ["play" | "resume", target @ ..] => (Some(Action::Play), target),
            ["walk", target @ ..] => (Some(Action::Walk), target),
            ["sprint", value, target @ ..] => {
                let ticks = value
                    .parse::<i64>()
                    .ok()
                    .filter(|n| !value.starts_with('+') && (0..=100_000).contains(n))
                    .ok_or_else(|| invalid("Sprint duration must be 0 to 100000 ticks"))?;
                (Some(Action::Sprint(ticks)), target)
            }
            _ => return Err(invalid(TICK_USAGE)),
        };
        if let [scope] = target
            && (scope.eq_ignore_ascii_case("server") || scope.eq_ignore_ascii_case("global"))
        {
            let Some(action) = action else {
                return Ok(status());
            };
            for executor in worlds.executors() {
                if let Some(executor) = executor.as_ref() {
                    executor.post_console(action, scope.eq_ignore_ascii_case("server"))?;
                }
            }
            return Ok(format!("Requested {} for {scope}", args[0]));
        }
        let chunk = target_chunk(target)?;
        let name = format!("region at chunk {} {}", chunk.x, chunk.z);
        let control = worlds
            .primary()
            .live
            .control(chunk)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("No {name}")))?;
        if let Some(action) = action {
            control
                .post_console(action)
                .map_err(|_| io::Error::other("Region changed, retry command"))?;
            return Ok(format!("Requested {} for {name}", args[0]));
        }
        let state = if control.is_frozen() {
            "paused"
        } else {
            "running"
        };
        let sprint = if control.is_sprinting() {
            ", sprinting"
        } else {
            ""
        };
        Ok(format!("{name} | {state}{sprint}"))
    }

    pub fn storage_command(&self, input: &str) -> io::Result<String> {
        let args = input.strip_prefix("data ").ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, crate::commands::data::USAGE)
        })?;
        let request = crate::commands::data::parse(args)?;
        let (dimension, source) = self.world.spawn_source();
        let world = self
            .worlds
            .get(dimension)
            .ok_or_else(|| io::Error::other("spawn dimension is not mounted"))?;
        data::console(
            &self.worlds,
            &world.world,
            &self.roster,
            source.pos.map(f64::floor),
            request,
        )
    }

    pub(in crate::play) fn run_world_function_tag(
        worlds: &crate::play::dimensions::Worlds,
        roster: &crate::play::Roster,
        time: &super::Time,
        library: &functions::Library,
        tag: &str,
        stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) {
        let source = ConsoleSource {
            world: worlds.primary(),
            worlds,
            roster,
            time,
            cart: None,
        };
        if let Some(runtime) = library.worker() {
            worlds.primary().bind_schedule_runtime(runtime);
        }
        let id = tag.parse().expect("built-in function tag");
        if library.tag(&id).is_empty() {
            return;
        }
        let call = crate::commands::FunctionCall {
            id: crate::data_core::Identifier::parse(tag).expect("built-in function tag"),
            tag: true,
            arguments: crate::commands::FunctionArguments::None,
        };
        if let Err(error) = source.run_function(library, call, &mut functions::Run::until(stop)) {
            eprintln!("Function tag #{tag}: {error}");
        }
    }

    pub fn world_command(&self, input: &str) -> io::Result<String> {
        let body = input.trim();
        let body = body.strip_prefix('/').unwrap_or(body);
        match body {
            "plugins" | "pl" | "bukkit:plugins" | "bukkit:pl" => {
                return Ok(self.rust_plugins().map_or_else(
                    || "Rust plugins (0):".into(),
                    crate::rust_plugins::WasmPluginManager::listing,
                ));
            }
            "tps" => {
                let summary = crate::play::game::command::tps_line(self.world.live.tick_rate());
                return Ok(format_region_tps(
                    &summary,
                    &region_tps_rows(&self.world.live),
                ));
            }
            _ => {}
        }
        ConsoleSource {
            world: &self.world,
            worlds: &self.worlds,
            roster: &self.roster,
            time: &self.time,
            cart: None,
        }
        .command(input, &mut functions::Run::default())
    }
}

struct ConsoleSource<'a> {
    world: &'a std::sync::Arc<crate::play::World>,
    worlds: &'a crate::play::dimensions::Worlds,
    roster: &'a crate::play::Roster,
    time: &'a super::Time,
    cart: Option<CartSource<'a>>,
}

struct CartSource<'a> {
    position: [f64; 3],
    rotation: [f32; 2],
    name: &'a str,
}

pub(in crate::play) fn run_cart_commands(
    worlds: &crate::play::dimensions::Worlds,
    roster: &crate::play::Roster,
    time: &super::Time,
) {
    for mounted in worlds.active_levels() {
        let world = &mounted.world;
        let local = world.time.as_ref().unwrap_or(time);
        world.run_block_commands(local, |pos, input, name| {
            ConsoleSource {
                world,
                worlds,
                roster,
                time: local,
                cart: Some(CartSource {
                    position: pos.map(|coordinate| f64::from(coordinate) + 0.5),
                    rotation: [0.; 2],
                    name,
                }),
            }
            .command(
                input
                    .trim_start_matches('/')
                    .trim_start_matches("minecraft:"),
                &mut functions::Run::default(),
            )
        });
        for command in world.take_cart_commands() {
            if !command.live() {
                continue;
            }
            let result = ConsoleSource {
                world,
                worlds,
                roster,
                time: local,
                cart: Some(CartSource {
                    position: command.position,
                    rotation: command.rotation,
                    name: &command.name,
                }),
            }
            .command(
                command
                    .input
                    .trim_start_matches('/')
                    .trim_start_matches("minecraft:"),
                &mut functions::Run::default(),
            );
            command.finish(result, local.rules().send_command_feedback);
        }
    }
}

impl ConsoleSource<'_> {
    fn run_function(
        &self,
        library: &functions::Library,
        call: crate::commands::FunctionCall,
        run: &mut functions::Run,
    ) -> io::Result<usize> {
        let lines = functions::lines(library, call, Some(self.worlds), run)?;
        run.dispatch(&lines, |line, run| self.command(line, run).map(|_| ()))
    }

    fn command(&self, input: &str, run: &mut functions::Run) -> io::Result<String> {
        let commands = CommandSet::only(&[
            CommandKind::Data,
            CommandKind::Item,
            CommandKind::Loot,
            CommandKind::Attribute,
            CommandKind::DataPack,
            CommandKind::Reload,
            CommandKind::Function,
            CommandKind::Say,
            CommandKind::SetBlock,
            CommandKind::Tag,
            CommandKind::DefaultGameMode,
            CommandKind::IdleTimeout,
            CommandKind::Version,
            CommandKind::SaveOn,
            CommandKind::SaveOff,
            CommandKind::GameMode,
            CommandKind::Op,
            CommandKind::Deop,
            CommandKind::Kick,
            CommandKind::Transfer,
            CommandKind::BanIp,
            CommandKind::PardonIp,
            CommandKind::Ban,
            CommandKind::BanList,
            CommandKind::Pardon,
            CommandKind::Whitelist,
            CommandKind::Particle,
            CommandKind::Random,
            CommandKind::RandomReset,
            CommandKind::RandomRoll,
            CommandKind::RandomValue,
            CommandKind::WorldBorder,
            CommandKind::Kill,
            CommandKind::Damage,
            CommandKind::Rotate,
            CommandKind::Spectate,
            CommandKind::Swing,
            CommandKind::PostEffect,
            CommandKind::Waypoint,
            CommandKind::Difficulty,
            CommandKind::Seed,
            CommandKind::Locate,
            CommandKind::Stopwatch,
            CommandKind::Team,
            CommandKind::Advancement,
            CommandKind::BossBar,
            CommandKind::PlaySound,
            CommandKind::StopSound,
            CommandKind::Message,
            CommandKind::Emote,
            CommandKind::TeamMessage,
            CommandKind::TellRaw,
            CommandKind::Title,
            CommandKind::Recipe,
            CommandKind::Raid,
            CommandKind::RegionBar,
            CommandKind::RegionTick,
            CommandKind::CanvasHelp,
            CommandKind::CanvasReload,
            CommandKind::MobCaps,
            CommandKind::WorldDistance,
            CommandKind::SetMaxPlayers,
            CommandKind::Scoreboard,
            CommandKind::Trigger,
            CommandKind::SpawnPoint,
            CommandKind::Teleport,
            CommandKind::Execute,
            CommandKind::Clone,
            CommandKind::Fill,
            CommandKind::FillBiome,
            CommandKind::Place,
            CommandKind::ForceLoad,
            CommandKind::SpreadPlayers,
            CommandKind::SetWorldSpawn,
            CommandKind::Clear,
            CommandKind::Effect,
            CommandKind::Give,
            CommandKind::Enchant,
            CommandKind::Experience,
            CommandKind::Summon,
            CommandKind::Weather,
            CommandKind::TimeQuery,
            CommandKind::TimeSet,
            CommandKind::GameRule,
            CommandKind::Schedule,
            CommandKind::Return,
            CommandKind::Dialog,
            CommandKind::FetchProfile,
            CommandKind::Debug,
            CommandKind::Perf,
            CommandKind::Ride,
            CommandKind::Test,
        ]);
        let commands = if run.is_nested() || self.cart.is_some() {
            commands
                .intersection(crate::play::game::command::available(
                    self.world,
                    Some(2),
                    false,
                ))
                .without(CommandKind::DataPack)
                .without(CommandKind::Reload)
        } else {
            commands
        };
        // MinecraftServer.createCommandSourceStack resolves the selected
        // level and the lower corner of its default spawn, with zero angles.
        let (dimension, world, origin, rotation) = if let Some(cart) = &self.cart {
            (
                self.world.dimension(),
                self.world.as_ref(),
                cart.position,
                cart.rotation,
            )
        } else {
            let (dimension, source) = self.world.spawn_source();
            let world = self
                .worlds
                .get(dimension)
                .ok_or_else(|| io::Error::other("spawn dimension is not mounted"))?;
            (
                dimension,
                world.world.as_ref(),
                source.pos.map(f64::floor),
                [0.; 2],
            )
        };
        let commands = if world.dev_commands {
            commands
        } else {
            commands.without(CommandKind::Raid)
        };
        let local = world.time.as_ref().unwrap_or(self.time);
        let registry = world
            .registry
            .as_deref()
            .ok_or_else(|| io::Error::other("world has no registry"))?;
        let body = input.strip_prefix('/').unwrap_or(input);
        let command = match commands.parse_for_dispatch(input, origin, registry) {
            Ok(command) => command,
            Err(error) => {
                if let Some(reply) = give_limit_error(error, registry, self.roster, None) {
                    return reply.console();
                }
                return Err(io::Error::new(io::ErrorKind::InvalidInput, error.plain()));
            }
        };
        match command {
            Command::Return(action) => {
                crate::play::game::command::console_return(action, run, &mut |input, run| {
                    self.command(input, run).map(|_| ())
                })
            }
            Command::Schedule(request) => {
                let primary = self.worlds.primary();
                let Some(runtime) = primary.schedule_runtime() else {
                    return Err(io::Error::other("Server command runtime is unavailable"));
                };
                runtime
                    .schedule(&primary.function_library(), request)
                    .console()
            }
            command @ (Command::Dialog(_)
            | Command::FetchProfile(_)
            | Command::Debug(_)
            | Command::Perf(_)
            | Command::Test(_)) => crate::play::game::command::console_server_command(command),
            Command::GameMode(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Only players may use this command without a target",
            )),
            Command::GameModeTargets(mode, selector) => {
                crate::play::game::command::mailbox::mode::console(
                    self.worlds,
                    world,
                    self.roster,
                    origin,
                    mode,
                    *selector,
                    local.rules().send_command_feedback,
                )
            }
            Command::DefaultGameMode(mode) => {
                crate::play::game::command::mailbox::mode::set_default(
                    world,
                    self.roster,
                    self.time,
                    mode,
                )
                .console()
            }
            Command::Version => crate::play::game::command::server::version()
                .into_iter()
                .map(|reply| reply.console())
                .collect::<io::Result<Vec<_>>>()
                .map(|lines| lines.join("\n")),
            action @ (Command::AutoSave(_) | Command::IdleTimeout(_)) => {
                crate::play::game::command::server::execute(world, self.time, self.roster, action)
                    .console()
            }
            Command::Admin(request) => crate::play::game::command::admin::console(
                self.worlds,
                world,
                self.roster,
                self.time,
                origin,
                *request,
            ),
            Command::Particle(request) => crate::play::game::command::particles::execute(
                self.worlds,
                world,
                self.roster,
                None,
                origin,
                rotation,
                *request,
            )
            .console(),
            Command::Random(request) => {
                crate::play::game::command::random::execute(world, self.roster, None, request)
                    .console()
            }
            Command::WorldBorder(request) => {
                crate::play::game::command::border::execute(world, local, self.world, request)
                    .console()
            }
            Command::EntityTag(request) => crate::play::game::command::tags::run(
                self.worlds,
                world,
                self.roster,
                None,
                origin,
                *request,
            )
            .console(),
            Command::Harm(request) => crate::play::game::command::mailbox::harm::console(
                self.worlds,
                world,
                self.roster,
                origin,
                *request,
            ),
            Command::View(request) => crate::play::game::command::mailbox::view::console(
                self.worlds,
                world,
                self.roster,
                origin,
                *request,
            ),
            Command::WaypointList => {
                crate::play::game::command::mailbox::view::list_waypoints(world, self.roster, None)
                    .console()
            }
            Command::CanvasHelp => Ok(crate::play::game::command::canvas::help::console(commands)),
            Command::CanvasReload => {
                crate::play::game::command::canvas::reload_console(self.worlds, self.time)
            }
            Command::Canvas(request) => crate::play::game::command::canvas::run(
                Some(self.worlds),
                world,
                self.time,
                &self.roster.limits,
                None,
                request,
            )
            .console(),
            Command::Advancement {
                target,
                grant,
                scope,
            } => match advancement::action(self.worlds, grant, scope) {
                Ok(action) => mailbox::console(self.world, self.roster, &target, action),
                Err(reply) => reply.console(),
            },
            Command::Sound { target, action } => match target {
                Some(target) => mailbox::console(
                    world,
                    self.roster,
                    &target,
                    sounds::request(action, dimension),
                ),
                None => sounds::too_far().console(),
            },
            Command::Emote(text) => message::console_emote(registry, self.time, self.roster, &text),
            Command::TeamMessage(_) => Err(io::Error::other(
                "An entity is required to run this command",
            )),
            Command::Message { target, message } => {
                message::console(registry, self.time, self.roster, &target, &message)
            }
            Command::TellRaw { target, message } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::TellRaw(std::sync::Arc::new(message), None),
            ),
            Command::Title { target, action } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::Title(std::sync::Arc::new(action), None),
            ),
            Command::Raid(action) => {
                crate::play::game::command::raid::console(world, origin, action)
            }
            Command::Recipe {
                target,
                give,
                recipe,
            } => match crate::play::game::command::recipe::action(world, give, recipe) {
                Ok(action) => mailbox::console(self.world, self.roster, &target, action),
                Err(reply) => reply.console(),
            },
            Command::Function(call) => self
                .run_function(&self.world.function_library(), call, run)
                .map(|count| format!("Executed {count} function commands")),
            Command::Say(text) => {
                let name = self.cart.as_ref().map_or("Server", |cart| cart.name);
                let message = crate::nbt::Tag::String(format!("[{name}] {text}").into());
                self.roster.announce_component(
                    crate::nbt::write_network(&message).map_err(io::Error::other)?,
                );
                Ok(text)
            }
            Command::SetBlock { pos, state } => {
                if registry
                    .chunk_metadata(&state)
                    .is_none_or(|m| m.has_block_entity && !world.supports_container(&state))
                {
                    return Err(io::Error::other("Block entity placement is unavailable"));
                }
                let chunk = crate::region::ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
                let (view, _) = world.watch(chunk)?;
                if !world.set_block(&view, pos, state)? {
                    return Err(io::Error::other("Could not set the block"));
                }
                let [x, y, z] = pos;
                Ok(format!("Changed the block at {x}, {y}, {z}"))
            }
            Command::DataPack(request) => datapack::run(self.world, request).console(),
            Command::Reload => datapack::reload(self.world).console(),
            Command::Data(request) => {
                data::console(self.worlds, world, self.roster, origin, *request)
            }
            Command::Loot(request) => crate::play::game::command::item::loot::console(
                self.worlds,
                world,
                self.roster,
                origin,
                *request,
            ),
            Command::Item(request) => crate::play::game::command::item::console(
                self.worlds,
                world,
                self.roster,
                origin,
                *request,
            ),
            Command::Attribute(request) => crate::play::game::command::attribute::console(
                self.worlds,
                world,
                self.roster,
                origin,
                *request,
            ),
            Command::Difficulty(requested) => self
                .time
                .difficulty_command(self.world, None, requested)?
                .console(),
            Command::Stopwatch(action) => self.time.stopwatch(self.world, action)?.console(),
            Command::Give {
                target,
                item,
                count,
            } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::Give(Box::new(item), count),
            ),
            // Bare clear calls getPlayerOrException. Explicit @s uses the
            // selector path and fails with "No player was found" instead.
            Command::Clone(request) => {
                fill::clone_blocks(world, Some(self.worlds), *request).console()
            }
            Command::Fill(request) => fill::run(world, request).console(),
            Command::Place(request) => fill::place(world, request).console(),
            Command::FillBiome(request) => fill::biome(world, request).console(),
            Command::ForceLoad(request) => {
                forceload::run(self.worlds, dimension, origin, request).console()
            }
            Command::Execute(command) => {
                match execute::resolve_rotated(world, self.roster, rotation, command) {
                    Ok(execute::Resolved::Teleport(target, action)) => {
                        mailbox::console(self.world, self.roster, &target, action)
                    }
                    Ok(execute::Resolved::Clone(level, request)) => {
                        let mounted = self
                            .worlds
                            .get(level)
                            .ok_or_else(|| io::Error::other("clone dimension is not mounted"))?;
                        fill::clone_blocks(&mounted.world, Some(self.worlds), *request).console()
                    }
                    Ok(execute::Resolved::Fill(level, request)) => {
                        let mounted = self
                            .worlds
                            .get(level)
                            .ok_or_else(|| io::Error::other("fill dimension is not mounted"))?;
                        fill::run(&mounted.world, request).console()
                    }
                    Ok(execute::Resolved::Place(level, request)) => {
                        let mounted = self
                            .worlds
                            .get(level)
                            .ok_or_else(|| io::Error::other("place dimension is not mounted"))?;
                        fill::place(&mounted.world, request).console()
                    }
                    Ok(execute::Resolved::FillBiome(level, request)) => {
                        let mounted = self.worlds.get(level).ok_or_else(|| {
                            io::Error::other("fillbiome dimension is not mounted")
                        })?;
                        fill::biome(&mounted.world, request).console()
                    }
                    Ok(execute::Resolved::ForceLoad(level, origin, request)) => {
                        forceload::run(self.worlds, level, origin, request).console()
                    }
                    Ok(execute::Resolved::Spawn(level, change)) => {
                        let mounted = self
                            .worlds
                            .get(level)
                            .ok_or_else(|| io::Error::other("spawn dimension is not mounted"))?;
                        change.console(self.time, &mounted.world, self.roster)
                    }
                    Err(reply) => reply.console(),
                }
            }
            Command::TeleportTo {
                target: Some(target),
                destination,
            } => {
                let Some(action) = self.roster.teleport_destination(&destination) else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "No entity was found",
                    ));
                };
                mailbox::console(self.world, self.roster, &target, action)
            }
            Command::TeleportTo { .. } | Command::Teleport(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "An entity is required to run this command here",
            )),
            Command::Trigger { .. } => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "A player is required to run this command here",
            )),
            Command::Clear { .. } if body == "clear" => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "A player is required to run this command here",
            )),
            Command::Clear {
                target,
                item,
                max_count,
            } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::Clear(item, max_count),
            ),
            Command::Effect { .. } if body == "effect clear" => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "An entity is required to run this command here",
            )),
            Command::Effect { target, action } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::Effect(action, None),
            ),
            Command::Enchant {
                target,
                enchantment,
                level,
            } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::Enchant(enchantment, level),
            ),
            Command::Experience {
                target,
                action,
                unit,
            } => mailbox::console(
                self.world,
                self.roster,
                &target,
                mailbox::Action::Experience(action, unit),
            ),
            Command::SetWorldSpawn { pos, rotation } => {
                Change::World(pos, rotation.resolve([0.; 2])).console(self.time, world, self.roster)
            }
            Command::SpawnPoint {
                target,
                pos,
                rotation,
            } => Change::Personal(target, pos, rotation.resolve([0.; 2])).console(
                self.time,
                world,
                self.roster,
            ),
            Command::RegionBar {
                bar,
                target,
                placement,
            } => {
                let name = target.as_deref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "A player is required to run this command here",
                    )
                })?;
                mailbox::console(
                    self.world,
                    self.roster,
                    name,
                    mailbox::Action::RegionBar(bar, placement),
                )
            }
            Command::BossBar(action) => crate::play::game::command::bossbar::run(
                self.time,
                self.world,
                self.roster,
                None,
                action,
            )?
            .console(),
            Command::Scoreboard(action) => crate::play::game::command::scoreboard::console(
                self.time,
                self.world,
                &self.roster.team_targets(),
                action,
                run.is_nested(),
            ),
            Command::Team(action) => crate::play::game::command::team::run(
                self.time,
                self.world,
                None,
                &self.roster.team_targets(),
                action,
            )?
            .console(),
            Command::Summon { entity, pos } => {
                let pos = entity.position(pos, rotation);
                if world.copied() && !world.in_place_java()
                    || !crate::play::game::allowed(pos)
                    || !dimension.build_range().contains(&(pos[1].floor() as i32))
                {
                    return Err(io::Error::other(
                        "summoning requires a position in a playable Rustolia world",
                    ));
                }
                // Keep the target's view ticket until the owner has published
                // the new resident, even with no players in this region.
                let chunk = crate::region::ChunkPos::new(
                    (pos[0].floor() as i32) >> 4,
                    (pos[2].floor() as i32) >> 4,
                );
                let (view, _) = world.watch(chunk)?;
                let id = world.summon_command(&view, &entity, pos)?;
                Ok(format!("Summoned {entity} (entity {id})"))
            }
            Command::SpreadPlayers(request) => {
                crate::play::game::command::spread::console(world, self.time, self.roster, request)
            }
            Command::LocateBiome { biome, origin } => {
                crate::play::game::command::locate::biome::console(world, biome, origin)
            }
            Command::Locate { structure, origin } => {
                crate::play::game::command::locate::execute(world, &structure, origin).console()
            }
            Command::Seed => world
                .seed()
                .map(|seed| format!("Seed: [{seed}]"))
                .ok_or_else(|| io::Error::other("this world has no seed")),
            Command::TimeQuery(crate::commands::TimeQuery::GameTime) => {
                Ok(format!("The time is {}", local.game_time()))
            }
            Command::TimeQuery(kind) if std::ptr::eq(world, self.world.as_ref()) => {
                Ok(format!("The time is {}", self.time.query(kind)))
            }
            Command::TimeSet(_) | Command::TimeMarker(_)
                if std::ptr::eq(world, self.world.as_ref()) =>
            {
                let ticks = self.time.set(world, command)?;
                Ok(format!("Set the time to {ticks}"))
            }
            Command::TimeQuery(_) | Command::TimeSet(_) | Command::TimeMarker(_) => {
                let clock = dimension.default_clock().ok_or_else(|| {
                    io::Error::other(format!(
                        "There is no default clock in dimension {}",
                        dimension.id()
                    ))
                })?;
                let (manager, owner) = if world.shared_time {
                    (self.time, self.world.as_ref())
                } else {
                    (local, world)
                };
                if let Command::TimeQuery(kind) = command {
                    Ok(format!("The time is {}", manager.query_clock(clock, kind)?))
                } else {
                    let ticks = manager.set_clock(owner, clock, command)?;
                    Ok(format!("Set the time to {ticks}"))
                }
            }
            Command::Weather(target, duration) => {
                local.set_weather(self.world, target, duration)?;
                Ok(match target {
                    Weather::Clear => "Set the weather to clear",
                    Weather::Rain => "Set the weather to rain",
                    Weather::Thunder => "Set the weather to thunder",
                }
                .into())
            }
            Command::GameRule(rule, value) => local.on_global(world, move |time| {
                let old = time.rules().get(rule);
                let name = rule.identifier();
                match value {
                    None => Ok(format!("Game rule {name} is {old}")),
                    Some(value) if old == value => Ok(format!("Game rule {name} is already {old}")),
                    Some(value) => {
                        if !time.update(None, rule, value)? {
                            return Err(io::Error::other("game rule change cancelled"));
                        }
                        Ok(format!(
                            "Game rule {name} is now {}",
                            time.rules().get(rule)
                        ))
                    }
                }
            }),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown world command",
            )),
        }
    }
}

/// One region's row in the `/tps` breakdown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RegionTpsRow {
    chunks: usize,
    players: usize,
    tps: f64,
    mspt: f64,
}

/// Reads each live region's five-second report without waiting on a tick.
/// Regions without a completed report yet are skipped.
fn region_tps_rows(live: &crate::scheduler::TickWorld) -> Vec<RegionTpsRow> {
    let mut rows: Vec<(crate::region::ChunkPos, RegionTpsRow)> = live
        .region_ids()
        .into_iter()
        .filter_map(|id| {
            let chunks = live.region_chunks(id);
            let anchor = chunks
                .iter()
                .copied()
                .min_by_key(|chunk| (chunk.x, chunk.z))?;
            let metrics = live.region_metrics(anchor)?;
            Some((
                anchor,
                RegionTpsRow {
                    chunks: chunks.len(),
                    players: metrics.players,
                    tps: metrics.tps,
                    mspt: metrics.mspt,
                },
            ))
        })
        .collect();
    rows.sort_by_key(|(anchor, _)| (anchor.x, anchor.z));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// Overall summary followed by one line per region, in a stable order.
fn format_region_tps(summary: &str, rows: &[RegionTpsRow]) -> String {
    let mut text = summary.to_owned();
    if rows.is_empty() {
        return text;
    }
    text.push_str(&format!("\nRegions ({}):", rows.len()));
    for (index, row) in rows.iter().enumerate() {
        text.push_str(&format!(
            "\n  #{}: TPS: {:.2}, MSPT: {:.2}, chunks: {}, players: {}",
            index + 1,
            row.tps,
            row.mspt,
            row.chunks,
            row.players
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tps_without_regions_is_the_plain_summary() {
        assert_eq!(
            format_region_tps("TPS: 20.00, MSPT: 50.00", &[]),
            "TPS: 20.00, MSPT: 50.00"
        );
    }

    #[test]
    fn tps_lists_every_region_after_the_summary() {
        let rows = [
            RegionTpsRow {
                chunks: 12,
                players: 2,
                tps: 20.0,
                mspt: 3.456,
            },
            RegionTpsRow {
                chunks: 1,
                players: 0,
                tps: 19.5,
                mspt: 51.0,
            },
        ];
        assert_eq!(
            format_region_tps("TPS: 20.00, MSPT: 50.00", &rows),
            "TPS: 20.00, MSPT: 50.00\nRegions (2):\
             \n  #1: TPS: 20.00, MSPT: 3.46, chunks: 12, players: 2\
             \n  #2: TPS: 19.50, MSPT: 51.00, chunks: 1, players: 0"
        );
    }
}
