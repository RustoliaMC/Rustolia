//! Service boundaries between management RPC and the running server.
//!
//! Global RPC work uses the global tick scheduler. Player disconnects and
//! messages delegate to the player service so it can use the owning region.

use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use super::api::PlayerDto;
use super::errors::RpcError;
use super::methods::{ClientInfo, GameRuleUpdate, IpBanDto, Message, OperatorDto, UserBanDto};
use crate::gamerules::{GameRules, Rule, Value as RuleValue};

pub type GlobalTask = Box<dyn FnOnce() + Send + 'static>;

pub trait MinecraftExecutorService: Send + Sync {
    fn schedule_to_or_execute(&self, task: GlobalTask) -> Result<(), RpcError>;
}

pub struct MinecraftExecutorServiceImpl {
    is_global_tick_thread: Box<dyn Fn() -> bool + Send + Sync>,
    schedule_global: Box<dyn Fn(GlobalTask) -> Result<(), RpcError> + Send + Sync>,
}

impl MinecraftExecutorServiceImpl {
    pub fn new(
        is_global_tick_thread: impl Fn() -> bool + Send + Sync + 'static,
        schedule_global: impl Fn(GlobalTask) -> Result<(), RpcError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            is_global_tick_thread: Box::new(is_global_tick_thread),
            schedule_global: Box::new(schedule_global),
        }
    }
}

impl MinecraftExecutorService for MinecraftExecutorServiceImpl {
    fn schedule_to_or_execute(&self, task: GlobalTask) -> Result<(), RpcError> {
        if (self.is_global_tick_thread)() {
            task();
            Ok(())
        } else {
            (self.schedule_global)(task)
        }
    }
}

pub struct MinecraftApi {
    pub allow_list: Arc<dyn MinecraftAllowListService>,
    pub ban_list: Arc<dyn MinecraftBanListService>,
    pub player_list: Arc<dyn MinecraftPlayerListService>,
    pub game_rules: Arc<dyn MinecraftGameRuleService>,
    pub operators: Arc<dyn MinecraftOperatorListService>,
    pub settings: Arc<dyn MinecraftServerSettingsService>,
    pub server_state: Arc<dyn MinecraftServerStateService>,
    pub executor: Arc<dyn MinecraftExecutorService>,
    initialized: AtomicBool,
    heartbeat: Mutex<(i32, Option<Instant>)>,
}

pub struct Services {
    pub allow_list: Arc<dyn MinecraftAllowListService>,
    pub ban_list: Arc<dyn MinecraftBanListService>,
    pub player_list: Arc<dyn MinecraftPlayerListService>,
    pub game_rules: Arc<dyn MinecraftGameRuleService>,
    pub operators: Arc<dyn MinecraftOperatorListService>,
    pub settings: Arc<dyn MinecraftServerSettingsService>,
    pub server_state: Arc<dyn MinecraftServerStateService>,
}

impl MinecraftApi {
    pub fn new(services: Services, executor: Arc<dyn MinecraftExecutorService>) -> Self {
        Self {
            allow_list: services.allow_list,
            ban_list: services.ban_list,
            player_list: services.player_list,
            game_rules: services.game_rules,
            operators: services.operators,
            settings: services.settings,
            server_state: services.server_state,
            executor,
            initialized: AtomicBool::new(false),
            heartbeat: Mutex::default(),
        }
    }

    pub fn in_memory(executor: Arc<dyn MinecraftExecutorService>) -> Self {
        Self::new(
            Services {
                allow_list: Arc::new(MinecraftAllowListServiceImpl::default()),
                ban_list: Arc::new(MinecraftBanListServiceImpl::default()),
                player_list: Arc::new(MinecraftPlayerListServiceImpl::default()),
                game_rules: Arc::new(MinecraftGameRuleServiceImpl::default()),
                operators: Arc::new(MinecraftOperatorListServiceImpl::default()),
                settings: Arc::new(MinecraftServerSettingsServiceImpl::default()),
                server_state: Arc::new(MinecraftServerStateServiceImpl::default()),
            },
            executor,
        )
    }

    pub fn set_initialized(&self, initialized: bool) {
        self.initialized.store(initialized, Ordering::Release);
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    pub fn set_heartbeat_interval(&self, seconds: i32) {
        *self.heartbeat.lock().unwrap() = (
            seconds,
            (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds as u64)),
        );
    }

    pub fn heartbeat_interval(&self) -> i32 {
        self.heartbeat.lock().unwrap().0
    }

