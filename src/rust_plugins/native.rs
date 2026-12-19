// SPDX-License-Identifier: GPL-3.0-only
//! In-process plugin lifecycle and live host bridge.
use super::{AsyncPool, LiveServer, live_imports, uuid, uuid_bytes};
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
    pdc::{NamespacedKey, Value},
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
    primary: Arc<TickWorld>,
    players: PlayerEntities,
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
        move |server, plugins| {
            let runtime = NativeRuntime::new(server, registry, operators);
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
        let runtime = &session.runtime;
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
        }
        *self.runtime.shutdown_thread.lock().unwrap() = None;
        self.runtime.pool.close();
    }
}

impl NativeRuntime {
    fn new(
        server: &LocalServer,
        registry: Arc<crate::registry::RegistrySnapshot>,
        operators: Option<Arc<crate::play::Operators>>,
    ) -> Arc<Self> {
        let primary = server.world_access().scheduler();
        let worlds = server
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
        Arc::new(Self {
            worlds,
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
        })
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
            PluginCommand::Permissions(_) => return None,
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
                let mut history = runtime.global_history.lock().unwrap();
                let now = Instant::now();
                if history
                    .back()
                    .is_none_or(|(sample, _)| now.duration_since(*sample) >= Duration::from_secs(1))
                {
                    history.push_back((now, runtime.primary.stats().global_ticks));
                    while history.len() > 901 {
                        history.pop_front();
                    }
                }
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
    permissions: Mutex<BTreeMap<String, super::abi::permissions::PermissionDefault>>,
    active: Arc<AtomicBool>,
    next_task: AtomicU64,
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

impl HostBridge for NativeBridge {
    fn schedule(&self, request: Schedule, task: Task, retired: Option<Task>) -> Result<TaskHandle> {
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
            return Ok(TaskHandle::new(id, move || pending.cancel()));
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
                    return Ok(TaskHandle::new(id, move || pending.cancel()));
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
            .map_err(debug_error)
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
        let name = pdc_key(key)?;
        let data = self
            .runtime
            .players
            .plugin_persistent_data(self.player(player)?, None)
            .map_err(debug_error)?;
        data.get(&name)
            .map(|tag| {
                super::read_pdc_value(tag)
                    .map(pdc_from_abi)
                    .map_err(debug_error)
            })
            .transpose()
    }

    fn set_player_data(&self, player: Uuid, key: &NamespacedKey, value: Value) -> Result<()> {
        let player = self.player(player)?;
        let name = pdc_key(key)?;
        let tag = super::write_pdc_value(pdc_to_abi(value)).map_err(debug_error)?;
        let mut data = self
            .runtime
            .players
            .plugin_persistent_data(player, None)
            .map_err(debug_error)?;
        data.insert(name, tag);
        self.runtime
            .players
            .plugin_persistent_data(player, Some(data))
            .map(|_| ())
            .map_err(debug_error)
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
        Ok((self.runtime.commands)(command).is_some())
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
        if ticks == 0 || !self.is_frozen()? {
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
        let mut global = step(self.global_control()?);
        let mut handles = vec![
            self.runtime
                .primary
                .schedule_global(1, Some(1), move |handle, _| global(handle))
                .map_err(debug_error)?,
        ];
        for world in self.runtime.world_ids() {
            let live = self.live(world)?;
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
            pdc: view.id as u64,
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
        let (_, world, view) = self
            .runtime
            .mob(entity)
            .ok_or_else(|| "entity unavailable".to_owned())?;
        world
            .plugin_remove_entity(view.id)
            .map_err(debug_error)?
            .then_some(())
            .ok_or_else(|| "entity removal was rejected".into())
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
