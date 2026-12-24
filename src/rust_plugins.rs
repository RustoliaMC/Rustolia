// SPDX-License-Identifier: GPL-3.0-only
//! Live Rust plugin components. Each component has one store and one set of
//! registrations. Calls into that store are serialized across scheduler owners.
use crate::{
    level::BuiltinDimension,
    nbt::{self, Compound, Tag},
    play::{
        PlaySettings, PlayerEntities, PlayerEvent, PlayerEventKind, PlayerSnapshot,
        PluginBlockError, PluginCommand, WorldAccess,
    },
    region::ChunkPos,
    task::TaskHandle,
};
use rustolia_plugin_api::scheduler::Owner;
use rustolia_wasm_host::{
    Host, ServerBackend, abi,
    abi::{
        command::{CommandSender, Invocation, Node, NodeKind},
        events::{Event, EventKind, Payload},
        types::{Error, Location, NamespacedKey, Uuid, Vector3},
    },
    event_bridge::{self, Subscription},
    lifecycle::Instance,
    scheduler_bridge::Job,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock, PoisonError, TryLockError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

mod gameplay;
mod hud;
mod live_imports;
mod menus;
#[cfg(test)]
mod tests;
mod text;

const MAX_REGISTRATIONS: usize = 256;
const MAX_PERMISSIONS: usize = 1024;
const MAX_PERMISSION_NODE: usize = 128;
/// Longest a gameplay event waits for a busy plugin store before giving up.
const GAMEPLAY_LOCK_WAIT: Duration = Duration::from_millis(25);
type Store = StoreLock<Instance<Backend>>;

thread_local! {
    /// Addresses of the stores whose lock this thread currently holds.
    static ACTIVE_STORES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Marks a store as held by the current thread until dropped, so panics and
/// early returns always unwind the marker.
struct ActiveStore(usize);

impl ActiveStore {
    fn enter(address: usize) -> Self {
        ACTIVE_STORES.with(|active| active.borrow_mut().push(address));
        Self(address)
    }
}

impl Drop for ActiveStore {
    fn drop(&mut self) {
        let _ = ACTIVE_STORES.try_with(|active| {
            let mut active = active.borrow_mut();
            if let Some(index) = active.iter().rposition(|address| *address == self.0) {
                active.remove(index);
            }
        });
    }
}

/// A mutex with re-entrancy detection and a bounded, condvar-backed wait.
struct StoreLock<T> {
    inner: Mutex<T>,
    gate: Mutex<()>,
    released: Condvar,
}

struct StoreGuard<'a, T> {
    // Declared before `active` so the mutex is released first.
    guard: Option<std::sync::MutexGuard<'a, T>>,
    lock: &'a StoreLock<T>,
    _active: ActiveStore,
}

impl<T> StoreLock<T> {
    fn new(value: T) -> Self {
        Self {
            inner: Mutex::new(value),
            gate: Mutex::new(()),
            released: Condvar::new(),
        }
    }

    fn address(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    /// True when the calling thread is already executing inside this store.
    fn held_by_current_thread(&self) -> bool {
        let address = self.address();
        ACTIVE_STORES.with(|active| active.borrow().contains(&address))
    }

    fn wrap<'a>(&'a self, guard: std::sync::MutexGuard<'a, T>) -> StoreGuard<'a, T> {
        StoreGuard {
            guard: Some(guard),
            lock: self,
            _active: ActiveStore::enter(self.address()),
        }
    }

    /// Blocking acquire. The caller must not already hold this store.
    fn lock(&self) -> StoreGuard<'_, T> {
        let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        self.wrap(guard)
    }

    /// Acquire without waiting for longer than `timeout`. Returns `None` for
    /// same-thread re-entrancy (immediately) or when the wait expires.
    fn lock_timeout(&self, timeout: Duration) -> Option<StoreGuard<'_, T>> {
        if self.held_by_current_thread() {
            return None;
        }
        let deadline = Instant::now() + timeout;
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match self.inner.try_lock() {
                Ok(guard) => return Some(self.wrap(guard)),
                Err(TryLockError::Poisoned(poisoned)) => {
                    return Some(self.wrap(poisoned.into_inner()));
                }
                Err(TryLockError::WouldBlock) => {}
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            // The releaser notifies while holding `gate`, so a release between
            // the failed try_lock above and this wait cannot be missed.
            gate = self
                .released
                .wait_timeout(gate, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl<T> std::ops::Deref for StoreGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.guard.as_ref().unwrap()
    }
}

impl<T> std::ops::DerefMut for StoreGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.guard.as_mut().unwrap()
    }
}

impl<T> Drop for StoreGuard<'_, T> {
    fn drop(&mut self) {
        self.guard.take();
        let _gate = self
            .lock
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.lock.released.notify_all();
    }
}

/// Validate and normalise a permission node.
fn permission_node(node: &str) -> Result<String, Error> {
    if node.is_empty()
        || node.len() > MAX_PERMISSION_NODE
        || !node
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'*'))
    {
        return Err(invalid("invalid permission node"));
    }
    Ok(node.to_ascii_lowercase())
}

fn register_permission(
    map: &mut BTreeMap<String, abi::permissions::PermissionDefault>,
    node: &str,
    default: abi::permissions::PermissionDefault,
) -> Result<(), Error> {
    let node = permission_node(node)?;
    if map.len() >= MAX_PERMISSIONS && !map.contains_key(&node) {
        return Err(invalid("too many registered permissions"));
    }
    map.insert(node, default);
    Ok(())
}

/// Exact match first, then `a.b.*` parents from most to least specific, then `*`.
fn permission_default(
    map: &BTreeMap<String, abi::permissions::PermissionDefault>,
    node: &str,
) -> Option<abi::permissions::PermissionDefault> {
    let node = node.to_ascii_lowercase();
    if let Some(default) = map.get(&node) {
        return Some(*default);
    }
    let mut end = node.len();
    while let Some(dot) = node[..end].rfind('.') {
        if let Some(default) = map.get(&format!("{}.*", &node[..dot])) {
            return Some(*default);
        }
        end = dot;
    }
    map.get("*").copied()
}

fn permission_allows(default: Option<abi::permissions::PermissionDefault>, is_op: bool) -> bool {
    use abi::permissions::PermissionDefault as D;
    match default {
        Some(D::Everyone) => true,
        Some(D::Op) | None => is_op,
        Some(D::NonOp) => !is_op,
        Some(D::Nobody) => false,
    }
}

/// Authorise a command node. Console is always allowed.
fn node_authorized(
    permission: Option<&str>,
    sender_op: Option<bool>,
    lookup: impl Fn(&str) -> Option<abi::permissions::PermissionDefault>,
) -> bool {
    match (permission, sender_op) {
        (None, _) | (_, None) => true,
        (Some(node), Some(is_op)) => permission_allows(lookup(node), is_op),
    }
}

type PlayerSnapshots = Arc<dyn Fn() -> Vec<PlayerSnapshot> + Send + Sync>;

struct LiveServer {
    players: PlayerEntities,
    snapshots: PlayerSnapshots,
    worlds: Vec<LiveWorld>,
    unload: Option<crate::play::WorldUnloadAccess>,
    operators: Option<Arc<crate::play::Operators>>,
    registry: crate::registry::RegistrySnapshot,
    manager: OnceLock<Weak<WasmPluginManager>>,
}

pub(crate) struct PendingPlugins {
    root: PathBuf,
    manager: Arc<OnceLock<Arc<WasmPluginManager>>>,
    snapshots: PlayerSnapshots,
}

impl PendingPlugins {
    pub(crate) fn install(
        root: Option<&Path>,
        settings: &mut PlaySettings,
        snapshots: impl FnOnce() -> PlayerSnapshots,
    ) -> io::Result<Option<Self>> {
        let Some(root) = root.or(settings.config_root.as_deref()) else {
            return Ok(None);
        };
        if !settings.rust_plugins_enabled || !has_components(root)? {
            return Ok(None);
        }
        let pending = Self {
            root: root.to_path_buf(),
            manager: Arc::default(),
            snapshots: snapshots(),
        };
        gameplay::install(settings, &pending.manager);
        settings.player_details = true;
        let events = pending.manager.clone();
        let prior = settings.player_events.take();
        settings.player_events = Some(Arc::new(move |event| {
            if let Some(prior) = &prior {
                prior(event.clone());
            }
            if let Some(plugins) = events.get() {
                plugins.player_event(event);
            }
        }));
        let commands = pending.manager.clone();
        let prior = settings.plugin_commands.take();
        settings.plugin_commands = Some(Arc::new(move |id, request| {
            let wasm = || commands.get()?.player_command(id, &request);
            let java = || prior.as_ref().and_then(|prior| prior(id, request.clone()));
            match &request {
                PluginCommand::Roots | PluginCommand::Help => {
                    let mut labels = java().unwrap_or_default();
                    labels.extend(wasm().unwrap_or_default());
                    labels.sort_unstable();
                    labels.dedup();
                    Some(labels)
                }
                PluginCommand::Execute(line) if line.trim().eq_ignore_ascii_case("plugins") => {
                    let mut lines = java().unwrap_or_default();
                    lines.extend(wasm().unwrap_or_default());
                    Some(lines)
                }
                _ => java().or_else(wasm),
            }
        }));
        Ok(Some(pending))
    }

