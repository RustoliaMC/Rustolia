// SPDX-License-Identifier: GPL-3.0-only
//! In-process plugin lifecycle and live host bridge.
use super::{AsyncPool, LiveServer, live_imports, uuid, uuid_bytes};
use crate::rust_plugins::{
    Backend, LiveWorld, menus::MenuRegistry,
    abi::{inventory::Host as InventoryHost, player::Host as PlayerHost, world::Host as WorldHost},
};
use crate::{
    level::BuiltinDimension,
    play::{GameRuleAccess, LocalServer, PlaySettings, PlayerEntities, WorldAccess},
    region::{ChunkPos, RegionId, RegionState},
    scheduler::TickWorld,
    task::{CancelledState, TaskHandle as LiveTask},
    tick::{Action, TickRate, TickSender},
};
use rustolia_plugin_api::{
    self as api, HostBridge, PluginContext, Result, RustoliaPlugin, Uuid,
    commands::CommandBuilder,
    entity::{EntitySnapshot, EntityState, LivingEntityState},
    events::{self, Event, EventRegistry},
    pdc::{NamespacedKey, PdcTarget, Value},
    region::{
        ChunkRegion, ChunkRegionState, RegionTickSnapshot, RegionizerConfig, TickFrame,
        WorldUnloadCallback, WorldUnloadResult,
    },
    scheduler::{Owner, Schedule, Task, TaskHandle},
    text::Component,
    world::{BlockPos, BlockState, Border, Difficulty, Location, Vector3, Weather, WorldInfo},
};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

type NativePlugins = Vec<Box<dyn RustoliaPlugin>>;
type NativeFinalizer = Box<dyn FnOnce()>;
type SaveJob = Box<dyn FnOnce() -> io::Result<()> + Send>;
type RegionSaves = dyn Fn(BuiltinDimension, RegionId, bool) -> Option<SaveJob> + Send + Sync;

struct NativeWorld {
    access: WorldAccess,
    rules: GameRuleAccess,
}

pub(in crate::rust_plugins) struct NativeRuntime {
    worlds: BTreeMap<Uuid, NativeWorld>,
    settings: Mutex<NativeSettings>,
    pub(in crate::rust_plugins) login_hook: AtomicBool,
    services: Arc<ServicesManager>,
    tasks: Tasks,
    pub(in crate::rust_plugins) hud: Arc<hud::HudState>,
    live: Arc<LiveServer>,
    menus: Arc<MenuRegistry>,
    primary: Arc<TickWorld>,
    pub(in crate::rust_plugins) players: PlayerEntities,
    registry: Arc<crate::registry::RegistrySnapshot>,
    unload: crate::play::WorldUnloadAccess,
    region_saves: Box<RegionSaves>,
    pool: Arc<AsyncPool>,
    plugins: Mutex<Vec<Weak<NativeBridge>>>,
    global_history: Mutex<VecDeque<(Instant, u64)>>,
    shutdown_thread: Mutex<Option<ThreadId>>,
    pub(in crate::rust_plugins) logins: Mutex<BTreeMap<i32, (Uuid, String)>>,
    commands: crate::play::ConsoleCommandRunner,
    operators: Option<Arc<crate::play::Operators>>,
}

impl LocalServer {
    /// Prepare native hooks for a server started with these play settings.
    /// Bind the returned callback once the server is mounted. Pass the
    /// resulting finalizer to `shutdown_with` for shutdown region ownership.
    pub fn prepare_native_rust_plugins(
        settings: &mut PlaySettings,
        registry: Arc<crate::registry::RegistrySnapshot>,
    ) -> impl FnOnce(&Self, NativePlugins) -> io::Result<NativeFinalizer> + use<> {
        let session = Arc::new(OnceLock::new());
        super::gameplay::install_native(settings, &session);
        settings.player_details = true;
        let operators = settings.operators.clone();
        let mut config = NativeSettings::from_play(settings);
        let recipes = settings.recipes.clone();
        move |server, plugins| {
            config.packs = packs(&server.datapack_list());
            if let Some(book) = recipes {
                let packs = server.world_access().datapacks();
                for display in book.displays() {
                    let id = &display.recipe;
                    if let Some(recipe) = packs
                        .recipe_json(id)
                        .and_then(|json| recipe_from_json(id, json))
                    {
                        config.base_recipes.insert(recipe.key.clone(), recipe);
                    }
                }
                config.recipes = config.base_recipes.clone();
            }
            let runtime = NativeRuntime::new(server, registry, operators, config);
            let _ = session.set(Arc::downgrade(&runtime));
            let session = NativeSession::enable(runtime, plugins).map_err(io::Error::other)?;
            Ok(Box::new(move || drop(session)))
        }
    }

    /// Start local play with in-process plugins and return its shutdown
    /// finalizer. This uses the same native hooks as a dedicated embedding.
    pub fn with_native_rust_plugins(
        directory: impl AsRef<Path>,
        port: u16,
        registry: Arc<crate::registry::RegistrySnapshot>,
        mut settings: PlaySettings,
        plugins: NativePlugins,
    ) -> io::Result<(Self, NativeFinalizer)> {
        let bind = Self::prepare_native_rust_plugins(&mut settings, registry.clone());
        let server = Self::with_settings(directory, port, registry, settings)?;
        match bind(&server, plugins) {
            Ok(finalize) => Ok((server, finalize)),
            Err(error) => {
                let _ = server.shutdown();
                Err(error)
            }
        }
    }
}

struct NativeSession {
    runtime: Arc<NativeRuntime>,
    plugins: Vec<(Box<dyn RustoliaPlugin>, Arc<NativeBridge>)>,
}

impl NativeSession {
    fn enable(runtime: Arc<NativeRuntime>, plugins: NativePlugins) -> Result<Self> {
        let mut session = Self {
            runtime,
            plugins: Vec::new(),
        };
        for mut plugin in plugins {
            let meta = plugin.metadata();
            if !meta.folia_supported {
                return Err(format!("{} must declare Folia support", meta.name));
            }
            let bridge = Arc::new(NativeBridge {
                runtime: session.runtime.clone(),
                meta,
                listeners: Mutex::default(),
                commands: Mutex::default(),
                permissions: Mutex::default(),
                subjects: Default::default(),
                ticket_id: allocate_ticket(),
                spawn_tickets: Default::default(),
                channels: Default::default(),
                active: Arc::new(AtomicBool::new(true)),
                next_task: AtomicU64::new(0),
            });
            let ctx = PluginContext(bridge.clone());
            if let Err(error) = plugin.on_load(&ctx) {
                bridge.active.store(false, Ordering::Release);
                bridge.listeners.lock().unwrap().0.clear();
                bridge.commands.lock().unwrap().clear();
                return Err(error);
            }
            session.plugins.push((plugin, bridge));
        }
        for (plugin, bridge) in &mut session.plugins {
            plugin.on_enable(&PluginContext(bridge.clone()))?;
        }
        session.runtime.plugins.lock().unwrap().extend(
            session
                .plugins
                .iter()
                .map(|(_, bridge)| Arc::downgrade(bridge)),
        );
        session.runtime.start_global_history()?;
        if session.plugins.iter().any(|(_, bridge)| {
            bridge.listeners.lock().unwrap().0.iter().any(|l| {
                matches!(
                    l.kind,
                    events::EventKind::AsyncPlayerPreLogin
                        | events::EventKind::ProfileWhitelistVerify
                        | events::EventKind::PlayerLogin
                )
            })
        }) {
            let weak = Arc::downgrade(&session.runtime);
            let installed = crate::play::install_login_events(
                &session.runtime.primary,
                Arc::new(move |input| {
                    let Some(runtime) = weak.upgrade() else {
                        return Ok(input.denial);
                    };
                    Ok(runtime.admit(input))
                }),
            );
            session
                .runtime
                .login_hook
                .store(installed, Ordering::Release);
        }
        let runtime = &session.runtime;
        let packs = runtime.settings.lock().unwrap().packs.available_packs();
        runtime.event(Event::LifecycleDatapackDiscovery(
            events::LifecycleDatapackDiscoveryEvent {
                packs,
                cancelled: false,
            },
        ));
        for world in runtime.world_ids() {
            runtime.event(Event::WorldInit(events::WorldInitEvent {
                world,
                cancelled: false,
            }));
        }
        runtime.event(Event::RegionizedServerInit(
            events::RegionizedServerInitEvent { cancelled: false },
        ));
        for world in runtime.world_ids() {
            runtime.event(Event::WorldLoad(events::WorldLoadEvent {
                world,
                cancelled: false,
            }));
        }
        runtime.event(Event::ServerReady(events::ServerReadyEvent {
            cancelled: false,
        }));
        Ok(session)
    }
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        if self.runtime.primary.is_stopped() {
            *self.runtime.shutdown_thread.lock().unwrap() = Some(thread::current().id());
        }
        for (plugin, bridge) in self.plugins.iter_mut().rev() {
            bridge.active.store(false, Ordering::Release);
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                plugin.on_disable(&PluginContext(bridge.clone()));
            }))
            .is_err()
            {
                eprintln!("[{}] native on_disable panicked", bridge.meta.name);
            }
            bridge.listeners.lock().unwrap().0.clear();
            bridge.commands.lock().unwrap().clear();
            for world in self.runtime.worlds.values() {
                world.access.remove_plugin_chunk_tickets(bridge.ticket_id);
            }
            self.runtime
                .hud
                .cleanup(&bridge.meta.name, self.runtime.as_ref());
        }
        *self.runtime.shutdown_thread.lock().unwrap() = None;
        self.runtime.services.clear();
        self.runtime.pool.close();
    }
}

impl NativeRuntime {
    fn new(
        server: &LocalServer,
        registry: Arc<crate::registry::RegistrySnapshot>,
        operators: Option<Arc<crate::play::Operators>>,
        settings: NativeSettings,
    ) -> Arc<Self> {
        let primary = server.world_access().scheduler();
        let worlds: BTreeMap<_, _> = server
            .dimensions()
            .iter()
            .filter_map(|&dimension| {
                let access = server.dimension_access(dimension)?;
                let rules = server
                    .game_rule_access_for(dimension)
                    .unwrap_or_else(|| server.game_rule_access());
                access.scheduler().enable_region_reports();
                Some((LiveServer::world_id(&access), NativeWorld { access, rules }))
            })
            .collect();
        let live = Arc::new(LiveServer {
            unload: None,
            players: server.player_entities(),
            snapshots: Arc::new(server.plugin_player_snapshots()),
            operators: operators.clone(),
            registry: registry.as_ref().clone(),
            manager: OnceLock::new(),
            worlds: worlds.values().map(|world| {
                let access = world.access.clone();
                LiveWorld {
                    name: access.dimension().id().into(),
                    access: access.clone(),
                    rules: world.rules.clone(),
                    border: Box::new(move |_| Some(access.world_border()?.0)),
                }
            }).collect(),
        });
        let runtime = Arc::new(Self {
            live,
            menus: Arc::default(),
            worlds,
            settings: Mutex::new(settings),
            login_hook: AtomicBool::new(false),
            services: Arc::default(),
            tasks: Default::default(),
            hud: Default::default(),
            primary,
            players: server.player_entities(),
            registry,
            unload: server.world_unload_access(),
            region_saves: Box::new(server.region_save_provider()),
            pool: Arc::default(),
            plugins: Mutex::default(),
            global_history: Mutex::default(),
            shutdown_thread: Mutex::default(),
            logins: Mutex::default(),
            commands: server.console_command_runner(),
            operators,
        });
        let weak = Arc::downgrade(&runtime);
        runtime.menus.set_dispatcher(Arc::new(move |_, data| {
            use api::events::Cancellable;
            weak.upgrade().is_none_or(|runtime| {
                runtime.event(super::abi::events::Event { data, cancelled: false }.into()).cancelled()
            })
        }));
        runtime
    }

    fn world(&self, id: Uuid) -> Result<&NativeWorld> {
        self.worlds
            .get(&id)
            .filter(|world| world.access.is_mounted())
            .ok_or_else(|| "world is unavailable".into())
    }

    fn world_ids(&self) -> Vec<Uuid> {
        self.worlds
            .iter()
            .filter(|(_, world)| world.access.is_mounted())
            .map(|(&id, _)| id)
            .collect()
    }

    pub(in crate::rust_plugins) fn world_id(&self, dimension: BuiltinDimension) -> Option<Uuid> {
        self.worlds
            .iter()
            .find_map(|(&id, world)| (world.access.dimension() == dimension).then_some(id))
    }

    pub(in crate::rust_plugins) fn player_id(&self, id: i32) -> Option<Uuid> {
        self.players
            .plugin_player_uuid(id)
            .map(uuid)
            .or_else(|| self.logins.lock().unwrap().get(&id).map(|(uuid, _)| *uuid))
    }

    pub(in crate::rust_plugins) fn dimension(&self, world: Uuid) -> Option<BuiltinDimension> {
        Some(self.world(world).ok()?.access.dimension())
    }

    pub(in crate::rust_plugins) fn player_location(&self, id: i32) -> Option<Location> {
        let state = self.players.state(id)?;
        Some(location(self.world_id(state.dimension)?, state.location))
    }

    pub(in crate::rust_plugins) fn player_command(
        &self,
        id: i32,
        request: &crate::play::PluginCommand,
    ) -> Option<Vec<String>> {
        use crate::play::PluginCommand;
        use api::commands::{CommandContext, CommandSender};
        let player = self.player_id(id)?;
        let plugins: Vec<_> = self
            .plugins
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        let mut commands = plugins
            .iter()
            .filter(|plugin| plugin.active.load(Ordering::Acquire))
            .flat_map(|plugin| {
                plugin
                    .commands
                    .lock()
                    .unwrap()
                    .clone()
                    .into_iter()
                    .map(move |command| (plugin, command))
            })
            .filter(|(plugin, command)| {
                command.tree[0]
                    .permission
                    .as_ref()
                    .is_none_or(|node| plugin.has_permission(player, node))
            });
        let line = match request {
            PluginCommand::Execute(line) | PluginCommand::Suggest(line) => line,
            PluginCommand::Roots | PluginCommand::Help => {
                return Some(
                    commands
                        .map(|(_, command)| command.tree[0].name.clone())
                        .collect(),
                );
            }
            PluginCommand::Permissions(_) | PluginCommand::Tree { .. } => return None,
        };
        let mut words = line.trim_start_matches('/').split_whitespace();
        let label = words.next()?;
        let args: Vec<_> = words.map(str::to_owned).collect();
        let (plugin, command) = commands.find(|(plugin, command)| {
            command.tree[0].name.eq_ignore_ascii_case(label)
                && (matches!(request, PluginCommand::Suggest(_))
                    || super::accepts(&command.tree, &args, |node| {
                        node.permission
                            .as_ref()
                            .is_none_or(|node| plugin.has_permission(player, node))
                    }))
        })?;
        if !plugin.active.load(Ordering::Acquire) {
            return None;
        }
        let ctx = CommandContext {
            sender: CommandSender::Player(player),
            label: label.into(),
            args,
        };
        match request {
            PluginCommand::Suggest(_) => Some(command.handler.complete(&ctx)),
            _ if command.handler.execute(&ctx) => Some(Vec::new()),
            _ => None,
        }
    }

