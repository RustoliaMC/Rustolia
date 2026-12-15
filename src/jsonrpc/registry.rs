use serde_json::Value;

use super::api::{MethodInfo, ParamInfo, ResultInfo, Schema};
use super::errors::RpcError;
use super::internalapi::MinecraftApi;
use super::methods::{
    AllowlistService, BanlistService, ClientInfo, DiscoveryService, GameRulesService,
    IpBanlistService, OperatorService, PlayerService, ServerSettingsService, ServerStateService,
};

#[derive(Clone, Copy, Debug)]
enum SchemaSpec {
    Primitive(&'static str),
    Reference(&'static str),
    PrimitiveArray(&'static str),
    ReferenceArray(&'static str),
}

use SchemaSpec::*;

impl SchemaSpec {
    fn schema(self) -> Schema {
        match self {
            Primitive(kind) => Schema::of_type(kind),
            Reference(name) => Schema::of_ref(name),
            PrimitiveArray(kind) => Schema::of_type(kind).as_array(),
            ReferenceArray(name) => Schema::of_ref(name).as_array(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Field {
    name: &'static str,
    schema: SchemaSpec,
}

const fn field(name: &'static str, schema: SchemaSpec) -> Field {
    Field { name, schema }
}

fn method_info(
    name: &'static str,
    description: &'static str,
    param: Option<Field>,
    result: Option<Field>,
) -> MethodInfo {
    MethodInfo {
        name,
        description,
        params: param
            .into_iter()
            .map(|param| ParamInfo {
                name: param.name,
                schema: param.schema.schema(),
                required: true,
            })
            .collect(),
        result: result.map(|result| ResultInfo {
            name: result.name,
            schema: result.schema.schema(),
        }),
    }
}

type Handler = fn(&MinecraftApi, &str, Option<Value>, ClientInfo) -> Result<Value, RpcError>;

#[derive(Clone, Copy, Debug)]
pub struct IncomingRpcMethod {
    pub name: &'static str,
    description: &'static str,
    param: Option<Field>,
    result: Option<Field>,
    handler: Handler,
    operation: &'static str,
    pub discoverable: bool,
    pub run_on_main_thread: bool,
    pub allow_pre_server_init: bool,
}

const fn incoming(
    name: &'static str,
    description: &'static str,
    param: Option<Field>,
    result: Option<Field>,
    handler: Handler,
    operation: &'static str,
) -> IncomingRpcMethod {
    IncomingRpcMethod {
        name,
        description,
        param,
        result,
        handler,
        operation,
        discoverable: true,
        run_on_main_thread: true,
        allow_pre_server_init: false,
    }
}

impl IncomingRpcMethod {
    pub fn info(&self) -> MethodInfo {
        method_info(self.name, self.description, self.param, self.result)
    }

    pub fn apply(
        &self,
        api: &MinecraftApi,
        params: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        let param = match (self.param, params) {
            (None, None) => None,
            (None, Some(Value::Array(items))) if items.is_empty() => None,
            (None, _) => {
                return Err(RpcError::InvalidParameter(
                    "Expected no params, or an empty array".into(),
                ));
            }
            (Some(_), Some(Value::Array(mut items))) if items.len() == 1 => items.pop(),
            (Some(_), Some(Value::Array(_))) => {
                return Err(RpcError::InvalidParameter(
                    "Expected exactly one element in the params array".into(),
                ));
            }
            (Some(param), Some(Value::Object(mut items))) => {
                Some(items.swap_remove(param.name).ok_or_else(|| {
                    RpcError::InvalidParameter(format!(
                        "Params passed by-name, but expected param [{}] does not exist",
                        param.name
                    ))
                })?)
            }
            (Some(_), _) => {
                return Err(RpcError::InvalidParameter(
                    "Expected params as array or named".into(),
                ));
            }
        };
        (self.handler)(api, self.operation, param, client)
    }
}

pub struct IncomingRpcMethods;

impl IncomingRpcMethods {
    pub fn all() -> impl Iterator<Item = &'static IncomingRpcMethod> {
        INCOMING.iter().chain(std::iter::once(&Self::DISCOVER))
    }

    pub fn get(name: &str) -> Option<&'static IncomingRpcMethod> {
        let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
        if !matches!(namespace, "" | "minecraft") {
            return None;
        }
        Self::all().find(|method| method.name.strip_prefix("minecraft:") == Some(path))
    }

    pub const DISCOVER: IncomingRpcMethod = IncomingRpcMethod {
        discoverable: false,
        run_on_main_thread: false,
        allow_pre_server_init: true,
        ..incoming(
            "minecraft:rpc.discover",
            "",
            None,
            Some(field("result", Primitive("string"))),
            DiscoveryService::call,
            "",
        )
    };
}

#[derive(Clone, Copy, Debug)]
pub struct OutgoingRpcMethod {
    pub name: &'static str,
    description: &'static str,
    param: Option<Field>,
    pub allow_pre_server_init: bool,
    response: Option<(&'static str, fn() -> Schema)>,
    custom_param: Option<(&'static str, fn() -> Schema)>,
}

impl OutgoingRpcMethod {
    pub fn info(&self) -> MethodInfo {
        let mut info = method_info(self.name, self.description, self.param, None);
        if let Some((name, schema)) = self.custom_param {
            info.params.push(ParamInfo {
                name,
                schema: schema(),
                required: true,
            });
        }
        info.result = self.response.map(|(name, schema)| ResultInfo {
            name,
            schema: schema(),
        });
        info
    }

    pub const fn request(
        name: &'static str,
        description: &'static str,
        parameter: Option<(&'static str, fn() -> Schema)>,
        response: (&'static str, fn() -> Schema),
        allow_pre_server_init: bool,
    ) -> Self {
        Self {
            name,
            description,
            param: None,
            custom_param: parameter,
            response: Some(response),
            allow_pre_server_init,
        }
    }

    pub fn expects_result(&self) -> bool {
        self.response.is_some()
    }

    pub fn encode_params(&self, value: Option<Value>) -> Result<Vec<Value>, RpcError> {
        if (self.param.is_some() || self.custom_param.is_some()) != value.is_some() {
            return Err(RpcError::Encode(format!(
                "Incorrect parameter count for {}",
                self.name
            )));
        }
        Ok(value.into_iter().collect())
    }
}

const fn outgoing(
    name: &'static str,
    description: &'static str,
    param: Option<Field>,
    allow_pre_server_init: bool,
) -> OutgoingRpcMethod {
    OutgoingRpcMethod {
        name,
        description,
        param,
        allow_pre_server_init,
        custom_param: None,
        response: None,
    }
}

pub struct OutgoingRpcMethods;

const INCOMING: &[IncomingRpcMethod] = &[
    incoming(
        "minecraft:allowlist",
        "Get the allowlist",
        None,
        Some(field("allowlist", ReferenceArray("player"))),
        AllowlistService::call,
        "",
    ),
    incoming(
        "minecraft:allowlist/set",
        "Set the allowlist",
        Some(field("players", ReferenceArray("player"))),
        Some(field("allowlist", ReferenceArray("player"))),
        AllowlistService::call,
        "set",
    ),
    incoming(
        "minecraft:allowlist/add",
        "Add players to allowlist",
        Some(field("add", ReferenceArray("player"))),
        Some(field("allowlist", ReferenceArray("player"))),
        AllowlistService::call,
        "add",
    ),
    incoming(
        "minecraft:allowlist/remove",
        "Remove players from allowlist",
        Some(field("remove", ReferenceArray("player"))),
        Some(field("allowlist", ReferenceArray("player"))),
        AllowlistService::call,
        "remove",
    ),
    incoming(
        "minecraft:allowlist/clear",
        "Clear all players in allowlist",
        None,
        Some(field("allowlist", ReferenceArray("player"))),
        AllowlistService::call,
        "clear",
    ),
    incoming(
        "minecraft:bans",
        "Get the ban list",
        None,
        Some(field("banlist", ReferenceArray("user_ban"))),
        BanlistService::call,
        "",
    ),
    incoming(
        "minecraft:bans/set",
        "Set the banlist",
        Some(field("bans", ReferenceArray("user_ban"))),
        Some(field("banlist", ReferenceArray("user_ban"))),
        BanlistService::call,
        "set",
    ),
    incoming(
        "minecraft:bans/add",
        "Add players to ban list",
        Some(field("add", ReferenceArray("user_ban"))),
        Some(field("banlist", ReferenceArray("user_ban"))),
        BanlistService::call,
        "add",
    ),
    incoming(
        "minecraft:bans/remove",
        "Remove players from ban list",
        Some(field("remove", ReferenceArray("player"))),
        Some(field("banlist", ReferenceArray("user_ban"))),
        BanlistService::call,
        "remove",
    ),
    incoming(
        "minecraft:bans/clear",
        "Clear all players in ban list",
        None,
        Some(field("banlist", ReferenceArray("user_ban"))),
        BanlistService::call,
        "clear",
    ),
    incoming(
        "minecraft:ip_bans",
        "Get the ip ban list",
        None,
        Some(field("banlist", ReferenceArray("ip_ban"))),
        IpBanlistService::call,
        "",
    ),
    incoming(
        "minecraft:ip_bans/set",
        "Set the ip banlist",
        Some(field("banlist", ReferenceArray("ip_ban"))),
        Some(field("banlist", ReferenceArray("ip_ban"))),
        IpBanlistService::call,
        "set",
    ),
    incoming(
        "minecraft:ip_bans/add",
        "Add ip to ban list",
        Some(field("add", ReferenceArray("incoming_ip_ban"))),
        Some(field("banlist", ReferenceArray("ip_ban"))),
        IpBanlistService::call,
        "add",
    ),
    incoming(
        "minecraft:ip_bans/remove",
        "Remove ip from ban list",
        Some(field("ip", PrimitiveArray("string"))),
        Some(field("banlist", ReferenceArray("ip_ban"))),
        IpBanlistService::call,
        "remove",
    ),
    incoming(
        "minecraft:ip_bans/clear",
        "Clear all ips in ban list",
        None,
        Some(field("banlist", ReferenceArray("ip_ban"))),
        IpBanlistService::call,
        "clear",
    ),
    incoming(
        "minecraft:players",
        "Get all connected players",
        None,
        Some(field("players", ReferenceArray("player"))),
        PlayerService::call,
        "",
    ),
    incoming(
        "minecraft:players/kick",
        "Kick players",
        Some(field("kick", ReferenceArray("kick_player"))),
        Some(field("kicked", ReferenceArray("player"))),
        PlayerService::call,
        "kick",
    ),
    incoming(
        "minecraft:operators",
        "Get all oped players",
        None,
        Some(field("operators", ReferenceArray("operator"))),
        OperatorService::call,
        "",
    ),
    incoming(
        "minecraft:operators/set",
        "Set all oped players",
        Some(field("operators", ReferenceArray("operator"))),
        Some(field("operators", ReferenceArray("operator"))),
        OperatorService::call,
        "set",
    ),
    incoming(
        "minecraft:operators/add",
        "Op players",
        Some(field("add", ReferenceArray("operator"))),
        Some(field("operators", ReferenceArray("operator"))),
        OperatorService::call,
        "add",
    ),
    incoming(
        "minecraft:operators/remove",
        "Deop players",
        Some(field("remove", ReferenceArray("player"))),
        Some(field("operators", ReferenceArray("operator"))),
        OperatorService::call,
        "remove",
    ),
    incoming(
        "minecraft:operators/clear",
        "Deop all players",
        None,
        Some(field("operators", ReferenceArray("operator"))),
        OperatorService::call,
        "clear",
    ),
    incoming(
        "minecraft:server/status",
        "Get server status",
        None,
        Some(field("status", Reference("server_state"))),
        ServerStateService::call,
        "status",
    ),
    incoming(
        "minecraft:server/save",
        "Save server state",
        Some(field("flush", Primitive("boolean"))),
        Some(field("saving", Primitive("boolean"))),
        ServerStateService::call,
        "save",
    ),
    incoming(
        "minecraft:server/stop",
        "Stop server",
        None,
        Some(field("stopping", Primitive("boolean"))),
        ServerStateService::call,
        "stop",
    ),
    incoming(
        "minecraft:server/system_message",
        "Send a system message",
        Some(field("message", Reference("system_message"))),
        Some(field("sent", Primitive("boolean"))),
        ServerStateService::call,
        "system_message",
    ),
    incoming(
        "minecraft:serversettings/autosave",
        "Get whether automatic world saving is enabled on the server",
        None,
        Some(field("enabled", Primitive("boolean"))),
        ServerSettingsService::call,
        "autosave",
    ),
    incoming(
        "minecraft:serversettings/autosave/set",
        "Enable or disable automatic world saving on the server",
        Some(field("enable", Primitive("boolean"))),
        Some(field("enabled", Primitive("boolean"))),
        ServerSettingsService::call,
        "autosave",
    ),
    incoming(
        "minecraft:serversettings/difficulty",
        "Get the current difficulty level of the server",
        None,
        Some(field("difficulty", Reference("difficulty"))),
        ServerSettingsService::call,
        "difficulty",
    ),
    incoming(
        "minecraft:serversettings/difficulty/set",
        "Set the difficulty level of the server",
        Some(field("difficulty", Reference("difficulty"))),
        Some(field("difficulty", Reference("difficulty"))),
        ServerSettingsService::call,
        "difficulty",
    ),
    incoming(
        "minecraft:serversettings/enforce_allowlist",
        "Get whether allowlist enforcement is enabled (kicks players immediately when removed from allowlist)",
        None,
        Some(field("enforced", Primitive("boolean"))),
        ServerSettingsService::call,
        "enforce_allowlist",
    ),
    incoming(
        "minecraft:serversettings/enforce_allowlist/set",
        "Enable or disable allowlist enforcement (when enabled, players are kicked immediately upon removal from allowlist)",
        Some(field("enforce", Primitive("boolean"))),
        Some(field("enforced", Primitive("boolean"))),
        ServerSettingsService::call,
        "enforce_allowlist",
    ),
    incoming(
        "minecraft:serversettings/use_allowlist",
        "Get whether the allowlist is enabled on the server",
        None,
        Some(field("used", Primitive("boolean"))),
        ServerSettingsService::call,
        "use_allowlist",
    ),
    incoming(
        "minecraft:serversettings/use_allowlist/set",
        "Enable or disable the allowlist on the server (controls whether only allowlisted players can join)",
        Some(field("use", Primitive("boolean"))),
        Some(field("used", Primitive("boolean"))),
        ServerSettingsService::call,
        "use_allowlist",
    ),
    incoming(
        "minecraft:serversettings/max_players",
        "Get the maximum number of players allowed to connect to the server",
        None,
        Some(field("max", Primitive("integer"))),
        ServerSettingsService::call,
        "max_players",
    ),
    incoming(
        "minecraft:serversettings/max_players/set",
        "Set the maximum number of players allowed to connect to the server",
        Some(field("max", Primitive("integer"))),
        Some(field("max", Primitive("integer"))),
        ServerSettingsService::call,
        "max_players",
    ),
    incoming(
        "minecraft:serversettings/pause_when_empty_seconds",
        "Get the number of seconds before the game is automatically paused when no players are online",
        None,
        Some(field("seconds", Primitive("integer"))),
        ServerSettingsService::call,
        "pause_when_empty_seconds",
    ),
    incoming(
        "minecraft:serversettings/pause_when_empty_seconds/set",
        "Set the number of seconds before the game is automatically paused when no players are online",
        Some(field("seconds", Primitive("integer"))),
        Some(field("seconds", Primitive("integer"))),
        ServerSettingsService::call,
        "pause_when_empty_seconds",
    ),
    incoming(
        "minecraft:serversettings/player_idle_timeout",
        "Get the number of seconds before idle players are automatically kicked from the server",
        None,
        Some(field("seconds", Primitive("integer"))),
        ServerSettingsService::call,
        "player_idle_timeout",
    ),
    incoming(
        "minecraft:serversettings/player_idle_timeout/set",
        "Set the number of seconds before idle players are automatically kicked from the server",
        Some(field("seconds", Primitive("integer"))),
        Some(field("seconds", Primitive("integer"))),
        ServerSettingsService::call,
        "player_idle_timeout",
    ),
    incoming(
        "minecraft:serversettings/allow_flight",
        "Get whether flight is allowed for players in Survival mode",
        None,
        Some(field("allowed", Primitive("boolean"))),
        ServerSettingsService::call,
        "allow_flight",
    ),
    incoming(
        "minecraft:serversettings/allow_flight/set",
        "Allow or disallow flight for players in Survival mode",
        Some(field("allow", Primitive("boolean"))),
        Some(field("allowed", Primitive("boolean"))),
        ServerSettingsService::call,
        "allow_flight",
    ),
    incoming(
        "minecraft:serversettings/motd",
        "Get the server's message of the day displayed to players",
        None,
        Some(field("message", Primitive("string"))),
        ServerSettingsService::call,
        "motd",
    ),
    incoming(
        "minecraft:serversettings/motd/set",
        "Set the server's message of the day displayed to players",
        Some(field("message", Primitive("string"))),
        Some(field("message", Primitive("string"))),
        ServerSettingsService::call,
        "motd",
    ),
    incoming(
        "minecraft:serversettings/spawn_protection_radius",
        "Get the spawn protection radius in blocks (only operators can edit within this area)",
        None,
        Some(field("radius", Primitive("integer"))),
        ServerSettingsService::call,
        "spawn_protection_radius",
    ),
    incoming(
        "minecraft:serversettings/spawn_protection_radius/set",
        "Set the spawn protection radius in blocks (only operators can edit within this area)",
        Some(field("radius", Primitive("integer"))),
        Some(field("radius", Primitive("integer"))),
        ServerSettingsService::call,
        "spawn_protection_radius",
    ),
    incoming(
        "minecraft:serversettings/force_game_mode",
        "Get whether players are forced to use the server's default game mode",
        None,
        Some(field("forced", Primitive("boolean"))),
        ServerSettingsService::call,
        "force_game_mode",
    ),
    incoming(
        "minecraft:serversettings/force_game_mode/set",
        "Enable or disable forcing players to use the server's default game mode",
        Some(field("force", Primitive("boolean"))),
        Some(field("forced", Primitive("boolean"))),
        ServerSettingsService::call,
        "force_game_mode",
    ),
    incoming(
        "minecraft:serversettings/game_mode",
        "Get the server's default game mode",
        None,
        Some(field("mode", Reference("game_type"))),
        ServerSettingsService::call,
        "game_mode",
    ),
    incoming(
        "minecraft:serversettings/game_mode/set",
        "Set the server's default game mode",
        Some(field("mode", Reference("game_type"))),
        Some(field("mode", Reference("game_type"))),
        ServerSettingsService::call,
        "game_mode",
    ),
    incoming(
        "minecraft:serversettings/view_distance",
        "Get the server's view distance in chunks",
        None,
        Some(field("distance", Primitive("integer"))),
        ServerSettingsService::call,
        "view_distance",
    ),
    incoming(
        "minecraft:serversettings/view_distance/set",
        "Set the server's view distance in chunks",
        Some(field("distance", Primitive("integer"))),
        Some(field("distance", Primitive("integer"))),
        ServerSettingsService::call,
        "view_distance",
    ),
    incoming(
        "minecraft:serversettings/simulation_distance",
        "Get the server's simulation distance in chunks",
        None,
        Some(field("distance", Primitive("integer"))),
        ServerSettingsService::call,
        "simulation_distance",
    ),
    incoming(
        "minecraft:serversettings/simulation_distance/set",
        "Set the server's simulation distance in chunks",
        Some(field("distance", Primitive("integer"))),
        Some(field("distance", Primitive("integer"))),
        ServerSettingsService::call,
        "simulation_distance",
    ),
    incoming(
        "minecraft:serversettings/accept_transfers",
        "Get whether the server accepts player transfers from other servers",
        None,
        Some(field("accepted", Primitive("boolean"))),
        ServerSettingsService::call,
        "accept_transfers",
    ),
    incoming(
        "minecraft:serversettings/accept_transfers/set",
        "Enable or disable accepting player transfers from other servers",
        Some(field("accept", Primitive("boolean"))),
        Some(field("accepted", Primitive("boolean"))),
        ServerSettingsService::call,
        "accept_transfers",
    ),
    incoming(
        "minecraft:serversettings/status_heartbeat_interval",
        "Get the interval in seconds between server status heartbeats",
        None,
        Some(field("seconds", Primitive("integer"))),
        ServerSettingsService::call,
        "status_heartbeat_interval",
    ),
    incoming(
        "minecraft:serversettings/status_heartbeat_interval/set",
        "Set the interval in seconds between server status heartbeats",
        Some(field("seconds", Primitive("integer"))),
        Some(field("seconds", Primitive("integer"))),
        ServerSettingsService::call,
        "status_heartbeat_interval",
    ),
    incoming(
        "minecraft:serversettings/operator_user_permission_level",
        "Get default operator permission level",
        None,
        Some(field("level", Primitive("integer"))),
        ServerSettingsService::call,
        "operator_user_permission_level",
    ),
    incoming(
        "minecraft:serversettings/operator_user_permission_level/set",
        "Set default operator permission level",
        Some(field("level", Primitive("integer"))),
        Some(field("level", Primitive("integer"))),
        ServerSettingsService::call,
        "operator_user_permission_level",
    ),
    incoming(
        "minecraft:serversettings/hide_online_players",
        "Get whether the server hides online player information from status queries",
        None,
        Some(field("hidden", Primitive("boolean"))),
        ServerSettingsService::call,
        "hide_online_players",
    ),
    incoming(
        "minecraft:serversettings/hide_online_players/set",
        "Enable or disable hiding online player information from status queries",
        Some(field("hide", Primitive("boolean"))),
        Some(field("hidden", Primitive("boolean"))),
        ServerSettingsService::call,
        "hide_online_players",
    ),
    incoming(
        "minecraft:serversettings/status_replies",
        "Get whether the server responds to connection status requests",
        None,
        Some(field("enabled", Primitive("boolean"))),
        ServerSettingsService::call,
        "status_replies",
    ),
    incoming(
        "minecraft:serversettings/status_replies/set",
        "Enable or disable the server responding to connection status requests",
        Some(field("enable", Primitive("boolean"))),
        Some(field("enabled", Primitive("boolean"))),
        ServerSettingsService::call,
        "status_replies",
    ),
    incoming(
        "minecraft:serversettings/entity_broadcast_range",
        "Get the entity broadcast range as a percentage",
        None,
        Some(field("percentage_points", Primitive("integer"))),
        ServerSettingsService::call,
        "entity_broadcast_range",
    ),
    incoming(
        "minecraft:serversettings/entity_broadcast_range/set",
        "Set the entity broadcast range as a percentage",
        Some(field("percentage_points", Primitive("integer"))),
        Some(field("percentage_points", Primitive("integer"))),
        ServerSettingsService::call,
        "entity_broadcast_range",
    ),
    incoming(
        "minecraft:gamerules",
        "Get the available game rule keys and their current values",
        None,
        Some(field("gamerules", ReferenceArray("typed_game_rule"))),
        GameRulesService::call,
        "",
    ),
    incoming(
        "minecraft:gamerules/update",
        "Update game rule value",
        Some(field("gamerule", Reference("untyped_game_rule"))),
        Some(field("gamerule", Reference("typed_game_rule"))),
        GameRulesService::call,
        "update",
    ),
];

impl OutgoingRpcMethods {
    pub const SERVER_STARTED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/server/started",
        "Server started",
        None,
        false,
    );
    pub const SERVER_SHUTTING_DOWN: OutgoingRpcMethod = outgoing(
        "minecraft:notification/server/stopping",
        "Server shutting down",
        None,
        false,
    );
    pub const SERVER_SAVE_STARTED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/server/saving",
        "Server save started",
        None,
        false,
    );
    pub const SERVER_SAVE_COMPLETED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/server/saved",
        "Server save completed",
        None,
        false,
    );
    pub const SERVER_ACTIVITY_OCCURRED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/server/activity",
        "Server activity occurred. Rate limited to 1 notification per 30 seconds",
        None,
        false,
    );
    pub const WORLD_UPGRADE_STARTED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/world/upgrade_started",
        "World upgrade started",
        None,
        true,
    );
    pub const WORLD_UPGRADE_PROGRESS: OutgoingRpcMethod = outgoing(
        "minecraft:notification/world/upgrade_progress",
        "World upgrade progress. Rate limited to 1 notification per second",
        Some(field("progress", Primitive("number"))),
        true,
    );
    pub const WORLD_UPGRADE_FINISHED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/world/upgrade_finished",
        "World upgrade finished",
        None,
        true,
    );
    pub const WORLD_UPGRADE_FAILED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/world/upgrade_failed",
        "World upgrade failed",
        Some(field("reason", Primitive("string"))),
        true,
    );
    pub const PLAYER_JOINED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/players/joined",
        "Player joined",
        Some(field("player", Reference("player"))),
        false,
    );
    pub const PLAYER_LEFT: OutgoingRpcMethod = outgoing(
        "minecraft:notification/players/left",
        "Player left",
        Some(field("player", Reference("player"))),
        false,
    );
    pub const PLAYER_OPED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/operators/added",
        "Player was oped",
        Some(field("player", Reference("operator"))),
        false,
    );
    pub const PLAYER_DEOPED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/operators/removed",
        "Player was deoped",
        Some(field("player", Reference("operator"))),
        false,
    );
    pub const PLAYER_ADDED_TO_ALLOWLIST: OutgoingRpcMethod = outgoing(
        "minecraft:notification/allowlist/added",
        "Player was added to allowlist",
        Some(field("player", Reference("player"))),
        false,
    );
    pub const PLAYER_REMOVED_FROM_ALLOWLIST: OutgoingRpcMethod = outgoing(
        "minecraft:notification/allowlist/removed",
        "Player was removed from allowlist",
        Some(field("player", Reference("player"))),
        false,
    );
    pub const IP_BANNED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/ip_bans/added",
        "Ip was added to ip ban list",
        Some(field("player", Reference("ip_ban"))),
        false,
    );
    pub const IP_UNBANNED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/ip_bans/removed",
        "Ip was removed from ip ban list",
        Some(field("player", Primitive("string"))),
        false,
    );
    pub const PLAYER_BANNED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/bans/added",
        "Player was added to ban list",
        Some(field("player", Reference("user_ban"))),
        false,
    );
    pub const PLAYER_UNBANNED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/bans/removed",
        "Player was removed from ban list",
        Some(field("player", Reference("player"))),
        false,
    );
    pub const GAMERULE_CHANGED: OutgoingRpcMethod = outgoing(
        "minecraft:notification/gamerules/updated",
        "Gamerule was changed",
        Some(field("gamerule", Reference("typed_game_rule"))),
        false,
    );
    pub const STATUS_HEARTBEAT: OutgoingRpcMethod = outgoing(
        "minecraft:notification/server/status",
        "Server status heartbeat, including before the server has spun up",
        Some(field("status", Reference("server_state"))),
        true,
    );
    pub const ALL: &'static [OutgoingRpcMethod] = &[
        Self::SERVER_STARTED,
        Self::SERVER_SHUTTING_DOWN,
        Self::SERVER_SAVE_STARTED,
        Self::SERVER_SAVE_COMPLETED,
        Self::SERVER_ACTIVITY_OCCURRED,
        Self::WORLD_UPGRADE_STARTED,
        Self::WORLD_UPGRADE_PROGRESS,
        Self::WORLD_UPGRADE_FINISHED,
        Self::WORLD_UPGRADE_FAILED,
        Self::PLAYER_JOINED,
        Self::PLAYER_LEFT,
        Self::PLAYER_OPED,
        Self::PLAYER_DEOPED,
        Self::PLAYER_ADDED_TO_ALLOWLIST,
        Self::PLAYER_REMOVED_FROM_ALLOWLIST,
        Self::IP_BANNED,
        Self::IP_UNBANNED,
        Self::PLAYER_BANNED,
        Self::PLAYER_UNBANNED,
        Self::GAMERULE_CHANGED,
        Self::STATUS_HEARTBEAT,
    ];
}
