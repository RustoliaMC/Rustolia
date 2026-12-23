use super::{Entries, entropy, invalid};
use std::io;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Peaceful,
    Easy,
    Normal,
    Hard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

// Keep each public field, key and default together. Each reader writes the
// canonical serialized value back to the original map, as Settings.get does.
macro_rules! fields {
    ($reader:ident { $($name:ident: $ty:ty = $value:expr,)* }) => {
        #[derive(Clone)]
        pub struct ServerValues {
            $(pub $name: $ty,)*
        }

        impl ServerValues {
            pub(super) fn normalize(entries: &mut Entries) -> io::Result<Self> {
                let mut $reader = Reader(entries);
                Ok(Self { $($name: $value,)* })
            }
        }
    };
}

impl ServerValues {
    pub(crate) fn initial_datapacks(&self) -> (Vec<String>, Vec<String>) {
        let nonempty = |packs: &[String]| packs.iter().filter(|name| !name.is_empty()).cloned().collect();
        (nonempty(&self.initial_enabled_packs), nonempty(&self.initial_disabled_packs))
    }

    pub const DEFAULT_VIEW_DISTANCE: i32 = 10;
    pub const DEFAULT_SIMULATION_DISTANCE: i32 = 10;
}

fields!(p {
    debug: bool = p.boolean("debug", false),
    online_mode: bool = p.boolean("online-mode", true),
    prevent_proxy_connections: bool = p.boolean("prevent-proxy-connections", false),
    server_ip: String = p.string("server-ip", ""),
    allow_flight: bool = p.boolean("allow-flight", false),
    motd: String = p.string("motd", "A Minecraft Server"),
    enable_code_of_conduct: bool = p.boolean("enable-code-of-conduct", false),
    bug_report_link: String = p.string("bug-report-link", ""),
    force_gamemode: bool = p.boolean("force-gamemode", false),
    enforce_whitelist: bool = p.boolean("enforce-whitelist", false),
    difficulty: Difficulty = p.difficulty(),
    game_mode: GameMode = p.game_mode(),
    level_name: String = p.string("level-name", "world"),
    server_port: i32 = p.number("server-port", 25565),
    management_server_enabled: bool = p.boolean("management-server-enabled", false),
    management_server_host: String = p.string("management-server-host", "localhost"),
    management_server_port: i32 = p.number("management-server-port", 0),
    management_server_secret: String = p.secret()?,
    management_server_tls_enabled: bool = p.boolean("management-server-tls-enabled", true),
    management_server_tls_keystore: String = p.string("management-server-tls-keystore", ""),
    management_server_tls_keystore_password: String = p.string("management-server-tls-keystore-password", ""),
    management_server_allowed_origins: String = p.string("management-server-allowed-origins", ""),
    announce_player_achievements: Option<bool> = p.0.remove("announce-player-achievements").map(|s| s.eq_ignore_ascii_case("true")),
    enable_query: bool = p.boolean("enable-query", false),
    query_port: i32 = p.number("query.port", 25565),
    enable_rcon: bool = p.boolean("enable-rcon", false),
    rcon_port: i32 = p.number("rcon.port", 25575),
    rcon_password: String = p.string("rcon.password", ""),
    rcon_ip: String = p.0.get("rcon.ip").unwrap_or(&p.0["server-ip"]).clone(),
    hardcore: bool = p.boolean("hardcore", false),
    use_native_transport: bool = p.boolean("use-native-transport", true),
    spawn_protection: i32 = p.number("spawn-protection", 16),
    op_permission_level: i32 = p.bounded("op-permission-level", 4, 0, 4),
    function_permission_level: i32 = p.bounded("function-permission-level", 2, 0, 4),
    max_tick_time: i64 = p.number("max-tick-time", 60_000),
    max_chained_neighbor_updates: i32 = p.number("max-chained-neighbor-updates", 1_000_000),
    rate_limit: i32 = p.number("rate-limit", 0),
    command_spam_threshold_seconds: i32 = p.number("command-spam-threshold-seconds", 10),
    chat_spam_threshold_seconds: i32 = p.number("chat-spam-threshold-seconds", 10),
    view_distance: i32 = p.number("view-distance", ServerValues::DEFAULT_VIEW_DISTANCE),
    simulation_distance: i32 = p.number("simulation-distance", ServerValues::DEFAULT_SIMULATION_DISTANCE),
    max_players: i32 = p.number("max-players", 20),
    network_compression_threshold: i32 = p.number("network-compression-threshold", 256),
    broadcast_rcon_to_ops: bool = p.boolean("broadcast-rcon-to-ops", true),
    broadcast_console_to_ops: bool = p.boolean("broadcast-console-to-ops", true),
    max_world_size: i32 = p.bounded("max-world-size", 29_999_984, 1, 29_999_984),
    sync_chunk_writes_requested: bool = p.boolean("sync-chunk-writes", true),
    // Paper additionally gates this with a JVM system property, off by default.
    sync_chunk_writes: bool = false,
    region_file_compression: String = p.string("region-file-compression", "deflate"),
    enable_jmx_monitoring: bool = p.boolean("enable-jmx-monitoring", false),
    enable_status: bool = p.boolean("enable-status", true),
    hide_online_players: bool = p.boolean("hide-online-players", false),
    entity_broadcast_range_percentage: i32 = p.entity_range()?,
    text_filtering_config: String = p.string("text-filtering-config", ""),
    text_filtering_version: i32 = p.number("text-filtering-version", 0),
    player_idle_timeout: i32 = p.number("player-idle-timeout", 0),
    status_heartbeat_interval: i32 = p.number("status-heartbeat-interval", 0),
    white_list: bool = p.boolean("white-list", true),
    enforce_secure_profile: bool = p.boolean("enforce-secure-profile", true),
    log_ips: bool = p.boolean("log-ips", true),
    pause_when_empty_seconds: i32 = p.number("pause-when-empty-seconds", -1),
    accepts_transfers: bool = p.boolean("accepts-transfers", false),
    world_seed: i64 = p.world_seed()?,
    generate_structures: bool = p.boolean("generate-structures", true),
    generator_settings: serde_json::Map<String, serde_json::Value> = p.generator_settings()?,
    level_type: String = p.level_type(),
    resource_pack_id: String = p.string("resource-pack-id", ""),
    resource_pack: String = p.string("resource-pack", ""),
    resource_pack_sha1: String = p.string("resource-pack-sha1", ""),
    resource_pack_hash: String = p.resource_hash(),
    require_resource_pack: bool = p.boolean("require-resource-pack", false),
    resource_pack_prompt: String = p.string("resource-pack-prompt", ""),
    initial_enabled_packs: Vec<String> = p.packs("initial-enabled-packs", "vanilla"),
    initial_disabled_packs: Vec<String> = p.packs("initial-disabled-packs", ""),
});