    pub(in crate::rust_plugins) fn player_world(&self, id: i32) -> Option<Uuid> {
        self.world_id(self.players.dimension(id)?)
    }

    pub(in crate::rust_plugins) fn event(&self, mut event: Event) -> Event {
        let plugins: Vec<_> = self
            .plugins
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        let mut listeners: Vec<_> = plugins
            .iter()
            .flat_map(|plugin| {
                plugin
                    .listeners
                    .lock()
                    .unwrap()
                    .0
                    .iter()
                    .filter(|listener| listener.kind == event.kind())
                    .filter(|_| match &event {
                        Event::PluginMessage(e) => plugin
                            .channels
                            .lock()
                            .unwrap()
                            .contains(&(true, e.channel.clone())),
                        _ => true,
                    })
                    .cloned()
                    .map(|listener| (plugin, listener))
                    .collect::<Vec<_>>()
            })
            .collect();
        listeners.sort_by_key(|(_, listener)| listener.priority);
        for (plugin, listener) in listeners {
            if plugin.active.load(Ordering::Acquire)
                && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    listener.invoke(&mut event)
                }))
                .is_err()
            {
                eprintln!("[{}] native event listener panicked", plugin.meta.name);
                if !matches!(event, Event::ServerException(_)) {
                    self.event(Event::ServerException(events::ServerExceptionEvent {
                        message: "native event listener panicked".into(),
                        plugin: Some(plugin.meta.name.clone()),
                        cancelled: false,
                    }));
                }
            }
        }
        event
    }

    fn start_global_history(self: &Arc<Self>) -> Result<()> {
        let weak = Arc::downgrade(self);
        self.primary
            .schedule_global(1, Some(1), move |handle, _| {
                let Some(runtime) = weak.upgrade() else {
                    handle.cancel();
                    return;
                };
                let now = Instant::now();
                if runtime.login_hook.load(Ordering::Acquire) {
                    // install_login_events pauses startup watchdog accounting
                    // until the first owner dispatch observes the global flags.
                    runtime.primary.owned_tick_flags(None);
                }
                let tick = runtime.primary.stats().global_ticks.saturating_add(1);
                runtime.event(Event::ServerTickStart(events::ServerTickStartEvent {
                    tick,
                    cancelled: false,
                }));
                let mut history = runtime.global_history.lock().unwrap();
                if history
                    .back()
                    .is_none_or(|(sample, _)| now.duration_since(*sample) >= Duration::from_secs(1))
                {
                    history.push_back((now, runtime.primary.stats().global_ticks));
                    while history.len() > 901 {
                        history.pop_front();
                    }
                }
                drop(history);
                let elapsed = now.elapsed().as_secs_f64();
                runtime.event(Event::ServerTickEnd(events::ServerTickEndEvent {
                    tick,
                    duration_ms: elapsed * 1000.,
                    remaining_ns: ((1. / f64::from(runtime.primary.tick_rate().tps()) - elapsed)
                        * 1e9) as i64,
                    cancelled: false,
                }));
            })
            .map_err(debug_error)?;
        Ok(())
    }

    fn tps(&self) -> [f64; 5] {
        let now = Instant::now();
        let completed = self.primary.stats().global_ticks;
        let rate = f64::from(self.primary.tick_rate().tps());
        let history = self.global_history.lock().unwrap();
        TickFrame::ALL.map(|frame| {
            let duration = Duration::from_secs(frame.seconds() as u64);
            let sample = history
                .iter()
                .rev()
                .find(|(at, _)| now.saturating_duration_since(*at) >= duration)
                .or_else(|| history.front());
            sample
                .and_then(|&(at, count)| {
                    let elapsed = now.saturating_duration_since(at).as_secs_f64();
                    (elapsed >= 1.0).then(|| completed.saturating_sub(count) as f64 / elapsed)
                })
                .unwrap_or(rate)
        })
    }

    fn submit(&self, job: impl FnOnce() + Send + 'static) -> Result<()> {
        self.pool
            .submit(
                Duration::ZERO,
                Box::new(move || {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }),
            )
            .map(|_| ())
            .map_err(debug_error)
    }

    fn handle_player(&self, entity: Uuid) -> Option<i32> {
        i32::try_from(self.players.get(uuid_bytes(entity))?.id()).ok()
    }

    fn teleport_mob(
        &self,
        entity: Uuid,
        to: Location,
        complete: impl FnOnce() + Send + 'static,
    ) -> bool {
        let Some((world, access, view)) = self.mob(entity) else {
            return false;
        };
        let from = location(
            world,
            crate::play::PlayerLocation {
                pos: view.pose.pos,
                rotation: view.pose.rotation,
            },
        );
        let event = Event::EntityTeleportAsync(events::EntityTeleportAsyncEvent {
            entity,
            from,
            to,
            cause: events::TeleportCause::Plugin,
            cancelled: false,
        });
        let Event::EntityTeleportAsync(event) = self.event(event) else {
            return false;
        };
        if event.cancelled {
            return false;
        }
        let Some(dimension) = self.dimension(event.to.world) else {
            return false;
        };
        let destination = super::gameplay::native_position(event.to);
        access.plugin_entity_teleport_async(
            view.id,
            uuid_bytes(entity),
            dimension,
            crate::auxiliary::EntityPose {
                pos: destination.pos,
                rotation: destination.rotation,
                ..view.pose
            },
            move |_| complete(),
        )
    }

    fn mob(&self, entity: Uuid) -> Option<(Uuid, &WorldAccess, NativeMob)> {
        if super::gameplay::in_native_terrain_event() {
            return None;
        }
        self.worlds
            .iter()
            .filter(|(_, world)| world.access.is_mounted())
            .find_map(|(&id, world)| {
                world
                    .access
                    .plugin_entities(0)
                    .into_iter()
                    .find(|view| uuid(view.uuid) == entity)
                    .map(|view| {
                        (
                            id,
                            &world.access,
                            NativeMob {
                                id: view.id,
                                kind: view.kind,
                                pose: view.pose,
                                name: view.name,
                                flags: view.flags,
                                health: view.health,
                                max_health: view.max_health,
                            },
                        )
                    })
            })
    }
}

struct NativeMob {
    id: i32,
    kind: &'static str,
    pose: crate::auxiliary::EntityPose,
    name: Option<String>,
    flags: u8,
    health: Option<f32>,
    max_health: Option<(f32, f64)>,
}

#[derive(Clone)]
struct NativeCommand {
    tree: Vec<super::Node>,
    handler: CommandBuilder,
}

impl NativeCommand {
    fn new(handler: CommandBuilder) -> Result<Self> {
        use super::{Node, NodeKind, abi::command::ArgumentType as W};
        use api::commands::ArgumentType as A;

        let tree: Vec<_> = handler
            .nodes()
            .iter()
            .map(|node| {
                let kind = match node.argument {
                    None => NodeKind::Literal,
                    Some(argument) => NodeKind::Argument(match argument {
                        A::String => W::String,
                        A::Int => W::Int,
                        A::Float => W::Float,
                        A::Bool => W::Bool,
                        A::Player => W::Player,
                        A::World => W::World,
                        A::BlockPos => W::BlockPos,
                        A::GreedyString => W::GreedyString,
                    }),
                };
                Node {
                    name: node.name.clone(),
                    kind,
                    permission: node.permission.clone(),
                    parent: node.parent,
                    executable: node.executable,
                }
            })
            .collect();

        let root = tree
            .first()
            .ok_or_else(|| "empty command tree".to_owned())?;
        let label = root.name.to_ascii_lowercase();
        let commands = crate::commands::CommandSet::only(&[crate::commands::CommandKind::Raid]);
        if !commands.plugin_label(&label)
            || matches!(
                label.as_str(),
                "plugins"
                    | "pl"
                    | "stop"
                    | "status"
                    | "workers"
                    | "profiler"
                    | "spark"
                    | "reload-config"
            )
        {
            return Err("invalid or reserved command label".into());
        }
        Ok(Self { tree, handler })
    }
}

struct NativeBridge {
    runtime: Arc<NativeRuntime>,
    meta: api::PluginMeta,
    listeners: Mutex<EventRegistry>,
    commands: Mutex<Vec<NativeCommand>>,
    subjects: Mutex<BTreeMap<Uuid, Subject>>,
    ticket_id: u32,
    spawn_tickets: Mutex<BTreeMap<Uuid, ChunkPos>>,
    channels: Mutex<BTreeSet<(bool, String)>>,
    permissions: Mutex<BTreeMap<String, super::abi::permissions::PermissionDefault>>,
    active: Arc<AtomicBool>,
    next_task: AtomicU64,
}

pub(super) fn step_live_ticks(
    primary: &TickWorld,
    worlds: impl IntoIterator<Item = Result<Arc<TickWorld>>>,
    ticks: u32,
) -> Result<bool> {
    if ticks == 0 {
        return Ok(false);
    }
    let control = primary.global_control().ok_or("global tick stopped")?;
    if !control.is_frozen() {
        return Ok(false);
    }
    let step = |control: TickSender| {
        let mut remaining = ticks;
        move |task: &LiveTask| {
            if remaining == ticks && control.post(Action::Play).is_err() {
                task.cancel();
                return;
            }
            if remaining == 0 {
                let _ = control.post(Action::Pause);
                task.cancel();
            } else {
                remaining -= 1;
            }
        }
    };
    let mut global = step(control);
    let mut handles = vec![
        primary
            .schedule_global(1, Some(1), move |handle, _| global(handle))
            .map_err(debug_error)?,
    ];
    for live in worlds {
        let live = live?;
        for region in live.region_ids() {
            if let Some(control) = live.region_control(region)
                && let Some(chunk) = live.region_chunks(region).into_iter().next()
            {
                let mut region_step = step(control);
                match live.schedule(chunk, 1, Some(1), move |handle, _| region_step(handle)) {
                    Ok(handle) => handles.push(handle),
                    Err(error) => {
                        for handle in handles {
                            handle.cancel();
                        }
                        return Err(debug_error(error));
                    }
                }
            }
        }
    }
    Ok(true)
}

pub(super) fn arrow_motion(
    direction: Vector3,
    speed: f32,
    spread: f32,
    mut sample: impl FnMut(f64) -> f64,
) -> Result<[f64; 3]> {
    let length = direction.x.hypot(direction.y).hypot(direction.z);
    if !length.is_finite() || length == 0. || !speed.is_finite() || speed < 0.
        || !spread.is_finite() || spread < 0.
    {
        return Err("invalid arrow launch".into());
    }
    Ok([direction.x, direction.y, direction.z].map(|axis| {
        (axis / length + sample(0.0172275 * f64::from(spread))) * f64::from(speed)
    }))
}

