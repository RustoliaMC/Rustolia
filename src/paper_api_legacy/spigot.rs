//! Spigot compatibility events, Bungee chat adapters and Spigot configuration.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    sync::Arc,
};

use super::{
    Location, Uuid,
    names::NamespacedKey,
    timings::{Timing, TimingHandler, TimingIdentifier, TimingsManager},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityMountEvent<E> {
    pub entity: E,
    pub mount: E,
    cancelled: bool,
}

impl<E> EntityMountEvent<E> {
    pub fn new(entity: E, mount: E) -> Self {
        Self {
            entity,
            mount,
            cancelled: false,
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }
    pub fn set_cancelled(&mut self, value: bool) {
        self.cancelled = value;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityDismountEvent<E> {
    pub entity: E,
    pub dismounted: E,
    cancellable: bool,
    cancelled: bool,
}

impl<E> EntityDismountEvent<E> {
    pub fn new(entity: E, dismounted: E) -> Self {
        Self::with_cancellable(entity, dismounted, true)
    }
    pub fn with_cancellable(entity: E, dismounted: E, cancellable: bool) -> Self {
        Self {
            entity,
            dismounted,
            cancellable,
            cancelled: false,
        }
    }
    pub fn is_cancellable(&self) -> bool {
        self.cancellable
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }
    pub fn set_cancelled(&mut self, value: bool) {
        if self.cancellable || !value {
            self.cancelled = value;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSpawnLocationEvent<P, W> {
    pub player: P,
    spawn_location: Location<W>,
}

impl<P, W> PlayerSpawnLocationEvent<P, W> {
    pub fn new(player: P, spawn_location: Location<W>) -> Self {
        Self {
            player,
            spawn_location,
        }
    }
    pub fn spawn_location(&self) -> &Location<W> {
        &self.spawn_location
    }
    pub fn spawn_location_mut(&mut self) -> &mut Location<W> {
        &mut self.spawn_location
    }
    pub fn set_spawn_location(&mut self, location: &Location<W>)
    where
        W: Clone,
    {
        self.spawn_location = location.clone();
    }
}

type Callback<E> = Box<dyn FnMut(&mut E)>;

pub struct HandlerList<E> {
    next_id: u64,
    listeners: BTreeMap<(EventPriority, u64), Callback<E>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventPriority {
    Lowest,
    Low,
    Normal,
    High,
    Highest,
    Monitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandlerId(EventPriority, u64);

impl<E> Default for HandlerList<E> {
    fn default() -> Self {
        Self {
            next_id: 0,
            listeners: BTreeMap::new(),
        }
    }
}

impl<E> HandlerList<E> {
    pub fn register(
        &mut self,
        priority: EventPriority,
        listener: impl FnMut(&mut E) + 'static,
    ) -> HandlerId {
        let id = HandlerId(priority, self.next_id);
        self.next_id += 1;
        self.listeners.insert((priority, id.1), Box::new(listener));
        id
    }
    pub fn unregister(&mut self, id: HandlerId) -> bool {
        self.listeners.remove(&(id.0, id.1)).is_some()
    }
    pub fn dispatch(&mut self, event: &mut E) {
        for listener in self.listeners.values_mut() {
            listener(event);
        }
    }
}

pub struct SpigotEventHandlers<E, P, W> {
    pub mount: HandlerList<EntityMountEvent<E>>,
    pub dismount: HandlerList<EntityDismountEvent<E>>,
    pub spawn_location: HandlerList<PlayerSpawnLocationEvent<P, W>>,
}

impl<E, P, W> Default for SpigotEventHandlers<E, P, W> {
    fn default() -> Self {
        Self {
            mount: HandlerList::default(),
            dismount: HandlerList::default(),
            spawn_location: HandlerList::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CustomTimingsHandler(Arc<TimingHandler>);

impl CustomTimingsHandler {
    pub fn new(name: &str, manager: &mut TimingsManager, nag: impl FnOnce(&str)) -> Self {
        nag("Deprecated use of CustomTimingsHandler. Timings has been removed.");
        Self(manager.handler(
            TimingIdentifier::new(None, format!("(Deprecated API) {name}")),
            None,
        ))
    }
    pub fn start_timing(&self) {
        self.0.start_timing();
    }
    pub fn stop_timing(&self) {
        self.0.stop_timing();
    }
    pub fn handler(&self) -> &TimingHandler {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMessageType {
    Chat,
    System,
    ActionBar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsupportedSpigotOperation;

pub type SpigotResult<T> = Result<T, UnsupportedSpigotOperation>;

pub trait CommandSenderSpigot {
    type Component;
    fn send_message(
        &mut self,
        _sender: Option<Uuid>,
        _components: &[Self::Component],
    ) -> SpigotResult<()> {
        Err(UnsupportedSpigotOperation)
    }
}

pub trait EntitySpigot: CommandSenderSpigot {}

pub trait PlayerSpigot: EntitySpigot {
    type Player: Ord;

    fn raw_address(&self) -> SpigotResult<SocketAddr> {
        Err(UnsupportedSpigotOperation)
    }
    fn respawn(&mut self) -> SpigotResult<()> {
        Err(UnsupportedSpigotOperation)
    }
    fn hidden_players(&self) -> SpigotResult<BTreeSet<Self::Player>> {
        Err(UnsupportedSpigotOperation)
    }
    fn ping(&self) -> SpigotResult<i32> {
        Err(UnsupportedSpigotOperation)
    }
    fn send_positioned_message(
        &mut self,
        _position: ChatMessageType,
        _sender: Option<Uuid>,
        _components: &[Self::Component],
    ) -> SpigotResult<()> {
        Err(UnsupportedSpigotOperation)
    }
}

pub trait WorldSpigot {
    type World;
    type LightningStrike;
    fn strike_lightning(
        &mut self,
        _location: &Location<Self::World>,
        _silent: bool,
        _effect_only: bool,
    ) -> SpigotResult<Self::LightningStrike> {
        Err(UnsupportedSpigotOperation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyConfig {
    Server,
    Bukkit,
    Spigot,
    Paper,
}

pub trait ServerSpigot {
    type Component;
    type Config;

    fn config(&self, _config: LegacyConfig) -> SpigotResult<&Self::Config> {
        Err(UnsupportedSpigotOperation)
    }
    fn broadcast(&mut self, _components: &[Self::Component]) -> SpigotResult<()> {
        Err(UnsupportedSpigotOperation)
    }
    fn restart(&mut self) -> SpigotResult<()> {
        Err(UnsupportedSpigotOperation)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConfigValue {
    Bool(bool),
    Integer(i32),
    Decimal(f64),
    Text(String),
    Strings(Vec<String>),
}

pub type ConfigValues = BTreeMap<String, ConfigValue>;

#[derive(Clone, Debug, PartialEq)]
pub struct SpigotConfig {
    pub source_version: i32,
    pub log_commands: bool,
    pub tab_complete: i32,
    pub send_namespaced: bool,
    pub whitelist_message: String,
    pub unknown_command_message: String,
    pub server_full_message: String,
    pub outdated_client_message: String,
    pub outdated_server_message: String,
    pub timeout_time: i32,
    pub restart_on_crash: bool,
    pub restart_script: String,
    pub restart_message: String,
    pub bungee: bool,
    pub netty_threads: i32,
    pub disable_stat_saving: bool,
    pub forced_stats: BTreeMap<NamespacedKey, i32>,
    pub player_sample: i32,
    pub player_shuffle: i32,
    pub enable_spam_exclusions: bool,
    pub spam_exclusions: Vec<String>,
    pub silent_command_blocks: bool,
    pub replace_commands: BTreeSet<String>,
    pub user_cache_cap: i32,
    pub save_user_cache_on_stop_only: bool,
    pub moved_wrongly_threshold: f64,
    pub moved_too_quickly_multiplier: f64,
    pub max_absorption: f64,
    pub max_health: f64,
    pub movement_speed: f64,
    pub attack_damage: f64,
    pub debug: bool,
    pub disable_advancement_saving: bool,
    pub disabled_advancements: Vec<String>,
    pub log_villager_deaths: bool,
    pub log_named_deaths: bool,
    pub disable_player_data_saving: bool,
    pub below_zero_generation_in_existing_chunks: bool,
}

impl Default for SpigotConfig {
    fn default() -> Self {
        Self::load(&mut ConfigValues::new(), |_| false)
    }
}

impl SpigotConfig {
    pub const CONFIG_VERSION: i32 = 13;
    pub const COMMANDS: &[(&str, &str)] = &[("Spigot", "spigot")];

    pub fn load(
        values: &mut ConfigValues,
        is_custom_stat: impl Fn(&NamespacedKey) -> bool,
    ) -> Self {
        use ConfigValue::{Bool, Integer, Text};
        let source_version = integer(values, "config-version", Self::CONFIG_VERSION);
        values.insert("config-version".into(), Integer(Self::CONFIG_VERSION));
        if source_version < 6 {
            let old = boolean(values, "commands.tab-complete", true);
            values.insert(
                "commands.tab-complete".into(),
                Integer(if old { 0 } else { -1 }),
            );
        }
        const OUTDATED_CLIENT: &str = "Outdated client! Please use {0}";
        const OUTDATED_SERVER: &str = "Outdated server! I'm still on {0}";
        if source_version < 8 {
            values.insert(
                "messages.outdated-client".into(),
                Text(OUTDATED_CLIENT.into()),
            );
            values.insert(
                "messages.outdated-server".into(),
                Text(OUTDATED_SERVER.into()),
            );
        }
        if source_version < 4 {
            values.insert("settings.bungeecord".into(), Bool(false));
        }
        if let Some(old) = values.remove("replace-commands") {
            values.insert("commands.replace-commands".into(), old);
        }
        let spam_exclusions = strings(values, "commands.spam-exclusions", &["/skill"]);
        let enable_spam_exclusions = boolean(
            values,
            "commands.enable-spam-exclusions",
            spam_exclusions != ["/skill"],
        );
        values.insert(
            "commands.enable-spam-exclusions".into(),
            Bool(enable_spam_exclusions),
        );
        let forced_stats = values
            .iter()
            .filter_map(|(path, value)| {
                let stat = path.strip_prefix("stats.forced-stats.")?.parse().ok()?;
                match value {
                    Integer(count) if is_custom_stat(&stat) => Some((stat, *count)),
                    _ => None,
                }
            })
            .collect();
        let message = |path, default| transform_message(&string(values, path, default));
        Self {
            source_version,
            log_commands: boolean(values, "commands.log", true),
            tab_complete: integer(values, "commands.tab-complete", 0),
            send_namespaced: boolean(values, "commands.send-namespaced", true),
            whitelist_message: message(
                "messages.whitelist",
                "You are not whitelisted on this server!",
            ),
            unknown_command_message: message(
                "messages.unknown-command",
                "Unknown command. Type \"/help\" for help.",
            ),
            server_full_message: message("messages.server-full", "The server is full!"),
            outdated_client_message: message("messages.outdated-client", OUTDATED_CLIENT),
            outdated_server_message: message("messages.outdated-server", OUTDATED_SERVER),
            timeout_time: integer(values, "settings.timeout-time", 60),
            restart_on_crash: boolean(values, "settings.restart-on-crash", true),
            restart_script: string(values, "settings.restart-script", "./start.sh"),
            restart_message: message("messages.restart", "Server is restarting"),
            bungee: boolean(values, "settings.bungeecord", false),
            netty_threads: integer(values, "settings.netty-threads", 4),
            disable_stat_saving: boolean(values, "stats.disable-saving", false),
            forced_stats,
            player_sample: integer(values, "settings.sample-count", 12).max(0),
            player_shuffle: integer(values, "settings.player-shuffle", 0),
            enable_spam_exclusions,
            spam_exclusions,
            silent_command_blocks: boolean(values, "commands.silent-commandblock-console", false),
            replace_commands: strings(
                values,
                "commands.replace-commands",
                &["setblock", "summon", "testforblock", "tellraw"],
            )
            .into_iter()
            .collect(),
            user_cache_cap: integer(values, "settings.user-cache-size", 1000),
            save_user_cache_on_stop_only: boolean(
                values,
                "settings.save-user-cache-on-stop-only",
                false,
            ),
            moved_wrongly_threshold: decimal(values, "settings.moved-wrongly-threshold", 0.0625),
            moved_too_quickly_multiplier: decimal(
                values,
                "settings.moved-too-quickly-multiplier",
                10.0,
            ),
            max_absorption: decimal(values, "settings.attribute.maxAbsorption.max", 2048.0),
            max_health: decimal(values, "settings.attribute.maxHealth.max", 1024.0),
            movement_speed: decimal(values, "settings.attribute.movementSpeed.max", 1024.0),
            attack_damage: decimal(values, "settings.attribute.attackDamage.max", 2048.0),
            debug: boolean(values, "settings.debug", false),
            disable_advancement_saving: boolean(values, "advancements.disable-saving", false),
            disabled_advancements: strings(
                values,
                "advancements.disabled",
                &["minecraft:story/disabled"],
            ),
            log_villager_deaths: boolean(values, "settings.log-villager-deaths", true),
            log_named_deaths: boolean(values, "settings.log-named-deaths", true),
            disable_player_data_saving: boolean(values, "players.disable-saving", false),
            below_zero_generation_in_existing_chunks: boolean(
                values,
                "world-settings.default.below-zero-generation-in-existing-chunks",
                true,
            ),
        }
    }

    pub fn register_commands(&self, mut register: impl FnMut(&str, &str)) {
        for &(prefix, label) in Self::COMMANDS {
            register(prefix, label);
        }
    }
}

fn boolean(values: &ConfigValues, key: &str, default: bool) -> bool {
    match values.get(key) {
        Some(ConfigValue::Bool(value)) => *value,
        _ => default,
    }
}
fn integer(values: &ConfigValues, key: &str, default: i32) -> i32 {
    match values.get(key) {
        Some(ConfigValue::Integer(value)) => *value,
        Some(ConfigValue::Decimal(value)) => *value as i32,
        _ => default,
    }
}
fn decimal(values: &ConfigValues, key: &str, default: f64) -> f64 {
    match values.get(key) {
        Some(ConfigValue::Decimal(value)) => *value,
        Some(ConfigValue::Integer(value)) => f64::from(*value),
        _ => default,
    }
}
fn string(values: &ConfigValues, key: &str, default: &str) -> String {
    match values.get(key) {
        Some(ConfigValue::Text(value)) => value.clone(),
        _ => default.to_owned(),
    }
}
fn strings(values: &ConfigValues, key: &str, default: &[&str]) -> Vec<String> {
    match values.get(key) {
        Some(ConfigValue::Strings(value)) => value.clone(),
        _ => default.iter().map(|value| (*value).to_owned()).collect(),
    }
}
fn transform_message(raw: &str) -> String {
    let mut message = String::new();
    let mut characters = raw.chars().peekable();
    while let Some(character) = characters.next() {
        let next = characters.peek().copied();
        if character == '&'
            && next
                .is_some_and(|next| "0123456789abcdefklmnorx".contains(next.to_ascii_lowercase()))
        {
            message.push('§');
            if let Some(code) = characters.next() {
                message.push(code.to_ascii_lowercase());
            }
        } else if character == '\\' && next == Some('n') {
            characters.next();
            message.push('\n');
        } else {
            message.push(character);
        }
    }
    message
}