    pub(super) fn heartbeat_due(&self, now: Instant) -> bool {
        let mut heartbeat = self.heartbeat.lock().unwrap();
        if let Some(deadline) = heartbeat.1
            && deadline <= now
        {
            heartbeat.1 = Some(deadline + Duration::from_secs(heartbeat.0 as u64));
            return true;
        }
        false
    }

    pub fn submit<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<mpsc::Receiver<T>, RpcError> {
        let (tx, rx) = mpsc::channel();
        self.executor.schedule_to_or_execute(Box::new(move || {
            let _ = tx.send(task());
        }))?;
        Ok(rx)
    }
}

pub trait ListStore<E>: Send + Sync {
    fn entries(&self) -> Vec<E>;
    fn add(&self, entry: E, client: ClientInfo);
    fn remove(&self, key: &str, client: ClientInfo);
    fn clear(&self, client: ClientInfo);
}

pub trait MinecraftAllowListService: ListStore<PlayerDto> {}
pub trait MinecraftOperatorListService: ListStore<OperatorDto> {}

pub trait MinecraftBanListService: Send + Sync {
    fn user_bans(&self) -> &dyn ListStore<UserBanDto>;
    fn ip_bans(&self) -> &dyn ListStore<IpBanDto>;
}

struct EntryList<E>(Mutex<BTreeMap<String, E>>);

impl<E> Default for EntryList<E> {
    fn default() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }
}

pub(super) fn player_key(player: &PlayerDto) -> &str {
    player
        .id
        .as_deref()
        .or(player.name.as_deref())
        .unwrap_or_default()
}

trait EntryKey {
    fn key(&self) -> &str;

    fn expires(&self) -> Option<&str> {
        None
    }
}

impl EntryKey for PlayerDto {
    fn key(&self) -> &str {
        player_key(self)
    }
}

impl EntryKey for OperatorDto {
    fn key(&self) -> &str {
        player_key(&self.player)
    }
}

impl EntryKey for UserBanDto {
    fn key(&self) -> &str {
        player_key(&self.player)
    }

    fn expires(&self) -> Option<&str> {
        self.expires.as_deref()
    }
}

impl EntryKey for IpBanDto {
    fn key(&self) -> &str {
        &self.ip
    }

    fn expires(&self) -> Option<&str> {
        self.expires.as_deref()
    }
}

impl<E: Clone + EntryKey + Send> ListStore<E> for EntryList<E> {
    fn entries(&self) -> Vec<E> {
        self.0.lock().unwrap().values().cloned().collect()
    }

    fn add(&self, entry: E, _client: ClientInfo) {
        let mut entries = self.0.lock().unwrap();
        entries.insert(entry.key().into(), entry);
        let now = SystemTime::now();
        entries.retain(|_, entry| {
            !entry
                .expires()
                .is_some_and(|date| super::instant::expired(date, now))
        });
    }

    fn remove(&self, key: &str, _client: ClientInfo) {
        let mut entries = self.0.lock().unwrap();
        if entries.remove(key).is_some() {
            let now = SystemTime::now();
            entries.retain(|_, entry| {
                !entry
                    .expires()
                    .is_some_and(|date| super::instant::expired(date, now))
            });
        }
    }

    fn clear(&self, _client: ClientInfo) {
        self.0.lock().unwrap().clear();
    }
}

macro_rules! memory_list {
    ($implementation:ident, $service:ident, $entry:ty) => {
        #[derive(Default)]
        pub struct $implementation(EntryList<$entry>);

        impl ListStore<$entry> for $implementation {
            fn entries(&self) -> Vec<$entry> {
                self.0.entries()
            }
            fn add(&self, entry: $entry, client: ClientInfo) {
                self.0.add(entry, client);
            }
            fn remove(&self, key: &str, client: ClientInfo) {
                self.0.remove(key, client);
            }
            fn clear(&self, client: ClientInfo) {
                self.0.clear(client);
            }
        }

        impl $service for $implementation {}
    };
}

memory_list!(
    MinecraftAllowListServiceImpl,
    MinecraftAllowListService,
    PlayerDto
);
memory_list!(
    MinecraftOperatorListServiceImpl,
    MinecraftOperatorListService,
    OperatorDto
);

#[derive(Default)]
pub struct MinecraftBanListServiceImpl {
    users: EntryList<UserBanDto>,
    addresses: EntryList<IpBanDto>,
}