fn debug_error(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

pub(in crate::rust_plugins) fn location(world: Uuid, pos: crate::play::PlayerLocation) -> Location {
    let [x, y, z] = pos.pos;
    let [yaw, pitch] = pos.rotation;
    Location {
        world,
        x,
        y,
        z,
        yaw,
        pitch,
    }
}

pub(in crate::rust_plugins) fn region_snapshot(
    world: Uuid,
    live: &TickWorld,
    id: RegionId,
    chunks: &mut [ChunkPos],
) -> Option<RegionTickSnapshot> {
    let current_tick = live.region_tick_number(id)?;
    let middle = chunks.len() / 2;
    let center_chunk = if chunks.is_empty() {
        (0, 0)
    } else {
        let (_, center, _) = chunks.select_nth_unstable_by_key(middle, |chunk| (chunk.z, chunk.x));
        (center.x, center.z)
    };
    let frames = TickFrame::ALL.map(|frame| live.region_report(id, frame.seconds()));
    let rate = f64::from(live.tick_rate().tps());
    Some(RegionTickSnapshot {
        world,
        region_id: id,
        center_chunk,
        chunk_count: chunks.len(),
        current_tick: current_tick.max(0) as u64,
        tps: frames.map(|report| report.map_or(rate, |report| report.tps)),
        mspt: frames.map(|report| report.map_or(0.0, |report| report.mspt)),
        utilization: frames.map(|report| report.map_or(0.0, |report| report.utilisation)),
    })
}

fn cancel_live(handle: &LiveTask) -> bool {
    matches!(
        handle.cancel(),
        CancelledState::CancelledByCaller | CancelledState::NextRunsCancelled
    )
}

impl NativeBridge {
    // Share the component host's live services and validators. Keep each
    // call independent so a menu listener can re-enter without a store lock.
    fn backend(&self) -> Backend {
        Backend {
            name: self.meta.name.clone(),
            live: self.runtime.live.clone(),
            hud: self.runtime.hud.clone(),
            menus: self.runtime.menus.clone(),
            pool: self.runtime.pool.clone(),
            enabled: self.active.clone(),
            terrain_event: super::gameplay::in_native_terrain_event(),
            shutdown_region: None,
            metadata: Arc::default(),
            registrations: Arc::default(),
            store: Arc::default(),
            tasks: BTreeMap::new(),
            next_task: 0,
            visible_player: None,
        }
    }

    fn world(&self, world: Uuid) -> Result<&NativeWorld> {
        self.runtime.world(world)
    }

    fn live(&self, world: Uuid) -> Result<Arc<TickWorld>> {
        Ok(self.world(world)?.access.scheduler())
    }

    fn player(&self, id: Uuid) -> Result<i32> {
        self.runtime
            .handle_player(id)
            .ok_or_else(|| "player retired".into())
    }

    fn living_edit(&self, player: Uuid, field: i32, value: i32) -> Result {
        self.runtime.players.plugin_edit_living(self.owned_login(player)?, field, value)
            .map(drop).map_err(debug_error)
    }

    fn station_inventory(
        &self,
        handle: u64,
    ) -> Result<(Uuid, &'static str, String, Arc<[Option<crate::player_data::Item>]>)> {
        let login = (handle >> 32) as i32;
        let player = self.runtime.player_id(login).ok_or("retired inventory")?;
        self.owned_login(player)?;
        let menu = self.runtime.players.plugin_menu_snapshot(login, false)
            .filter(|menu| menu.token == handle as i32 && menu.token < 0)
            .ok_or("station is not open")?;
        Ok((player, menu.kind, menu.title, menu.top))
    }

    fn pdc_target(&self, target: &PdcTarget) -> Result<live_imports::PdcTarget<'_>> {
        use live_imports::PdcTarget as LiveTarget;
        match *target {
            PdcTarget::Player(uuid) => Ok(LiveTarget::Player(
                &self.runtime.players,
                self.player(uuid)?,
            )),
            PdcTarget::Entity(uuid) => {
                if let Some(id) = self.runtime.handle_player(uuid) {
                    return Ok(LiveTarget::Player(&self.runtime.players, id));
                }
                let (_, world, entity) = self.runtime.mob(uuid).ok_or("entity unavailable")?;
                Ok(LiveTarget::Entity(world, entity.id))
            }
            PdcTarget::Chunk(world, x, z) => Ok(LiveTarget::Chunk(
                &self.world(world)?.access,
                ChunkPos::new(x, z),
            )),
            PdcTarget::Container(handle) => {
                let id = i32::try_from(handle as u32)
                    .ok()
                    .filter(|id| *id > 0)
                    .ok_or("container unavailable")?;
                let index = handle >> 32;
                if index == 0 {
                    return Ok(LiveTarget::Player(&self.runtime.players, id));
                }
                if super::gameplay::in_native_terrain_event() {
                    return Err("entity simulation is inside a terrain callback".into());
                }
                let world = self
                    .runtime
                    .worlds
                    .values()
                    .nth((index - 1) as usize)
                    .filter(|world| world.access.is_mounted())
                    .ok_or("container unavailable")?;
                Ok(LiveTarget::Entity(&world.access, id))
            }
        }
    }

    fn global_control(&self) -> Result<TickSender> {
        self.runtime
            .primary
            .global_control()
            .ok_or_else(|| "global tick stopped".into())
    }

    fn tick_controls(&self) -> Result<Vec<TickSender>> {
        let mut controls = vec![self.global_control()?];
        for id in self.runtime.world_ids() {
            let live = self.live(id)?;
            controls.extend(
                live.region_ids()
                    .into_iter()
                    .filter_map(|id| live.region_control(id)),
            );
        }
        Ok(controls)
    }

    fn save(&self, world: Uuid, regions: Vec<RegionId>, flush: bool) -> Result<()> {
        let dimension = self.world(world)?.access.dimension();
        let jobs: Vec<_> = regions
            .into_iter()
            .filter_map(|id| (self.runtime.region_saves)(dimension, id, flush))
            .collect();
        if jobs.is_empty() {
            return Err("no region save ticket available".into());
        }
        let runtime = Arc::downgrade(&self.runtime);
        self.runtime.submit(move || {
            let mut success = true;
            for job in jobs {
                if let Err(error) = job() {
                    eprintln!("Native plugin world save failed: {error}");
                    success = false;
                }
            }
            if success && let Some(runtime) = runtime.upgrade() {
                runtime.event(Event::WorldSave(events::WorldSaveEvent {
                    world,
                    cancelled: false,
                }));
            }
        })
    }
}

include!("native_api.rs");

