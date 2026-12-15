//! Status, query, tick and server lifecycle events.
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroU16;
use std::time::Instant;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub suggestion: String,
    pub tooltip: Option<Component>,
}

payload! { AsyncTabCompleteEvent {
    sender: Handle, buffer: String, is_command: bool, location: Option<Location>,
    completions: Vec<Completion> => set_completions,
} defaults { handled: bool => set_handled = false } }

impl AsyncTabCompleteEvent {
    pub fn is_handled(&self) -> bool {
        self.handled() || !self.completions.borrow().is_empty()
    }

    pub fn add_completion(&self, completion: Completion) {
        self.completions.borrow_mut().push(completion);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryType {
    Basic,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInformation {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryResponse {
    pub motd: String,
    pub game_version: String,
    pub map: String,
    pub current_players: Quantity,
    pub max_players: Quantity,
    pub hostname: String,
    /// An omitted port represents the Java builder's default of zero.
    pub port: Option<NonZeroU16>,
    pub players: Vec<String>,
    pub server_version: String,
    pub plugins: Vec<PluginInformation>,
}

payload! { GS4QueryEvent {
    query_type: QueryType, querier_address: IpAddr, response: QueryResponse => set_response,
} }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusClient {
    pub socket_address: ConnectionAddress,
    pub protocol_version: i32,
    pub virtual_host: Option<SocketAddr>,
    pub is_legacy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedPlayerInfo {
    pub name: String,
    pub id: Uuid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnlinePlayer {
    pub player: Handle,
    pub id: Uuid,
}

payload! { ServerListPingEvent {
    hostname: String, address: ConnectionAddress, motd: Component => set_motd,
    num_players: Quantity => _, max_players: Quantity => set_max_players,
} defaults {
    hide_players: bool => set_hide_players = false,
    icon: Option<Vec<u8>> = None,
} }

impl ServerListPingEvent {
    pub fn visible_num_players(&self) -> Option<Quantity> {
        (!self.hide_players()).then(|| self.num_players())
    }

    pub fn visible_max_players(&self) -> Option<Quantity> {
        (!self.hide_players()).then(|| self.max_players())
    }

    pub fn set_server_icon(&self, icon: Option<Vec<u8>>) {
        self.icon.replace(icon.filter(|bytes| !bytes.is_empty()));
    }
}

payload! { PaperServerListPingEvent using from_base: (base: ServerListPingEvent) {
    client: StatusClient, version: String => set_version,
    protocol_version: i32 => set_protocol_version, online_players: Vec<OnlinePlayer> => _,
} defaults {
    listed_players: Vec<ListedPlayerInfo> => set_listed_players = Vec::new(),
    original_player_count: bool = true,
} }

impl PaperServerListPingEvent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        client: StatusClient,
        motd: Component,
        num_players: Quantity,
        max_players: Quantity,
        version: String,
        protocol_version: i32,
        icon: Option<Vec<u8>>,
        online_players: Vec<OnlinePlayer>,
    ) -> Self {
        let base = ServerListPingEvent::new(
            String::new(),
            client.socket_address.clone(),
            motd,
            num_players,
            max_players,
        );
        base.set_server_icon(icon);
        Self::from_base(base, client, version, protocol_version, online_players)
    }

    pub fn num_players(&self) -> Option<Quantity> {
        self.base.visible_num_players()
    }

    pub fn max_players(&self) -> Option<Quantity> {
        self.base.visible_max_players()
    }

    pub fn add_listed_player(&self, player: ListedPlayerInfo) {
        self.listed_players.borrow_mut().push(player);
    }

    pub fn set_num_players(&self, count: Quantity) {
        if self.base.num_players() != count {
            self.base.num_players.replace(count);
            self.original_player_count.replace(false);
        }
    }

    /// Mirrors removing a player through Paper's legacy ping iterator.
    pub fn remove_online_player(&self, player: Handle) -> bool {
        let mut players = self.online_players.borrow_mut();
        let Some(index) = players.iter().position(|entry| entry.player == player) else {
            return false;
        };
        let id = players.remove(index).id;
        self.listed_players
            .borrow_mut()
            .retain(|entry| entry.id != id);
        if self.original_player_count() {
            self.base
                .num_players
                .replace(self.base.num_players().saturating_decrement());
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerException {
    pub class: String,
    pub message: Option<String>,
    pub stack_trace: Vec<String>,
    pub cause: Option<Box<ServerException>>,
}

payload! { ServerExceptionEvent { exception: ServerException } }
payload! { ServerTickStartEvent { tick_number: i32 } }
payload! { ServerTickEndEvent {
    tick_number: i32, tick_duration: f64, initial_time_remaining_nanos: i64,
} defaults { sampled_at: Instant = Instant::now() } }

impl ServerTickEndEvent {
    pub fn time_remaining_nanos(&self) -> i64 {
        let remaining = i128::from(self.initial_time_remaining_nanos)
            - self.sampled_at().elapsed().as_nanos() as i128;
        remaining.max(i128::from(i64::MIN)) as i64
    }
}

payload! { WhitelistToggleEvent { enabled: bool } }
payload! { AsyncServerDataFixerRemoveBlockEntityEvent {
    world_key: Key, block_entity_type: Key, block_position: BlockPosition,
    persistent_data: BTreeMap<Key, Vec<u8>>,
} }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReloadCause {
    Command,
    Plugin,
}

payload! { ServerResourcesReloadedEvent { cause: ReloadCause } }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhitelistStatus {
    Added,
    Removed,
}

payload! { WhitelistStateUpdateEvent { player_profile: PlayerProfile, status: WhitelistStatus } }
