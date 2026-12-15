//! Management method implementations and their wire payloads.

use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::api::{MethodInfo, PlayerDto, Schema};
use super::errors::RpcError;
use super::internalapi::{
    DisconnectCause, ListStore, MinecraftApi, Setting, SettingValue, player_key,
};
use super::protocol::JsonRpcUtils;
use super::registry::{IncomingRpcMethods, OutgoingRpcMethods};
use crate::gamerules::{Rule, Value as RuleValue};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClientInfo {
    pub connection_id: u32,
}

pub(super) fn decode<T: DeserializeOwned>(value: Value) -> Result<T, RpcError> {
    serde_json::from_value(value).map_err(|error| RpcError::InvalidParameter(error.to_string()))
}

fn params<T: DeserializeOwned>(value: Option<Value>) -> Result<T, RpcError> {
    decode(value.ok_or(RpcError::Internal)?)
}

pub(super) fn encode(value: impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|error| RpcError::Encode(error.to_string()))
}

fn lenient_optional<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    de: D,
) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(de)?).ok())
}

fn optional_java_int<'de, D: Deserializer<'de>>(de: D) -> Result<Option<i32>, D::Error> {
    Ok(Option::<serde_json::Number>::deserialize(de)?
        .as_ref()
        .map(super::protocol::java_int))
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translatable: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_optional"
    )]
    pub translatable_params: Option<Vec<String>>,
}

impl Message {
    pub fn translation(key: &str) -> Self {
        Self {
            translatable: Some(key.into()),
            ..Self::default()
        }
    }