impl MinecraftBanListService for MinecraftBanListServiceImpl {
    fn user_bans(&self) -> &dyn ListStore<UserBanDto> {
        &self.users
    }
    fn ip_bans(&self) -> &dyn ListStore<IpBanDto> {
        &self.addresses
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectedPlayer {
    pub profile: PlayerDto,
    pub address: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisconnectCause {
    Kicked,
    Banned,
    IpBanned,
    Allowlist,
}

pub trait MinecraftPlayerListService: Send + Sync {
    fn players(&self) -> Vec<ConnectedPlayer>;
    fn resolve_user(&self, selector: &PlayerDto) -> Option<PlayerDto>;

    fn allowlist_kick_message(&self) -> Message {
        Message {
            literal: Some("You are not whitelisted on this server!".into()),
            ..Message::default()
        }
    }

    fn player(&self, selector: &PlayerDto) -> Option<ConnectedPlayer> {
        self.players()
            .into_iter()
            .find(|player| player_matches(&player.profile, selector))
    }

    fn disconnect(
        &self,
        player: &ConnectedPlayer,
        message: Message,
        cause: DisconnectCause,
        client: ClientInfo,
    );
    fn send_system_message(&self, player: &ConnectedPlayer, message: &Message, overlay: bool);
}

fn player_matches(profile: &PlayerDto, selector: &PlayerDto) -> bool {
    if let Some(id) = &selector.id {
        return profile.id.as_ref() == Some(id);
    }
    match (&profile.name, &selector.name) {
        (Some(profile), Some(selector)) => profile.eq_ignore_ascii_case(selector),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    Disconnected(PlayerDto, Message, DisconnectCause, ClientInfo),
    SystemMessage(PlayerDto, Message, bool),
}

#[derive(Default)]
pub struct MinecraftPlayerListServiceImpl {
    profiles: Mutex<Vec<PlayerDto>>,
    connected: Mutex<Vec<ConnectedPlayer>>,
    events: Mutex<Vec<PlayerEvent>>,
}

impl MinecraftPlayerListServiceImpl {
    pub fn cache_profile(&self, profile: PlayerDto) {
        let mut profiles = self.profiles.lock().unwrap();
        profiles.retain(|existing| !player_matches(existing, &profile));
        profiles.push(profile);
    }

    pub fn join(&self, player: ConnectedPlayer) {
        self.cache_profile(player.profile.clone());
        let mut connected = self.connected.lock().unwrap();
        connected.retain(|existing| !player_matches(&existing.profile, &player.profile));
        connected.push(player);
    }

    pub fn take_events(&self) -> Vec<PlayerEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

impl MinecraftPlayerListService for MinecraftPlayerListServiceImpl {
    fn players(&self) -> Vec<ConnectedPlayer> {
        self.connected.lock().unwrap().clone()
    }

    fn resolve_user(&self, selector: &PlayerDto) -> Option<PlayerDto> {
        self.profiles
            .lock()
            .unwrap()
            .iter()
            .find(|profile| player_matches(profile, selector))
            .cloned()
    }

    fn disconnect(
        &self,
        player: &ConnectedPlayer,
        message: Message,
        cause: DisconnectCause,
        client: ClientInfo,
    ) {
        self.connected
            .lock()
            .unwrap()
            .retain(|existing| existing != player);
        self.events.lock().unwrap().push(PlayerEvent::Disconnected(
            player.profile.clone(),
            message,
            cause,
            client,
        ));
    }

    fn send_system_message(&self, player: &ConnectedPlayer, message: &Message, overlay: bool) {
        self.events.lock().unwrap().push(PlayerEvent::SystemMessage(
            player.profile.clone(),
            message.clone(),
            overlay,
        ));
    }
}

pub trait MinecraftGameRuleService: Send + Sync {
    fn rules(&self) -> Vec<GameRuleUpdate>;
    fn update(
        &self,
        update: GameRuleUpdate,
        client: ClientInfo,
    ) -> Result<GameRuleUpdate, RpcError>;
}

#[derive(Default)]
pub struct MinecraftGameRuleServiceImpl(pub Mutex<GameRules>);

impl MinecraftGameRuleService for MinecraftGameRuleServiceImpl {
    fn rules(&self) -> Vec<GameRuleUpdate> {
        let rules = self.0.lock().unwrap();
        Rule::ALL
            .iter()
            .map(|&rule| GameRuleUpdate::from_rule(rule, rules.get(rule)))
            .collect()
    }

    fn update(
        &self,
        update: GameRuleUpdate,
        _client: ClientInfo,
    ) -> Result<GameRuleUpdate, RpcError> {
        let rule =
            Rule::by_id(update.key.strip_prefix(':').unwrap_or(&update.key)).ok_or_else(|| {
                RpcError::InvalidParameter(format!("Unknown game rule: {}", update.key))
            })?;
        let value = RuleValue::from(update.value);
        self.0
            .lock()
            .unwrap()
            .set(rule, value)
            .map_err(|error| RpcError::InvalidParameter(error.to_string()))?;
        Ok(GameRuleUpdate::from_rule(rule, value))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

macro_rules! settings {
    ($($key:ident, $path:literal, $kind:ident($type:ty), $default:expr;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
        pub enum Setting { $($key,)* }

        impl Setting {
            pub fn from_path(path: &str) -> Option<Self> {
                match path { $($path => Some(Self::$key),)* _ => None }
            }

            pub fn default_value(self) -> SettingValue {
                match self { $(Self::$key => SettingValue::$kind($default),)* }
            }

            pub fn decode(self, value: serde_json::Value) -> Result<SettingValue, RpcError> {
                match self {
                    $(Self::$key => setting_decode!($kind, $type, value),)*
                }.map(|value| self.normalize(value))
            }

            fn normalize(self, value: SettingValue) -> SettingValue {
                match (self, value) {
                    (Self::OperatorUserPermissionLevel, SettingValue::Integer(level)) => SettingValue::Integer(level.clamp(0, 4)),
                    (Self::EntityBroadcastRange, SettingValue::Integer(percent)) => SettingValue::Integer(percent.clamp(10, 1000)),
                    (_, value) => value,
                }
            }
        }
    };
}

macro_rules! setting_decode {
    (Integer, $type:ty, $value:expr) => {{
        $value
            .as_number()
            .map(|number| SettingValue::Integer(super::protocol::java_int(number)))
            .ok_or_else(|| RpcError::InvalidParameter(format!("Not a number: {}", $value)))
    }};
    (Bool, $type:ty, $value:expr) => {{
        $value
            .as_bool()
            .map(SettingValue::Bool)
            .ok_or_else(|| RpcError::InvalidParameter(format!("Not a boolean: {}", $value)))
    }};
    (Text, $type:ty, $value:expr) => {{
        $value
            .as_str()
            .map(|value| SettingValue::Text(value.to_owned()))
            .ok_or_else(|| RpcError::InvalidParameter(format!("Not a string: {}", $value)))
    }};
    ($kind:ident, $type:ty, $value:expr) => {
        super::methods::decode::<$type>($value).map(SettingValue::$kind)
    };
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum SettingValue {
    Bool(bool),
    Integer(i32),
    Text(String),
    Difficulty(Difficulty),
    GameMode(GameMode),
}

settings! {
    Autosave, "autosave", Bool(bool), true;
    Difficulty, "difficulty", Difficulty(Difficulty), Difficulty::Easy;
    EnforceAllowlist, "enforce_allowlist", Bool(bool), false;
    UseAllowlist, "use_allowlist", Bool(bool), true;
    MaxPlayers, "max_players", Integer(i32), 20;
    PauseWhenEmpty, "pause_when_empty_seconds", Integer(i32), -1;
    PlayerIdleTimeout, "player_idle_timeout", Integer(i32), 0;
    AllowFlight, "allow_flight", Bool(bool), false;
    Motd, "motd", Text(String), "A Minecraft Server".into();
    SpawnProtection, "spawn_protection_radius", Integer(i32), 16;
    ForceGameMode, "force_game_mode", Bool(bool), false;
    GameMode, "game_mode", GameMode(GameMode), GameMode::Survival;
    ViewDistance, "view_distance", Integer(i32), 10;
    SimulationDistance, "simulation_distance", Integer(i32), 10;
    AcceptTransfers, "accept_transfers", Bool(bool), false;
    StatusHeartbeatInterval, "status_heartbeat_interval", Integer(i32), 0;
    OperatorUserPermissionLevel, "operator_user_permission_level", Integer(i32), 4;
    HideOnlinePlayers, "hide_online_players", Bool(bool), false;
    StatusReplies, "status_replies", Bool(bool), true;
    EntityBroadcastRange, "entity_broadcast_range", Integer(i32), 100;
}

pub trait MinecraftServerSettingsService: Send + Sync {
    fn get(&self, setting: Setting) -> SettingValue;
    fn set(
        &self,
        setting: Setting,
        value: SettingValue,
        client: ClientInfo,
    ) -> Result<SettingValue, RpcError>;
}

pub struct MinecraftServerSettingsServiceImpl {
    configured: Mutex<BTreeMap<Setting, SettingValue>>,
    world_difficulty: Mutex<Difficulty>,
}

impl MinecraftServerSettingsServiceImpl {
    pub fn new(world_difficulty: Difficulty) -> Self {
        Self {
            configured: Mutex::default(),
            world_difficulty: Mutex::new(world_difficulty),
        }
    }

    pub fn set_world_difficulty(&self, difficulty: Difficulty) {
        *self.world_difficulty.lock().unwrap() = difficulty;
    }
}

impl Default for MinecraftServerSettingsServiceImpl {
    fn default() -> Self {
        Self::new(Difficulty::Easy)
    }
}

impl MinecraftServerSettingsService for MinecraftServerSettingsServiceImpl {
    fn get(&self, setting: Setting) -> SettingValue {
        if setting == Setting::Difficulty {
            return SettingValue::Difficulty(*self.world_difficulty.lock().unwrap());
        }
        self.configured
            .lock()
            .unwrap()
            .get(&setting)
            .cloned()
            .unwrap_or_else(|| setting.default_value())
    }

    fn set(
        &self,
        setting: Setting,
        value: SettingValue,
        _client: ClientInfo,
    ) -> Result<SettingValue, RpcError> {
        if std::mem::discriminant(&setting.default_value()) != std::mem::discriminant(&value) {
            return Err(RpcError::InvalidParameter(
                "Incorrect setting value type".into(),
            ));
        }
        let value = setting.normalize(value);
        self.configured.lock().unwrap().insert(setting, value);
        // Canvas stores the property, while the current world keeps its own
        // difficulty because DedicatedServer.forceDifficulty is a no-op.
        Ok(self.get(setting))
    }
}

pub trait MinecraftServerStateService: Send + Sync {
    fn is_ready(&self) -> bool;
    fn save_everything(
        &self,
        suppress_logs: bool,
        flush: bool,
        force: bool,
        client: ClientInfo,
    ) -> bool;
    fn halt(&self, wait_for_shutdown: bool, client: ClientInfo);
    fn broadcast_system_message(&self, message: &Message, overlay: bool, client: ClientInfo);
}

type Save = dyn Fn(bool, bool, bool, ClientInfo) -> bool + Send + Sync;
type Halt = dyn Fn(bool, ClientInfo) + Send + Sync;
type Broadcast = dyn Fn(&Message, bool, ClientInfo) + Send + Sync;

pub struct MinecraftServerStateServiceImpl {
    ready: AtomicBool,
    save: Box<Save>,
    halt: Box<Halt>,
    broadcast: Box<Broadcast>,
}

impl MinecraftServerStateServiceImpl {
    pub fn new(
        save: impl Fn(bool, bool, bool, ClientInfo) -> bool + Send + Sync + 'static,
        halt: impl Fn(bool, ClientInfo) + Send + Sync + 'static,
        broadcast: impl Fn(&Message, bool, ClientInfo) + Send + Sync + 'static,
    ) -> Self {
        Self {
            ready: AtomicBool::new(false),
            save: Box::new(save),
            halt: Box::new(halt),
            broadcast: Box::new(broadcast),
        }
    }

    pub fn set_ready(&self, ready: bool) {
        self.ready.store(ready, Ordering::Release);
    }
}

impl Default for MinecraftServerStateServiceImpl {
    fn default() -> Self {
        Self::new(|_, _, _, _| true, |_, _| {}, |_, _, _| {})
    }
}

impl MinecraftServerStateService for MinecraftServerStateServiceImpl {
    fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    fn save_everything(
        &self,
        suppress_logs: bool,
        flush: bool,
        force: bool,
        client: ClientInfo,
    ) -> bool {
        (self.save)(suppress_logs, flush, force, client)
    }

    fn halt(&self, wait_for_shutdown: bool, client: ClientInfo) {
        (self.halt)(wait_for_shutdown, client);
        self.set_ready(false);
    }

    fn broadcast_system_message(&self, message: &Message, overlay: bool, client: ClientInfo) {
        (self.broadcast)(message, overlay, client);
    }
}
