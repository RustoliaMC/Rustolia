use super::{Key, profile::PaperPlayerProfile};
pub use crate::protocol::custom::{ClickCallbacks, ClickKind};
use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

// The wire Identifier codec also permits empty paths, unlike Key::parse.
pub(crate) fn click_key(raw: &str) -> Option<Key> {
    crate::commands::stopwatch_id(raw).map(Key)
}

pub const MAX_COOKIE_BYTES: usize = 5120;
pub const CONFIGURATION_TASK: &str = "paper_event_handling";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Login,
    Configuration,
    Play,
    AwaitingConfigurationAcknowledgement,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisconnectionReason {
    Unknown,
    Timeout,
    ResourcePackRejection,
    InvalidCookie,
    DuplicateLogin,
    InvalidPayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidPhase,
    TooLarge,
    UnknownCookie,
    LegacyLogin,
    PendingTask,
    RequestIdExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CookieRequestId(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    RequestCookie(Key),
    StoreCookie(Key, Vec<u8>),
    ReportDetails(BTreeMap<String, String>),
    ServerLinks(Vec<(String, String)>),
    Transfer {
        host: String,
        port: u16,
    },
    Disconnect {
        message: String,
        reason: DisconnectionReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    ConfigurationTask,
    CookieResponse(CookieRequestId, Option<Vec<u8>>),
    CookieCancelled(CookieRequestId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnectionHandle(pub u64);

pub trait ConnectionHost {
    fn send(&mut self, connection: ConnectionHandle, message: Outbound);
    fn event(&mut self, connection: ConnectionHandle, event: Event);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInformation {
    pub locale: String,
    pub view_distance: i8,
    pub chat_visibility: ChatVisibility,
    pub chat_colors: bool,
    pub skin_parts: u8,
    pub right_handed: bool,
    pub text_filtering: bool,
    pub allows_listing: bool,
    pub particle_visibility: ParticleVisibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatVisibility {
    Full,
    System,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleVisibility {
    All,
    Decreased,
    Minimal,
}

pub struct Connection {
    pub handle: ConnectionHandle,
    pub address: Option<SocketAddr>,
    pub client_address: Option<SocketAddr>,
    pub virtual_host: Option<SocketAddr>,
    pub proxy_address: Option<SocketAddr>,
    pub transferred: bool,
    pub brand: Option<String>,
    pub client_information: Option<ClientInformation>,
    requested: Option<PaperPlayerProfile>,
    authenticated: Option<PaperPlayerProfile>,
    phase: Phase,
    legacy_login: bool,
    configuration_task: bool,
    next_request: u64,
    pending: BTreeMap<Key, VecDeque<CookieRequestId>>,
}

impl Connection {
    pub fn new(handle: ConnectionHandle, requested: Option<PaperPlayerProfile>) -> Self {
        Self {
            handle,
            requested,
            authenticated: None,
            phase: Phase::Login,
            legacy_login: false,
            configuration_task: false,
            next_request: 0,
            pending: BTreeMap::new(),
            address: None,
            client_address: None,
            virtual_host: None,
            proxy_address: None,
            transferred: false,
            brand: None,
            client_information: None,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn is_connected(&self) -> bool {
        self.phase != Phase::Closed
    }
    pub fn is_awaiting_cookies(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn unsafe_profile(&self) -> Option<PaperPlayerProfile> {
        self.requested.clone()
    }
    pub fn authenticated_profile(&self) -> Option<PaperPlayerProfile> {
        self.authenticated.clone()
    }

    pub fn effective_client_address(&self) -> SocketAddr {
        self.client_address
            .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
    }

    pub fn begin_configuration(
        &mut self,
        profile: PaperPlayerProfile,
        handled_legacy_login: bool,
    ) -> Result<(), Error> {
        if self.phase != Phase::Login {
            return Err(Error::InvalidPhase);
        }
        if self.is_awaiting_cookies() {
            return Err(Error::PendingTask);
        }
        self.authenticated = Some(profile);
        self.legacy_login = handled_legacy_login;
        self.phase = Phase::Configuration;
        Ok(())
    }

    pub fn start_configuration_task(
        &mut self,
        host: &mut impl ConnectionHost,
        has_listeners: bool,
    ) -> Result<(), Error> {
        if self.phase != Phase::Configuration {
            return Err(Error::InvalidPhase);
        }
        if self.configuration_task {
            return Err(Error::PendingTask);
        }
        self.configuration_task = has_listeners;
        if has_listeners {
            host.event(self.handle, Event::ConfigurationTask);
        }
        Ok(())
    }

    pub fn finish_configuration_task(&mut self) -> Result<(), Error> {
        if !self.configuration_task {
            return Err(Error::InvalidPhase);
        }
        self.configuration_task = false;
        Ok(())
    }

    pub fn enter_play(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Configuration {
            return Err(Error::InvalidPhase);
        }
        if self.configuration_task || self.is_awaiting_cookies() {
            return Err(Error::PendingTask);
        }
        self.phase = Phase::Play;
        Ok(())
    }

    pub fn reenter_configuration(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Play {
            return Err(Error::InvalidPhase);
        }
        if self.legacy_login {
            return Err(Error::LegacyLogin);
        }
        if self.is_awaiting_cookies() {
            return Err(Error::PendingTask);
        }
        self.phase = Phase::AwaitingConfigurationAcknowledgement;
        Ok(())
    }

    pub fn acknowledge_configuration(&mut self) -> Result<(), Error> {
        if self.phase != Phase::AwaitingConfigurationAcknowledgement {
            return Err(Error::InvalidPhase);
        }
        self.phase = Phase::Configuration;
        Ok(())
    }

    pub fn retrieve_cookie(
        &mut self,
        host: &mut impl ConnectionHost,
        key: Key,
    ) -> Result<CookieRequestId, Error> {
        if !self.is_connected() {
            return Err(Error::InvalidPhase);
        }
        let id = CookieRequestId(self.next_request);
        self.next_request = self
            .next_request
            .checked_add(1)
            .ok_or(Error::RequestIdExhausted)?;
        self.pending.entry(key.clone()).or_default().push_back(id);
        host.send(self.handle, Outbound::RequestCookie(key));
        Ok(id)
    }

    pub fn receive_cookie(
        &mut self,
        host: &mut impl ConnectionHost,
        key: &Key,
        value: Option<Vec<u8>>,
    ) -> Result<(), Error> {
        if !self.is_connected() {
            return Err(Error::InvalidPhase);
        }
        if value
            .as_ref()
            .is_some_and(|value| value.len() > MAX_COOKIE_BYTES)
        {
            return Err(Error::TooLarge);
        }
        let queue = self.pending.get_mut(key).ok_or(Error::UnknownCookie)?;
        let request = queue.pop_front().ok_or(Error::UnknownCookie)?;
        if queue.is_empty() {
            self.pending.remove(key);
        }
        host.event(self.handle, Event::CookieResponse(request, value));
        Ok(())
    }

    pub fn handle_cookie_packet(
        &mut self,
        host: &mut impl ConnectionHost,
        key: &Key,
        value: Option<Vec<u8>>,
    ) -> Result<(), Error> {
        let result = self.receive_cookie(host, key, value);
        if matches!(result, Err(Error::UnknownCookie | Error::TooLarge)) {
            self.disconnect(
                host,
                "multiplayer.disconnect.unexpected_query_response".into(),
                DisconnectionReason::InvalidCookie,
            );
        }
        result
    }

    pub fn send_common(
        &self,
        host: &mut impl ConnectionHost,
        packet: Outbound,
    ) -> Result<(), Error> {
        if !matches!(
            self.phase,
            Phase::Configuration | Phase::Play | Phase::AwaitingConfigurationAcknowledgement
        ) {
            return Err(Error::InvalidPhase);
        }
        match &packet {
            Outbound::StoreCookie(_, value) if value.len() > MAX_COOKIE_BYTES => {
                return Err(Error::TooLarge);
            }
            Outbound::RequestCookie(_) | Outbound::Disconnect { .. } => {
                return Err(Error::InvalidPhase);
            }
            _ => {}
        }
        host.send(self.handle, packet);
        Ok(())
    }

    pub fn disconnect(
        &mut self,
        host: &mut impl ConnectionHost,
        message: String,
        reason: DisconnectionReason,
    ) {
        if !self.is_connected() {
            return;
        }
        self.phase = Phase::Closed;
        self.configuration_task = false;
        host.send(self.handle, Outbound::Disconnect { message, reason });
        for request in std::mem::take(&mut self.pending).into_values().flatten() {
            host.event(self.handle, Event::CookieCancelled(request));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginDecision {
    Allowed,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyLoginDecision {
    pub result: LoginDecision,
    pub message: Option<String>,
}

#[derive(Default)]
pub struct LegacyLoginBridge<P> {
    warned: bool,
    player: Option<P>,
    decided_override: Option<LegacyLoginDecision>,
}

impl<P: Copy> LegacyLoginBridge<P> {
    pub fn execute(
        &mut self,
        expected: LegacyLoginDecision,
        listeners: &[String],
        report_plugins: impl FnOnce(&[String]),
        create_player: impl FnOnce() -> P,
        fire: impl FnOnce(P, LegacyLoginDecision) -> LegacyLoginDecision,
    ) -> LegacyLoginDecision {
        if listeners.is_empty() {
            return expected;
        }
        if !self.warned {
            self.warned = true;
            let mut plugins = listeners.to_vec();
            plugins.sort_unstable();
            plugins.dedup();
            report_plugins(&plugins);
        }
        let player = *self.player.get_or_insert_with(create_player);
        let prior = expected.result;
        let mut decision = fire(player, expected);
        if decision.result == LoginDecision::Allowed {
            decision.message = None;
        }
        if decision.result != prior {
            self.decided_override = Some(decision.clone());
        }
        decision
    }

    pub fn player(&self) -> Option<P> {
        self.player
    }
    pub fn override_result(&self) -> Option<&LegacyLoginDecision> {
        self.decided_override.as_ref()
    }
}