    /// Convert to the network chat component representation used by the host.
    pub fn as_component(&self) -> Option<Value> {
        if let Some(key) = &self.translatable {
            let mut component = serde_json::json!({"translate": key});
            if let Some(args) = &self.translatable_params {
                component["with"] = serde_json::json!(args);
            }
            Some(component)
        } else {
            self.literal
                .as_ref()
                .map(|text| serde_json::json!({"text": text}))
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct UserBanDto {
    pub player: PlayerDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::instant::deserialize"
    )]
    pub expires: Option<String>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct IpBanDto {
    pub ip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::instant::deserialize"
    )]
    pub expires: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct IncomingIpBanDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<PlayerDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::instant::deserialize"
    )]
    pub expires: Option<String>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorDto {
    pub player: PlayerDto,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_java_int"
    )]
    pub permission_level: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypasses_player_limit: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct KickDto {
    pub player: PlayerDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ServerVersion {
    pub name: &'static str,
    pub protocol: i32,
}

impl ServerVersion {
    pub const CURRENT: Self = Self {
        name: "26.3",
        protocol: 777,
    };
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ServerState {
    pub started: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub players: Vec<PlayerDto>,
    pub version: ServerVersion,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMessage {
    pub message: Message,
    pub overlay: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_optional"
    )]
    pub receiving_players: Option<Vec<PlayerDto>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum GameRuleValue {
    Boolean(bool),
    Integer(i32),
}

impl<'de> Deserialize<'de> for GameRuleValue {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        match Value::deserialize(de)? {
            Value::Bool(value) => Ok(Self::Boolean(value)),
            Value::Number(value) => Ok(Self::Integer(super::protocol::java_int(&value))),
            value => Err(serde::de::Error::custom(format!(
                "Expected boolean or number, got {value}"
            ))),
        }
    }
}

impl From<RuleValue> for GameRuleValue {
    fn from(value: RuleValue) -> Self {
        match value {
            RuleValue::Bool(value) => Self::Boolean(value),
            RuleValue::Int(value) => Self::Integer(value),
        }
    }
}

impl From<GameRuleValue> for RuleValue {
    fn from(value: GameRuleValue) -> Self {
        match value {
            GameRuleValue::Boolean(value) => Self::Bool(value),
            GameRuleValue::Integer(value) => Self::Int(value),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameRuleType {
    Integer,
    Boolean,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GameRuleUpdate {
    pub key: String,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<GameRuleType>,
    pub value: GameRuleValue,
}

impl GameRuleUpdate {
    pub fn from_rule(rule: Rule, value: RuleValue) -> Self {
        let kind = match value {
            RuleValue::Bool(_) => GameRuleType::Boolean,
            RuleValue::Int(_) => GameRuleType::Integer,
        };
        Self {
            key: rule.identifier().into(),
            kind: Some(kind),
            value: value.into(),
        }
    }
}

#[derive(Serialize)]
pub struct DiscoverInfo {
    pub title: &'static str,
    pub version: &'static str,
}

#[derive(Serialize)]
pub struct DiscoverComponents {
    pub schemas: BTreeMap<&'static str, Schema>,
}

#[derive(Serialize)]
pub struct DiscoverResponse {
    pub openrpc: &'static str,
    pub info: DiscoverInfo,
    pub methods: Vec<MethodInfo>,
    pub components: DiscoverComponents,
}

pub struct DiscoveryService;

impl DiscoveryService {
    pub fn discover() -> DiscoverResponse {
        DiscoverResponse {
            openrpc: JsonRpcUtils::OPEN_RPC_VERSION,
            info: DiscoverInfo {
                title: "Minecraft Server JSON-RPC",
                version: "3.1.0",
            },
            methods: IncomingRpcMethods::all()
                .filter(|method| method.discoverable)
                .map(|method| method.info())
                .chain(OutgoingRpcMethods::ALL.iter().map(|method| method.info()))
                .collect(),
            components: DiscoverComponents {
                schemas: Schema::registry()
                    .into_iter()
                    .map(|component| (component.name, component.schema))
                    .collect(),
            },
        }
    }

    pub(super) fn call(
        _: &MinecraftApi,
        _: &str,
        _: Option<Value>,
        _: ClientInfo,
    ) -> Result<Value, RpcError> {
        encode(Self::discover())
    }
}

fn resolved_players(api: &MinecraftApi, input: Option<Value>) -> Result<Vec<PlayerDto>, RpcError> {
    Ok(params::<Vec<PlayerDto>>(input)?
        .iter()
        .filter_map(|player| api.player_list.resolve_user(player))
        .collect())
}

fn replace<E: Clone + Eq + std::hash::Hash>(
    list: &(impl ListStore<E> + ?Sized),
    replacement: Vec<E>,
    key: impl Fn(&E) -> &str,
    client: ClientInfo,
) -> Vec<E> {
    let old = list.entries().into_iter().collect::<HashSet<_>>();
    let new = replacement.into_iter().collect::<HashSet<_>>();
    for entry in old.difference(&new) {
        list.remove(key(entry), client);
    }
    new.difference(&old).cloned().collect()
}

fn kick_unlisted(api: &MinecraftApi, client: ClientInfo) {
    if api.settings.get(Setting::UseAllowlist) != SettingValue::Bool(true)
        || api.settings.get(Setting::EnforceAllowlist) != SettingValue::Bool(true)
    {
        return;
    }
    let allowed = api.allow_list.entries();
    let operators = api.operators.entries();
    for player in api.player_list.players() {
        let key = player_key(&player.profile);
        if !allowed.iter().any(|entry| player_key(entry) == key)
            && !operators
                .iter()
                .any(|entry| player_key(&entry.player) == key)
        {
            api.player_list.disconnect(
                &player,
                api.player_list.allowlist_kick_message(),
                DisconnectCause::Allowlist,
                client,
            );
        }
    }
}

pub struct AllowlistService;

impl AllowlistService {
    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        let list = &*api.allow_list;
        match operation {
            "" => {}
            "clear" => list.clear(client),
            "remove" => {
                for player in resolved_players(api, input)? {
                    list.remove(player_key(&player), client);
                }
                kick_unlisted(api, client);
            }
            "set" | "add" => {
                let mut players = resolved_players(api, input)?;
                if operation == "set" {
                    players = replace(list, players, player_key, client);
                }
                for player in players {
                    list.add(player, client);
                }
                if operation == "set" {
                    kick_unlisted(api, client);
                }
            }
            _ => return Err(RpcError::Internal),
        }
        encode(list.entries())
    }
}

const BAN_SOURCE: &str = "Management server";

pub struct BanlistService;

impl BanlistService {
    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        let list = api.ban_list.user_bans();
        match operation {
            "" => {}
            "clear" => list.clear(client),
            "remove" => {
                for player in resolved_players(api, input)? {
                    list.remove(player_key(&player), client);
                }
            }
            "add" | "set" => {
                let mut bans = params::<Vec<UserBanDto>>(input)?
                    .into_iter()
                    .filter_map(|mut ban| {
                        ban.player = api.player_list.resolve_user(&ban.player)?;
                        ban.source.get_or_insert_with(|| BAN_SOURCE.into());
                        Some(ban)
                    })
                    .collect();
                if operation == "set" {
                    bans = replace(list, bans, |ban| player_key(&ban.player), client);
                }
                for ban in bans {
                    let player = ban.player.clone();
                    list.add(ban, client);
                    if let Some(connected) = api.player_list.player(&player) {
                        api.player_list.disconnect(
                            &connected,
                            Message::translation("multiplayer.disconnect.banned"),
                            DisconnectCause::Banned,
                            client,
                        );
                    }
                }
            }
            _ => return Err(RpcError::Internal),
        }
        encode(list.entries())
    }
}

pub struct IpBanlistService;

impl IpBanlistService {
    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        let list = api.ban_list.ip_bans();
        match operation {
            "" => {}
            "clear" => list.clear(client),
            "remove" => {
                for address in params::<Vec<String>>(input)? {
                    list.remove(&address, client);
                }
            }
            "add" | "set" => {
                let bans = if operation == "set" {
                    let replacement = params::<Vec<IpBanDto>>(input)?
                        .into_iter()
                        .filter_map(|mut ban| {
                            ban.ip.parse::<IpAddr>().ok()?;
                            ban.source.get_or_insert_with(|| BAN_SOURCE.into());
                            Some(ban)
                        })
                        .collect();
                    replace(list, replacement, |ban| &ban.ip, client)
                } else {
                    params::<Vec<IncomingIpBanDto>>(input)?
                        .into_iter()
                        .filter_map(|ban| {
                            let address = ban
                                .ip
                                .filter(|ip| ip.parse::<IpAddr>().is_ok())
                                .or_else(|| {
                                    let selector = ban.player.as_ref()?;
                                    api.player_list
                                        .player(selector)
                                        .map(|player| player.address)
                                })?;
                            Some(IpBanDto {
                                ip: address,
                                reason: ban.reason,
                                source: ban.source.or_else(|| Some(BAN_SOURCE.into())),
                                expires: ban.expires,
                            })
                        })
                        .collect()
                };
                for ban in bans {
                    let address = ban.ip.clone();
                    list.add(ban, client);
                    for player in api
                        .player_list
                        .players()
                        .into_iter()
                        .filter(|player| player.address == address)
                    {
                        api.player_list.disconnect(
                            &player,
                            Message::translation("multiplayer.disconnect.ip_banned"),
                            DisconnectCause::IpBanned,
                            client,
                        );
                    }
                }
            }
            _ => return Err(RpcError::Internal),
        }
        encode(list.entries())
    }
}

pub struct OperatorService;

impl OperatorService {
    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        let list = &*api.operators;
        match operation {
            "" => {}
            "clear" => list.clear(client),
            "remove" => {
                for player in resolved_players(api, input)? {
                    list.remove(player_key(&player), client);
                }
            }
            "add" | "set" => {
                let mut operators = params::<Vec<OperatorDto>>(input)?
                    .into_iter()
                    .filter_map(|mut op| {
                        op.player = api.player_list.resolve_user(&op.player)?;
                        op.permission_level = op.permission_level.map(|level| level.clamp(0, 4));
                        Some(op)
                    })
                    .collect();
                if operation == "set" {
                    operators = replace(list, operators, |op| player_key(&op.player), client);
                }
                for mut op in operators {
                    let SettingValue::Integer(default) =
                        api.settings.get(Setting::OperatorUserPermissionLevel)
                    else {
                        return Err(RpcError::Internal);
                    };
                    op.permission_level.get_or_insert(default);
                    op.bypasses_player_limit.get_or_insert_with(|| {
                        list.entries().iter().any(|current| {
                            player_key(&current.player) == player_key(&op.player)
                                && current.bypasses_player_limit == Some(true)
                        })
                    });
                    list.add(op, client);
                }
            }
            _ => return Err(RpcError::Internal),
        }
        encode(list.entries())
    }
}

pub struct PlayerService;

impl PlayerService {
    pub fn get(api: &MinecraftApi) -> Vec<PlayerDto> {
        api.player_list
            .players()
            .into_iter()
            .map(|player| player.profile)
            .collect()
    }

    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        if operation.is_empty() {
            return encode(Self::get(api));
        }
        let mut kicked = Vec::new();
        for kick in params::<Vec<KickDto>>(input)? {
            if let Some(player) = api.player_list.player(&kick.player) {
                let message = kick
                    .message
                    .filter(|m| m.as_component().is_some())
                    .unwrap_or_else(|| Message::translation("multiplayer.disconnect.kicked"));
                api.player_list
                    .disconnect(&player, message, DisconnectCause::Kicked, client);
                kicked.push(kick.player);
            }
        }
        encode(kicked)
    }
}

