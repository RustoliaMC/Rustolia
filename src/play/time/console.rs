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
            "tick query [target] | tick rate <tps> | tick pause|play|walk <target> | tick sprint <ticks> <target> | tick freeze|unsuspend [target] | tick step [<ticks>|stop] [target]\n",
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

        let (action, mut target) = match args {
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
            ["pause" | "freeze", target @ ..] => (Some(Action::Pause), target),
            ["play" | "resume" | "unsuspend", target @ ..] => (Some(Action::Play), target),
            ["walk", target @ ..] => (Some(Action::Walk), target),
            ["step"] => (Some(Action::Step(1)), &[][..]),
            ["step", "stop", target @ ..] => (Some(Action::StopStepping), target),
            ["step", value, target @ ..] => {
                let ticks = value
                    .parse::<u32>()
                    .ok()
                    .filter(|n| !value.starts_with('+') && (1..=100_000).contains(n))
                    .ok_or_else(|| invalid("Step duration must be 1 to 100000 ticks"))?;
                (Some(Action::Step(ticks)), target)
            }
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
        if target.is_empty() && matches!(args[0], "freeze" | "unsuspend" | "step") {
            target = &["server"];
        }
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
        let origin = source.pos.map(f64::floor);
        data::console(
            &self.worlds,
            &world.world,
            &self.roster,
            origin.into(),
            request,
            |selector| {
                crate::play::game::command::targets::select(
                    &self.worlds,
                    &world.world,
                    &self.roster,
                    None,
                    origin,
                    selector,
                )
            },
            &mut None,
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
    block: bool,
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
                    block: true,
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
                    block: false,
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

type CommandPosition = Option<execute::Source>;

impl ConsoleSource<'_> {
    fn run_function(
        &self,
        library: &functions::Library,
        call: crate::commands::FunctionCall,
        run: &mut functions::Run,
    ) -> io::Result<usize> {
        let (dimension, _) = self.world.spawn_source();
        let level = self
            .worlds
            .get(dimension)
            .map_or(self.world.as_ref(), |m| &m.world);
        run.initialize(level.time.as_ref().unwrap_or(self.time).rules());
        let lines = functions::instantiate(library, call, Some(self.worlds), run)?;
        let mut queue = functions::Queue::new();
        run.with_frames(|run| {
            queue.function(lines, None, run);
            self.drain(run, &mut queue).map(|(_, count)| count)
        })
    }

    fn command(&self, input: &str, run: &mut functions::Run) -> io::Result<String> {
        let mut queue = functions::Queue::new();
        queue.command(input.into(), None);
        run.with_frames(|run| self.drain(run, &mut queue).map(|(feedback, _)| feedback))
    }

    fn drain(
        &self,
        run: &mut functions::Run,
        queue: &mut functions::Queue<CommandPosition>,
    ) -> io::Result<(String, usize)> {
        let mut feedback = String::new();
        let mut count = 0;
        let mut first_error = None;
        while let Some(work) = queue.next(run)? {
            match work {
                functions::Work::Command(input, redirected) => {
                    let mut storing = false;
                    match self.command_at(&input, run, redirected, queue, &mut storing) {
                        Ok(output) if !output.is_empty() && !run.is_nested() => feedback = output,
                        Ok(_) => {}
                        Err(_) if queue.in_fork() => run.result = None,
                        Err(error) if run.is_nested() || storing => {
                            run.result = None;
                            first_error.get_or_insert(error);
                        }
                        Err(error) => return Err(error),
                    }
                }
                functions::Work::Store(stores) => {
                    if let Some(registry) = self.world.registry.as_deref() {
                        let environment = execute::Environment {
                            world: self.world,
                            worlds: Some(self.worlds),
                            roster: self.roster,
                            registry,
                            time: self.time,
                            view: None,
                        };
                        for store in stores {
                            store.write(environment, run.result);
                        }
                    }
                }
                functions::Work::FunctionDone(executed) => {
                    count = executed;
                    feedback = format!("Executed {count} function commands");
                }
            }
        }
        if queue.did_return() {
            feedback = match run.result {
                Some(value) => format!("Returned {value}"),
                None => "Returned failure".into(),
            };
        }
        first_error.map_or(Ok((feedback, count)), Err)
    }

    fn command_at(
        &self,
        input: &str,
        run: &mut functions::Run,
        mut redirected: CommandPosition,
        queue: &mut functions::Queue<CommandPosition>,
        storing: &mut bool,
    ) -> io::Result<String> {
        let commands = CommandSet::only(&[
            CommandKind::Data,
            CommandKind::Item,
            CommandKind::Loot,
            CommandKind::Attribute,
            CommandKind::DataPack,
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
            CommandKind::Help,
        ]);
        let level = self.cart.as_ref().map(|_| {
            let permissions = self.world.command_block_permissions;
            if permissions.force_level {
                permissions.level
            } else {
                // Native command senders have Bukkit's default operator grants.
                4
            }
        });
        let level = if run.is_nested() {
            let configured = self.world.function_permission_level;
            Some(level.map_or(configured, |level| level.min(configured)))
        } else {
            level
        };
        let commands = if let Some(level) = level {
            commands
                .intersection(crate::play::game::command::available(
                    self.world,
                    Some(level),
                    false,
                ))
                .without(CommandKind::Reload)
        } else {
            datapack::commands(self.world, commands)
        };
        // MinecraftServer.createCommandSourceStack resolves the selected
        // level and the lower corner of its default spawn, with zero angles.
        let source = redirected.clone().unwrap_or_else(|| {
            if let Some(cart) = &self.cart {
                execute::Source::console(self.world.dimension(), cart.position, cart.rotation)
            } else {
                let (dimension, spawn) = self.world.spawn_source();
                execute::Source::console(dimension, spawn.pos.map(f64::floor), [0.; 2])
            }
        });
        let dimension = source.level;
        let world = self
            .worlds
            .get(dimension)
            .ok_or_else(|| io::Error::other("Command dimension is not mounted"))?
            .world
            .as_ref();
        let origin = source.pos;
        let rotation = source.rotation;
        let commands = if world.dev_commands {
            commands
        } else {
            commands.without(CommandKind::Raid)
        };
        let local = world.time.as_ref().unwrap_or(self.time);
        run.initialize(local.rules());
        let registry = world
            .registry
            .as_deref()
            .ok_or_else(|| io::Error::other("world has no registry"))?;
        let body = input.strip_prefix('/').unwrap_or(input);
        let environment = execute::Environment {
            world: self.world,
            worlds: Some(self.worlds),
            roster: self.roster,
            registry,
            time: self.time,
            view: None,
        };
        let coordinates = source.coordinates_in(environment);
        let players = |raw: &str| source.select_in(environment, raw, true);
        let command = match commands.parse_for_dispatch(input, coordinates, registry) {
            Ok(command) => command,
            Err(error) => {
                run.result = None;
                if let Some(redirected) = &mut redirected {
                    *storing = queue.store_result(redirected.take_stores());
                }
                if let Some(reply) =
                    give_limit_error(error, registry, |target| !players(target).is_empty())
                {
                    return reply.console();
                }
                return Err(io::Error::new(io::ErrorKind::InvalidInput, error.plain()));
            }
        };
        let command = match execute::bind_actor(command, &source, environment, None) {
            Ok(command) => command,
            Err(reply) => {
                if let Some(redirected) = &mut redirected {
                    *storing = queue.store_result(redirected.take_stores());
                }
                return reply.console_result(&mut run.result);
            }
        };
        let send = |target: &str, action| {
            mailbox::console_selected(
                self.worlds,
                world,
                self.roster,
                &source,
                environment,
                target,
                action,
            )
        };
        if !matches!(command, Command::Execute(_))
            && let Some(redirected) = &mut redirected
        {
            *storing = queue.store_result(redirected.take_stores());
        }
        run.result = Some(1);
        if !matches!(
            command,
            Command::Function(_) | Command::Return(_) | Command::Execute(_)
        ) {
            run.cost()?;
        }
        let block = self.cart.as_ref().filter(|source| {
            source.block && !run.is_nested() && command.broadcasts_admin_success()
        });
        let result = match command {
            Command::Help => Ok(commands.usage().join("\n")),
            Command::ContextualHelp(path) => commands.contextual_usage(&path)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown command")),
            Command::Return(action) => {
                queue.returning(action, redirected, run);
                Ok(String::new())
            }
            Command::Schedule(request) => {
                if let Some(reply) = run.schedule_worker(request.clone()) {
                    return reply.console_result(&mut run.result);
                }
                let primary = self.worlds.primary();
                let Some(runtime) = primary.schedule_runtime() else {
                    return Err(io::Error::other("Server command runtime is unavailable"));
                };
                runtime
                    .schedule(&primary.function_library(), request)
                    .console_result(&mut run.result)
            }
            Command::Dialog(dialog) => crate::play::game::command::vanilla::deliver_dialog(
                dialog, registry, self.roster,
                |selector| source.select_arg_in(environment, selector, true),
            )?.console_result(&mut run.result),
            Command::FetchProfile(query) => {
                let runtime = self.worlds.primary().schedule_runtime()
                    .ok_or_else(|| io::Error::other("Server command runtime is unavailable"))?;
                crate::play::game::command::vanilla::fetch_profile(runtime, query, &source, environment).console_result(&mut run.result)
            }
            command @ (Command::Debug(_)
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
                .console_result(&mut run.result)
            }
            Command::Version => crate::play::game::command::server::version()
                .into_iter()
                .map(|reply| reply.console_result(&mut run.result))
                .collect::<io::Result<Vec<_>>>()
                .map(|lines| lines.join("\n")),
            action @ (Command::AutoSave(_) | Command::IdleTimeout(_)) => {
                crate::play::game::command::server::execute(world, self.time, self.roster, action)
                    .console_result(&mut run.result)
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
            .console_result(&mut run.result),
            Command::Random(request) => {
                crate::play::game::command::random::execute(world, self.roster, None, request)
                    .console_result(&mut run.result)
            }
            Command::WorldBorder(request) => {
                crate::play::game::command::border::execute(world, local, self.world, request)
                    .console_result(&mut run.result)
            }
            Command::EntityTag(request) => crate::play::game::command::tags::run(
                self.worlds,
                world,
                self.roster,
                None,
                origin,
                *request,
            )
            .console_result(&mut run.result),
            Command::Harm(request) => crate::play::game::command::mailbox::harm::console(
                self.worlds,
                world,
                self.roster,
                &source,
                environment,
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
                    .console_result(&mut run.result)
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
            .console_result(&mut run.result),
            Command::Advancement {
                target,
                grant,
                scope,
            } => match advancement::action(self.worlds, grant, scope) {
                Ok(action) => send(&target, action),
                Err(reply) => reply.console_result(&mut run.result),
            },
            Command::Sound { target, action } => match target {
                Some(target) => send(&target, sounds::request(action, dimension)),
                None => sounds::too_far().console_result(&mut run.result),
            },
            Command::Emote(text) => message::console_emote(registry, self.time, self.roster, &text),
            Command::TeamMessage(_) => Err(io::Error::other(
                "An entity is required to run this command",
            )),
            Command::Message { target, message } => {
                message::console(registry, self.time, self.roster, players(&target), &message)
            }
            Command::TellRaw { target, message } => send(
                &target,
                mailbox::Action::TellRaw(std::sync::Arc::new(message), None),
            ),
            Command::Title { target, action } => send(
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
                Ok(action) => send(&target, action),
                Err(reply) => reply.console_result(&mut run.result),
            },
            Command::Function(call) => {
                let lines = functions::instantiate(
                    &world.function_library(),
                    call,
                    Some(self.worlds),
                    run,
                )?;
                queue.function(lines, redirected, run);
                Ok(String::new())
            }
            Command::Say(text) => {
                let label = source.label();
                let name = label
                    .as_deref()
                    .unwrap_or_else(|| self.cart.as_ref().map_or("Server", |cart| cart.name));
                let message = crate::nbt::Tag::String(format!("[{name}] {text}").into());
                self.roster.announce_component(
                    crate::nbt::write_network(&message).map_err(io::Error::other)?,
                );
                Ok(text)
            }
            Command::SetBlock { pos, state } => crate::play::game::command::change_block(
                world,
                registry,
                None,
                pos,
                state,
                crate::commands::SetBlockMode::Replace,
                None,
            ),
            Command::SetBlockWith {
                pos,
                state,
                mode,
                data,
            } => crate::play::game::command::change_block(
                world,
                registry,
                None,
                pos,
                state,
                mode,
                data.map(|data| *data),
            ),
            Command::DataPack(request) => {
                datapack::run(self.world, request).console_result(&mut run.result)
            }
            Command::Reload => datapack::reload(self.world).console_result(&mut run.result),
            Command::Data(request) => data::console(
                self.worlds,
                world,
                self.roster,
                coordinates,
                *request,
                |selector| source.select_arg_in(environment, selector, false),
                &mut run.result,
            ),
            Command::Loot(request) => crate::play::game::command::item::loot::console(
                self.worlds,
                world,
                self.roster,
                coordinates,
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
            Command::Difficulty(requested) => local
                .difficulty_command(world, None, requested)?
                .console_result(&mut run.result),
            Command::Stopwatch(action) => self
                .time
                .stopwatch(self.world, action)?
                .console_result(&mut run.result),
            Command::Give {
                target,
                item,
                count,
            } => send(&target, mailbox::Action::Give(Box::new(item), count)),
            // Bare clear calls getPlayerOrException. Explicit @s uses the
            // selector path and fails with "No player was found" instead.
            Command::Clone(request) => {
                fill::clone_blocks(world, Some(self.worlds), *request).console_result(&mut run.result)
            }
            Command::Fill(request) => fill::run(world, request).console_result(&mut run.result),
            Command::Place(request) => fill::place(world, request).console_result(&mut run.result),
            Command::FillBiome(request) => fill::biome(world, request).console_result(&mut run.result),
            Command::ForceLoad(request) => {
                forceload::run(self.worlds, dimension, origin, request).console_result(&mut run.result)
            }
            Command::Execute(command) => {
                use crate::commands::execute::Run;
                let input = match command.run {
                    Run::Command { input, .. } => Some(input),
                    Run::Test => None,
                    Run::Teleport {
                        target,
                        destination,
                    } => {
                        run.cost()?;
                        return execute::console_teleport(
                            environment,
                            &source,
                            execute::legacy_teleport(target, destination),
                        );
                    }
                    _ => return Err(io::Error::other("Invalid execute redirect")),
                };
                run.result = None;
                match execute::redirect(
                    environment,
                    &source,
                    &command.contexts,
                    input,
                    run,
                    queue,
                    Some,
                ) {
                    Ok(None) => Ok(String::new()),
                    Ok(Some(reply)) => reply.console_result(&mut run.result),
                    Err(reply) => reply.console_result(&mut run.result),
                }
            }
            Command::TeleportTargets(request) => {
                execute::console_teleport(environment, &source, request)
            }
            Command::TeleportTo {
                target,
                destination,
            } => execute::console_teleport(
                environment,
                &source,
                crate::commands::execute::Teleport {
                    target,
                    destination: crate::commands::execute::TeleportDestination::Entity(destination),
                },
            ),
            Command::Teleport(pos) => execute::console_teleport(
                environment,
                &source,
                execute::legacy_teleport(
                    None,
                    crate::commands::execute::Destination::Position {
                        values: pos,
                        relative: [false; 3],
                    },
                ),
            ),
            Command::Trigger { .. } => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "A player is required to run this command here",
            )),
            Command::Clear { .. } if body == "clear" && source.actor.is_none() => {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "A player is required to run this command here",
                ))
            }
            Command::Clear {
                target,
                item,
                max_count,
            } => send(&target, mailbox::Action::Clear(item, max_count)),
            Command::Effect { .. } if body == "effect clear" && source.actor.is_none() => {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "An entity is required to run this command here",
                ))
            }
            Command::Effect { target, action } => {
                send(&target, mailbox::Action::Effect(action, None))
            }
            Command::Enchant {
                target,
                enchantment,
                level,
            } => send(&target, mailbox::Action::Enchant(enchantment, level)),
            Command::Experience {
                target,
                action,
                unit,
            } => send(&target, mailbox::Action::Experience(action, unit)),
            Command::SetWorldSpawn {
                pos,
                rotation: angle,
            } => Change::World(pos, angle.resolve(rotation))
                .console(self.time, world, self.roster, self.worlds),
            Command::SpawnPoint {
                target,
                pos,
                rotation: angle,
            } => {
                let targets = target.as_deref().map(players).or_else(|| {
                    source.actor.as_ref().map(|_| players("@s"))
                });
                Change::Personal(targets, pos, angle.resolve(rotation))
                    .console(self.time, world, self.roster, self.worlds)
            }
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
                players,
            )?
            .console_result(&mut run.result),
            Command::Scoreboard(action) => crate::play::game::command::scoreboard::console_result(
                self.time,
                self.world,
                &self.roster.team_targets(),
                action,
                run.is_nested(),
                &mut run.result,
            ),
            Command::Team(action) => crate::play::game::command::team::run(
                self.time,
                self.world,
                None,
                &self.roster.team_targets(),
                action,
            )?
            .console_result(&mut run.result),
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
            Command::SpreadPlayers(request) => crate::play::game::command::spread::console(
                self.worlds,
                origin,
                world,
                self.time,
                self.roster,
                request,
            ),
            Command::LocatePoi { poi, origin } => {
                crate::play::game::command::locate::poi(world, registry, &poi, origin)
                    .console_result(&mut run.result)
            }
            Command::LocateBiome { biome, origin } => {
                crate::play::game::command::locate::biome::console(world, biome, origin)
            }
            Command::Locate { structure, origin } => {
                crate::play::game::command::locate::execute(world, &structure, origin)
                    .console_result(&mut run.result)
            }
            Command::Seed => world
                .seed()
                .map(|seed| format!("Seed: [{seed}]"))
                .ok_or_else(|| io::Error::other("this world has no seed")),
            Command::TimeQuery(crate::commands::TimeQuery::GameTime) => {
                let ticks = local.game_time();
                run.result = Some(ticks.rem_euclid(i64::from(i32::MAX)) as i32);
                Ok(format!("The time is {ticks}"))
            }
            Command::TimeQuery(_)
            | Command::TimeSet(_)
            | Command::TimeMarker(_)
            | Command::Clock { .. } => {
                let owner = if world.shared_time {
                    self.worlds.primary().as_ref()
                } else {
                    world
                };
                let manager = owner.time.as_ref().unwrap_or(local);
                let (message, result, _) = manager.clock_command(owner, dimension, command)?;
                run.result = Some(result);
                Ok(message)
            }
            Command::Weather(target, duration) => {
                local.set_weather(world, target, duration)?;
                Ok(match target {
                    Weather::Clear => "Set the weather to clear",
                    Weather::Rain => "Set the weather to rain",
                    Weather::Thunder => "Set the weather to thunder",
                }
                .into())
            }
            Command::GameRule(rule, None) => {
                let value = local.rules().get(rule);
                run.result = Some(value.command_result());
                Ok(format!("Game rule {} is {value}", rule.identifier()))
            }
            Command::GameRule(rule, Some(value)) => local.on_global(world, move |time| {
                let old = time.rules().get(rule);
                let name = rule.identifier();
                if old == value {
                    return Ok(format!("Game rule {name} is already {old}"));
                }
                if !time.update(None, rule, value)? {
                    return Err(io::Error::other("game rule change cancelled"));
                }
                Ok(format!("Game rule {name} is now {}", time.rules().get(rule)))
            }),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown world command",
            )),
        };
        if let (Some(block), Ok(output)) = (block, &result) {
            self.roster.block_feedback(self.time.rules(), block.name, output);
        }
        result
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
    fn execute_store_writes_command_results_to_each_destination() -> io::Result<()> {
        use crate::nbt::Tag;
        let root = tempfile::tempdir()?;
        let registry = std::sync::Arc::new(crate::registry::RegistrySnapshot::load(
            crate::registry::VANILLA_SNAPSHOT,
        )?);
        crate::datapack::tests::write_pack(
            root.path(),
            "store",
            None,
            &[(
                "demo/function/result.mcfunction",
                "return run data get storage demo:store count\n",
            )],
        )?;
        let server = LocalServer::start(root.path(), 0, registry)?;
        let (_view, _) = server.world.watch(crate::play::CENTER)?;
        let run = |command| server.world_command(command);
        run("data merge storage demo:store {count:7}")?;
        run("scoreboard objectives add stored dummy")?;
        run("bossbar add demo:stored Stored")?;
        run(
            "execute store result score #value stored store result bossbar demo:stored max \
             store result storage demo:store answer short -2 run function demo:result",
        )?;
        assert_eq!(server.time.objectives().score("#value", "stored"), Some(7));
        assert_eq!(server.time.bosses().get("demo:stored").unwrap().max, 7);
        assert_eq!(
            server.command_storage("demo:store")?.get("answer"),
            Some(&Tag::Short(-14)),
        );

        let failed = run(
            "execute store success storage demo:store passed byte 1 \
             store result bossbar demo:stored value if score #value stored matches 8",
        );
        assert!(failed.is_err());
        assert_eq!(
            server.command_storage("demo:store")?.get("passed"),
            Some(&Tag::Byte(0)),
        );
        assert_eq!(server.time.bosses().get("demo:stored").unwrap().value, 0);

        run(r#"fill 40 100 40 40 100 40 chest{Items:[{Slot:0b,id:"minecraft:diamond",count:1}]}"#)?;
        run(
            "execute positioned 40 100 40 store result block ~ ~ ~ Items[0].count int 1 \
             positioned 44 100 40 run data get storage demo:store count",
        )?;
        assert!(run("data get block 40 100 40 Items[0].count")?.ends_with(": 7"));

        run("summon pig 40 101 40 {NoAI:1b}")?;
        run("summon pig 42 101 40 {NoAI:1b}")?;
        run(
            "execute as @e[type=pig] store success entity @s Silent byte 1 \
             run data get storage demo:store count",
        )?;
        run(
            "execute store result storage demo:store pigs int 1 if entity @e[type=pig,nbt={Silent:1b}]",
        )?;
        assert_eq!(
            server.command_storage("demo:store")?.get("pigs"),
            Some(&Tag::Int(2))
        );
        server.shutdown()
    }

    #[test]
    fn time_commands_select_clocks_and_query_registry_timelines() -> io::Result<()> {
        use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
        use std::sync::Arc;

        let root = tempfile::tempdir()?;
        let server = LocalServer::start(
            root.path(),
            0,
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        )?;
        let run = |command| server.world_command(command);

        run("time pause")?;
        assert!(
            run("time pause")
                .unwrap_err()
                .to_string()
                .contains("already paused")
        );
        run("time of minecraft:the_end pause")?;
        run("time set 1d")?;
        run("time of the_end set 700t")?;
        run("time add -2.5t")?;
        run("time add 1s")?;
        assert_eq!(run("time query time")?, "The time is 24018");
        assert_eq!(run("time of the_end query time")?, "The time is 700");
        let query = Command::TimeQuery(crate::commands::TimeQuery::Time);
        assert_eq!(
            server
                .time
                .clock_command(
                    &server.world,
                    crate::level::BuiltinDimension::End,
                    query.clone()
                )?
                .1,
            700
        );
        assert!(
            server
                .time
                .clock_command(&server.world, crate::level::BuiltinDimension::Nether, query)
                .unwrap_err()
                .to_string()
                .contains("no default clock")
        );
        assert_eq!(
            server
                .time
                .clock_command(
                    &server.world,
                    crate::level::BuiltinDimension::Nether,
                    Command::Clock {
                        clock: Some(crate::clocks::OVERWORLD.into()),
                        action: crate::commands::ClockAction::QueryTime,
                    }
                )?
                .1,
            24018
        );
        assert_eq!(run("time query minecraft:day repetition")?, "The time is 1");
        assert_eq!(
            run("time of overworld query minecraft:moon")?,
            "The time is 24018"
        );
        assert_eq!(run("time query moon repetition")?, "The time is 0");
        assert!(run("time of the_end query moon").is_err());
        assert!(run("time of overworld query gametime").is_err());
        assert!(run("time of missing pause").is_err());
        assert!(run("time rate 0").is_err());

        run("time rate 2")?;
        assert!(
            run("time rate 2")
                .unwrap_err()
                .to_string()
                .contains("already has rate")
        );
        run("time resume")?;
        assert!(
            run("time resume")
                .unwrap_err()
                .to_string()
                .contains("already running")
        );
        run("execute store result storage demo:clock ticks int 1 run time of the_end add -1000")?;
        assert_eq!(
            server.command_storage("demo:clock")?.get("ticks"),
            Some(&crate::nbt::Tag::Int(0))
        );
        run("time of the_end set 2147483647t")?;
        run("execute store result storage demo:clock ticks int 1 run time of the_end add 5")?;
        assert_eq!(
            server.command_storage("demo:clock")?.get("ticks"),
            Some(&crate::nbt::Tag::Int(5))
        );
        server.shutdown()
    }

    #[test]
    fn console_dialog_and_fetchprofile_reach_server_runtime() -> io::Result<()> {
        use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
        use std::sync::Arc;

        let root = tempfile::tempdir()?;
        let server = LocalServer::start(
            root.path(),
            0,
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        )?;
        server.world.schedule_runtime().unwrap().remember(&crate::play::Profile {
            id: [1; 16],
            name: "ExamplePlayer".into(),
            properties: Vec::new(),
        });
        assert!(server.world_command("fetchprofile name exampleplayer")?.contains("ExamplePlayer"));
        assert_eq!(
            server.world_command("dialog clear @a").unwrap_err().to_string(),
            "No player was found",
        );
        server.shutdown()
    }

    #[test]
    fn execute_stopwatch_uses_elapsed_seconds_for_if_and_unless() -> io::Result<()> {
        use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
        use std::sync::Arc;

        let root = tempfile::tempdir()?;
        let server = LocalServer::start(
            root.path(),
            0,
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        )?;
        let run = |command| server.world_command(command);
        run("stopwatch create demo:timer")?;
        run("execute if stopwatch demo:timer 0..")?;
        assert!(!run(
            "minecraft:execute unless stopwatch demo:timer ..-1 run minecraft:time query gametime",
        )?.is_empty());
        assert!(run("execute if stopwatch demo:timer ..-1").is_err());
        assert!(run("execute unless stopwatch demo:missing 0..").is_err());
        assert!(run("execute if stopwatch demo:timer 2..1").is_err());
        server.shutdown()
    }

    #[test]
    fn execute_biome_conditions_run_and_chain_on_the_effective_position() -> io::Result<()> {
        use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
        use std::sync::Arc;

        let root = tempfile::tempdir()?;
        let server = LocalServer::start(
            root.path(),
            0,
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        )?;
        let (_view, _) = server.world.watch(crate::play::CENTER)?;
        let run = |command| server.world_command(command);
        run("fillbiome 40 100 40 40 100 40 minecraft:desert")?;
        run(
            "execute positioned 40 100 40 store success storage demo:biome terminal int 1 \
             if biome ~ ~ ~ minecraft:desert",
        )?;
        run(
            "execute positioned 40 100 40 if biome ~ ~ ~ #minecraft:is_overworld \
             unless biome ~ ~ ~ minecraft:plains store result storage demo:biome chained int 1 \
             run setblock ~ ~ ~ glass",
        )?;
        let results = server.command_storage("demo:biome")?;
        assert_eq!(results.get("terminal"), Some(&crate::nbt::Tag::Int(1)));
        assert_eq!(results.get("chained"), Some(&crate::nbt::Tag::Int(1)));
        server.shutdown()
    }

    #[test]
    fn tick_controls_execute_on_both_console_paths() -> io::Result<()> {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::time::{Duration, Instant};
        let root = tempfile::tempdir()?;
        let registry = std::sync::Arc::new(crate::registry::RegistrySnapshot::load(
            crate::registry::VANILLA_SNAPSHOT,
        )?);
        let server = LocalServer::start(root.path(), 0, registry)?;
        let control = server.world.live.global_control().unwrap();
        let wait = |condition: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !condition() {
                assert!(Instant::now() < end, "tick action did not reach its owner");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        server.tick_command(&["freeze", "global"])?;
        wait(&|| control.is_frozen());
        assert!(server.world_command("tick query global")?.contains("paused"));
        let stepped = std::sync::Arc::new(AtomicU32::new(0));
        let observed = stepped.clone();
        let task = server
            .world
            .live
            .schedule_global(1, Some(1), move |_, tick| {
                if tick.runs_game_elements {
                    observed.fetch_add(1, Ordering::Relaxed);
                }
            })
            .map_err(io::Error::other)?;
        server.world_command("tick step 2 global")?;
        wait(&|| stepped.load(Ordering::Relaxed) >= 2 && control.is_frozen());
        assert_eq!(stepped.load(Ordering::Relaxed), 2);
        task.cancel();
        server.tick_command(&["unsuspend", "global"])?;
        wait(&|| !control.is_frozen());
        server.shutdown()
    }

    #[test]
    fn fill_destroy_replaces_filtered_blocks_and_drops_container_contents() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = std::sync::Arc::new(crate::registry::RegistrySnapshot::load(
            crate::registry::VANILLA_SNAPSHOT,
        )?);
        let server = LocalServer::start(root.path(), 0, registry)?;
        let (view, _) = server.world.watch(crate::play::CENTER)?;
        let run = |command| server.world_command(command);
        run(r#"fill 40 100 40 41 100 40 chest{Items:[{Slot:0b,id:"minecraft:diamond",count:2}]}"#)?;
        run("setblock 42 100 40 stone")?;
        run("fill 40 100 40 42 100 40 air replace chest destroy")?;
        for x in [40, 41] {
            assert_eq!(*view.block([x, 100, 40]).unwrap().name(), "minecraft:air");
        }
        assert_eq!(*view.block([42, 100, 40]).unwrap().name(), "minecraft:stone");
        let drops = server.world.drops(crate::play::CENTER, 0);
        assert_eq!(
            drops.items
                .values()
                .filter_map(|drop| drop.item())
                .filter(|item| item.id == "minecraft:diamond")
                .map(|item| u32::from(item.count))
                .sum::<u32>(),
            4,
        );
        server.shutdown()
    }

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

#[cfg(test)]
mod dispatch_regressions {
    use super::*;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    use std::sync::Arc;

    fn wait_for_pig(server: &LocalServer, arrived: impl Fn(&crate::auxiliary::EntityPose) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let snapshot = server.world.mob_snapshot(crate::play::CENTER);
            let pose = snapshot
                .iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.kind == crate::mobs::Kind::Pig)
                .map(|mob| mob.pose);
            if pose.as_ref().is_some_and(&arrived) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "pig did not arrive: {pose:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn console_execute_redirects_to_native_commands_with_context() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let server = LocalServer::start(
            root.path(),
            0,
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        )?;
        let (_view, _) = server.world.watch(crate::play::CENTER)?;
        let run = |input| server.world_command(input);
        assert_eq!(run("execute run say Hello")?, "Hello");
        run("summon pig 41 102 40 {NoAI:1b}")?;
        run("summon pig 50 102 40 {NoAI:1b}")?;
        assert!(
            run("execute as @n[type=pig] run data get entity @s Health")?.contains("Pig")
        );
        assert!(run("execute as @e[type=pig] run give @s stone")?.is_empty());
        assert_eq!(
            run("execute positioned 40 102 40 run kill @e[type=minecraft:pig,distance=..3]")?,
            "Killed Pig"
        );
        assert!(run("execute positioned 40 102 40 if entity @e[type=pig,distance=..3]").is_err());
        assert!(run("execute if entity @e[type=pig]").is_ok());
        assert!(run("execute as @s run say Unreachable")?.is_empty());
        server.shutdown()
    }

    #[test]
    fn console_dispatches_modes_facing_and_poi_lookup() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let server = LocalServer::start(
            root.path(),
            0,
            Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        )?;
        let (_view, _) = server.world.watch(crate::play::CENTER)?;
        let run = |input| server.world_command(input);
        let reply =
            run("execute positioned 40.25 100 40.25 rotated 90 0 run setblock ^ ^ ^3 stone keep")?;
        assert!(reply.contains("37, 100, 40"), "{reply}");
        run("setblock 40 100 40 stone keep")?;
        assert!(
            run("setblock 40 100 40 glass keep")
                .unwrap_err()
                .to_string()
                .contains("Could not set")
        );
        run("setblock 40 100 40 glass strict")?;
        run("setblock 40 100 40 stone destroy")?;
        run(
            r#"setblock 39 100 40 barrel{Items:[{Slot:0b,id:"minecraft:stone",count:2}]} replace"#,
        )?;
        assert!(server.world.block_data([39, 100, 40], |fields| {
            Ok(matches!(fields.get("Items"), Some(crate::nbt::Tag::List(items)) if items.len() == 1))
        })?);
        run("setblock 41 100 40 bell")?;
        assert!(run("locate poi minecraft:meeting")?.contains("41"));
        run("summon pig 40 102 40 {NoAI:1b}")?;
        run("tp @e[type=pig] 42 102 40 facing 0 64 0")?;
        wait_for_pig(&server, |pose| {
            pose.pos[0] == 42.5
                && pose.pos[2] == 40.5
                && pose.rotation[0] > 90.
                && pose.rotation[1] > 0.
        });
        assert!(
            run("tp ^ ^ ^3")
                .unwrap_err()
                .to_string()
                .contains("entity is required")
        );
        assert!(
            run("tp @a 10 70 10 facing 0 64 0")
                .unwrap_err()
                .to_string()
                .contains("No entity")
        );
        server.shutdown()
    }

    #[test]
    fn console_applies_and_clears_mob_effects_enchants_and_spreads() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        let mut settings = crate::play::PlaySettings::default();
        settings.anvils = Some(Arc::new(crate::anvil::Anvils::load(
            crate::anvil::VANILLA_ANVIL,
            &registry,
        )?));
        let server = LocalServer::with_settings(root.path(), 0, registry, settings)?;
        let (_view, _) = server.world.watch(crate::play::CENTER)?;
        let run = |input| server.world_command(input);
        run("summon cow 40 95 40 {NoAI:1b}")?;
        run("summon pig 41 95 40 {NoAI:1b}")?;
        run("effect give @e[type=cow] speed 30")?;
        assert!(run("effect clear @e[type=pig] speed").is_err());
        run("effect clear @e[type=cow] speed")?;
        assert!(run("effect clear @e[type=cow] speed").is_err());
        run(
            r#"summon zombie 42 95 40 {NoAI:1b,equipment:{mainhand:{id:"minecraft:iron_sword",count:1}}}"#,
        )?;
        run("enchant @e[type=zombie] sharpness 1")?;
        let snapshot = server.world.mob_snapshot(crate::play::CENTER);
        let zombie = snapshot
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.kind == crate::mobs::Kind::Zombie)
            .unwrap();
        assert_eq!(zombie.equipped_item(0).unwrap().enchantment("sharpness"), 1);
        assert!(run("enchant @e[type=cow] sharpness 1").is_err());
        run("spreadplayers 36 36 2 2 under 100 false @e[type=pig]")?;
        wait_for_pig(&server, |pose| {
            (34.0..39.0).contains(&pose.pos[0])
                && (34.0..39.0).contains(&pose.pos[2])
                && pose.pos[1] < 101.
        });
        server.shutdown()
    }
}