impl HostBridge for NativeBridge {
    fn data_folder(&self) -> Result<String> {
        let name = &self.meta.name;
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':']) {
            return Err("invalid plugin directory name".into());
        }
        let root = self.runtime.settings.lock().unwrap().root.clone().unwrap_or_default();
        let folder = root.join("plugins").join(name);
        std::fs::create_dir_all(&folder).map_err(debug_error)?;
        Ok(folder.to_string_lossy().into_owned())
    }

    fn from_mini_message(&self, input: &str) -> Result<Component> {
        super::rich_text::from_mini_message(input).map(convert::component).map_err(debug_error)
    }

    fn to_mini_message(&self, value: &Component) -> Result<String> {
        Ok(super::rich_text::to_mini_message(&convert::spans(value.clone())))
    }

    fn from_json(&self, input: &str) -> Result<Component> {
        super::rich_text::from_json(input).map(convert::component).map_err(debug_error)
    }

    fn to_json(&self, value: &Component) -> Result<String> {
        Ok(super::rich_text::to_json(&convert::spans(value.clone())))
    }

    fn send_action_bar(&self, player: Uuid, message: Component) -> Result {
        self.backend().send_action_bar(player, convert::spans(message)).map_err(debug_error)
    }

    fn send_title(&self, player: Uuid, title: Component, subtitle: Component) -> Result {
        self.backend().send_title(player, convert::spans(title), convert::spans(subtitle))
            .map_err(debug_error)
    }

    fn send_title_times(&self, player: Uuid, fade_in: u32, stay: u32, fade_out: u32) -> Result {
        self.backend().send_title_times(player, fade_in, stay, fade_out).map_err(debug_error)
    }

    fn clear_title(&self, player: Uuid) -> Result {
        self.backend().clear_title(player).map_err(debug_error)
    }

    fn kick_player(&self, player: Uuid, reason: Component) -> Result {
        self.backend().kick(player, convert::spans(reason)).map_err(debug_error)
    }

    fn perform_command(&self, player: Uuid, command: &str) -> Result<bool> {
        let body = command.strip_prefix('/').unwrap_or(command);
        if !super::gameplay::valid_command(body) {
            return Err("invalid player command".into());
        }
        let login = self.owned_login(player)?;
        Ok(self.runtime.players.dispatch_command(login, body.into())
            || self.runtime.player_command(login, &crate::play::PluginCommand::Execute(body.into())).is_some())
    }

    fn play_player_sound(&self, player: Uuid, sound: &NamespacedKey, volume: f32, pitch: f32) -> Result {
        self.play_player_sound_in(player, sound, "master", volume, pitch)
    }

    fn play_player_sound_in(&self, player: Uuid, sound: &NamespacedKey, category: &str, volume: f32, pitch: f32) -> Result {
        self.backend().play_sound_in(player, sound.clone().into(), category.into(), volume, pitch)
            .map_err(debug_error)
    }

    fn stop_player_sound(&self, player: Uuid, sound: Option<&NamespacedKey>, category: Option<&str>) -> Result {
        self.backend().stop_sound(player, sound.cloned().map(Into::into), category.map(str::to_owned))
            .map_err(debug_error)
    }

    fn set_game_mode(&self, player: Uuid, mode: GameMode) -> Result {
        self.backend().set_game_mode(player, mode.into()).map_err(debug_error)
    }

    fn set_health(&self, player: Uuid, health: f32) -> Result {
        self.backend().set_health(player, health).map_err(debug_error)
    }

    fn set_food(&self, player: Uuid, food: u32, saturation: f32) -> Result {
        self.backend().set_food(player, food, saturation).map_err(debug_error)
    }

    fn set_exp(&self, player: Uuid, level: u32, progress: f32, total: u32) -> Result {
        self.backend().set_exp(player, level, progress, total).map_err(debug_error)
    }

    fn add_potion_effect(&self, player: Uuid, effect: &api::PotionEffect) -> Result {
        self.backend().add_potion_effect(player, effect.clone().into()).map_err(debug_error)
    }

    fn remove_potion_effect(&self, player: Uuid, kind: &NamespacedKey) -> Result {
        self.backend().remove_potion_effect(player, kind.clone().into()).map_err(debug_error)
    }

    fn clear_potion_effects(&self, player: Uuid) -> Result {
        self.backend().clear_potion_effects(player).map_err(debug_error)
    }

    fn set_allow_flight(&self, player: Uuid, allow: bool) -> Result {
        self.backend().set_allow_flight(player, allow).map_err(debug_error)
    }

    fn set_flying(&self, player: Uuid, flying: bool) -> Result {
        self.backend().set_flying(player, flying).map_err(debug_error)
    }

    fn hide_player(&self, viewer: Uuid, target: Uuid) -> Result {
        self.backend().hide_player(viewer, target).map_err(debug_error)
    }

    fn show_player(&self, viewer: Uuid, target: Uuid) -> Result {
        self.backend().show_player(viewer, target).map_err(debug_error)
    }

    fn get_item_cooldown(&self, player: Uuid, item: &NamespacedKey) -> Result<u32> {
        self.backend().get_item_cooldown(player, item.clone().into()).map_err(debug_error)
    }

    fn set_item_cooldown(&self, player: Uuid, item: &NamespacedKey, ticks: u32) -> Result {
        self.backend().set_item_cooldown(player, item.clone().into(), ticks).map_err(debug_error)
    }

    fn set_compass_target(&self, player: Uuid, world: Uuid, pos: BlockPos) -> Result {
        self.backend().set_compass_target(player, world, pos.into()).map_err(debug_error)
    }

    fn kill_player(&self, player: Uuid, source: &str) -> Result {
        self.backend().kill(player, source.into()).map_err(debug_error)
    }

    fn damage_player(&self, player: Uuid, amount: f32, source: &str) -> Result {
        self.backend().damage(player, amount, source.into()).map_err(debug_error)
    }

    fn set_listed(&self, viewer: Uuid, target: Uuid, listed: bool) -> Result {
        self.backend().set_listed(viewer, target, listed).map_err(debug_error)
    }

    fn send_block_change(&self, player: Uuid, state: &BlockState) -> Result {
        self.backend().send_block_change(player, state.clone().into()).map_err(debug_error)
    }

    fn send_multi_block_change(&self, player: Uuid, states: &[BlockState]) -> Result {
        self.backend().send_multi_block_change(player, states.iter().cloned().map(Into::into).collect())
            .map_err(debug_error)
    }

    fn inspect_inventory(&self, inventory: u64) -> Result<api::inventory::InventoryView> {
        if inventory >> 32 != 0 && !super::menus::custom(inventory) {
            let (player, _, title, top) = self.station_inventory(inventory)?;
            return Ok(api::inventory::InventoryView {
                id: inventory, title: Component::text(title), size: top.len() as u32, viewers: vec![player],
            });
        }
        InventoryHost::inspect(&mut self.backend(), inventory).map(Into::into).map_err(debug_error)
    }

    fn get_slot(&self, inventory: u64, slot: u32) -> Result<Option<ItemStack>> {
        if inventory >> 32 != 0 && !super::menus::custom(inventory) {
            let (_, _, _, top) = self.station_inventory(inventory)?;
            let item = top.get(slot as usize).ok_or("inventory slot out of bounds")?;
            return Ok(item.as_ref().map(live_imports::item_snapshot).map(Into::into));
        }
        self.backend().get_slot(inventory, slot).map(|item| item.map(Into::into)).map_err(debug_error)
    }

    fn set_slot(&self, inventory: u64, slot: u32, stack: Option<&ItemStack>) -> Result {
        if inventory >> 32 != 0 && !super::menus::custom(inventory) {
            let (player, kind, _, top) = self.station_inventory(inventory)?;
            let index = slot as usize;
            let previous = top.get(index).ok_or("inventory slot out of bounds")?;
            let input = match kind {
                "WORKBENCH" => index != 0,
                "ENCHANTING" => true,
                "ANVIL" | "GRINDSTONE" | "SMITHING" | "LOOM" | "STONECUTTER"
                | "CARTOGRAPHY" | "MERCHANT" => index + 1 < top.len(),
                _ => false,
            };
            if !input {
                return Err("expected a workstation input slot".into());
            }
            let item = live_imports::slot_item_update(
                &self.runtime.registry, previous.as_ref(), stack.cloned().map(Into::into),
            ).map_err(debug_error)?;
            self.runtime.players.plugin_station_input(
                self.owned_login(player)?, inventory as i32, index, item,
            ).map_err(debug_error)
        } else {
            self.backend().set_slot(inventory, slot, stack.cloned().map(Into::into)).map_err(debug_error)
        }
    }

    fn open_menu(&self, player: Uuid, title: Component, rows: u8, items: &[(u32, ItemStack)]) -> Result<u64> {
        let items = items.iter().map(|(slot, item)| (*slot, item.clone().into())).collect();
        self.backend().open_menu(player, convert::spans(title), rows, items).map_err(debug_error)
    }

    fn close_menu(&self, player: Uuid) -> Result {
        self.backend().close_menu(player).map_err(debug_error)
    }

    fn item_on_cursor(&self, player: Uuid) -> Result<Option<ItemStack>> {
        let menu = self.runtime.players.plugin_menu_snapshot(self.owned_login(player)?, false)
            .ok_or("menu retired")?;
        Ok(menu.cursor.as_ref().map(live_imports::item_snapshot).map(Into::into))
    }

    fn set_item_on_cursor(&self, player: Uuid, stack: Option<ItemStack>) -> Result {
        let login = self.owned_login(player)?;
        let menu = self.runtime.players.plugin_menu_snapshot(login, false).ok_or("menu retired")?;
        let stack = live_imports::slot_item_update(
            &self.runtime.registry, menu.cursor.as_ref(), stack.map(Into::into),
        ).map_err(debug_error)?;
        live_imports::player_reply(self.runtime.players.plugin_menu_cursor(login, menu.token, stack))
            .map_err(debug_error)
    }

    fn set_player_profile(&self, player: Uuid, profile: api::player::PlayerProfile) -> Result {
        use crate::protocol::online::{AuthenticatedProfile, ProfileProperty};
        let login = self.owned_login(player)?;
        let display = AuthenticatedProfile {
            id: uuid_bytes(player),
            name: profile.name,
            properties: profile.properties.into_iter().map(|(name, value, signature)| {
                ProfileProperty { name, value, signature }
            }).collect(),
        };
        self.runtime.players.set_display_profile(login, display).then_some(())
            .ok_or_else(|| "invalid or retired display profile".into())
    }

    fn save_data(&self, player: Uuid) -> Result {
        self.living_edit(player, 19, 0)
    }

    fn set_sneaking(&self, player: Uuid, sneaking: bool) -> Result {
        self.living_edit(player, 22, i32::from(sneaking))
    }

    fn set_sprinting(&self, player: Uuid, sprinting: bool) -> Result {
        self.living_edit(player, 23, i32::from(sprinting))
    }

    fn reset_cooldown(&self, player: Uuid) -> Result {
        self.living_edit(player, 24, 0)
    }

    fn reset_flying_ticks(&self, player: Uuid) -> Result {
        self.living_edit(player, 25, 0)
    }

    fn set_arrows_stuck(&self, player: Uuid, count: i32) -> Result {
        self.living_edit(player, 26, count)
    }

    fn attack_cooldown(&self, player: Uuid) -> Result<f32> {
        self.runtime.players.plugin_attack_status(self.owned_login(player)?)
            .map(|status| status.0).ok_or_else(|| "player retired".into())
    }

    fn can_critical_attack(&self, player: Uuid, target: Uuid) -> Result<bool> {
        let login = self.owned_login(player)?;
        if player == target {
            return Ok(false);
        }
        let living = if let Some(id) = self.runtime.handle_player(target) {
            self.runtime.player_world(login) == self.runtime.player_world(id)
                && self.runtime.players.plugin_player_health(id).is_some_and(|hp| hp > 0.)
        } else {
            self.runtime.mob(target).is_some_and(|(world, _, mob)| {
                Some(world) == self.runtime.player_world(login) && mob.health.is_some_and(|hp| hp > 0.)
            })
        };
        Ok(living && self.runtime.players.plugin_attack_status(login).is_some_and(|status| status.1))
    }

    fn open_merchant(&self, player: Uuid, merchant: Uuid, force: bool) -> Result<Option<u64>> {
        let login = self.owned_login(player)?;
        let Some((world, access, mob)) = self.runtime.mob(merchant) else { return Ok(None) };
        if Some(world) != self.runtime.player_world(login)
            || !matches!(mob.kind, "minecraft:villager" | "minecraft:wandering_trader")
            || !access.scheduler().owns(mob.pose.chunk())
        {
            return Ok(None);
        }
        self.runtime.players.plugin_request_menu(login, None, Some((mob.id, uuid_bytes(merchant))), force)
            .map(Some).map_err(debug_error)
    }

    fn open_workstation(&self, player: Uuid, kind: api::player::Workstation, at: Option<Location>, force: bool) -> Result<Option<u64>> {
        use api::player::Workstation::*;
        let login = self.owned_login(player)?;
        let current = self.runtime.player_location(login).ok_or("player retired")?;
        let at = at.unwrap_or(current);
        if at.world != current.world {
            return Ok(None);
        }
        let world = &self.world(at.world)?.access;
        let pos = live_imports::owned_position(world, Vector3 { x: at.x, y: at.y, z: at.z }.into())
            .map_err(debug_error)?.map(|v| v.floor() as i32);
        let block = match kind {
            Workbench => "minecraft:crafting_table",
            Anvil => "minecraft:anvil",
            Enchanting => "minecraft:enchanting_table",
            Grindstone => "minecraft:grindstone",
            Loom => "minecraft:loom",
            CartographyTable => "minecraft:cartography_table",
            SmithingTable => "minecraft:smithing_table",
            Stonecutter => "minecraft:stonecutter",
        };
        if !force {
            let [x, y, z] = pos;
            let Some(chunk) = world.owned_chunk(ChunkPos::new(x >> 4, z >> 4)) else { return Ok(None) };
            let Some(state) = chunk.block(x, y, z) else { return Ok(None) };
            if *state.name() != block && !(kind == Anvil && crate::anvil::is_anvil(&state.name().to_string_lossy())) {
                return Ok(None);
            }
        }
        self.runtime.players.plugin_request_menu(login, Some((pos, block)), None, force)
            .map(Some).map_err(debug_error)
    }

    fn refresh_chunk(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        let access = &self.world(world)?.access;
        let pos = ChunkPos::new(cx, cz);
        if !access.is_chunk_loaded(cx, cz) {
            return Ok(false);
        }
        if !access.scheduler().owns(pos) {
            return Err("chunk is outside the current region".into());
        }
        let viewers = self.runtime.hud.states.lock().unwrap().iter()
            .filter(|(_, state)| state.chunks.contains(&(world, cx, cz)))
            .map(|(&player, _)| player).collect::<Vec<_>>();
        let mut queued = true;
        for id in viewers.into_iter().filter_map(|player| self.runtime.handle_player(player)) {
            queued &= self.runtime.players.plugin_refresh_chunk(id, access.dimension(), pos);
        }
        Ok(queued)
    }

    fn set_hardcore(&self, world: Uuid, hardcore: bool) -> Result {
        self.world(world)?.rules.set_hardcore(hardcore).map_err(debug_error)
    }

    fn spawn_arrow(&self, world: Uuid, pos: Vector3, direction: Vector3, speed: f32, spread: f32) -> Result<Uuid> {
        if super::gameplay::in_native_terrain_event() {
            return Err("cannot modify the world during a terrain callback".into());
        }
        use crate::random::{LegacyRandomSource, RandomSource};
        let world = &self.world(world)?.access;
        let pos = live_imports::owned_position(world, pos.into()).map_err(debug_error)?;
        let mut rng = LegacyRandomSource::new(getrandom::u64().map_err(debug_error)? as i64);
        let motion = arrow_motion(direction, speed, spread, |deviation| rng.triangle(0., deviation))?;
        let pose = crate::auxiliary::EntityPose { pos, ..Default::default() };
        let id = world.plugin_spawn_initialized("minecraft:arrow", pose, false, |_, _| {
            use crate::nbt::Tag;
            let vector = Tag::List(motion.map(|v| Tag::Double(v.to_bits())).to_vec());
            Ok(Some([("Motion", vector)].into_iter().collect()))
        }).map_err(debug_error)?;
        live_imports::spawned_uuid(world, id).map_err(debug_error)
    }

    fn spawn_falling_block(&self, world: Uuid, pos: Vector3, block: &BlockState) -> Result<Uuid> {
        if super::gameplay::in_native_terrain_event() {
            return Err("cannot modify the world during a terrain callback".into());
        }
        let world = &self.world(world)?.access;
        let pos = live_imports::owned_position(world, pos.into()).map_err(debug_error)?;
        let id = self.runtime.live.resolve_state(block.clone().into()).map_err(debug_error)?;
        let state = self.runtime.registry.block_state(id).ok_or("unknown block state")?;
        let block = state.pairs().fold(crate::chunk::BlockState::new(state.name.as_str()),
            |block, (key, value)| block.with_property(key, value));
        world.plugin_falling_block(pos, block).map(uuid).map_err(debug_error)
    }

    fn generate_tree(&self, world: Uuid, pos: BlockPos, kind: &NamespacedKey) -> Result<bool> {
        if super::gameplay::in_native_terrain_event() {
            return Err("cannot modify the world during a terrain callback".into());
        }
        let feature = live_imports::identifier(kind.clone().into()).map_err(debug_error)?;
        self.world(world)?.access.plugin_generate_tree([pos.x, pos.y, pos.z], &feature).map_err(debug_error)
    }

    fn set_blocks(&self, world: Uuid, states: &[BlockState], physics: bool) -> Result<u32> {
        self.backend().set_blocks(world, states.iter().cloned().map(Into::into).collect(), physics)
            .map_err(debug_error)
    }

    fn play_world_sound(&self, world: Uuid, pos: Vector3, sound: &NamespacedKey, volume: f32, pitch: f32) -> Result {
        WorldHost::play_sound(&mut self.backend(), world, pos.into(), sound.clone().into(), volume, pitch)
            .map_err(debug_error)
    }

    fn spawn_particle(&self, world: Uuid, pos: Vector3, kind: &NamespacedKey, count: u32) -> Result {
        self.backend().spawn_particle(world, pos.into(), kind.clone().into(), count).map_err(debug_error)
    }

    fn spawn_particle_styled(&self, world: Uuid, pos: Vector3, kind: &NamespacedKey, count: u32, options: &api::world::ParticleOptions) -> Result {
        self.backend().spawn_particle_styled(world, pos.into(), kind.clone().into(), count, options.clone().into())
            .map_err(debug_error)
    }

    fn update_boss_bar(&self, id: &str, title: Component, progress: f32, color: &str) -> Result {
        self.update_boss_bar_styled(id, title, progress, color, "progress")
    }

    fn update_boss_bar_styled(&self, id: &str, title: Component, progress: f32, color: &str, overlay: &str) -> Result {
        self.runtime.hud.update(self.runtime.as_ref(), self.board_key(id), convert::spans(title),
            progress, (color, overlay), None).map_err(debug_error)
    }

    fn show_boss_bar(&self, id: &str, player: Uuid) -> Result {
        self.runtime.hud.display(self.runtime.as_ref(), self.board_key(id), self.player(player)?, true)
            .map_err(debug_error)
    }

    fn hide_boss_bar(&self, id: &str, player: Uuid) -> Result {
        self.runtime.hud.display(self.runtime.as_ref(), self.board_key(id), self.player(player)?, false)
            .map_err(debug_error)
    }

    fn remove_boss_bar(&self, id: &str) -> Result {
        self.runtime.hud.remove_bar(self.runtime.as_ref(), self.board_key(id)).map_err(debug_error)
    }

    fn bukkit_version(&self) -> Result<String> {
        Ok(format!("{}-R0.1-SNAPSHOT", self.minecraft_version()?))
    }
    fn services_manager(&self) -> Result<Arc<ServicesManager>> {
        Ok(self.runtime.services.clone())
    }
    fn reload_data(&self) -> Result {
        let lines = self.console("reload")?;
        if lines
            .iter()
            .any(|line| line.starts_with("Enabled data packs"))
        {
            self.runtime.settings.lock().unwrap().packs = packs(&lines.join("\n"));
        }
        self.runtime.event(Event::ServerResourcesReloaded(
            events::ServerResourcesReloadedEvent {
                cause: "plugin".into(),
                cancelled: false,
            },
        ));
        Ok(())
    }
    fn save_players(&self) -> Result {
        self.console("save-all").map(drop)
    }
    fn datapack_manager(&self) -> Result<DatapackManager> {
        Ok(self.runtime.settings.lock().unwrap().packs.clone())
    }
    fn default_gamemode(&self) -> Result<GameMode> {
        Ok(self.runtime.settings.lock().unwrap().default_mode)
    }
    fn set_default_gamemode(&self, value: GameMode) -> Result {
        self.console(&format!(
            "defaultgamemode {}",
            format!("{value:?}").to_ascii_lowercase()
        ))?;
        self.runtime.settings.lock().unwrap().default_mode = value;
        Ok(())
    }
    fn idle_timeout(&self) -> Result<u32> {
        Ok(self.runtime.settings.lock().unwrap().idle)
    }
    fn set_idle_timeout(&self, minutes: u32) -> Result {
        let value = i32::try_from(minutes).map_err(debug_error)?;
        self.console(&format!("setidletimeout {value}"))?;
        self.runtime.settings.lock().unwrap().idle = minutes;
        Ok(())
    }
    fn spawn_radius(&self) -> Result<u32> {
        Ok(self
            .primary_rules()?
            .read()
            .ok_or("game rules unavailable")?
            .respawn_radius as u32)
    }
    fn set_spawn_radius(&self, radius: u32) -> Result {
        self.primary_rules()?
            .set(
                crate::gamerules::Rule::RespawnRadius,
                crate::gamerules::Value::Int(i32::try_from(radius).map_err(debug_error)?),
            )
            .map_err(debug_error)?
            .then_some(())
            .ok_or("spawn radius change rejected".into())
    }
    fn motd(&self) -> Result<Component> {
        match self.runtime.motd_override() {
            Some(v) => Ok(v),
            None => Ok(Component::text(self.properties()?.motd.clone())),
        }
    }
    fn set_motd(&self, motd: Component) -> Result {
        self.runtime.settings.lock().unwrap().motd = Some(motd);
        Ok(())
    }
    fn spigot_config(&self) -> Result<String> {
        self.config("spigot.yml")
    }
    fn paper_config(&self) -> Result<String> {
        self.config("config/paper-global.yml")
    }
    fn bukkit_config(&self) -> Result<String> {
        self.config("bukkit.yml")
    }
    fn resource_pack(&self) -> Result<Option<ResourcePack>> {
        resource_pack(&self.properties()?)
    }
    fn recipes(&self) -> Result<Vec<Recipe>> {
        Ok(self
            .runtime
            .settings
            .lock()
            .unwrap()
            .recipes
            .values()
            .cloned()
            .collect())
    }
    fn add_recipe(&self, recipe: Recipe) -> Result<bool> {
        pdc_key(&recipe.key)?;
        if recipe.result.count == 0 || recipe.ingredients.is_empty() {
            return Err("recipe needs ingredients and a result".into());
        }
        let mut settings = self.runtime.settings.lock().unwrap();
        if settings.recipes.contains_key(&recipe.key) {
            return Ok(false);
        }
        settings.recipes.insert(recipe.key.clone(), recipe);
        Ok(true)
    }
    fn has_recipe(&self, key: &NamespacedKey) -> Result<bool> {
        Ok(self
            .runtime
            .settings
            .lock()
            .unwrap()
            .recipes
            .contains_key(key))
    }
    fn remove_recipe(&self, key: &NamespacedKey) -> Result<bool> {
        Ok(self
            .runtime
            .settings
            .lock()
            .unwrap()
            .recipes
            .remove(key)
            .is_some())
    }
    fn recipes_for(&self, key: &NamespacedKey) -> Result<Vec<Recipe>> {
        Ok(self
            .recipes()?
            .into_iter()
            .filter(|r| r.result.material == *key)
            .collect())
    }
    fn clear_recipes(&self) -> Result {
        self.runtime.settings.lock().unwrap().recipes.clear();
        Ok(())
    }
    fn reset_recipes(&self) -> Result {
        let mut settings = self.runtime.settings.lock().unwrap();
        settings.recipes = settings.base_recipes.clone();
        Ok(())
    }
    fn create_world(&self, name: &str) -> Result<Uuid> {
        self.runtime
            .worlds
            .iter()
            .find_map(|(&id, w)| {
                let dim = w.access.dimension().id();
                (name == dim || name == dim.trim_start_matches("minecraft:")).then_some(id)
            })
            .ok_or_else(|| "the play server cannot mount a new dimension at runtime".into())
    }
    fn is_blocking(&self, player: Uuid) -> Result<bool> {
        blocking(&self.runtime.players, self.owned_login(player)?)
    }
    fn open_book(&self, player: Uuid, book: &ItemStack) -> Result {
        open_book(
            &self.runtime.players,
            &self.runtime.registry,
            self.owned_login(player)?,
            book,
        )
    }
    fn set_keep_spawn_in_memory(&self, world: Uuid, keep: bool) -> Result {
        let access = &self.world(world)?.access;
        keep_spawn(
            access,
            world,
            keep,
            self.ticket_id,
            &mut self.spawn_tickets.lock().unwrap(),
        )
    }
    fn unload_chunk_request(&self, world: Uuid, x: i32, z: i32) -> Result<bool> {
        if self.is_chunk_in_use(world, x, z)? {
            return Ok(false);
        }
        request_unload(&self.world(world)?.access, ChunkPos::new(x, z))
    }
    fn locate_nearest_poi(
        &self,
        world: Uuid,
        origin: BlockPos,
        kind: &NamespacedKey,
        radius: u32,
    ) -> Result<Option<BlockPos>> {
        nearest_poi(&self.world(world)?.access, origin, radius, kind, false)
    }
    fn locate_nearest_structure(
        &self,
        world: Uuid,
        origin: BlockPos,
        kind: &NamespacedKey,
        radius: u32,
        unexplored: bool,
    ) -> Result<Option<BlockPos>> {
        nearest_structure(&self.world(world)?.access, origin, kind, radius, unexplored)
    }
    fn locate_nearest_raid(
        &self,
        world: Uuid,
        origin: BlockPos,
        radius: u32,
    ) -> Result<Option<BlockPos>> {
        self.world(world)?;
        Ok(nearest_raid(&self.runtime.hud, world, origin, radius))
    }
    fn locate_nearest_biome(
        &self,
        world: Uuid,
        origin: BlockPos,
        kind: &NamespacedKey,
        radius: u32,
    ) -> Result<Option<BlockPos>> {
        nearest(&self.world(world)?.access, origin, radius, Some(kind))
    }
    fn find_lightning_rod(&self, world: Uuid, origin: BlockPos) -> Result<Option<BlockPos>> {
        nearest(&self.world(world)?.access, origin, 128, None)
    }
    fn find_lightning_target(&self, world: Uuid, origin: BlockPos) -> Result<Option<BlockPos>> {
        lightning_target(&self.world(world)?.access, origin)
    }
    fn get_map(&self, id: i32) -> Result<Option<MapView>> {
        Ok(self
            .runtime
            .settings
            .lock()
            .unwrap()
            .maps
            .get(&id)
            .map(|&world| MapView { id, world }))
    }
    fn create_map(&self, world: Uuid) -> Result<MapView> {
        self.world(world)?;
        let id = {
            let mut state = self.runtime.settings.lock().unwrap();
            let id = i32::MAX
                .checked_sub(i32::try_from(state.maps.len()).map_err(debug_error)?)
                .ok_or("map IDs exhausted")?;
            state.maps.insert(id, world);
            id
        };
        self.runtime
            .event(Event::MapInitialize(events::MapInitializeEvent {
                map: id,
                world,
                cancelled: false,
            }));
        Ok(MapView { id, world })
    }
    fn send_map(&self, player: Uuid, map: i32) -> Result {
        let id = self.owned_login(player)?;
        self.get_map(map)?.ok_or("unknown map")?;
        let mut packet = vec![52];
        crate::protocol::put_varint(&mut packet, map as usize);
        packet.extend([0, 0, 0, 0]);
        send_packet(&self.runtime.players, id, packet)
    }
    fn plugin_channel(&self, channel: &str, incoming: bool, register: bool) -> Result {
        validate_channel(channel)?;
        let mut channels = self.channels.lock().unwrap();
        let key = (incoming, channel.to_owned());
        if register {
            if channels.len() >= super::MAX_REGISTRATIONS {
                return Err("too many plugin channels".into());
            }
            channels.insert(key);
        } else {
            channels.remove(&key);
        }
        Ok(())
    }
    fn send_plugin_message(&self, player: Uuid, channel: &str, data: &[u8]) -> Result {
        if !self
            .channels
            .lock()
            .unwrap()
            .contains(&(false, channel.to_owned()))
        {
            return Err("unregistered outgoing channel".into());
        }
        self.runtime
            .players
            .send_payload(self.owned_login(player)?, channel, data)
            .then_some(())
            .ok_or("plugin payload rejected".into())
    }

    fn player_permissions(&self, player: Uuid) -> Result<Subject> {
        self.owned_login(player)?;
        let mut subjects = self.subjects.lock().unwrap();
        let op = self.is_op(player)?;
        let subject = subjects.entry(player).or_insert_with(|| {
            let mut base = PermissibleBase::new(op);
            for (name, default) in self.permissions.lock().unwrap().iter() {
                base.register(api::permissions::Permission::new(name, (*default).into()));
            }
            Arc::new(Mutex::new(base))
        });
        Ok(subject.clone())
    }
    fn inspect_player(&self, player: Uuid) -> Result<PlayerSnapshot> {
        let id = self.owned_login(player)?;
        let name = self
            .runtime
            .logins
            .lock()
            .unwrap()
            .get(&id)
            .ok_or("player retired")?
            .1
            .clone();
        let players = &self.runtime.players;
        let state = players.state(id).ok_or("player retired")?;
        let d = players.details(id).ok_or("player details unavailable")?;
        let permissions = self
            .player_permissions(player)?
            .lock()
            .unwrap()
            .effective_permissions()
            .iter()
            .filter(|(_, v)| **v)
            .map(|(n, _)| n.clone())
            .collect();
        Ok(PlayerSnapshot {
            name,
            id: player,
            mode: mode(state.mode),
            health: d.vitals.health,
            food: d.vitals.food.max(0) as u32,
            saturation: d.vitals.saturation,
            exp: d.experience.progress,
            exp_level: d.experience.level.max(0) as u32,
            total_exp: d.experience.total.max(0) as u32,
            inventory: id as u64,
            ping: players.ping(id).unwrap_or_default().max(0) as u32,
            permissions,
        })
    }
    fn sent_chunks(&self, player: Uuid) -> Result<Vec<(i32, i32)>> {
        let world = self
            .runtime
            .player_world(self.owned_login(player)?)
            .ok_or("world unavailable")?;
        self.with_login(player, |s| {
            s.chunks
                .iter()
                .filter(|(w, _, _)| *w == world)
                .map(|(_, x, z)| (*x, *z))
                .collect()
        })
    }
    fn health_scale(&self, player: Uuid) -> Result<f64> {
        self.with_login(player, |s| s.scale.unwrap_or(20.))
    }
    fn is_health_scaled(&self, player: Uuid) -> Result<bool> {
        self.with_login(player, |s| s.scaled)
    }
    fn set_health_scale(&self, player: Uuid, scale: f64) -> Result {
        if !scale.is_finite() || scale <= 0. || scale > f32::MAX as f64 {
            return Err("invalid health scale".into());
        }
        self.with_login(player, |s| {
            s.scale = Some(scale);
            s.scaled = true;
        })?;
        self.send_health_update(player)
    }
    fn set_health_scaled(&self, player: Uuid, scaled: bool) -> Result {
        self.with_login(player, |s| s.scaled = scaled)?;
        self.send_health_update(player)
    }
    fn send_health_update(&self, player: Uuid) -> Result {
        let id = self.owned_login(player)?;
        let scale = self.with_login(player, |s| {
            s.scaled.then_some(s.scale.unwrap_or(20.) as f32)
        })?;
        send_health(&self.runtime.players, id, scale)
    }
    fn send_op_level(&self, player: Uuid, level: u8) -> Result {
        send_op(&self.runtime.players, self.owned_login(player)?, level)
    }
    fn play_hurt_animation(&self, player: Uuid, yaw: f32) -> Result {
        hurt(&self.runtime.players, self.owned_login(player)?, yaw)
    }
    fn swing_hand(&self, player: Uuid, hand: EquipmentSlot) -> Result {
        if !matches!(hand, EquipmentSlot::MainHand | EquipmentSlot::OffHand) {
            return Err("expected hand slot".into());
        }
        self.runtime
            .players
            .plugin_swing_player(self.owned_login(player)?, hand == EquipmentSlot::OffHand)
            .map_err(debug_error)
    }
    fn look_at(&self, player: Uuid, target: Vector3) -> Result {
        look(&self.runtime.players, self.owned_login(player)?, target)
    }
    fn open_virtual_sign(&self, player: Uuid, pos: BlockPos, front: bool) -> Result {
        let id = self.owned_login(player)?;
        let world = self.runtime.player_world(id).ok_or("world unavailable")?;
        if events::Cancellable::cancelled(&self.runtime.event(Event::PlayerSignOpen(
            events::PlayerSignOpenEvent {
                player,
                world,
                pos,
                front,
                cancelled: false,
            },
        ))) {
            return Err("sign open cancelled".into());
        }
        sign(&self.runtime.players, id, pos, front)
    }
    fn open_sign(&self, player: Uuid, pos: BlockPos, front: bool) -> Result {
        let world = self
            .runtime
            .player_world(self.owned_login(player)?)
            .ok_or("world unavailable")?;
        if !self.get_block(world, pos)?.material.key.ends_with("_sign") {
            return Err("expected a sign".into());
        }
        self.open_virtual_sign(player, pos, front)
    }
    fn is_sleeping_ignored(&self, player: Uuid) -> Result<bool> {
        self.with_login(player, |s| s.ignore_sleep)
    }
    fn set_sleeping_ignored(&self, player: Uuid, ignored: bool) -> Result {
        self.with_login(player, |s| s.ignore_sleep = ignored)
    }
    fn is_deeply_sleeping(&self, player: Uuid) -> Result<bool> {
        Ok(self
            .runtime
            .players
            .details(self.owned_login(player)?)
            .ok_or("details unavailable")?
            .sleep_ticks
            >= 100)
    }
    fn bed_location(&self, player: Uuid) -> Result<Option<Location>> {
        self.with_login(player, |s| s.bed)
    }
    fn last_death_location(&self, player: Uuid) -> Result<Option<Location>> {
        self.with_login(player, |s| s.death)
    }
    fn set_last_death_location(&self, player: Uuid, location: Option<Location>) -> Result {
        if let Some(at) = location {
            self.world(at.world)?;
            if !super::gameplay::native_position(at).valid() {
                return Err("invalid death location".into());
            }
        }
        self.with_login(player, |s| s.death = location)
    }
    fn arrows_stuck(&self, player: Uuid) -> Result<i32> {
        Ok(self
            .runtime
            .players
            .living_state(self.owned_login(player)?)
            .ok_or("living state unavailable")?
            .arrows)
    }
    fn idle_duration(&self, player: Uuid) -> Result<Duration> {
        self.with_login(player, |s| {
            s.last_active.get_or_insert_with(Instant::now).elapsed()
        })
    }
    fn reset_idle_duration(&self, player: Uuid) -> Result {
        self.with_login(player, |s| s.last_active = Some(Instant::now()))
    }
    fn flying_fall_damage(&self, player: Uuid) -> Result<bool> {
        self.with_login(player, |s| s.flying_damage)
    }
    fn set_flying_fall_damage(&self, player: Uuid, enabled: bool) -> Result {
        self.with_login(player, |s| s.flying_damage = enabled)
    }
    fn has_seen_win_screen(&self, player: Uuid) -> Result<bool> {
        self.with_login(player, |s| s.seen_win)
    }
    fn set_has_seen_win_screen(&self, player: Uuid, seen: bool) -> Result {
        self.with_login(player, |s| s.seen_win = seen)
    }
    fn show_win_screen(&self, player: Uuid) -> Result {
        send_packet(
            &self.runtime.players,
            self.owned_login(player)?,
            vec![39, 4, 0, 0, 0, 0],
        )?;
        self.set_has_seen_win_screen(player, true)
    }
    fn starvation_rate(&self, player: Uuid) -> Result<i32> {
        self.with_login(player, |s| s.starvation.unwrap_or(80))
    }
    fn set_starvation_rate(&self, player: Uuid, ticks: i32) -> Result {
        if ticks <= 0 {
            return Err("expected positive starvation rate".into());
        }
        self.with_login(player, |s| s.starvation = Some(ticks))
    }
    fn spawn_limit(&self, world: Uuid, category: SpawnCategory) -> Result<i32> {
        self.world(world)?
            .access
            .spawn_limit(category.name())
            .ok_or("spawn limits unavailable".into())
    }
    fn set_spawn_limit(&self, world: Uuid, category: SpawnCategory, value: i32) -> Result {
        self.world(world)?
            .access
            .set_spawn_limit(category.name(), value)
            .then_some(())
            .ok_or("invalid or unavailable spawn limit".into())
    }
    fn ticks_per_spawn(&self, world: Uuid, category: SpawnCategory) -> Result<i32> {
        self.world(world)?
            .access
            .spawn_interval(category.name())
            .ok_or("spawn intervals unavailable".into())
    }
    fn set_ticks_per_spawn(&self, world: Uuid, category: SpawnCategory, value: i32) -> Result {
        self.world(world)?
            .access
            .set_spawn_interval(category.name(), value)
            .then_some(())
            .ok_or("invalid or unavailable spawn interval".into())
    }
    fn set_allow_monster_spawning(&self, world: Uuid, enabled: bool) -> Result {
        let primary = &self.runtime.live.worlds.first().ok_or("no primary world")?.access;
        self.world(world)?.access.set_plugin_spawn_flags(primary, enabled, None).map_err(debug_error)
    }
    fn set_spawn_flags(&self, world: Uuid, monsters: bool, animals: bool) -> Result {
        let primary = &self.runtime.live.worlds.first().ok_or("no primary world")?.access;
        self.world(world)?.access.set_plugin_spawn_flags(primary, monsters, Some(animals)).map_err(debug_error)
    }
    fn is_chunk_in_use(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        let access = &self.world(world)?.access;
        let pos = ChunkPos::new(cx, cz);
        Ok(
            access.scheduler().ticket_level(pos) <= crate::ticket::FULL_CHUNK_LEVEL
                || access.is_chunk_force_loaded(pos).unwrap_or(false)
                || access
                    .plugin_chunk_tickets(Some(pos))
                    .is_some_and(|t| !t.is_empty())
                || self
                    .runtime
                    .hud
                    .states
                    .lock()
                    .unwrap()
                    .values()
                    .any(|s| s.chunks.contains(&(world, cx, cz))),
        )
    }
    fn world_border_set_warning_time(&self, world: Uuid, seconds: i32) -> Result {
        if seconds < 0 {
            return Err("negative warning time".into());
        }
        self.world(world)?
            .access
            .apply_border(crate::play::BorderEdit::WarningTime(seconds))
            .then_some(())
            .ok_or("border change rejected".into())
    }
    fn drop_item(&self, world: Uuid, pos: Vector3, stack: &ItemStack) -> Result<Uuid> {
        if super::gameplay::in_native_terrain_event() {
            return Err("cannot drop during a terrain callback".into());
        }
        let access = &self.world(world)?.access;
        let item = live_imports::item_from_abi(&self.runtime.registry, stack.clone().into())
            .map_err(debug_error)?;
        let id = access
            .plugin_drop_item([pos.x, pos.y, pos.z], item, false)
            .map_err(debug_error)?;
        let entity = live_imports::spawned_uuid(access, id).map_err(debug_error)?;
        let event = self.runtime.event(Event::ItemSpawn(events::ItemSpawnEvent {
            entity,
            at: Location {
                world,
                x: pos.x,
                y: pos.y,
                z: pos.z,
                yaw: 0.,
                pitch: 0.,
            },
            stack: stack.clone(),
            cancelled: false,
        }));
        if events::Cancellable::cancelled(&event) {
            access.plugin_remove_entity(id).map_err(debug_error)?;
            return Err("item spawn cancelled".into());
        }
        Ok(entity)
    }
    fn assign_scoreboard(&self, player: Uuid, board: &str) -> Result {
        self.runtime
            .hud
            .assign(
                self.runtime.as_ref(),
                self.owned_login(player)?,
                self.board_key(board),
            )
            .map_err(debug_error)
    }
    fn scoreboard_snapshot(&self, board: &str) -> Result<BoardSnapshot> {
        self.runtime
            .hud
            .snapshot(self.board_key(board))
            .map_err(debug_error)
    }
    fn register_scoreboard_objective(&self, board: &str, objective: &Objective) -> Result {
        self.edit_board(board, true, |b| b.register_objective(objective))
    }
    fn register_scoreboard_team(&self, board: &str, name: &str) -> Result {
        self.edit_board(board, true, |b| b.register_team(name))
    }
    fn set_scoreboard_objective(&self, board: &str, name: &str, title: Component) -> Result {
        self.edit_board(board, true, |b| {
            b.objective(name.into(), convert::spans(title))
        })
    }
    fn set_scoreboard_display_slot(&self, board: &str, objective: &str, slot: &str) -> Result {
        self.edit_board(board, false, |b| b.slot(objective.into(), slot))
    }
    fn clear_scoreboard_slot(&self, board: &str, slot: &str) -> Result {
        self.edit_board(board, false, |b| b.clear_slot(slot))
    }
    fn set_score(&self, board: &str, objective: &str, entry: &str, value: i32) -> Result {
        self.edit_board(board, false, |b| {
            b.score(objective.into(), entry.into(), Some(value))
        })
    }
    fn reset_score(&self, board: &str, objective: &str, entry: &str) -> Result {
        self.edit_board(board, false, |b| {
            b.score(objective.into(), entry.into(), None)
        })
    }
    fn reset_scoreboard_scores(&self, board: &str, entry: &str) -> Result {
        self.edit_board(board, false, |b| b.reset_scores(entry))
    }
    fn clear_objective(&self, board: &str, objective: &str) -> Result {
        self.edit_board(board, false, |b| b.clear(objective))
    }
    fn set_scoreboard_team(&self, board: &str, name: &str, members: &[String]) -> Result {
        self.configure_scoreboard_team(board, name, &TeamOptions::default(), members)
    }
    fn configure_scoreboard_team(
        &self,
        board: &str,
        name: &str,
        options: &TeamOptions,
        members: &[String],
    ) -> Result {
        self.edit_board(board, true, |b| {
            b.team(name.into(), options.clone().into(), members.to_vec())
        })
    }
    fn remove_scoreboard(&self, board: &str) -> Result {
        self.runtime
            .hud
            .remove_board(self.runtime.as_ref(), self.board_key(board))
            .map_err(debug_error)
    }
    fn update_commands(&self, player: Uuid) -> Result {
        let id = self.owned_login(player)?;
        let labels = self
            .runtime
            .player_command(id, &crate::play::PluginCommand::Roots)
            .unwrap_or_default();
        let labels = self.runtime.command_labels(id, labels);
        send_commands(
            &self.runtime.players,
            id,
            &labels,
            self.is_op(player)? || self.runtime.operators.is_none(),
        )
    }
    fn update_resources(&self) -> Result {
        for player in self.online_players()? {
            let id = self.player(player)?;
            self.runtime
                .players
                .plugin_update_inventory(id)
                .map_err(debug_error)?;
            self.update_commands(player)?;
        }
        Ok(())
    }
    fn scheduler_metrics(&self) -> Result<SchedulerMetrics> {
        Ok(self.runtime.tasks.metrics())
    }

    fn schedule(&self, request: Schedule, task: Task, retired: Option<Task>) -> Result<TaskHandle> {
        Schedule::new(request.owner, request.delay, request.period)?;
        let task = self.runtime.tasks.track(task);
        let id = self.next_task.fetch_add(1, Ordering::Relaxed);
        if !self.active.load(Ordering::Acquire) || request.period == Some(0) {
            return Err("inactive plugin or zero task period".into());
        }
        if request.owner == Owner::Async {
            let pending = Arc::new(AsyncTask {
                pool: Arc::downgrade(&self.runtime.pool),
                task,
                active: self.active.clone(),
                period: request.period.map(Duration::from_millis),
                state: Mutex::default(),
            });
            pending.arm(Duration::from_millis(request.delay))?;
            let pending = Arc::downgrade(&pending);
            return Ok(TaskHandle::for_owner(id, request.owner, move || {
                pending.upgrade().is_some_and(|task| task.cancel())
            }));
        }
        let delay = i64::try_from(request.delay.max(1)).map_err(debug_error)?;
        let period = request
            .period
            .map(i64::try_from)
            .transpose()
            .map_err(debug_error)?;
        let player = match request.owner {
            Owner::Entity(entity) => {
                if let Some(player) = self.runtime.players.get(uuid_bytes(entity)) {
                    Some(player)
                } else {
                    let (_, world, view) = self
                        .runtime
                        .mob(entity)
                        .ok_or_else(|| "entity retired".to_owned())?;
                    let pending = Arc::new(MobTask {
                        runtime: Arc::downgrade(&self.runtime),
                        entity,
                        task,
                        retired,
                        period,
                        active: self.active.clone(),
                        state: Mutex::default(),
                    });
                    pending.arm(&world.scheduler(), view.pose.chunk(), delay)?;
                    let pending = Arc::downgrade(&pending);
                    return Ok(TaskHandle::for_owner(id, request.owner, move || {
                        pending.upgrade().is_some_and(|task| task.cancel())
                    }));
                }
            }
            _ => None,
        };
        let active = self.active.clone();
        let run = move |handle: &LiveTask| {
            if active.load(Ordering::Acquire) {
                task();
            } else {
                handle.cancel();
            }
        };
        let handle = match request.owner {
            Owner::Global => {
                self.runtime
                    .primary
                    .schedule_global(delay, period, move |handle, _| run(handle))
            }
            Owner::Region(world, x, z) => {
                self.live(world)?
                    .schedule(ChunkPos::new(x, z), delay, period, move |handle, _| {
                        run(handle)
                    })
            }
            Owner::Entity(_) => {
                let handle = player.ok_or_else(|| "entity retired".to_owned())?;
                let active = self.active.clone();
                let retired = retired.map(|task| {
                    Box::new(move || {
                        if active.load(Ordering::Acquire) {
                            task();
                        }
                    }) as crate::entity::RetiredCallback
                });
                handle.add(delay, period, move |handle, _| run(handle), retired)
            }
            Owner::Async => return Err("async task must use the async scheduler".into()),
        }
        .map_err(debug_error)?;
        Ok(TaskHandle::new(id, move || cancel_live(&handle)))
    }

    fn register_command(&self, command: CommandBuilder) -> Result<()> {
        let command = NativeCommand::new(command)?;
        let mut commands = self.commands.lock().unwrap();
        if commands.len() >= super::MAX_REGISTRATIONS
            || commands.iter().any(|registered| {
                registered.tree[0]
                    .name
                    .eq_ignore_ascii_case(&command.tree[0].name)
            })
        {
            return Err("duplicate command or too many commands".into());
        }
        commands.push(command);
        Ok(())
    }

    fn register_events(&self, events: EventRegistry) -> Result<()> {
        self.listeners.lock().unwrap().0.extend(events.0);
        Ok(())
    }

    fn broadcast(&self, message: Component) {
        for id in self
            .runtime
            .logins
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            let _ = self
                .runtime
                .players
                .plugin_messages(id, vec![plain_message(&message)]);
        }
    }

    fn send_message(&self, player: Uuid, message: Component) -> Result<()> {
        match self
            .runtime
            .players
            .plugin_messages(self.player(player)?, vec![plain_message(&message)])
        {
            Some(true) => Ok(()),
            _ => Err("player message could not be delivered".into()),
        }
    }

    fn log(&self, message: &str) {
        println!("[{}] {message}", self.meta.name);
    }

    fn has_permission(&self, player: Uuid, node: &str) -> bool {
        let subject = self.subjects.lock().unwrap().get(&player).cloned();
        if let Some(subject) = subject {
            let Ok(mut permissions) = subject.try_lock() else {
                return false;
            };
            permissions.set_op(self.is_op(player).unwrap_or(false));
            return permissions.has_permission(node);
        }
        let default = super::permission_default(&self.permissions.lock().unwrap(), node);
        super::permission_allows(default, self.is_op(player).unwrap_or(false))
    }

    fn is_op(&self, player: Uuid) -> Result<bool> {
        Ok(self
            .runtime
            .operators
            .as_ref()
            .and_then(|ops| ops.level(uuid_bytes(player)))
            .is_some())
    }

    fn register_permission(
        &self,
        node: &str,
        default: api::permissions::PermissionDefault,
    ) -> Result<()> {
        use super::abi::permissions::PermissionDefault as Abi;
        use api::permissions::PermissionDefault as Native;
        let default = match default {
            Native::Everyone => Abi::Everyone,
            Native::Op => Abi::Op,
            Native::NonOp => Abi::NonOp,
            Native::Nobody => Abi::Nobody,
        };
        super::register_permission(&mut self.permissions.lock().unwrap(), node, default)
            .map_err(debug_error)?;
        for subject in self.subjects.lock().unwrap().values() {
            subject
                .lock()
                .unwrap()
                .register(api::permissions::Permission::new(node, default.into()));
        }
        Ok(())
    }

    fn get_block(&self, world: Uuid, pos: BlockPos) -> Result<BlockState> {
        let world = &self.world(world)?.access;
        let data = world
            .owned_chunk(ChunkPos::new(pos.x >> 4, pos.z >> 4))
            .ok_or_else(|| "block is outside the current region or unavailable".to_owned())?;
        let block = data
            .block(pos.x, pos.y, pos.z)
            .ok_or_else(|| "block unavailable".to_owned())?;
        let state = live_imports::block_state([pos.x, pos.y, pos.z], block);
        Ok(BlockState {
            pos,
            material: key(state.material),
            properties: state.properties,
        })
    }

    fn set_block(&self, world: Uuid, state: BlockState, physics: bool) -> Result<()> {
        let world = &self.world(world)?.access;
        let name = format!("{}:{}", state.material.namespace, state.material.key);
        let properties: Vec<_> = state
            .properties
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let registry = &self.runtime.registry;
        let id = if properties.is_empty() {
            registry.default_block_state(&name)
        } else {
            registry.block_state_id(&name, &properties)
        }
        .ok_or_else(|| "unknown block state".to_owned())?;
        let BlockPos { x, y, z } = state.pos;
        world
            .plugin_set_block_with_physics([x, y, z], id, physics)
            .map(|_| ())
            .map_err(debug_error)
    }

    fn player_data(&self, player: Uuid, key: &NamespacedKey) -> Result<Option<Value>> {
        self.pdc_get(&PdcTarget::Player(player), key)
    }

    fn set_player_data(&self, player: Uuid, key: &NamespacedKey, value: Value) -> Result<()> {
        self.pdc_set(&PdcTarget::Player(player), key, value)
    }

    fn pdc_get(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<Option<Value>> {
        let name = pdc_key(key)?;
        let data = self.pdc_target(target)?.access(None).map_err(debug_error)?;
        data.get(&name)
            .map(|tag| {
                super::read_pdc_value(tag)
                    .map(pdc_from_abi)
                    .map_err(debug_error)
            })
            .transpose()
    }

    fn pdc_set(&self, target: &PdcTarget, key: &NamespacedKey, value: Value) -> Result<()> {
        let name = pdc_key(key)?;
        let tag = super::write_pdc_value(pdc_to_abi(value)).map_err(debug_error)?;
        let target = self.pdc_target(target)?;
        let mut data = target.access(None).map_err(debug_error)?;
        data.insert(name, tag);
        target.write(data).map_err(debug_error)
    }

    fn pdc_has(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<bool> {
        let name = pdc_key(key)?;
        let data = self.pdc_target(target)?.access(None).map_err(debug_error)?;
        Ok(data.get(&name).is_some())
    }

    fn pdc_remove(&self, target: &PdcTarget, key: &NamespacedKey) -> Result<()> {
        let name = pdc_key(key)?;
        let target = self.pdc_target(target)?;
        let mut data = target.access(None).map_err(debug_error)?;
        data.remove(&name);
        target.write(data).map_err(debug_error)
    }

    fn pdc_keys(&self, target: &PdcTarget) -> Result<Vec<NamespacedKey>> {
        let data = self.pdc_target(target)?.access(None).map_err(debug_error)?;
        Ok(data
            .iter()
            .filter_map(|(name, _)| {
                let name = name.to_string_lossy();
                let (namespace, key) = name.split_once(':')?;
                NamespacedKey::new(namespace, key).ok()
            })
            .collect())
    }

    fn server_name(&self) -> Result<String> {
        Ok("Rustolia".into())
    }

    fn server_version(&self) -> Result<String> {
        Ok(env!("CARGO_PKG_VERSION").into())
    }

    fn minecraft_version(&self) -> Result<String> {
        Ok("26.3".into())
    }

    fn online_players(&self) -> Result<Vec<Uuid>> {
        Ok(self
            .runtime
            .logins
            .lock()
            .unwrap()
            .values()
            .map(|(id, _)| *id)
            .collect())
    }

    fn worlds(&self) -> Result<Vec<Uuid>> {
        Ok(self.runtime.world_ids())
    }

    fn dispatch_command(&self, command: &str) -> Result<bool> {
        let Event::ServerCommand(event) =
            self.runtime
                .event(Event::ServerCommand(events::ServerCommandEvent {
                    command: command.into(),
                    cancelled: false,
                }))
        else {
            return Ok(false);
        };
        if event.cancelled || !super::gameplay::valid_command(&event.command) {
            return Ok(false);
        }
        Ok((self.runtime.commands)(&event.command).is_some())
    }

    fn plugin_list(&self) -> Result<Vec<api::PluginMeta>> {
        Ok(self
            .runtime
            .plugins
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
            .map(|plugin| plugin.meta.clone())
            .collect())
    }

    fn is_owned_by_current_region(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        Ok(self
            .runtime
            .world(world)
            .is_ok_and(|world| world.access.scheduler().owns(ChunkPos::new(cx, cz))))
    }

    fn is_owned_by_current_region_area(
        &self,
        world: Uuid,
        cx: i32,
        cz: i32,
        radius: u32,
    ) -> Result<bool> {
        let radius = i32::try_from(radius).map_err(debug_error)?;
        let bounds = cx
            .checked_sub(radius)
            .zip(cz.checked_sub(radius))
            .zip(cx.checked_add(radius).zip(cz.checked_add(radius)));
        Ok(bounds.is_some_and(|((min_x, min_z), (max_x, max_z))| {
            self.runtime.world(world).is_ok_and(|world| {
                world
                    .access
                    .scheduler()
                    .owns_area(ChunkPos::new(min_x, min_z), ChunkPos::new(max_x, max_z))
            })
        }))
    }

    fn is_owned_by_current_entity_region(&self, entity: Uuid) -> Result<bool> {
        if let Some(player) = self.runtime.handle_player(entity) {
            return Ok(self.runtime.players.owns_entity(player));
        }
        Ok(self
            .runtime
            .mob(entity)
            .is_some_and(|(_, world, view)| world.scheduler().owns(view.pose.chunk())))
    }

    fn is_global_tick_thread(&self) -> Result<bool> {
        Ok(self.runtime.primary.owns_global())
    }

    fn region_tps(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<[f64; 5]>> {
        Ok(self.region_at(world, cx, cz)?.map(|sample| sample.tps))
    }

    fn region_mspt(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<[f64; 5]>> {
        Ok(self.region_at(world, cx, cz)?.map(|sample| sample.mspt))
    }

    fn global_tps(&self) -> Result<[f64; 5]> {
        Ok(self.runtime.tps())
    }

    fn current_tick(&self) -> Result<u64> {
        let live = &self.runtime.primary;
        Ok(live
            .stats()
            .global_ticks
            .saturating_add(u64::from(live.owns_global())))
    }

    fn tick_rate(&self) -> Result<f32> {
        Ok(self.runtime.primary.tick_rate().tps())
    }

    fn set_tick_rate(&self, rate: f32) -> Result<()> {
        let rate = TickRate::new(rate).map_err(|error| error.to_string())?;
        for world in self.runtime.world_ids() {
            let live = self.live(world)?;
            live.set_rate(rate).map_err(debug_error)?;
            live.request_tick_update();
        }
        Ok(())
    }

    fn is_frozen(&self) -> Result<bool> {
        Ok(self.global_control()?.is_frozen())
    }

    fn set_frozen(&self, frozen: bool) -> Result<()> {
        let action = if frozen { Action::Pause } else { Action::Play };
        for control in self.tick_controls()? {
            control.post(action).map_err(debug_error)?;
        }
        Ok(())
    }

    fn step_ticks(&self, ticks: u32) -> Result<bool> {
        let worlds = self
            .runtime
            .world_ids()
            .into_iter()
            .map(|world| self.live(world));
        step_live_ticks(&self.runtime.primary, worlds, ticks)
    }

    fn sprint_ticks(&self, ticks: u32) -> Result<bool> {
        if ticks == 0 {
            return Ok(false);
        }
        for control in self.tick_controls()? {
            control
                .post(Action::Sprint(i64::from(ticks)))
                .map_err(debug_error)?;
        }
        Ok(true)
    }

    fn run_shutdown_at(&self, world: Uuid, cx: i32, cz: i32, task: Task) -> Result<()> {
        if *self.runtime.shutdown_thread.lock().unwrap() != Some(thread::current().id()) {
            return Err("shutdown region tasks require the shutdown callback".into());
        }
        let live = self.live(world)?;
        let region = live
            .owner(ChunkPos::new(cx, cz))
            .ok_or_else(|| "no shutdown region at chunk".to_owned())?;
        live.with_shutdown_region(region, || task())
            .then_some(())
            .ok_or_else(|| "shutdown region is unavailable".into())
    }

    fn unload_world_async(
        &self,
        world: Uuid,
        save: bool,
        on_complete: WorldUnloadCallback,
    ) -> Result<()> {
        let weak = Arc::downgrade(&self.runtime);
        let active = self.active.clone();
        self.runtime
            .primary
            .schedule_global(1, None, move |_, _| {
                let Some(runtime) = weak.upgrade().filter(|_| active.load(Ordering::Acquire))
                else {
                    return;
                };
                let callback = on_complete.clone();
                let callback_active = active.clone();
                let complete = move |result| {
                    if callback_active.load(Ordering::Acquire) {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            callback(result)
                        }));
                    }
                };
                let Ok(level) = runtime.world(world) else {
                    complete(WorldUnloadResult::FailedNotFound);
                    return;
                };
                let dimension = level.access.dimension();
                match runtime.unload.preflight(dimension) {
                    Some(crate::play::WorldUnloadResult::Success) => {}
                    Some(result) => {
                        complete(unload_result(result));
                        return;
                    }
                    None => {
                        complete(WorldUnloadResult::FailedUnsupported);
                        return;
                    }
                }
                use events::Cancellable as _;
                if runtime
                    .event(Event::WorldUnloadAsync(events::WorldUnloadAsyncEvent {
                        world,
                        save,
                        cancelled: false,
                    }))
                    .cancelled()
                {
                    complete(WorldUnloadResult::FailedUnsupported);
                    return;
                }
                if runtime
                    .event(Event::WorldUnload(events::WorldUnloadEvent {
                        world,
                        save,
                        cancelled: false,
                    }))
                    .cancelled()
                {
                    complete(WorldUnloadResult::FailedUnsupported);
                    return;
                }
                let started = runtime.unload.start(dimension, save, {
                    let complete = complete.clone();
                    move |result| complete(unload_result(result))
                });
                match started {
                    Some(crate::play::WorldUnloadResult::Success) => {}
                    Some(result) => complete(unload_result(result)),
                    None => complete(WorldUnloadResult::FailedUnsupported),
                }
            })
            .map(|_| ())
            .map_err(debug_error)
    }

    fn regionizer_config(&self, world: Uuid) -> Result<RegionizerConfig> {
        let (section_shift, create_radius) = self.live(world)?.section_dimensions();
        Ok(RegionizerConfig {
            section_shift,
            region_section_merge_radius: 1,
            empty_section_create_radius: create_radius as u32,
            max_dead_region_percent: 1.0 / 6.0,
        })
    }

    fn region_at(&self, world: Uuid, cx: i32, cz: i32) -> Result<Option<RegionTickSnapshot>> {
        let live = self.live(world)?;
        Ok(live
            .owner(ChunkPos::new(cx, cz))
            .and_then(|id| region_snapshot(world, &live, id, &mut live.region_chunks(id))))
    }

    fn all_regions(&self, world: Uuid) -> Result<Vec<RegionTickSnapshot>> {
        let live = self.live(world)?;
        Ok(live
            .region_ids()
            .into_iter()
            .filter_map(|id| region_snapshot(world, &live, id, &mut live.region_chunks(id)))
            .collect())
    }

    fn chunk_region(&self, world: Uuid, region_id: u64) -> Result<Option<ChunkRegion>> {
        let live = self.live(world)?;
        let mut chunks = live.region_chunks(region_id);
        let state = match live.state(region_id) {
            RegionState::Transient => ChunkRegionState::Transient,
            RegionState::Ready => ChunkRegionState::Ready,
            RegionState::Ticking => ChunkRegionState::Ticking,
            RegionState::Dead => return Ok(None),
        };
        let Some(tick_data) = region_snapshot(world, &live, region_id, &mut chunks) else {
            return Ok(None);
        };
        let mut owned_chunks: Vec<_> = chunks.into_iter().map(|chunk| (chunk.x, chunk.z)).collect();
        owned_chunks.sort_unstable();
        Ok(Some(ChunkRegion {
            tick_data,
            state,
            owned_chunks,
            dead_section_fraction: live.dead_section_fraction(region_id).unwrap_or(0.0),
        }))
    }

    fn propagate_save_all(&self, world: Uuid, cx: i32, cz: i32, flush: bool) -> Result<()> {
        let region = self
            .live(world)?
            .owner(ChunkPos::new(cx, cz))
            .ok_or_else(|| "no region at chunk".to_owned())?;
        self.save(world, vec![region], flush)
    }

    fn is_chunk_loaded(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        Ok(self.world(world)?.access.is_chunk_loaded(cx, cz))
    }

    fn is_chunk_generated(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        Ok(self
            .world(world)?
            .access
            .is_chunk_generated(ChunkPos::new(cx, cz)))
    }

    fn is_slime_chunk(&self, world: Uuid, cx: i32, cz: i32) -> Result<bool> {
        Ok(api::world::is_slime_chunk(
            self.world_info(world)?.seed,
            cx,
            cz,
        ))
    }

    fn chunk_count(&self, world: Uuid) -> Result<usize> {
        let access = &self.world(world)?.access;
        let live = access.scheduler();
        Ok(live
            .region_ids()
            .into_iter()
            .flat_map(|id| live.region_chunks(id))
            .filter(|chunk| access.is_chunk_loaded(chunk.x, chunk.z))
            .count())
    }

    fn entity_count(&self, world: Uuid) -> Result<usize> {
        if super::gameplay::in_native_terrain_event() {
            return Err("entity simulation is executing a callback".into());
        }
        let access = &self.world(world)?.access;
        let dimension = access.dimension();
        let players = self
            .runtime
            .logins
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>();
        Ok(access.plugin_entities(0).len()
            + players
                .into_iter()
                .filter(|&id| self.runtime.players.dimension(id) == Some(dimension))
                .count())
    }

    fn save_world(&self, world: Uuid) -> Result<()> {
        self.save(world, self.live(world)?.region_ids(), false)
    }

    fn world_info(&self, id: Uuid) -> Result<WorldInfo> {
        let world = self.world(id)?;
        let rules = world
            .rules
            .read()
            .ok_or_else(|| "game rules unavailable".to_owned())?;
        let weather = world
            .rules
            .weather()
            .ok_or_else(|| "weather unavailable".to_owned())?;
        let (border, _) = world
            .access
            .world_border()
            .ok_or_else(|| "world border unavailable".to_owned())?;
        let dim = world.access.dimension().id();
        let level = match world.rules.difficulty() {
            Some(crate::properties::Difficulty::Peaceful) => Difficulty::Peaceful,
            Some(crate::properties::Difficulty::Easy) => Difficulty::Easy,
            Some(crate::properties::Difficulty::Hard) => Difficulty::Hard,
            Some(crate::properties::Difficulty::Normal) | None => Difficulty::Normal,
        };
        Ok(WorldInfo {
            name: dim.trim_start_matches("minecraft:").into(),
            id,
            dimension: NamespacedKey::new("minecraft", dim.trim_start_matches("minecraft:"))?,
            seed: world.access.seed().unwrap_or_default(),
            time: world.rules.game_time().unwrap_or_default().max(0) as u64,
            climate: if weather.thundering {
                Weather::Thunder
            } else if weather.raining {
                Weather::Rain
            } else {
                Weather::Clear
            },
            boundary: Border {
                x: border.center_x,
                z: border.center_z,
                diameter: border.size,
            },
            rules: crate::gamerules::Rule::ALL
                .iter()
                .map(|&rule| (rule.identifier().into(), rules.get(rule).to_string()))
                .collect(),
            level,
        })
    }

    fn get_highest_block_y(&self, world: Uuid, x: i32, z: i32) -> Result<i32> {
        self.world(world)?
            .access
            .plugin_highest_block_y(x, z)
            .map_err(debug_error)
    }

    fn spawn_entity(&self, world: Uuid, pos: Vector3, kind: &NamespacedKey) -> Result<Uuid> {
        if super::gameplay::in_native_terrain_event() {
            return Err("cannot spawn during a terrain callback".into());
        }
        let access = &self.world(world)?.access;
        let pos = live_imports::owned_position(
            access,
            super::Vector3 {
                x: pos.x,
                y: pos.y,
                z: pos.z,
            },
        )
        .map_err(debug_error)?;
        let kind = pdc_key(kind)?;
        let id = access
            .plugin_spawn_entity(&kind, pos, 0.0, 0.0)
            .map_err(debug_error)?;
        live_imports::spawned_uuid(access, id).map_err(debug_error)
    }

    fn inspect_entity(&self, entity: Uuid) -> Result<EntitySnapshot> {
        if let Some(id) = self.runtime.handle_player(entity) {
            let state = self
                .runtime
                .players
                .state(id)
                .ok_or_else(|| "player snapshot unavailable".to_owned())?;
            let world = self
                .runtime
                .world_id(state.dimension)
                .ok_or_else(|| "world unavailable".to_owned())?;
            return Ok(EntitySnapshot {
                id,
                unique_id: entity,
                kind: NamespacedKey::new("minecraft", "player")?,
                position: location(world, state.location),
                velocity: {
                    let [x, y, z] = self
                        .runtime
                        .players
                        .plugin_player_velocity(id)
                        .unwrap_or_default();
                    Vector3::new(x, y, z)
                },
                custom_name: None,
                pdc: id as u64,
            });
        }
        let (world, _, view) = self
            .runtime
            .mob(entity)
            .ok_or_else(|| "entity unavailable".to_owned())?;
        let index = self
            .runtime
            .worlds
            .keys()
            .position(|&id| id == world)
            .ok_or("world unavailable")?;
        let [x, y, z] = view.pose.motion;
        Ok(EntitySnapshot {
            id: view.id,
            unique_id: entity,
            kind: key(live_imports::namespaced(view.kind)),
            position: location(
                world,
                crate::play::PlayerLocation {
                    pos: view.pose.pos,
                    rotation: view.pose.rotation,
                },
            ),
            velocity: Vector3::new(x, y, z),
            custom_name: view.name.map(Component::text),
            pdc: ((index as u64 + 1) << 32) | u64::from(view.id as u32),
        })
    }

    fn entity_state(&self, entity: Uuid) -> Result<EntityState> {
        if let Some(id) = self.runtime.handle_player(entity) {
            let details = self.runtime.players.details(id);
            return Ok(EntityState {
                flags: self.runtime.players.state(id).map(|state| state.flags),
                living: Some(LivingEntityState {
                    health: details.as_ref().map(|details| details.vitals.health),
                    max_health: details.map(|details| f64::from(details.max_health)),
                }),
            });
        }
        let (_, _, view) = self
            .runtime
            .mob(entity)
            .ok_or_else(|| "entity unavailable".to_owned())?;
        Ok(EntityState {
            flags: Some(view.flags),
            living: view.health.map(|health| LivingEntityState {
                health: Some(health),
                max_health: view.max_health.map(|(_, max)| max),
            }),
        })
    }

    fn set_entity_velocity(&self, entity: Uuid, velocity: Vector3) -> Result<()> {
        let velocity = [velocity.x, velocity.y, velocity.z];
        if !velocity.into_iter().all(f64::is_finite) {
            return Err("invalid velocity".into());
        }
        self.runtime
            .players
            .plugin_set_player_velocity(self.player(entity)?, velocity)
            .map_err(debug_error)
    }

    fn set_entity_custom_name(&self, entity: Uuid, name: Option<Component>) -> Result<()> {
        let (_, world, view) = self
            .runtime
            .mob(entity)
            .ok_or_else(|| "entity unavailable".to_owned())?;
        let name = name.as_ref().map(plain_message);
        if name.as_ref().is_some_and(|name| name.len() > 256) {
            return Err("entity name too long".into());
        }
        world
            .plugin_edit_entity(view.id, 0, name, false)
            .map_err(debug_error)?
            .then_some(())
            .ok_or_else(|| "entity name edit was rejected".into())
    }

    fn remove_entity(&self, entity: Uuid) -> Result<()> {
        let (world_id, world, view) = self
            .runtime
            .mob(entity)
            .ok_or_else(|| "entity unavailable".to_owned())?;
        world
            .plugin_remove_entity(view.id)
            .map_err(debug_error)?
            .then_some(())
            .ok_or("entity removal was rejected")?;
        self.runtime
            .event(Event::EntityRemove(events::EntityRemoveEvent {
                entity,
                cause: "plugin".into(),
                cancelled: false,
            }));
        self.runtime.event(Event::EntityRemoveFromWorld(
            events::EntityRemoveFromWorldEvent {
                entity,
                world: world_id,
                cancelled: false,
            },
        ));
        Ok(())
    }

    fn teleport_entity_async(
        &self,
        entity: Uuid,
        target: Location,
        on_complete: Option<Task>,
    ) -> Result<()> {
        let dimension = self.world(target.world)?.access.dimension();
        let pos = super::gameplay::native_position(target);
        let pose = crate::auxiliary::EntityPose {
            pos: pos.pos,
            rotation: pos.rotation,
            ..Default::default()
        };
        pose.validate().map_err(debug_error)?;
        let runtime = Arc::downgrade(&self.runtime);
        let active = self.active.clone();
        let complete = move || {
            if let Some(runtime) = runtime.upgrade()
                && let Some(on_complete) = on_complete.clone()
            {
                let active = active.clone();
                let _ = runtime.submit(move || {
                    if active.load(Ordering::Acquire) {
                        on_complete();
                    }
                });
            }
        };
        if let Some(id) = self.runtime.handle_player(entity) {
            return self
                .runtime
                .players
                .teleport(
                    id,
                    dimension,
                    pos,
                    crate::play::TeleportCause::Api(2),
                    Box::new(move |_| complete()),
                )
                .then_some(())
                .ok_or_else(|| "entity teleport was rejected".into());
        }

        let runtime = Arc::downgrade(&self.runtime);
        let retired = complete.clone();
        self.schedule(
            Schedule::new(Owner::Entity(entity), 0, None)?,
            Arc::new(move || {
                if let Some(runtime) = runtime.upgrade()
                    && runtime.teleport_mob(entity, target, complete.clone())
                {
                    return;
                }
                complete();
            }),
            Some(Arc::new(retired)),
        )
        .map(|_| ())
    }

    fn teleport_player_async(
        &self,
        player: Uuid,
        target: Location,
        on_complete: Option<Task>,
    ) -> Result<()> {
        self.player(player)?;
        self.teleport_entity_async(player, target, on_complete)
    }

    fn set_living_entity_health(&self, entity: Uuid, health: f32) -> Result<()> {
        if !health.is_finite() || health < 0.0 {
            return Err("invalid health".into());
        }
        if let Some(id) = self.runtime.handle_player(entity) {
            if !self.runtime.players.owns_entity(id) {
                return Err("player is outside the current region".into());
            }
            let result = if health == 0.0 {
                self.runtime.players.plugin_kill_player(id, "generic")
            } else {
                self.runtime
                    .players
                    .plugin_set_vital(id, crate::play::PluginVital::Health(health))
            };
            return live_imports::player_reply(result).map_err(debug_error);
        }
        let (_, world, view) = self
            .runtime
            .mob(entity)
            .ok_or_else(|| "entity unavailable".to_owned())?;
        world
            .plugin_set_mob_health(view.id, f64::from(health))
            .map_err(debug_error)
    }
}