    pub(crate) fn start(
        self,
        players: PlayerEntities,
        operators: Option<Arc<crate::play::Operators>>,
        unload: crate::play::WorldUnloadAccess,
        worlds: Vec<LiveWorld>,
    ) -> io::Result<Arc<WasmPluginManager>> {
        let live = LiveServer {
            players,
            snapshots: self.snapshots,
            operators,
            worlds,
            unload: Some(unload),
            registry: crate::registry::RegistrySnapshot::load(crate::assets_path::resolve(
                crate::registry::VANILLA_SNAPSHOT,
            ))?,
            manager: OnceLock::new(),
        };
        let plugins =
            Arc::new(WasmPluginManager::boot(&self.root, live).map_err(io::Error::other)?);
        let manager = Arc::downgrade(&plugins);
        plugins.menus.set_dispatcher(Arc::new(move |kind, payload| {
            manager
                .upgrade()
                .is_some_and(|manager| manager.event(kind, payload, None).cancelled)
        }));
        let _ = plugins.live.manager.set(Arc::downgrade(&plugins));
        let _ = self.manager.set(plugins.clone());
        Ok(plugins)
    }
}

pub(crate) struct LiveWorld {
    pub name: String,
    pub access: WorldAccess,
    pub rules: crate::play::GameRuleAccess,
    pub border: Box<dyn Fn(i64) -> Option<crate::level::BorderState> + Send + Sync>,
}

impl LiveServer {
    fn world_id(world: &WorldAccess) -> Uuid {
        world.uid().map_or_else(
            || {
                (
                    0,
                    match world.dimension() {
                        BuiltinDimension::Overworld => 1,
                        BuiltinDimension::Nether => 2,
                        BuiltinDimension::End => 3,
                    },
                )
            },
            uuid,
        )
    }

    fn world(&self, id: Uuid) -> Result<&LiveWorld, Error> {
        self.worlds
            .iter()
            .find(|world| Self::world_id(&world.access) == id && world.access.is_mounted())
            .ok_or(Error::Retired)
    }

    fn player_world(&self, id: i32) -> Option<&LiveWorld> {
        let dimension = self.players.dimension_key(id)?;
        self.worlds.iter().find(|world| {
            world.access.dimension_key().as_deref() == Some(&*dimension)
        })
    }

    fn location(&self, id: i32, pos: [f64; 3]) -> Option<Location> {
        let world = &self.player_world(id)?.access;
        let [x, y, z] = pos;
        Some(Location {
            world: Self::world_id(world),
            position: Vector3 { x, y, z },
            yaw: 0.,
            pitch: 0.,
        })
    }

    fn player(&self, id: Uuid) -> Result<i32, Error> {
        let entity = self.players.get(uuid_bytes(id)).ok_or(Error::Retired)?;
        i32::try_from(entity.id()).map_err(|_| Error::Retired)
    }

    fn is_op(&self, id: Uuid) -> bool {
        self.operators
            .as_ref()
            .and_then(|ops| ops.level(uuid_bytes(id)))
            .is_some()
    }

    fn send(&self, id: i32, message: String) -> Result<(), Error> {
        if message.len() > 8192 {
            return Err(invalid("message exceeds text limit"));
        }
        match self.players.plugin_messages(id, vec![message]) {
            Some(true) => Ok(()),
            Some(false) => Err(Error::Retired),
            None => Err(unavailable()),
        }
    }
}

fn uuid(bytes: [u8; 16]) -> Uuid {
    let (high, low) = bytes.split_at(8);
    (
        u64::from_be_bytes(high.try_into().unwrap()),
        u64::from_be_bytes(low.try_into().unwrap()),
    )
}

fn uuid_bytes((high, low): Uuid) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&high.to_be_bytes());
    bytes[8..].copy_from_slice(&low.to_be_bytes());
    bytes
}

#[derive(Default)]
struct Registrations {
    commands: BTreeMap<String, (Vec<Node>, u64)>,
    listeners: Vec<(EventKind, Subscription<()>)>,
    permissions: BTreeMap<String, abi::permissions::PermissionDefault>,
}

struct Plugin {
    name: String,
    store: Arc<Store>,
    registrations: Arc<Mutex<Registrations>>,
    enabled: Arc<AtomicBool>,
}

pub struct WasmPluginManager {
    plugins: Vec<Plugin>,
    live: Arc<LiveServer>,
    pool: Arc<AsyncPool>,
    hud: Arc<hud::HudState>,
    menus: Arc<menus::MenuRegistry>,
}