#[test]
fn paper_script_permissions_gate_functions_and_command_devices() -> io::Result<()> {
    use crate::nbt::Tag;
    use std::sync::Arc;

    for (function_level, force, function_allowed, device_allowed) in
        [(1, true, false, false), (2, false, true, true)]
    {
        let root = tempfile::tempdir()?;
        std::fs::write(
            root.path().join("paper-world.yml"),
            format!("command-blocks: {{permissions-level: 1, force-follow-perm-level: {force}}}\n"),
        )?;
        crate::datapack::tests::write_pack(
            root.path(),
            "permissions",
            None,
            &[(
                "demo/function/limited.mcfunction",
                "data merge storage demo:configured {function:1}\n",
            )],
        )?;
        let registry = Arc::new(crate::registry::RegistrySnapshot::load(
            crate::registry::VANILLA_SNAPSHOT,
        )?);
        let server = LocalServer::with_settings(
            root.path(),
            0,
            registry,
            crate::play::PlaySettings {
                function_permission_level: function_level,
                ..Default::default()
            },
        )?;
        server.world_command("data merge storage demo:configured {baseline:1}")?;
        let _ = server.world_command("function demo:limited");
        let data = server.command_storage("demo:configured")?;
        assert_eq!(
            data.get("function"),
            function_allowed.then_some(&Tag::Int(1))
        );

        for (block, input, field) in [
            (
                true,
                "data merge storage demo:configured {block:1}",
                "block",
            ),
            (
                false,
                "execute run data merge storage demo:configured {cart:1}",
                "cart",
            ),
        ] {
            let source = ConsoleSource {
                world: &server.world,
                worlds: &server.worlds,
                roster: &server.roster,
                time: &server.time,
                cart: Some(CartSource {
                    position: [40.5, 64.5, 40.5],
                    rotation: [0.; 2],
                    block,
                    name: "Device",
                }),
            };
            let _ = source.command(input, &mut functions::Run::default());
            let data = server.command_storage("demo:configured")?;
            assert_eq!(data.get(field), device_allowed.then_some(&Tag::Int(1)));
        }
        server.shutdown()?;
    }
    Ok(())
}