fn unload_result(result: crate::play::WorldUnloadResult) -> WorldUnloadResult {
    use crate::play::WorldUnloadResult as Live;
    match result {
        Live::Success => WorldUnloadResult::Success,
        Live::PlayersJoining | Live::PlayersPresent => WorldUnloadResult::FailedHasPlayers,
        _ => WorldUnloadResult::FailedUnsupported,
    }
}

fn key(key: super::NamespacedKey) -> NamespacedKey {
    NamespacedKey {
        namespace: key.namespace,
        key: key.key,
    }
}

fn pdc_key(key: &NamespacedKey) -> Result<String> {
    super::key_string(super::NamespacedKey {
        namespace: key.namespace.clone(),
        key: key.key.clone(),
    })
    .map_err(debug_error)
}

macro_rules! pdc_convert {
    ($($variant:ident),* $(,)?) => {
        fn pdc_to_abi(value: Value) -> super::abi::pdc::Value {
            use super::abi::pdc::Value as Abi;
            match value {
                $(Value::$variant(value) => Abi::$variant(value),)*
                Value::CompoundNbt(value) => Abi::CompoundNbt(value.0),
            }
        }

        fn pdc_from_abi(value: super::abi::pdc::Value) -> Value {
            use super::abi::pdc::Value as Abi;
            match value {
                $(Abi::$variant(value) => Value::$variant(value),)*
                Abi::CompoundNbt(value) => Value::CompoundNbt(api::pdc::CompoundNbt(value)),
            }
        }
    };
}