/// Check for regular top-level components before allocating an engine, store
/// or scheduler. Missing plugin directories are normal for local play.
pub fn has_components(root: &Path) -> io::Result<bool> {
    let entries = match fs::read_dir(root.join("plugins")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if entry.path().extension().is_some_and(|ext| ext == "wasm") && entry.file_type()?.is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl WasmPluginManager {
    fn boot(
        root: &Path,
        live: LiveServer,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let host = Host::new()?;
        let candidates = host.discover(root)?;
        for world in &live.worlds {
            world.access.scheduler().enable_region_reports();
        }
        let mut manager = Self {
            plugins: Vec::new(),
            live: Arc::new(live),
            pool: Arc::default(),
            hud: Arc::new(hud::HudState::default()),
            menus: Arc::new(menus::MenuRegistry::default()),
        };
        let metadata = Arc::new(
            candidates
                .iter()
                .map(|candidate| {
                    let m = candidate.metadata();
                    abi::types::PluginMeta {
                        name: m.name.clone(),
                        version: m.version.clone(),
                        api_version: m.api_version.clone(),
                        authors: m.authors.clone(),
                        description: m.description.clone(),
                        depend: m.depend.clone(),
                        soft_depend: m.soft_depend.clone(),
                        load_before: m.load_before.clone(),
                        folia_supported: m.folia_supported,
                    }
                })
                .collect(),
        );
        for candidate in candidates {
            let name = &candidate.metadata().name;
            let registrations = Arc::default();
            let enabled = Arc::new(AtomicBool::new(false));
            let store_ref = Arc::new(OnceLock::new());
            let backend = Backend {
                name: name.clone(),
                live: manager.live.clone(),
                metadata: Arc::clone(&metadata),
                pool: manager.pool.clone(),
                hud: Arc::clone(&manager.hud),
                menus: Arc::clone(&manager.menus),
                store: store_ref.clone(),
                registrations: Arc::clone(&registrations),
                enabled: enabled.clone(),
                next_task: 0,
                tasks: BTreeMap::new(),
                visible_player: None,
                terrain_event: false,
                shutdown_region: None,
            };
            let instance = host.instantiate(root, &candidate, backend).map_err(|e| {
                io::Error::other(format!("Rust plugin {name} instantiation: {e:#}"))
            })?;
            let store = Arc::new(StoreLock::new(instance));
            store_ref.set(Arc::downgrade(&store)).ok().unwrap();
            let plugin = Plugin {
                name: name.clone(),
                store,
                registrations,
                enabled,
            };
            manager.plugins.push(plugin);
            manager
                .plugins
                .last()
                .unwrap()
                .store
                .lock()
                .load()
                .map_err(|e| io::Error::other(format!("Rust plugin {name} on_load: {e:#}")))?;
        }
        for plugin in &manager.plugins {
            let mut instance = plugin.store.lock();
            instance.enable().map_err(|e| {
                io::Error::other(format!("Rust plugin {} on_enable: {e:#}", plugin.name))
            })?;
            plugin.enabled.store(true, Ordering::Release);
            instance.backend_mut().activate().map_err(|e| {
                io::Error::other(format!("Rust plugin {} startup task: {e:?}", plugin.name))
            })?;
        }
        for world in &manager.live.worlds {
            manager.event(
                EventKind::WorldLoad,
                Payload::WorldLoad(LiveServer::world_id(&world.access)),
                None,
            );
        }
        Ok(manager)
    }

    pub(crate) fn ready(&self) {
        self.event(EventKind::ServerReady, Payload::ServerReady, None);
    }

    pub fn names(&self) -> Vec<&str> {
        self.plugins
            .iter()
            .filter(|plugin| plugin.enabled.load(Ordering::Acquire))
            .map(|plugin| plugin.name.as_str())
            .collect()
    }

    pub fn listing(&self) -> String {
        let names = self.names();
        format!("Rust plugins ({}): {}", names.len(), names.join(", "))
    }

    fn event(&self, kind: EventKind, data: Payload, join: Option<(Uuid, i32, Location)>) -> Event {
        // Menu callbacks can run on a region owner. Nested dispatch can also
        // contend with another store whose callback is waiting on this one.
        let bounded = matches!(kind, EventKind::InventoryClick | EventKind::InventoryClose)
            || ACTIVE_STORES.with(|active| !active.borrow().is_empty());
        self.dispatch_event(kind, data, join, bounded)
    }

    fn dispatch_event(
        &self,
        kind: EventKind,
        data: Payload,
        join: Option<(Uuid, i32, Location)>,
        gameplay: bool,
    ) -> Event {
        // These callbacks can run with terrain or mob simulation locks held.
        let terrain_event = matches!(
            kind,
            EventKind::BlockBreak
                | EventKind::BlockPlace
                | EventKind::PlayerInteract
                | EventKind::ProjectileHit
                | EventKind::EntityExplode
                | EventKind::BlockExplode
                | EventKind::BlockFromTo
                | EventKind::PlayerBucketEmpty
                | EventKind::PlayerBucketFill
                | EventKind::BlockPistonExtend
                | EventKind::BlockPistonRetract
                | EventKind::ChunkLoad
                | EventKind::ChunkUnload
        ) || matches!(&data, Payload::EntityDamage(data) if !data.is_player)
            || matches!(&data, Payload::EntityDeath(data) if !data.is_player);
        let mut input = Event {
            data,
            cancelled: false,
        };
        let mut listeners = Vec::new();
        for plugin in &self.plugins {
            if plugin.enabled.load(Ordering::Acquire) {
                listeners.extend(
                    plugin
                        .registrations
                        .lock()
                        .unwrap()
                        .listeners
                        .iter()
                        .filter(|(registered, _)| *registered == kind)
                        .map(|(_, sub)| Subscription {
                            target: plugin,
                            priority: sub.priority,
                            handler: sub.handler,
                            ignore_cancelled: sub.ignore_cancelled,
                        }),
                );
            }
        }
        event_bridge::order(&mut listeners);
        for listener in listeners {
            let plugin = listener.target;
            if listener.ignore_cancelled && input.cancelled {
                continue;
            }
            // A store already running on this thread (a callback re-entering
            // the dispatcher) is skipped. Otherwise gameplay events wait a
            // bounded time for the store, so contention never drops them
            // silently and lock inversion cannot freeze the server.
            let store = if plugin.store.held_by_current_thread() {
                None
            } else if gameplay {
                let store = plugin.store.lock_timeout(GAMEPLAY_LOCK_WAIT);
                if store.is_none() {
                    eprintln!(
                        "[{}] gameplay event {kind:?} skipped: plugin store busy for {}ms",
                        plugin.name,
                        GAMEPLAY_LOCK_WAIT.as_millis()
                    );
                }
                store
            } else {
                Some(plugin.store.lock())
            };
            if let Some(mut store) = store
                && plugin.enabled.load(Ordering::Acquire)
            {
                store.backend_mut().visible_player = join;
                store.backend_mut().terrain_event = terrain_event;
                let result = store.event(&listener, &mut input);
                store.backend_mut().visible_player = None;
                store.backend_mut().terrain_event = false;
                if let Err(error) = result {
                    eprintln!("[{}] event failed: {error:#}", plugin.name);
                }
            }
        }
        input
    }

    fn player_event(&self, event: PlayerEvent) {
        let player = uuid(event.uuid);
        match event.kind {
            PlayerEventKind::Join => {
                let snapshot = (self.live.snapshots)()
                    .into_iter()
                    .find(|player| player.id == event.id);
                let pos = snapshot.map_or(
                    [
                        f64::from(event.chunk.x) * 16.,
                        0.,
                        f64::from(event.chunk.z) * 16.,
                    ],
                    |p| p.pos,
                );
                if let Some(at) = self.live.location(event.id, pos) {
                    let join = abi::events::Join {
                        player,
                        name: event.name,
                        at,
                        message: Vec::new(),
                    };
                    self.event(
                        EventKind::PlayerJoin,
                        Payload::PlayerJoin(join),
                        Some((player, event.id, at)),
                    );
                }
            }
            PlayerEventKind::Quit => {
                self.event(
                    EventKind::PlayerQuit,
                    Payload::PlayerQuit((player, Vec::new())),
                    None,
                );
            }
            _ => {}
        }
    }

    /// Return the console command after event listeners have had a chance to
    /// edit or cancel it.
    pub fn console_event(&self, line: &str) -> Option<String> {
        let event = self.event(
            EventKind::ServerCommand,
            Payload::ServerCommand(line.into()),
            None,
        );
        match event.data {
            Payload::ServerCommand(line)
                if !event.cancelled && line.len() <= 8192 && !line.contains(['\r', '\n', '\0']) =>
            {
                Some(line)
            }
            _ => None,
        }
    }

    pub fn console_command(&self, line: &str) -> bool {
        let Some(lines) = self.invoke(CommandSender::Console, line, false) else {
            return false;
        };
        for line in lines {
            println!("{line}");
        }
        true
    }

    fn labels(&self, sender: &CommandSender) -> Vec<String> {
        self.plugins
            .iter()
            .filter(|plugin| plugin.enabled.load(Ordering::Acquire))
            .flat_map(|plugin| {
                // Permission lookup can lock this plugin's registrations again.
                plugin
                    .registrations
                    .lock()
                    .unwrap()
                    .commands
                    .iter()
                    .map(|(label, (tree, _))| (label.clone(), tree[0].clone()))
                    .collect::<Vec<_>>()
            })
            .filter(|(_, root)| self.allowed(sender, root))
            .map(|(label, _)| label)
            .collect()
    }

    /// Default registered for `node` by any enabled plugin.
    fn registered_default(&self, node: &str) -> Option<abi::permissions::PermissionDefault> {
        self.plugins
            .iter()
            .filter(|plugin| plugin.enabled.load(Ordering::Acquire))
            .find_map(|plugin| {
                permission_default(&plugin.registrations.lock().unwrap().permissions, node)
            })
    }

    fn allowed(&self, sender: &CommandSender, node: &Node) -> bool {
        let sender_op = match sender {
            CommandSender::Console => None,
            CommandSender::Player(id) => Some(self.live.is_op(*id)),
        };
        node_authorized(node.permission.as_deref(), sender_op, |node| {
            self.registered_default(node)
        })
    }

    fn invoke(&self, sender: CommandSender, line: &str, suggest: bool) -> Option<Vec<String>> {
        let mut words = line.split_whitespace();
        let label = words.next()?.to_ascii_lowercase();
        let args = words.map(str::to_owned).collect::<Vec<_>>();
        for plugin in &self.plugins {
            if !plugin.enabled.load(Ordering::Acquire) {
                continue;
            }
            let registration = plugin
                .registrations
                .lock()
                .unwrap()
                .commands
                .get(&label)
                .cloned();
            let Some((tree, handler)) = registration else {
                continue;
            };
            if !self.allowed(&sender, &tree[0]) {
                continue;
            }
            let input = Invocation {
                sender,
                label,
                args,
            };
            let mut store = plugin.store.lock();
            if !plugin.enabled.load(Ordering::Acquire) {
                return None;
            }
            let result = if suggest {
                store.tab_complete(handler, &input)
            } else if accepts(&tree, &input.args, |node| self.allowed(&input.sender, node)) {
                store.command(handler, &input).map(|handled| {
                    if handled {
                        Vec::new()
                    } else {
                        vec!["Command was not handled".into()]
                    }
                })
            } else {
                return Some(vec!["Invalid command arguments".into()]);
            };
            return Some(result.unwrap_or_else(|error| {
                eprintln!("[{}] command failed: {error:#}", plugin.name);
                vec!["Rust plugin command failed".into()]
            }));
        }
        None
    }

    pub(crate) fn player_command(&self, id: i32, request: &PluginCommand) -> Option<Vec<String>> {
        let sender = CommandSender::Player(uuid(self.live.players.plugin_player_uuid(id)?));
        match request {
            PluginCommand::Help | PluginCommand::Roots => {
                let mut labels = self.labels(&sender);
                labels.push("plugins".into());
                Some(labels)
            }
            PluginCommand::Execute(line) if line.trim().eq_ignore_ascii_case("plugins") => {
                Some(vec![self.listing()])
            }
            PluginCommand::Execute(line) => self.invoke(sender, line, false),
            PluginCommand::Suggest(line) => self.invoke(sender, line, true),
            PluginCommand::Permissions(_) | PluginCommand::Tree { .. } => None,
        }
    }

    pub fn shutdown(&self) {
        for plugin in self.plugins.iter().rev() {
            if let Err(error) = plugin.store.lock().disable() {
                eprintln!("[{}] disable failed: {error:#}", plugin.name);
            }
            self.hud.cleanup_plugin(&plugin.name, &self.live);
        }
        self.pool.close();
    }
}

impl Drop for WasmPluginManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn accepts(tree: &[Node], args: &[String], allowed: impl Fn(&Node) -> bool) -> bool {
    use abi::command::ArgumentType;
    let mut pending = vec![(0, args)];
    while let Some((parent, remaining)) = pending.pop() {
        let Some(word) = remaining.first() else {
            if tree[parent as usize].executable {
                return true;
            }
            continue;
        };
        for (index, node) in tree
            .iter()
            .enumerate()
            .filter(|(_, n)| n.parent == Some(parent) && allowed(n))
        {
            let consumed = match node.kind {
                NodeKind::Literal if node.name.eq_ignore_ascii_case(word) => 1,
                NodeKind::Argument(ArgumentType::Int) if word.parse::<i32>().is_ok() => 1,
                NodeKind::Argument(ArgumentType::Float)
                    if word.parse::<f64>().is_ok_and(f64::is_finite) =>
                {
                    1
                }
                NodeKind::Argument(ArgumentType::Bool)
                    if matches!(word.as_str(), "true" | "false") =>
                {
                    1
                }
                NodeKind::Argument(ArgumentType::BlockPos)
                    if remaining
                        .get(..3)
                        .is_some_and(|pos| pos.iter().all(|v| v.parse::<i32>().is_ok())) =>
                {
                    3
                }
                NodeKind::Argument(
                    ArgumentType::String | ArgumentType::Player | ArgumentType::World,
                ) => 1,
                NodeKind::Argument(ArgumentType::GreedyString) => remaining.len(),
                _ => continue,
            };
            pending.push((index as u32, &remaining[consumed..]));
        }
    }
    false
}

type Work = Box<dyn FnOnce() + Send>;
#[derive(Default)]
struct AsyncQueue {
    closed: bool,
    serial: u64,
    jobs: BTreeMap<(Instant, u64), Work>,
    reserved: BTreeSet<u64>,
}

#[derive(Default)]
struct AsyncPool {
    queue: Arc<(Mutex<AsyncQueue>, Condvar)>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl AsyncPool {
    fn submit(&self, delay: Duration, work: Work) -> Result<(Instant, u64), Error> {
        let deadline = Instant::now()
            .checked_add(delay)
            .ok_or_else(|| invalid("async delay overflow"))?;
        let (queue, changed) = &*self.queue;
        let mut state = queue.lock().unwrap();
        let key = (deadline, self.next_serial(&mut state)?);
        state.jobs.insert(key, work);
        changed.notify_one();
        Ok(key)
    }

    fn next_serial(&self, state: &mut AsyncQueue) -> Result<u64, Error> {
        if state.closed || state.jobs.len() + state.reserved.len() >= 1024 {
            return Err(unavailable());
        }
        let mut workers = self.workers.lock().unwrap();
        if workers.is_empty() {
            for _ in 0..2 {
                let queue = self.queue.clone();
                match thread::Builder::new()
                    .name("rust-plugin-async".into())
                    .spawn(move || {
                        while let Some(work) = Self::next(&queue) {
                            work();
                        }
                    }) {
                    Ok(worker) => workers.push(worker),
                    Err(_) if workers.is_empty() => return Err(unavailable()),
                    Err(_) => break,
                }
            }
        }
        let serial = state.serial;
        state.serial = serial.checked_add(1).ok_or_else(unavailable)?;
        Ok(serial)
    }

    fn reserve_completion(&self) -> Result<u64, Error> {
        let mut queue = self.queue.0.lock().unwrap();
        let serial = self.next_serial(&mut queue)?;
        queue.reserved.insert(serial);
        Ok(serial)
    }

    fn complete(&self, serial: u64, work: Work) {
        let (queue, changed) = &*self.queue;
        let mut queue = queue.lock().unwrap();
        if queue.reserved.remove(&serial) {
            queue.jobs.insert((Instant::now(), serial), work);
            changed.notify_one();
        }
    }

    fn cancel_completion(&self, serial: u64) {
        let mut queue = self.queue.0.lock().unwrap();
        queue.reserved.remove(&serial);
        if let Some(key) = queue.jobs.keys().find(|key| key.1 == serial).copied() {
            queue.jobs.remove(&key);
        }
        self.queue.1.notify_one();
    }

    fn next((queue, changed): &(Mutex<AsyncQueue>, Condvar)) -> Option<Work> {
        let mut state = queue.lock().unwrap();
        while !state.closed {
            if let Some((&(deadline, _), _)) = state.jobs.first_key_value() {
                let delay = deadline.saturating_duration_since(Instant::now());
                if delay.is_zero() {
                    return state.jobs.pop_first().map(|(_, work)| work);
                }
                (state, _) = changed
                    .wait_timeout(state, delay.min(Duration::from_secs(3600)))
                    .unwrap();
            } else {
                state = changed.wait(state).unwrap();
            }
        }
        None
    }

    fn cancel(&self, key: (Instant, u64)) {
        self.queue.0.lock().unwrap().jobs.remove(&key);
        self.queue.1.notify_one();
    }

    fn close(&self) {
        {
            let mut state = self.queue.0.lock().unwrap();
            state.closed = true;
            state.jobs.clear();
            state.reserved.clear();
            self.queue.1.notify_all();
        }
        for worker in self.workers.lock().unwrap().drain(..) {
            let _ = worker.join();
        }
    }
}

enum Task {
    Pending(Job),
    PendingUnload { world: Uuid, save: bool, handler: u64 },
    Tick(TaskHandle),
    Async((Instant, u64)),
    Completion(u64),
}

struct Backend {
    name: String,
    live: Arc<LiveServer>,
    metadata: Arc<Vec<abi::types::PluginMeta>>,
    pub(super) hud: Arc<hud::HudState>,
    pub(super) menus: Arc<menus::MenuRegistry>,
    pool: Arc<AsyncPool>,
    store: Arc<OnceLock<Weak<Store>>>,
    registrations: Arc<Mutex<Registrations>>,
    enabled: Arc<AtomicBool>,
    next_task: u64,
    tasks: BTreeMap<u64, Task>,
    visible_player: Option<(Uuid, i32, Location)>,
    terrain_event: bool,
    shutdown_region: Option<Box<dyn Send>>,
}

impl Backend {
    /// Own registrations first, then enabled plugins' (via the manager).
    /// Unregistered nodes fall back to operator status.
    fn check_permission(&self, player: Uuid, node: &str) -> bool {
        let own = permission_default(&self.registrations.lock().unwrap().permissions, node);
        let default = own.or_else(|| {
            self.live
                .manager
                .get()
                .and_then(Weak::upgrade)
                .and_then(|manager| manager.registered_default(node))
        });
        permission_allows(default, self.live.is_op(player))
    }

    fn allocate_task(&mut self) -> Result<u64, Error> {
        if self.tasks.len() >= MAX_REGISTRATIONS || self.store.get().is_none() {
            return Err(unavailable());
        }
        let id = self.next_task;
        self.next_task = id.checked_add(1).ok_or_else(unavailable)?;
        Ok(id)
    }

    fn claim_task(store: &Weak<Store>, id: u64) -> bool {
        let Some(store) = store.upgrade() else {
            return false;
        };
        let mut store = store.lock();
        let backend = store.backend_mut();
        backend.enabled.load(Ordering::Acquire) && backend.tasks.remove(&id).is_some()
    }

    fn activate(&mut self) -> Result<(), Error> {
        for (id, task) in std::mem::take(&mut self.tasks) {
            match task {
                Task::Pending(job) => self.schedule(id, job)?,
                Task::PendingUnload { world, save, handler } => {
                    self.schedule_world_unload(id, world, save, handler)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn schedule(&mut self, id: u64, job: Job) -> Result<(), Error> {
        let store = self.store.get().unwrap().clone();
        let finished = job.schedule.period.is_none();
        let task = if job.schedule.owner == Owner::Async {
            Task::Async(self.pool.submit(
                Duration::from_millis(job.schedule.delay),
                Box::new(move || {
                    Self::run(&store, id, job.handler, finished, Some(job));
                }),
            )?)
        } else {
            let delay = i64::try_from(job.schedule.delay.max(1))
                .map_err(|_| invalid("tick delay overflow"))?;
            let period = job
                .schedule
                .period
                .map(i64::try_from)
                .transpose()
                .map_err(|_| invalid("tick period overflow"))?;
            let retired = {
                let store = store.clone();
                Box::new(move || {
                    if let Some(handler) = job.retired {
                        Self::run(&store, id, handler, true, None);
                    } else {
                        Self::claim_task(&store, id);
                    }
                }) as crate::entity::RetiredCallback
            };
            let handle = match job.schedule.owner {
                Owner::Global => self
                    .live
                    .worlds
                    .first()
                    .ok_or_else(unavailable)?
                    .access
                    .scheduler()
                    .schedule_global(delay, period, move |_, _| {
                        Self::run(&store, id, job.handler, finished, None);
                    }),
                Owner::Region(world, x, z) => {
                    if !(-1_875_000..1_875_000).contains(&x)
                        || !(-1_875_000..1_875_000).contains(&z)
                    {
                        return Err(invalid("chunk out of bounds"));
                    }
                    self.live.world(world)?.access.scheduler().schedule(
                        ChunkPos::new(x, z),
                        delay,
                        period,
                        move |_, _| {
                            Self::run(&store, id, job.handler, finished, None);
                        },
                    )
                }
                Owner::Entity(entity) => self
                    .live
                    .players
                    .get(uuid_bytes(entity))
                    .ok_or(Error::Retired)?
                    .add(
                        delay,
                        period,
                        move |_, _| Self::run(&store, id, job.handler, finished, None),
                        Some(retired),
                    ),
                Owner::Async => unreachable!(),
            }
            .map_err(|error| Error::Unavailable(format!("scheduler: {error:?}")))?;
            Task::Tick(handle)
        };
        self.tasks.insert(id, task);
        Ok(())
    }

    fn run(store: &Weak<Store>, id: u64, handler: u64, finished: bool, async_job: Option<Job>) {
        let Some(store) = store.upgrade() else { return };
        let mut store = store.lock();
        let backend = store.backend_mut();
        if !backend.enabled.load(Ordering::Acquire) || !backend.tasks.contains_key(&id) {
            return;
        }
        if finished {
            backend.tasks.remove(&id);
        }
        if let Err(error) = store.task(handler, finished) {
            eprintln!("[{}] task failed: {error:#}", store.backend_mut().name);
        }
        let backend = store.backend_mut();
        if let Some(mut job) = async_job
            && let Some(period) = job.schedule.period
            && let Some(Task::Async((deadline, _))) = backend.tasks.remove(&id)
        {
            let elapsed = deadline.elapsed();
            job.schedule.delay = u64::try_from(
                Duration::from_millis(period)
                    .saturating_sub(elapsed)
                    .as_millis(),
            )
            .unwrap_or(u64::MAX);
            if let Err(error) = backend.schedule(id, job) {
                eprintln!("[{}] async task reschedule failed: {error:?}", backend.name);
            }
        }
    }

    fn log(&self, level: &str, message: &str, fields: abi::logging::Fields) {
        println!(
            "[Rust plugin {}] [{level}] {message:?} {fields:?}",
            self.name
        );
    }
}

impl ServerBackend for Backend {
    fn enqueue(&mut self, job: Job) -> Result<u64, Error> {
        let id = self.allocate_task()?;
        if self.enabled.load(Ordering::Acquire) {
            self.schedule(id, job)?;
        } else {
            self.tasks.insert(id, Task::Pending(job));
        }
        Ok(id)
    }

    fn cancel(&mut self, id: u64) -> bool {
        match self.tasks.remove(&id) {
            Some(Task::Tick(handle)) => {
                handle.cancel();
                true
            }
            Some(Task::Async(key)) => {
                self.pool.cancel(key);
                true
            }
            Some(Task::Completion(serial)) => {
                self.pool.cancel_completion(serial);
                true
            }
            Some(Task::Pending(_) | Task::PendingUnload { .. }) => true,
            None => false,
        }
    }

    fn shutdown(&mut self) {
        drop(self.shutdown_region.take());
        self.enabled.store(false, Ordering::Release);
        for id in self.tasks.keys().copied().collect::<Vec<_>>() {
            self.cancel(id);
        }
        *self.registrations.lock().unwrap() = Registrations::default();
    }
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

fn unavailable() -> Error {
    Error::Unavailable("operation unavailable".into())
}

fn block_error(error: PluginBlockError) -> Error {
    match error {
        PluginBlockError::WrongOwner => Error::WrongRegion,
        PluginBlockError::Unavailable => unavailable(),
    }
}

fn resolve_block_state(
    registry: &crate::registry::RegistrySnapshot,
    state: abi::block::BlockState,
) -> Result<u32, Error> {
    let name = live_imports::identifier(state.material)?;
    let properties: Vec<_> = state
        .properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    if properties.is_empty() {
        registry.default_block_state(&name)
    } else {
        registry.block_state_id(&name, &properties)
    }
    .ok_or_else(|| invalid("unknown block state or invalid properties"))
}

fn text(spans: abi::text::TextComponent) -> String {
    text::to_plain(&spans)
}

fn plain(input: String) -> abi::text::TextComponent {
    vec![abi::text::Span {
        value: abi::text::Content::Plain(input),
        color: None,
        style: abi::text::Decorations::empty(),
        unset: abi::text::Decorations::empty(),
        click: None,
        hover: None,
    }]
}

impl abi::server::Host for Backend {
    fn name(&mut self) -> String {
        "Rustolia".into()
    }
    fn version(&mut self) -> String {
        env!("CARGO_PKG_VERSION").into()
    }
    fn minecraft_version(&mut self) -> String {
        "26.3".into()
    }
    fn online_players(&mut self) -> Vec<Uuid> {
        (self.live.snapshots)()
            .into_iter()
            .map(|player| uuid(player.uuid))
            .collect()
    }
    fn worlds(&mut self) -> Vec<Uuid> {
        self.live
            .worlds
            .iter()
            .filter(|w| w.access.is_mounted())
            .map(|w| LiveServer::world_id(&w.access))
            .collect()
    }
    fn broadcast(&mut self, message: abi::text::TextComponent) {
        let plain = text::to_plain(&message);
        let tag = text::to_nbt(&message);
        self.log("INFO", &plain, Vec::new());
        for player in (self.live.snapshots)() {
            let _ = live_imports::send_component(&self.live, player.id, &tag);
        }
    }
    fn dispatch_command(&mut self, _: String) -> Result<bool, Error> {
        Err(Error::Denied)
    }
    fn data_folder(&mut self) -> String {
        "/data".into()
    }
    fn plugin_list(&mut self) -> Vec<abi::types::PluginMeta> {
        self.metadata.as_ref().clone()
    }
}

impl abi::logging::Host for Backend {
    fn trace(&mut self, message: String, context: abi::logging::Fields) {
        self.log("TRACE", &message, context);
    }
    fn debug(&mut self, message: String, context: abi::logging::Fields) {
        self.log("DEBUG", &message, context);
    }
    fn info(&mut self, message: String, context: abi::logging::Fields) {
        self.log("INFO", &message, context);
    }
    fn warn(&mut self, message: String, context: abi::logging::Fields) {
        self.log("WARN", &message, context);
    }
    fn error(&mut self, message: String, context: abi::logging::Fields) {
        self.log("ERROR", &message, context);
    }
}

impl abi::text::Host for Backend {
    fn from_mini_message(&mut self, input: String) -> Result<abi::text::TextComponent, Error> {
        text::from_mini_message(&input)
    }
    fn to_mini_message(&mut self, value: abi::text::TextComponent) -> String {
        text::to_mini_message(&value)
    }
    fn from_json(&mut self, input: String) -> Result<abi::text::TextComponent, Error> {
        text::from_json(&input)
    }
    fn to_json(&mut self, value: abi::text::TextComponent) -> String {
        text::to_json(&value)
    }
}

impl abi::command::Host for Backend {
    fn register(&mut self, tree: Vec<Node>, handler: u64) -> Result<(), Error> {
        let Some(root) = tree.first() else {
            return Err(invalid("empty command tree"));
        };
        if root.parent.is_some()
            || !matches!(root.kind, NodeKind::Literal)
            || tree.len() > MAX_REGISTRATIONS
            || tree.iter().enumerate().any(|(i, node)| {
                node.name.is_empty()
                    || node.name.len() > 64
                    || !node
                        .name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                    || (i > 0 && node.parent.is_none_or(|parent| parent as usize >= i))
            })
        {
            return Err(invalid("invalid command tree"));
        }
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
            return Err(invalid("reserved command label"));
        }
        let mut registrations = self.registrations.lock().unwrap();
        if registrations.commands.len() >= MAX_REGISTRATIONS
            || registrations.commands.contains_key(&label)
        {
            return Err(invalid("duplicate command or too many commands"));
        }
        registrations.commands.insert(label, (tree, handler));
        Ok(())
    }
}

impl abi::events::Host for Backend {
    fn listen(
        &mut self,
        kind: EventKind,
        priority: abi::events::EventPriority,
        ignore_cancelled: bool,
        handler: u64,
    ) -> Result<(), Error> {
        let mut registrations = self.registrations.lock().unwrap();
        if registrations.listeners.len() >= MAX_REGISTRATIONS {
            return Err(unavailable());
        }
        registrations.listeners.push((
            kind,
            Subscription {
                target: (),
                priority,
                ignore_cancelled,
                handler,
            },
        ));
        Ok(())
    }
}

impl abi::permissions::Host for Backend {
    fn has_permission(&mut self, player: Uuid, node: String) -> bool {
        self.check_permission(player, &node)
    }
    fn is_op(&mut self, player: Uuid) -> bool {
        self.live.is_op(player)
    }
    fn register(
        &mut self,
        node: String,
        default_value: abi::permissions::PermissionDefault,
    ) -> Result<(), Error> {
        register_permission(
            &mut self.registrations.lock().unwrap().permissions,
            &node,
            default_value,
        )
    }
}

fn key_string(key: NamespacedKey) -> Result<String, Error> {
    if key.namespace.len() + key.key.len() > 256 {
        return Err(invalid("persistent data key too long"));
    }
    rustolia_plugin_api::pdc::NamespacedKey::new(&key.namespace, &key.key)
        .map(|key| format!("{}:{}", key.namespace, key.key))
        .map_err(|_| invalid("invalid persistent data key"))
}

fn read_pdc_value(tag: &Tag) -> Result<abi::pdc::Value, Error> {
    use abi::pdc::Value;
    Ok(match tag {
        Tag::Byte(v) => Value::Byte(*v),
        Tag::Short(v) => Value::Short(*v),
        Tag::Int(v) => Value::Int(*v),
        Tag::Long(v) => Value::Long(*v),
        Tag::Float(v) => Value::Float(f32::from_bits(*v)),
        Tag::Double(v) => Value::Double(f64::from_bits(*v)),
        Tag::String(v) => Value::String(v.to_string_lossy()),
        Tag::ByteArray(v) => Value::ByteArray(v.clone()),
        Tag::IntArray(v) => Value::IntArray(v.clone()),
        Tag::LongArray(v) => Value::LongArray(v.clone()),
        Tag::Compound(v) => Value::CompoundNbt(nbt::write_file(v).map_err(|_| unavailable())?),
        _ => return Err(invalid("unsupported persistent data type")),
    })
}

fn write_pdc_value(value: abi::pdc::Value) -> Result<Tag, Error> {
    use abi::pdc::Value;
    Ok(match value {
        Value::Byte(v) => Tag::Byte(v),
        Value::Short(v) => Tag::Short(v),
        Value::Int(v) => Tag::Int(v),
        Value::Long(v) => Tag::Long(v),
        Value::Float(v) => Tag::Float(v.to_bits()),
        Value::Double(v) => Tag::Double(v.to_bits()),
        Value::String(v) if v.len() <= 8192 => Tag::String(v.into()),
        Value::ByteArray(v) if v.len() <= 8192 => Tag::ByteArray(v),
        Value::IntArray(v) if v.len() <= 2048 => Tag::IntArray(v),
        Value::LongArray(v) if v.len() <= 1024 => Tag::LongArray(v),
        Value::CompoundNbt(v) if v.len() <= 8192 => Tag::Compound(
            nbt::read_file(&v, nbt::Limits::default()).map_err(|_| invalid("invalid NBT"))?,
        ),
        _ => return Err(invalid("persistent data value too large")),
    })
}

impl abi::pdc::Host for Backend {
    fn chunk(&mut self, world: Uuid, x: i32, z: i32) -> Result<u64, Error> {
        let pos = ChunkPos::new(x, z);
        let access = &self.live.world(world)?.access;
        if !access.scheduler().owns(pos) {
            return Err(Error::WrongRegion);
        }
        access
            .plugin_chunk_persistent_data(pos, None)
            .map_err(block_error)?;
        let index = self
            .live
            .worlds
            .iter()
            .position(|candidate| std::ptr::eq(&candidate.access, access))
            .ok_or(Error::Retired)?;
        live_imports::chunk_pdc_handle(index, pos)
    }

    fn get(&mut self, id: u64, key: NamespacedKey) -> Result<Option<abi::pdc::Value>, Error> {
        let key = key_string(key)?;
        self.pdc(id)?.1.get(&key).map(read_pdc_value).transpose()
    }

    fn set(&mut self, id: u64, key: NamespacedKey, value: abi::pdc::Value) -> Result<(), Error> {
        let key = key_string(key)?;
        let (target, mut data) = self.pdc(id)?;
        let tag = write_pdc_value(value)?;
        if data.len() >= MAX_REGISTRATIONS && data.get(&key).is_none() {
            return Err(unavailable());
        }
        data.insert(key, tag);
        target.write(data)
    }

    fn has(&mut self, id: u64, key: NamespacedKey) -> Result<bool, Error> {
        Ok(self.pdc(id)?.1.get(&key_string(key)?).is_some())
    }

    fn remove(&mut self, id: u64, key: NamespacedKey) -> Result<(), Error> {
        let key = key_string(key)?;
        let (target, mut data) = self.pdc(id)?;
        data.remove(&key);
        target.write(data)
    }

    fn keys(&mut self, id: u64) -> Result<Vec<NamespacedKey>, Error> {
        Ok(self
            .pdc(id)?
            .1
            .iter()
            .filter_map(|(name, _)| {
                let name = name.to_string_lossy();
                let (namespace, key) = name.split_once(':')?;
                Some(NamespacedKey {
                    namespace: namespace.into(),
                    key: key.into(),
                })
            })
            .collect())
    }
}

impl abi::types::Host for Backend {}
impl abi::block::Host for Backend {}
impl abi::item::Host for Backend {}

impl abi::world::Host for Backend {
    fn info(&mut self, id: Uuid) -> Result<abi::world::WorldInfo, Error> {
        use crate::properties::Difficulty;
        let world = self.live.world(id)?;
        let game_time = world.rules.game_time().ok_or_else(unavailable)?;
        let boundary = (world.border)(game_time).ok_or_else(unavailable)?;
        let weather = world.rules.weather().ok_or_else(unavailable)?;
        let rules = world.rules.read().ok_or_else(unavailable)?;
        let level = match world.rules.difficulty().ok_or_else(unavailable)? {
            Difficulty::Peaceful => abi::types::Difficulty::Peaceful,
            Difficulty::Easy => abi::types::Difficulty::Easy,
            Difficulty::Normal => abi::types::Difficulty::Normal,
            Difficulty::Hard => abi::types::Difficulty::Hard,
        };
        Ok(abi::world::WorldInfo {
            name: world.name.clone(),
            id,
            dimension: NamespacedKey {
                namespace: "minecraft".into(),
                key: world
                    .access
                    .dimension()
                    .id()
                    .trim_start_matches("minecraft:")
                    .into(),
            },
            seed: world.access.seed().unwrap_or_default(),
            time: game_time as u64,
            climate: if weather.thundering {
                abi::world::Weather::Thunder
            } else if weather.raining {
                abi::world::Weather::Rain
            } else {
                abi::world::Weather::Clear
            },
            boundary: abi::world::Border {
                x: boundary.center_x,
                z: boundary.center_z,
                diameter: boundary.size,
            },
            rules: crate::gamerules::Rule::ALL
                .iter()
                .map(|&rule| (rule.identifier().into(), rules.get(rule).to_string()))
                .collect(),
            level,
        })
    }
    fn get_block(
        &mut self,
        id: Uuid,
        pos: abi::types::BlockPos,
    ) -> Result<abi::block::BlockState, Error> {
        let world = &self.live.world(id)?.access;
        let chunk = ChunkPos::new(pos.x >> 4, pos.z >> 4);
        if !world.scheduler().owns(chunk) {
            return Err(Error::WrongRegion);
        }
        let data = world.owned_chunk(chunk).ok_or_else(unavailable)?;
        let block = data.block(pos.x, pos.y, pos.z).ok_or_else(unavailable)?;
        Ok(live_imports::block_state([pos.x, pos.y, pos.z], block))
    }
    fn set_block(
        &mut self,
        id: Uuid,
        state: abi::block::BlockState,
        physics: bool,
    ) -> Result<(), Error> {
        if !physics {
            return self.live.set_block(id, state, false);
        }
        let world = &self.live.world(id)?.access;
        let abi::types::BlockPos { x, y, z } = state.pos;
        if !world.scheduler().owns(ChunkPos::new(x >> 4, z >> 4)) {
            return Err(Error::WrongRegion);
        }
        let state_id = resolve_block_state(&self.live.registry, state)?;
        world
            .plugin_set_block_with_physics([x, y, z], state_id, physics)
            .map_err(block_error)?;
        Ok(())
    }
    fn set_blocks(
        &mut self,
        id: Uuid,
        states: Vec<abi::block::BlockState>,
        physics: bool,
    ) -> Result<u32, Error> {
        if states.len() > 4096 {
            return Err(invalid("block batch exceeds 4096 entries"));
        }
        let world = &self.live.world(id)?.access;
        let scheduler = world.scheduler();
        if states
            .iter()
            .any(|state| !scheduler.owns(ChunkPos::new(state.pos.x >> 4, state.pos.z >> 4)))
        {
            return Err(Error::WrongRegion);
        }
        let mut edits = Vec::with_capacity(states.len());
        for state in states {
            let abi::types::BlockPos { x, y, z } = state.pos;
            if !(-30_000_000..30_000_000).contains(&x)
                || !(-30_000_000..30_000_000).contains(&z)
                || !world.dimension().build_range().contains(&y)
            {
                return Err(invalid("block position out of bounds"));
            }
            let chunk = world
                .owned_chunk(ChunkPos::new(x >> 4, z >> 4))
                .ok_or_else(unavailable)?;
            chunk.block(x, y, z).ok_or_else(unavailable)?;
            let state_id = resolve_block_state(&self.live.registry, state)?;
            edits.push(([x, y, z], state_id));
        }

        let mut applied = 0;
        for (pos, state) in edits {
            match world.plugin_set_block_with_physics(pos, state, physics) {
                Ok(true) => applied += 1,
                Ok(false) => {}
                Err(PluginBlockError::Unavailable) if applied > 0 => return Ok(applied),
                Err(error) => return Err(block_error(error)),
            }
        }
        Ok(applied)
    }
    fn get_highest_block_y(&mut self, id: Uuid, x: i32, z: i32) -> Result<i32, Error> {
        self.live
            .world(id)?
            .access
            .plugin_highest_block_y(x, z)
            .map_err(block_error)
    }
    fn spawn_entity(&mut self, id: Uuid, pos: Vector3, kind: NamespacedKey) -> Result<Uuid, Error> {
        let world = &self.live.world(id)?.access;
        let pos = live_imports::owned_position(world, pos)?;
        if self.terrain_event {
            return Err(Error::Unavailable(
                "cannot spawn during a gameplay callback".into(),
            ));
        }
        let kind = live_imports::identifier(kind)?;
        let entity = world
            .plugin_spawn_entity(&kind, pos, 0., 0.)
            .map_err(block_error)?;
        live_imports::spawned_uuid(world, entity)
    }
    fn drop_item(
        &mut self,
        id: Uuid,
        pos: Vector3,
        stack: abi::item::ItemStack,
    ) -> Result<Uuid, Error> {
        let world = &self.live.world(id)?.access;
        let pos = live_imports::owned_position(world, pos)?;
        if self.terrain_event {
            return Err(Error::Unavailable(
                "cannot drop during a gameplay callback".into(),
            ));
        }
        let item = live_imports::item_from_abi(&self.live.registry, stack)?;
        let entity = world
            .plugin_drop_item(pos, item, false)
            .map_err(block_error)?;
        live_imports::spawned_uuid(world, entity)
    }
    fn play_sound(
        &mut self,
        id: Uuid,
        pos: Vector3,
        sound: NamespacedKey,
        volume: f32,
        pitch: f32,
    ) -> Result<(), Error> {
        if !volume.is_finite() || volume < 0. || !pitch.is_finite() || pitch < 0. {
            return Err(invalid("invalid sound volume or pitch"));
        }
        let world = &self.live.world(id)?.access;
        let pos = live_imports::owned_position(world, pos)?;
        let key = live_imports::identifier(sound)?;
        let registered = self.live.registry.id("minecraft:sound_event", &key);
        self.live.visit_effect_recipients(
            world.dimension(),
            pos,
            16. * f64::from(volume.max(1.)),
            |player| {
                self.live.players.client_feedback(
                    player,
                    crate::play::ClientFeedback::Sound {
                        key: key.clone(),
                        registered,
                        category: 0,
                        pos,
                        entity: None,
                        volume,
                        pitch,
                        seed: 0,
                    },
                )
            },
        )
    }

    fn spawn_particle(
        &mut self,
        id: Uuid,
        pos: Vector3,
        kind: NamespacedKey,
        count: u32,
    ) -> Result<(), Error> {
        self.spawn_particle_styled(
            id,
            pos,
            kind,
            count,
            abi::world::ParticleOptions {
                offset: Vector3 {
                    x: 0.,
                    y: 0.,
                    z: 0.,
                },
                speed: 0.,
                color: None,
                scale: None,
                block: None,
                item: None,
            },
        )
    }

    fn spawn_particle_styled(
        &mut self,
        id: Uuid,
        pos: Vector3,
        kind: NamespacedKey,
        count: u32,
        options: abi::world::ParticleOptions,
    ) -> Result<(), Error> {
        use crate::protocol::{particle, put_varint};

        let offset = [options.offset.x, options.offset.y, options.offset.z].map(|v| v as f32);
        if !offset.into_iter().all(f32::is_finite)
            || !options.speed.is_finite()
            || options.speed < 0.
            || count > 1000
        {
            return Err(invalid("invalid particle offset, speed or count"));
        }
        let world = &self.live.world(id)?.access;
        let pos = live_imports::owned_position(world, pos)?;
        let key = live_imports::identifier(kind)?;
        let mut fields = Compound::new();
        if let Some(color) = options.color {
            let color = if key == "minecraft:dust" {
                color & 0x00ff_ffff
            } else {
                color
            };
            fields.insert("color", Tag::Int(color as i32));
        }
        if let Some(scale) = options.scale {
            if !scale.is_finite() || scale <= 0. {
                return Err(invalid("invalid particle scale"));
            }
            fields.insert("scale", Tag::Float(scale.to_bits()));
        } else if key == "minecraft:dust" {
            fields.insert("scale", Tag::Float(1_f32.to_bits()));
        }
        if let Some(block) = options.block {
            fields.insert(
                "block_state",
                Tag::String(live_imports::identifier(block)?.into()),
            );
        }
        if let Some(item) = options.item {
            fields.insert("item", Tag::String(live_imports::identifier(item)?.into()));
        }
        let payload = particle::options(&self.live.registry, &key, &fields)
            .ok_or_else(|| invalid("unknown particle or invalid particle options"))?;
        if count == 0 {
            return Ok(());
        }
        let [x, y, z] = offset;
        let speed = options.speed;
        let packet = particle::packet(
            payload,
            false,
            pos,
            [x, y, z, speed, speed, speed],
            count as usize,
        );
        let mut bytes = Vec::with_capacity(packet.payload.len() + 5);
        put_varint(&mut bytes, packet.id as usize);
        bytes.extend(packet.payload);
        self.live
            .visit_effect_recipients(world.dimension(), pos, 32., |player| {
                self.live.players.send_virtual_packet(player, &bytes)
            })
    }
}

impl LiveServer {
    fn visit_effect_recipients(
        &self,
        dimension: BuiltinDimension,
        origin: [f64; 3],
        range: f64,
        send: impl Fn(i32) -> bool,
    ) -> Result<(), Error> {
        let mut failed = false;
        for player in (self.snapshots)() {
            if player.dimension != dimension
                || self.players.plugin_player_uuid(player.id) != Some(player.uuid)
            {
                continue;
            }
            let Some(state) = self.players.state(player.id) else {
                continue;
            };
            let distance_squared = state
                .location
                .pos
                .into_iter()
                .zip(origin)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>();
            if state.dimension == dimension && distance_squared <= range * range && !send(player.id)
            {
                failed = true;
            }
        }
        if failed { Err(unavailable()) } else { Ok(()) }
    }
}

/// Keep JVM console input in the launcher while a WASM host is active in the
/// child. Only the dedicated launcher that owns stdin can reach this bridge.
pub fn run_mixed_console(mut command: std::process::Command) -> io::Result<()> {
    use std::{
        io::{BufRead, BufReader, Write},
        net::{Ipv4Addr, TcpListener},
        process::Stdio,
    };

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let mut token = [0; 16];
    getrandom::fill(&mut token).map_err(io::Error::other)?;
    let token = format!("{:032x}", u128::from_be_bytes(token));
    let mut child = command
        .env(
            "RUSTOLIA_WASM_CONSOLE_ADDR",
            listener.local_addr()?.to_string(),
        )
        .env("RUSTOLIA_WASM_CONSOLE_TOKEN", &token)
        .stdin(Stdio::piped())
        .spawn()?;
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    let signals = stdin.clone();
    if let Err(error) = ctrlc::set_handler(move || {
        if let Some(mut pipe) = signals.lock().unwrap().take() {
            let _ = writeln!(pipe, "stop");
        }
    }) {
        stdin.lock().unwrap().take();
        let _ = child.wait();
        return Err(io::Error::other(error));
    }

    thread::spawn(move || {
        let forward = || -> io::Result<()> {
            let mut bridge = loop {
                let (socket, _) = listener.accept()?;
                socket.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut bridge = BufReader::new(socket);
                let mut handshake = String::new();
                if std::io::Read::take(&mut bridge, 40)
                    .read_line(&mut handshake)
                    .is_ok()
                    && handshake.trim_end() == token
                {
                    bridge
                        .get_ref()
                        .set_read_timeout(Some(Duration::from_secs(30)))?;
                    bridge
                        .get_ref()
                        .set_write_timeout(Some(Duration::from_secs(30)))?;
                    break bridge;
                }
            };
            drop(listener);
            for line in io::stdin().lock().lines() {
                let line = line?;
                writeln!(bridge.get_mut(), "{line}")?;
                let mut response = String::new();
                if bridge.read_line(&mut response)? == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "plugin console bridge closed",
                    ));
                }
                if let Some(line) = serde_json::from_str::<Option<String>>(&response)? {
                    let mut stdin = stdin.lock().unwrap();
                    let Some(child) = stdin.as_mut() else { break };
                    writeln!(child, "{line}")?;
                }
            }
            Ok(())
        };
        if let Err(error) = forward() {
            eprintln!("Rust plugin console bridge: {error}");
        }
        stdin.lock().unwrap().take();
    });

    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Plugin sidecar exited with {status}"
        )))
    }
}

