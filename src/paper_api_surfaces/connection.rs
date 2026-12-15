//! Connection phases and cookie request completion.

use super::{Key, scheduler::Plugin, text::Component};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

pub const MAX_COOKIE_BYTES: usize = 5120;
pub const MAX_PLUGIN_MESSAGE_BYTES: usize = 1_048_576;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionError {
    Closed,
    InvalidPhase,
    InvalidCookie,
    UnexpectedCookie,
    PendingCookies,
    InvalidReportDetails,
    UnregisteredChannel,
    InvalidPluginMessage,
    PluginDisabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionPhase {
    Login,
    Configuration,
    Play,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addresses {
    pub address: SocketAddr,
    pub client_address: SocketAddr,
    pub virtual_host: Option<SocketAddr>,
    pub ha_proxy_address: Option<SocketAddr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    Disconnect(Component),
    RetrieveCookie(Key),
    StoreCookie(Key, Vec<u8>),
    ClearChat,
    PluginMessage(Key, Vec<u8>),
    CompleteReconfiguration,
    ReportDetails(BTreeMap<String, String>),
    Links(Vec<ServerLink>),
    Transfer { host: String, port: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLink {
    pub label: Component,
    pub uri: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatVisibility {
    Full,
    System,
    Hidden,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainHand {
    Left,
    Right,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleVisibility {
    All,
    Decreased,
    Minimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInformation {
    pub skin_parts: u8,
    pub chat_colors: bool,
    pub chat_visibility: ChatVisibility,
    pub locale: String,
    pub main_hand: MainHand,
    pub view_distance: i8,
    pub text_filtering: bool,
    pub allows_listing: bool,
    pub particle_visibility: ParticleVisibility,
}
impl Default for ClientInformation {
    fn default() -> Self {
        Self {
            skin_parts: 0,
            chat_colors: true,
            chat_visibility: ChatVisibility::Full,
            locale: "en_us".into(),
            main_hand: MainHand::Right,
            view_distance: 2,
            text_filtering: false,
            allows_listing: false,
            particle_visibility: ParticleVisibility::All,
        }
    }
}

/// A typed accessor for the options shared by configuration and play.
pub struct ClientOption<T>(fn(&ClientInformation) -> T);
impl ClientOption<u8> {
    pub const SKIN_PARTS: Self = Self(|info| info.skin_parts);
}
impl ClientOption<bool> {
    pub const CHAT_COLORS_ENABLED: Self = Self(|info| info.chat_colors);
    pub const TEXT_FILTERING_ENABLED: Self = Self(|info| info.text_filtering);
    pub const ALLOW_SERVER_LISTINGS: Self = Self(|info| info.allows_listing);
}
impl ClientOption<ChatVisibility> {
    pub const CHAT_VISIBILITY: Self = Self(|info| info.chat_visibility);
}
impl ClientOption<String> {
    pub const LOCALE: Self = Self(|info| info.locale.clone());
}
impl ClientOption<MainHand> {
    pub const MAIN_HAND: Self = Self(|info| info.main_hand);
}
impl ClientOption<i8> {
    pub const VIEW_DISTANCE: Self = Self(|info| info.view_distance);
}
impl ClientOption<ParticleVisibility> {
    pub const PARTICLE_VISIBILITY: Self = Self(|info| info.particle_visibility);
}

pub type CookieResult = Result<Option<Vec<u8>>, ConnectionError>;

#[derive(Default)]
struct CookieCompletion {
    result: Option<CookieResult>,
    waker: Option<Waker>,
}

/// A completed request resolves to bytes, absence, or disconnection.
pub struct CookieFuture(Arc<Mutex<CookieCompletion>>);

impl Future for CookieFuture {
    type Output = CookieResult;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut completion = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(result) = &completion.result {
            Poll::Ready(result.clone())
        } else {
            completion.waker = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

impl CookieFuture {
    pub fn result(&self) -> Option<CookieResult> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .result
            .clone()
    }
}

fn resolve(cookie: Arc<Mutex<CookieCompletion>>, result: CookieResult) {
    let waker = {
        let mut completion = cookie
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        completion.result = Some(result);
        completion.waker.take()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
}

pub trait PlayerConnection {
    fn disconnect(&mut self, reason: Component);
    fn is_connected(&self) -> bool;
    fn is_transferred(&self) -> bool;
    fn addresses(&self) -> Addresses;
    fn address(&self) -> SocketAddr {
        self.addresses().address
    }
    fn client_address(&self) -> SocketAddr {
        self.addresses().client_address
    }
    fn virtual_host(&self) -> Option<SocketAddr> {
        self.addresses().virtual_host
    }
    fn ha_proxy_address(&self) -> Option<SocketAddr> {
        self.addresses().ha_proxy_address
    }
}

pub trait ReadablePlayerCookieConnection: PlayerConnection {
    fn retrieve_cookie(&mut self, key: Key) -> Result<CookieFuture, ConnectionError>;
}

pub trait WritablePlayerCookieConnection: PlayerConnection {
    fn store_cookie(&mut self, key: Key, value: &[u8]) -> Result<(), ConnectionError>;
}

pub trait PlayerLoginConnection: ReadablePlayerCookieConnection {
    type Profile;
    fn authenticated_profile(&self) -> Option<&Self::Profile>;
    fn unsafe_profile(&self) -> Option<&Self::Profile>;
}

pub trait PlayerCommonConnection:
    ReadablePlayerCookieConnection + WritablePlayerCookieConnection
{
    fn send_report_details(
        &mut self,
        details: BTreeMap<String, String>,
    ) -> Result<(), ConnectionError>;
    fn send_links(&mut self, links: Vec<ServerLink>) -> Result<(), ConnectionError>;
    fn transfer(&mut self, host: String, port: u16) -> Result<(), ConnectionError>;
    fn client_brand(&self) -> Option<&str>;
    fn client_information(&self) -> &ClientInformation;
    fn client_option<T>(&self, option: ClientOption<T>) -> T {
        (option.0)(self.client_information())
    }
    fn listening_plugin_channels(&self) -> &BTreeSet<Key>;
    fn send_plugin_message(
        &mut self,
        plugin: &Plugin,
        channel: Key,
        payload: Vec<u8>,
        is_registered: impl FnOnce(&Plugin, &Key) -> bool,
    ) -> Result<(), ConnectionError>;
}

pub trait PlayerConfigurationConnection: PlayerCommonConnection {
    type Profile;
    type Audience;
    fn audience(&self) -> &Self::Audience;
    fn profile(&self) -> &Self::Profile;
    fn clear_chat(&mut self) -> Result<(), ConnectionError>;
    fn complete_reconfiguration(&mut self) -> Result<(), ConnectionError>;
}

/// Packet-facing connection state. The host flushes outbound messages in order.
pub struct Connection<P, A> {
    phase: ConnectionPhase,
    addresses: Addresses,
    transferred: bool,
    requested: Option<P>,
    authenticated: Option<P>,
    audience: A,
    brand: Option<String>,
    information: ClientInformation,
    listening_channels: BTreeSet<Key>,
    reconfiguring: bool,
    returning_to_world: bool,
    pending: BTreeMap<Key, VecDeque<Arc<Mutex<CookieCompletion>>>>,
    outbound: Vec<Outbound>,
}

impl<P, A> Connection<P, A> {
    pub fn new(addresses: Addresses, transferred: bool, requested: Option<P>, audience: A) -> Self {
        Self {
            phase: ConnectionPhase::Login,
            addresses,
            transferred,
            requested,
            authenticated: None,
            audience,
            brand: None,
            information: ClientInformation::default(),
            listening_channels: BTreeSet::new(),
            reconfiguring: false,
            returning_to_world: false,
            pending: BTreeMap::new(),
            outbound: Vec::new(),
        }
    }
    pub fn phase(&self) -> ConnectionPhase {
        self.phase
    }
    pub fn set_client_brand(&mut self, brand: Option<String>) {
        self.brand = brand;
    }
    pub fn set_client_information(&mut self, information: ClientInformation) {
        self.information = information;
    }
    pub fn set_listening_plugin_channels(&mut self, channels: BTreeSet<Key>) {
        self.listening_channels = channels;
    }
    pub fn drain_outbound(&mut self) -> std::vec::Drain<'_, Outbound> {
        self.outbound.drain(..)
    }
    pub fn is_awaiting_cookies(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn authenticate(&mut self, profile: P) -> Result<(), ConnectionError> {
        if self.phase != ConnectionPhase::Login {
            return Err(ConnectionError::InvalidPhase);
        }
        self.authenticated = Some(profile);
        Ok(())
    }
    pub fn begin_configuration(&mut self) -> Result<(), ConnectionError> {
        if self.phase != ConnectionPhase::Login || self.authenticated.is_none() {
            return Err(ConnectionError::InvalidPhase);
        }
        if self.is_awaiting_cookies() {
            return Err(ConnectionError::PendingCookies);
        }
        self.phase = ConnectionPhase::Configuration;
        Ok(())
    }
    pub fn configuration(&mut self) -> Option<ConfigurationConnection<'_, P, A>> {
        if self.phase != ConnectionPhase::Configuration {
            return None;
        }
        Some(ConfigurationConnection { connection: self })
    }
    pub fn enter_play(&mut self) -> Result<(), ConnectionError> {
        if self.phase != ConnectionPhase::Configuration {
            return Err(ConnectionError::InvalidPhase);
        }
        if self.is_awaiting_cookies() {
            return Err(ConnectionError::PendingCookies);
        }
        self.phase = ConnectionPhase::Play;
        self.reconfiguring = false;
        self.returning_to_world = false;
        Ok(())
    }
    pub fn begin_reconfiguration(&mut self) -> Result<(), ConnectionError> {
        if self.phase != ConnectionPhase::Play {
            return Err(ConnectionError::InvalidPhase);
        }
        if self.is_awaiting_cookies() {
            return Err(ConnectionError::PendingCookies);
        }
        self.phase = ConnectionPhase::Configuration;
        self.reconfiguring = true;
        Ok(())
    }
    pub fn receive_cookie(
        &mut self,
        key: &Key,
        value: Option<Vec<u8>>,
    ) -> Result<(), ConnectionError> {
        if !self.is_connected() {
            return Err(ConnectionError::Closed);
        }
        if value
            .as_ref()
            .is_some_and(|bytes| bytes.len() > MAX_COOKIE_BYTES)
        {
            return Err(ConnectionError::InvalidCookie);
        }
        let queue = self
            .pending
            .get_mut(key)
            .ok_or(ConnectionError::UnexpectedCookie)?;
        let future = queue.pop_front().ok_or(ConnectionError::UnexpectedCookie)?;
        if queue.is_empty() {
            self.pending.remove(key);
        }
        resolve(future, Ok(value));
        Ok(())
    }
    fn send_common(&mut self, packet: Outbound) -> Result<(), ConnectionError> {
        match self.phase {
            ConnectionPhase::Play | ConnectionPhase::Configuration => {
                self.outbound.push(packet);
                Ok(())
            }
            ConnectionPhase::Closed => Err(ConnectionError::Closed),
            ConnectionPhase::Login => Err(ConnectionError::InvalidPhase),
        }
    }
    fn cancel_cookies(&mut self) {
        for request in std::mem::take(&mut self.pending).into_values().flatten() {
            resolve(request, Err(ConnectionError::Closed));
        }
    }
}

impl<P, A> Drop for Connection<P, A> {
    fn drop(&mut self) {
        self.cancel_cookies();
    }
}

impl<P, A> PlayerConnection for Connection<P, A> {
    fn disconnect(&mut self, reason: Component) {
        if self.is_connected() {
            self.phase = ConnectionPhase::Closed;
            self.outbound.push(Outbound::Disconnect(reason));
            self.cancel_cookies();
        }
    }
    fn is_connected(&self) -> bool {
        self.phase != ConnectionPhase::Closed
    }
    fn is_transferred(&self) -> bool {
        self.transferred
    }
    fn addresses(&self) -> Addresses {
        self.addresses
    }
}

impl<P, A> ReadablePlayerCookieConnection for Connection<P, A> {
    fn retrieve_cookie(&mut self, key: Key) -> Result<CookieFuture, ConnectionError> {
        if !self.is_connected() {
            return Err(ConnectionError::Closed);
        }
        let completion = Arc::new(Mutex::new(CookieCompletion::default()));
        self.pending
            .entry(key.clone())
            .or_default()
            .push_back(completion.clone());
        self.outbound.push(Outbound::RetrieveCookie(key));
        Ok(CookieFuture(completion))
    }
}

impl<P, A> WritablePlayerCookieConnection for Connection<P, A> {
    fn store_cookie(&mut self, key: Key, value: &[u8]) -> Result<(), ConnectionError> {
        if value.len() > MAX_COOKIE_BYTES {
            return Err(ConnectionError::InvalidCookie);
        }
        self.send_common(Outbound::StoreCookie(key, value.into()))
    }
}

impl<P, A> PlayerLoginConnection for Connection<P, A> {
    type Profile = P;
    fn authenticated_profile(&self) -> Option<&P> {
        self.authenticated.as_ref()
    }
    fn unsafe_profile(&self) -> Option<&P> {
        self.requested.as_ref()
    }
}

impl<P, A> PlayerCommonConnection for Connection<P, A> {
    fn send_report_details(
        &mut self,
        details: BTreeMap<String, String>,
    ) -> Result<(), ConnectionError> {
        if details.len() > 32
            || details.iter().any(|(key, value)| {
                key.encode_utf16().count() > 128 || value.encode_utf16().count() > 4096
            })
        {
            return Err(ConnectionError::InvalidReportDetails);
        }
        self.send_common(Outbound::ReportDetails(details))
    }
    fn send_links(&mut self, links: Vec<ServerLink>) -> Result<(), ConnectionError> {
        self.send_common(Outbound::Links(links))
    }
    fn transfer(&mut self, host: String, port: u16) -> Result<(), ConnectionError> {
        self.send_common(Outbound::Transfer { host, port })
    }
    fn client_brand(&self) -> Option<&str> {
        self.brand.as_deref()
    }
    fn client_information(&self) -> &ClientInformation {
        &self.information
    }
    fn listening_plugin_channels(&self) -> &BTreeSet<Key> {
        &self.listening_channels
    }
    fn send_plugin_message(
        &mut self,
        plugin: &Plugin,
        channel: Key,
        payload: Vec<u8>,
        is_registered: impl FnOnce(&Plugin, &Key) -> bool,
    ) -> Result<(), ConnectionError> {
        if !plugin.is_enabled() {
            return Err(ConnectionError::PluginDisabled);
        }
        if !is_registered(plugin, &channel) {
            return Err(ConnectionError::UnregisteredChannel);
        }
        if payload.len() > MAX_PLUGIN_MESSAGE_BYTES {
            return Err(ConnectionError::InvalidPluginMessage);
        }
        if self.listening_channels.contains(&channel) {
            self.send_common(Outbound::PluginMessage(channel, payload))?;
        }
        Ok(())
    }
}

pub struct ConfigurationConnection<'a, P, A> {
    connection: &'a mut Connection<P, A>,
}

impl<P, A> PlayerConnection for ConfigurationConnection<'_, P, A> {
    fn disconnect(&mut self, reason: Component) {
        self.connection.disconnect(reason);
    }
    fn is_connected(&self) -> bool {
        self.connection.is_connected()
    }
    fn is_transferred(&self) -> bool {
        self.connection.is_transferred()
    }
    fn addresses(&self) -> Addresses {
        self.connection.addresses()
    }
}

impl<P, A> ReadablePlayerCookieConnection for ConfigurationConnection<'_, P, A> {
    fn retrieve_cookie(&mut self, key: Key) -> Result<CookieFuture, ConnectionError> {
        self.connection.retrieve_cookie(key)
    }
}

impl<P, A> WritablePlayerCookieConnection for ConfigurationConnection<'_, P, A> {
    fn store_cookie(&mut self, key: Key, value: &[u8]) -> Result<(), ConnectionError> {
        self.connection.store_cookie(key, value)
    }
}

impl<P, A> PlayerCommonConnection for ConfigurationConnection<'_, P, A> {
    fn send_report_details(
        &mut self,
        details: BTreeMap<String, String>,
    ) -> Result<(), ConnectionError> {
        self.connection.send_report_details(details)
    }
    fn send_links(&mut self, links: Vec<ServerLink>) -> Result<(), ConnectionError> {
        self.connection.send_links(links)
    }
    fn transfer(&mut self, host: String, port: u16) -> Result<(), ConnectionError> {
        self.connection.transfer(host, port)
    }
    fn client_brand(&self) -> Option<&str> {
        self.connection.client_brand()
    }
    fn client_information(&self) -> &ClientInformation {
        self.connection.client_information()
    }
    fn listening_plugin_channels(&self) -> &BTreeSet<Key> {
        self.connection.listening_plugin_channels()
    }
    fn send_plugin_message(
        &mut self,
        plugin: &Plugin,
        channel: Key,
        payload: Vec<u8>,
        is_registered: impl FnOnce(&Plugin, &Key) -> bool,
    ) -> Result<(), ConnectionError> {
        self.connection
            .send_plugin_message(plugin, channel, payload, is_registered)
    }
}

impl<P, A> PlayerConfigurationConnection for ConfigurationConnection<'_, P, A> {
    type Profile = P;
    type Audience = A;
    fn audience(&self) -> &A {
        &self.connection.audience
    }
    fn profile(&self) -> &P {
        self.connection
            .authenticated
            .as_ref()
            .expect("configuration requires an authenticated profile")
    }
    fn clear_chat(&mut self) -> Result<(), ConnectionError> {
        self.connection.send_common(Outbound::ClearChat)
    }
    fn complete_reconfiguration(&mut self) -> Result<(), ConnectionError> {
        if !self.connection.is_connected() {
            return Err(ConnectionError::Closed);
        }
        if self.connection.reconfiguring && !self.connection.returning_to_world {
            self.connection
                .send_common(Outbound::CompleteReconfiguration)?;
            self.connection.returning_to_world = true;
        }
        Ok(())
    }
}