pdc_convert!(
    Byte, Short, Int, Long, Float, Double, String, ByteArray, IntArray, LongArray
);

fn plain_message(message: &Component) -> String {
    use api::text::Content;
    message
        .0
        .iter()
        .map(|span| match &span.value {
            Content::Plain(text) | Content::Translatable(text, _) => text.as_str(),
        })
        .collect()
}

#[derive(Default)]
struct AsyncState {
    key: Option<(Instant, u64)>,
    finished: bool,
}

struct AsyncTask {
    pool: Weak<AsyncPool>,
    task: Task,
    active: Arc<AtomicBool>,
    period: Option<Duration>,
    state: Mutex<AsyncState>,
}

impl AsyncTask {
    fn arm(self: &Arc<Self>, delay: Duration) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.finished || !self.active.load(Ordering::Acquire) {
            return Ok(());
        }
        let pool = self
            .pool
            .upgrade()
            .ok_or_else(|| "async scheduler stopped".to_owned())?;
        let task = self.clone();
        state.key = Some(
            pool.submit(delay, Box::new(move || task.run()))
                .map_err(debug_error)?,
        );
        Ok(())
    }

    fn run(self: Arc<Self>) {
        let deadline = {
            let mut state = self.state.lock().unwrap();
            let Some((deadline, _)) = state.key.take() else {
                return;
            };
            state.finished = self.period.is_none();
            deadline
        };
        if self.active.load(Ordering::Acquire) {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.task)()));
            if let Some(period) = self.period
                && result.is_ok()
            {
                let _ = self.arm(period.saturating_sub(deadline.elapsed()));
            } else {
                self.state.lock().unwrap().finished = true;
            }
        }
    }

    fn cancel(&self) -> bool {
        let key = {
            let mut state = self.state.lock().unwrap();
            if state.finished {
                return false;
            }
            state.finished = true;
            state.key.take()
        };
        if let Some(key) = key
            && let Some(pool) = self.pool.upgrade()
        {
            pool.cancel(key);
        }
        true
    }
}