struct Reader<'a>(&'a mut Entries);

impl Reader<'_> {
    fn string(&mut self, key: &str, default: &str) -> String {
        self.0
            .entry(key.to_owned())
            .or_insert_with(|| default.to_owned())
            .clone()
    }

    fn boolean(&mut self, key: &str, default: bool) -> bool {
        let value = self
            .0
            .get(key)
            .map_or(default, |s| s.eq_ignore_ascii_case("true"));
        self.0.insert(key.to_owned(), value.to_string());
        value
    }

    fn number<T: FromStr + ToString>(&mut self, key: &str, default: T) -> T {
        let value = self
            .0
            .get(key)
            .and_then(|s| s.parse().ok())
            .unwrap_or(default);
        self.0.insert(key.to_owned(), value.to_string());
        value
    }

    fn bounded(&mut self, key: &str, default: i32, min: i32, max: i32) -> i32 {
        let value = self.number(key, default).clamp(min, max);
        self.0.insert(key.to_owned(), value.to_string());
        value
    }

    fn entity_range(&mut self) -> io::Result<i32> {
        // Unlike the other integer settings, this direct parseInt call is
        // outside wrapNumberDeserializer. Malformed input aborts the load.
        const KEY: &str = "entity-broadcast-range-percentage";
        let value = self
            .0
            .get(KEY)
            .map(|s| s.parse::<i32>())
            .transpose()
            .map_err(|_| invalid("invalid entity-broadcast-range-percentage"))?
            .unwrap_or(100)
            .clamp(10, 1000);
        self.0.insert(KEY.to_owned(), value.to_string());
        Ok(value)
    }

    fn difficulty(&mut self) -> Difficulty {
        use Difficulty::*;
        let modes = [
            ("peaceful", Peaceful),
            ("easy", Easy),
            ("normal", Normal),
            ("hard", Hard),
        ];
        let raw = self.string("difficulty", "easy");
        let choice = match raw.parse::<i32>() {
            Ok(id) => modes[id.rem_euclid(4) as usize],
            Err(_) => modes
                .into_iter()
                .find(|(name, _)| *name == raw)
                .unwrap_or(modes[1]),
        };
        self.0.insert("difficulty".into(), choice.0.into());
        choice.1
    }

    fn game_mode(&mut self) -> GameMode {
        use GameMode::*;
        let modes = [
            ("survival", Survival),
            ("creative", Creative),
            ("adventure", Adventure),
            ("spectator", Spectator),
        ];
        let raw = self.string("gamemode", "survival");
        let choice = match raw.parse::<i32>() {
            Ok(id) => modes.get(id as usize).copied(),
            Err(_) => modes.into_iter().find(|(name, _)| *name == raw),
        }
        .unwrap_or(modes[0]);
        self.0.insert("gamemode".into(), choice.0.into());
        choice.1
    }

    fn secret(&mut self) -> io::Result<String> {
        const KEY: &str = "management-server-secret";
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        if let Some(value) = self.0.get(KEY) {
            return Ok(value.clone());
        }
        let mut secret = String::with_capacity(40);
        while secret.len() < 40 {
            let mut bytes = [0; 48];
            entropy(&mut bytes)?;
            // 248 is the largest multiple of 62 below 256.
            for byte in bytes.into_iter().filter(|&b| b < 248) {
                secret.push(ALPHABET[byte as usize % ALPHABET.len()] as char);
                if secret.len() == 40 {
                    break;
                }
            }
        }
        self.0.insert(KEY.into(), secret.clone());
        Ok(secret)
    }

    fn world_seed(&mut self) -> io::Result<i64> {
        let raw = self.string("level-seed", "");
        let seed = raw.trim_matches(|c| c <= ' ');
        if seed.is_empty() {
            let mut bytes = [0; 8];
            entropy(&mut bytes)?;
            return Ok(i64::from_ne_bytes(bytes));
        }
        Ok(seed.parse().unwrap_or_else(|_| {
            // String.hashCode uses UTF-16, including both halves of a pair.
            let hash = seed
                .encode_utf16()
                .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)));
            i64::from(hash)
        }))
    }

    fn generator_settings(&mut self) -> io::Result<serde_json::Map<String, serde_json::Value>> {
        const KEY: &str = "generator-settings";
        let text = self.string(KEY, "");
        let source = if text.is_empty() { "{}" } else { &text };
        // GsonHelper reads a single strict object through the type adapter.
        let mut stream =
            serde_json::Deserializer::from_str(source).into_iter::<serde_json::Value>();
        let Some(Ok(serde_json::Value::Object(object))) = stream.next() else {
            return Err(invalid("generator-settings must be a JSON object"));
        };
        let canonical = serde_json::to_string(&object)?
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029");
        self.0.insert(KEY.into(), canonical);
        Ok(object)
    }

    fn level_type(&mut self) -> String {
        let value = self.string("level-type", "minecraft:normal").to_lowercase();
        self.0.insert("level-type".into(), value.clone());
        value
    }

    fn resource_hash(&mut self) -> String {
        let legacy = self.0.remove("resource-pack-hash");
        if self.0["resource-pack"].is_empty() {
            return String::new();
        }
        let modern = &self.0["resource-pack-sha1"];
        if modern.is_empty() {
            legacy.unwrap_or_default()
        } else {
            modern.clone()
        }
    }

    fn packs(&mut self, key: &str, default: &str) -> Vec<String> {
        self.string(key, default)
            .split(',')
            .map(|s| s.trim().to_owned())
            .collect()
    }
}