pub struct ServerStateService;

impl ServerStateService {
    pub fn status(api: &MinecraftApi) -> ServerState {
        let started = api.server_state.is_ready();
        ServerState {
            started,
            players: if started {
                PlayerService::get(api)
            } else {
                Vec::new()
            },
            version: ServerVersion::CURRENT,
        }
    }

    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        match operation {
            "status" => encode(Self::status(api)),
            "save" => encode(
                api.server_state
                    .save_everything(true, params(input)?, true, client),
            ),
            "stop" => {
                let state = api.server_state.clone();
                api.submit(move || state.halt(false, client))?;
                encode(true)
            }
            "system_message" => {
                let SystemMessage {
                    message,
                    overlay,
                    receiving_players,
                } = params(input)?;
                if message.as_component().is_none() {
                    return encode(false);
                }
                if let Some(players) = receiving_players {
                    if players.is_empty() {
                        return encode(false);
                    }
                    for selector in players {
                        if let Some(player) = api.player_list.player(&selector) {
                            api.player_list
                                .send_system_message(&player, &message, overlay);
                        }
                    }
                } else {
                    api.server_state
                        .broadcast_system_message(&message, overlay, client);
                }
                encode(true)
            }
            _ => Err(RpcError::Internal),
        }
    }
}

pub struct GameRulesService;

impl GameRulesService {
    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        if operation.is_empty() {
            return encode(api.game_rules.rules());
        }
        #[derive(Deserialize)]
        struct UntypedRule {
            key: String,
            value: GameRuleValue,
        }
        let UntypedRule { key, value } = params(input)?;
        let update = api.game_rules.update(
            GameRuleUpdate {
                key,
                kind: None,
                value,
            },
            client,
        )?;
        encode(update)
    }
}

pub struct ServerSettingsService;

impl ServerSettingsService {
    pub(super) fn call(
        api: &MinecraftApi,
        operation: &str,
        input: Option<Value>,
        client: ClientInfo,
    ) -> Result<Value, RpcError> {
        let setting = Setting::from_path(operation).ok_or(RpcError::Internal)?;
        let Some(input) = input else {
            return encode(api.settings.get(setting));
        };
        let value = api.settings.set(setting, setting.decode(input)?, client)?;
        match (setting, &value) {
            (Setting::UseAllowlist | Setting::EnforceAllowlist, _) => kick_unlisted(api, client),
            (Setting::StatusHeartbeatInterval, SettingValue::Integer(seconds)) => {
                api.set_heartbeat_interval(*seconds)
            }
            _ => {}
        }
        encode(value)
    }
}