#[derive(Default)]
struct MobTaskState {
    handle: Option<LiveTask>,
    finished: bool,
}

/// The location queue retains the task while an entity is moving. Resolve
/// its current position again before calling the plugin on the owning tick.
struct MobTask {
    runtime: Weak<NativeRuntime>,
    entity: Uuid,
    task: Task,
    retired: Option<Task>,
    period: Option<i64>,
    active: Arc<AtomicBool>,
    state: Mutex<MobTaskState>,
}

impl MobTask {
    fn arm(self: &Arc<Self>, live: &TickWorld, chunk: ChunkPos, delay: i64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.finished || !self.active.load(Ordering::Acquire) {
            return Ok(());
        }
        let task = self.clone();
        state.handle = Some(
            live.schedule(chunk, delay, None, move |_, _| task.run())
                .map_err(debug_error)?,
        );
        Ok(())
    }

    fn run(self: &Arc<Self>) {
        {
            let mut state = self.state.lock().unwrap();
            state.handle.take();
            if state.finished || !self.active.load(Ordering::Acquire) {
                return;
            }
        }
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        let Some((_, world, view)) = runtime.mob(self.entity) else {
            self.retire();
            return;
        };
        let live = world.scheduler();
        let chunk = view.pose.chunk();
        if !live.owns(chunk) {
            if self.arm(&live, chunk, 1).is_err() {
                self.retire();
            }
            return;
        }
        {
            let mut state = self.state.lock().unwrap();
            if state.finished {
                return;
            }
            state.finished = self.period.is_none();
        }
        (self.task)();
        if let Some(period) = self.period
            && self.arm(&live, chunk, period).is_err()
        {
            self.retire();
        }
    }