impl WasmPluginManager {
    pub(crate) fn serve_mixed_console(self: &Arc<Self>) -> io::Result<()> {
        use std::{
            io::{BufRead, BufReader, Write},
            net::{SocketAddr, TcpStream},
        };

        let (Ok(addr), Ok(token)) = (
            std::env::var("RUSTOLIA_WASM_CONSOLE_ADDR"),
            std::env::var("RUSTOLIA_WASM_CONSOLE_TOKEN"),
        ) else {
            return Ok(());
        };
        let addr: SocketAddr = addr
            .parse()
            .map_err(|_| io::Error::other("invalid plugin console address"))?;
        if !addr.ip().is_loopback() {
            return Err(io::Error::other("plugin console address must be loopback"));
        }
        let mut socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
        writeln!(socket, "{token}")?;
        let plugins = Arc::downgrade(self);
        thread::Builder::new()
            .name("rust-plugin-console".into())
            .spawn(move || {
                let mut input = BufReader::new(socket);
                let mut line = String::new();
                loop {
                    line.clear();
                    match input.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let Some(plugins) = plugins.upgrade() else {
                        break;
                    };
                    let edited = plugins.console_event(line.trim_end());
                    let forward = edited.filter(|line| {
                        let body = line.trim().trim_start_matches('/');
                        if matches!(
                            body.to_ascii_lowercase().as_str(),
                            "plugins" | "pl" | "bukkit:plugins" | "bukkit:pl"
                        ) {
                            println!("{}", plugins.listing());
                            true
                        } else {
                            !plugins.console_command(body)
                        }
                    });
                    let output = input.get_mut();
                    if serde_json::to_writer(&mut *output, &forward).is_err()
                        || writeln!(output).is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(())
    }
}

#[cfg(test)]
mod permission_and_lock_tests {
    use super::*;
    use abi::permissions::PermissionDefault as D;
    use std::sync::mpsc;

    fn lookup(map: &BTreeMap<String, D>) -> impl Fn(&str) -> Option<D> + '_ {
        |node| permission_default(map, node)
    }

    #[test]
    fn register_validates_nodes() {
        let mut map = BTreeMap::new();
        assert!(register_permission(&mut map, "Plugin.Use", D::Everyone).is_ok());
        assert!(map.contains_key("plugin.use"));
        for bad in ["", "has space", "ctl\u{1}", "naïve", &"a".repeat(129)] {
            assert!(
                register_permission(&mut map, bad, D::Op).is_err(),
                "{bad:?}"
            );
        }
        assert!(register_permission(&mut map, &"a".repeat(128), D::Op).is_ok());
        for i in map.len()..MAX_PERMISSIONS {
            register_permission(&mut map, &format!("n{i}"), D::Op).unwrap();
        }
        assert!(register_permission(&mut map, "overflow", D::Op).is_err());
        // Re-registering an existing node is still allowed at the cap.
        assert!(register_permission(&mut map, "plugin.use", D::Nobody).is_ok());
    }

    #[test]
    fn defaults_resolve_for_ops_and_players() {
        for (default, op, player) in [
            (Some(D::Everyone), true, true),
            (Some(D::Op), true, false),
            (Some(D::NonOp), false, true),
            (Some(D::Nobody), false, false),
            (None, true, false),
        ] {
            assert_eq!(permission_allows(default, true), op, "{default:?}");
            assert_eq!(permission_allows(default, false), player, "{default:?}");
        }
    }

    #[test]
    fn wildcards_and_command_authorization() {
        let mut map = BTreeMap::new();
        register_permission(&mut map, "shop.*", D::Everyone).unwrap();
        register_permission(&mut map, "shop.admin", D::Op).unwrap();
        register_permission(&mut map, "locked", D::Nobody).unwrap();
        assert_eq!(permission_default(&map, "SHOP.buy.bulk"), Some(D::Everyone));
        assert_eq!(permission_default(&map, "shop.admin"), Some(D::Op));
        assert_eq!(permission_default(&map, "other"), None);
        register_permission(&mut map, "*", D::NonOp).unwrap();
        assert_eq!(permission_default(&map, "other"), Some(D::NonOp));

        let auth = |node, op| node_authorized(node, op, lookup(&map));
        assert!(auth(None, Some(false)));
        assert!(auth(Some("locked"), None), "console bypasses nodes");
        assert!(auth(Some("shop.buy"), Some(false)));
        assert!(!auth(Some("shop.admin"), Some(false)));
        assert!(auth(Some("shop.admin"), Some(true)));
        assert!(!auth(Some("locked"), Some(true)));
        // Unregistered nodes fall back to operator status.
        let empty = BTreeMap::new();
        assert!(!node_authorized(Some("x"), Some(false), lookup(&empty)));
        assert!(node_authorized(Some("x"), Some(true), lookup(&empty)));
    }

    #[test]
    fn store_lock_waits_for_a_concurrent_holder() {
        let lock = Arc::new(StoreLock::new(0u32));
        let (held, ready) = mpsc::channel();
        let holder = {
            let lock = lock.clone();
            thread::spawn(move || {
                let mut guard = lock.lock();
                *guard += 1;
                held.send(()).unwrap();
                thread::sleep(Duration::from_millis(5));
            })
        };
        ready.recv().unwrap();
        let mut guard = lock
            .lock_timeout(Duration::from_secs(5))
            .expect("event must not be dropped");
        *guard += 1;
        drop(guard);
        holder.join().unwrap();
        assert_eq!(*lock.lock(), 2);
    }

    #[test]
    fn store_lock_detects_reentrancy_and_times_out() {
        let lock = Arc::new(StoreLock::new(()));
        {
            let _guard = lock.lock();
            assert!(lock.held_by_current_thread());
            let start = Instant::now();
            assert!(lock.lock_timeout(Duration::from_secs(5)).is_none());
            assert!(start.elapsed() < Duration::from_secs(1), "no waiting");
        }
        assert!(!lock.held_by_current_thread());

        let (held, ready) = mpsc::channel();
        let (done, finish) = mpsc::channel::<()>();
        let holder = {
            let lock = lock.clone();
            thread::spawn(move || {
                let _guard = lock.lock();
                held.send(()).unwrap();
                let _ = finish.recv();
            })
        };
        ready.recv().unwrap();
        let start = Instant::now();
        assert!(lock.lock_timeout(Duration::from_millis(20)).is_none());
        assert!(start.elapsed() < Duration::from_secs(5), "wait is bounded");
        done.send(()).unwrap();
        holder.join().unwrap();
        assert!(lock.lock_timeout(Duration::from_millis(20)).is_some());
    }

    #[test]
    fn store_lock_releases_after_a_panic() {
        let lock = Arc::new(StoreLock::new(()));
        let panicking = {
            let lock = lock.clone();
            thread::spawn(move || {
                let _guard = lock.lock();
                panic!("plugin panic");
            })
        };
        assert!(panicking.join().is_err());
        assert!(lock.lock_timeout(Duration::from_millis(50)).is_some());
        assert!(!lock.held_by_current_thread());
    }
}
