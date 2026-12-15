//! Paper status clients, legacy MOTDs and server-list ping events.

use std::net::{Ipv4Addr, SocketAddr};

use super::{
    Uuid,
    profile::{CraftPlayerProfile, GameProfile, NameAndId},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualHost {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperNetworkClient {
    pub socket_address: Option<SocketAddr>,
    pub protocol_version: i32,
    pub virtual_host: Option<VirtualHost>,
}

impl PaperNetworkClient {
    pub fn address(&self) -> SocketAddr {
        self.socket_address
            .unwrap_or_else(|| (Ipv4Addr::LOCALHOST, 0).into())
    }

    pub fn prepare_virtual_host(host: &str, port: u16) -> VirtualHost {
        let host = host.split_once('\0').map_or(host, |(host, _)| host);
        VirtualHost {
            host: host.strip_suffix('.').unwrap_or(host).into(),
            port,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperStatusClient(pub PaperNetworkClient);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperLegacyStatusClient(pub PaperNetworkClient);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusClient {
    Modern(PaperStatusClient),
    Legacy(PaperLegacyStatusClient),
}

impl StatusClient {
    pub fn connection(&self) -> &PaperNetworkClient {
        match self {
            Self::Modern(PaperStatusClient(client))
            | Self::Legacy(PaperLegacyStatusClient(client)) => client,
        }
    }
    pub fn is_legacy(&self) -> bool {
        matches!(self, Self::Legacy(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusPlayerList {
    pub max: i32,
    pub online: i32,
    pub sample: Vec<NameAndId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerStatus {
    pub motd: String,
    pub version: String,
    pub protocol_version: i32,
    pub players: Option<StatusPlayerList>,
    pub icon: Option<Vec<u8>>,
    pub enforce_secure_profile: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PingInput {
    pub motd: String,
    pub brand: String,
    pub server_version: String,
    pub player_count: i32,
    pub max_players: i32,
    pub online_players: Vec<NameAndId>,
    pub icon: Option<Vec<u8>>,
    pub enforce_secure_profile: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperServerListPingEventImpl {
    pub client: StatusClient,
    pub motd: String,
    pub version: String,
    pub protocol_version: i32,
    pub icon: Option<Vec<u8>>,
    pub hide_players: bool,
    pub cancelled: bool,
    num_players: i32,
    pub max_players: i32,
    original_player_count: bool,
    online_players: Vec<NameAndId>,
    listed_players: Vec<NameAndId>,
}

impl PaperServerListPingEventImpl {
    fn new(
        input: PingInput,
        client: StatusClient,
        protocol_version: i32,
        sample: Vec<NameAndId>,
    ) -> Self {
        let icon = if client.is_legacy() { None } else { input.icon };
        Self {
            client,
            motd: input.motd,
            version: format!("{} {}", input.brand, input.server_version),
            protocol_version,
            icon,
            hide_players: false,
            cancelled: false,
            num_players: input.player_count,
            max_players: input.max_players,
            original_player_count: true,
            online_players: input.online_players,
            listed_players: sample,
        }
    }
    pub fn num_players(&self) -> i32 {
        if self.hide_players {
            -1
        } else {
            self.num_players
        }
    }
    pub fn max_players(&self) -> i32 {
        if self.hide_players {
            -1
        } else {
            self.max_players
        }
    }

    pub fn set_num_players(&mut self, count: i32) {
        if self.num_players != count {
            self.original_player_count = false;
            self.num_players = count;
        }
    }
    pub fn online_players(&self) -> &[NameAndId] {
        &self.online_players
    }
    pub fn listed_players(&mut self) -> &mut Vec<NameAndId> {
        &mut self.listed_players
    }

    pub fn player_sample(&self) -> impl Iterator<Item = CraftPlayerProfile> + '_ {
        self.listed_players.iter().map(|player| {
            CraftPlayerProfile::from_game_profile(GameProfile {
                id: player.id,
                name: player.name.clone(),
                properties: Vec::new(),
            })
        })
    }

    pub fn remove_online_player(&mut self, id: Uuid) -> bool {
        let Some(index) = self
            .online_players
            .iter()
            .position(|player| player.id == id)
        else {
            return false;
        };
        self.online_players.remove(index);
        self.listed_players.retain(|player| player.id != id);
        if self.original_player_count {
            self.num_players = self.num_players.saturating_sub(1);
        }
        true
    }
}

pub struct StandardPaperServerListPingEventImpl;

impl StandardPaperServerListPingEventImpl {
    pub fn process_request(
        input: PingInput,
        client: PaperStatusClient,
        cached: Option<ServerStatus>,
        dispatch: impl FnOnce(&mut PaperServerListPingEventImpl),
    ) -> Option<ServerStatus> {
        let protocol = cached.as_ref().map_or(-1, |status| status.protocol_version);
        let sample = cached
            .and_then(|status| status.players)
            .map_or_else(Vec::new, |players| players.sample);
        let enforce_secure_profile = input.enforce_secure_profile;
        let mut event = PaperServerListPingEventImpl::new(
            input,
            StatusClient::Modern(client),
            protocol,
            sample,
        );
        dispatch(&mut event);
        if event.cancelled {
            return None;
        }
        Some(ServerStatus {
            motd: event.motd,
            version: event.version,
            protocol_version: event.protocol_version,
            players: (!event.hide_players).then_some(StatusPlayerList {
                online: event.num_players,
                max: event.max_players,
                sample: event.listed_players,
            }),
            icon: event.icon,
            enforce_secure_profile,
        })
    }
}

impl PaperLegacyStatusClient {
    pub fn process_request(
        self,
        input: PingInput,
        dispatch: impl FnOnce(&mut PaperServerListPingEventImpl),
    ) -> Option<PaperServerListPingEventImpl> {
        let mut event = PaperServerListPingEventImpl::new(
            input,
            StatusClient::Legacy(self),
            i8::MAX.into(),
            Vec::new(),
        );
        dispatch(&mut event);
        (!event.cancelled).then_some(event)
    }

    pub fn motd(formatted: &str) -> &str {
        formatted
            .split_once('\n')
            .map_or(formatted, |(first, _)| first)
    }

    /// The caller supplies the plain-text component rendering.
    pub fn unformatted_motd(plain: &str) -> String {
        Self::motd(plain).replace('§', "")
    }
}