    fn retire(&self) {
        if self.cancel()
            && self.active.load(Ordering::Acquire)
            && let Some(retired) = &self.retired
        {
            retired();
        }
    }

    fn cancel(&self) -> bool {
        let handle = {
            let mut state = self.state.lock().unwrap();
            if state.finished {
                return false;
            }
            state.finished = true;
            state.handle.take()
        };
        if let Some(handle) = handle {
            handle.cancel();
        }
        true
    }
}

#[test]
fn native_arrow_speed_is_independent_of_direction_length() {
    let direction = Vector3 { x: 3., y: 0., z: 4. };
    assert_eq!(arrow_motion(direction, 5., 0., |_| 0.).unwrap(), [3., 0., 4.]);
    assert!(arrow_motion(Vector3::default(), 5., 0., |_| 0.).is_err());
    assert!(arrow_motion(direction, f32::NAN, 0., |_| 0.).is_err());
    assert!(arrow_motion(direction, 1., -1., |_| 0.).is_err());
}

#[test]
fn native_context_uses_live_player_inventory_text_and_hud_services() -> io::Result<()> {
    struct Probe;
    impl RustoliaPlugin for Probe {
        fn metadata(&self) -> api::PluginMeta {
            api::PluginMeta {
                name: "HostProbe".into(),
                folia_supported: true,
                ..Default::default()
            }
        }

        fn on_enable(&mut self, ctx: &PluginContext) -> Result {
            let title = ctx.from_mini_message("<red>Title</red>")?;
            let json = ctx.to_json(&title)?;
            assert!(ctx.to_mini_message(&ctx.from_json(&json)?)?.contains("Title"));
            ctx.update_boss_bar("progress", title.clone(), 0.5, "red")?;
            ctx.remove_boss_bar("progress")?;
            let player = (0, 0);
            for result in [
                ctx.send_title(player, title.clone(), title.clone()),
                ctx.send_title_times(player, 1, 2, 3),
                ctx.kick_player(player, title.clone()),
                ctx.set_health(player, 10.),
                ctx.set_slot(0, 0, None),
                ctx.open_menu(player, title, 1, &[]).map(drop),
            ] {
                let error = result.unwrap_err();
                assert!(error.contains("Retired"), "{error}");
            }
            Ok(())
        }
    }
    let root = tempfile::tempdir()?;
    let registry = crate::registry::RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))?;
    let (server, finalize) = LocalServer::with_native_rust_plugins(
        root.path(), 0, Arc::new(registry), PlaySettings::default(), vec![Box::new(Probe)],
    )?;
    server.shutdown_with(finalize)
}
