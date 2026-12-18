//! Bukkit server event payloads.

use super::{
    Cancellable, Component, DispatchThread, Event, EventKind, EventPayload, Handle, Location,
    PayloadError,
};
use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};

event!(BroadcastMessageEvent: ServerEvent, async = base, cancel = yes(flag), {
    recipients: BTreeSet<Handle>,
    message: Component,
    cancelled: bool,
});
impl BroadcastMessageEvent {
    pub fn with_async(is_async: bool, message: Component, recipients: BTreeSet<Handle>) -> Self {
        Self {
            base: ServerEvent::with_async(is_async),
            recipients,
            message,
            cancelled: false,
        }
    }
    pub fn message(&self) -> &Component {
        &self.message
    }
    pub fn set_message(&mut self, value: Component) {
        self.message = value;
    }
    pub fn recipients(&self) -> &BTreeSet<Handle> {
        &self.recipients
    }
    pub fn recipients_mut(&mut self) -> &mut BTreeSet<Handle> {
        &mut self.recipients
    }
    pub fn new(message: Component, recipients: BTreeSet<Handle>) -> Self {
        Self::with_async(false, message, recipients)
    }
}

event!(MapInitializeEvent: ServerEvent, async = base, cancel = none, {
    map_view: Handle,
});
impl MapInitializeEvent {
    pub fn new(thread: DispatchThread, map_view: Handle) -> Self {
        Self {
            base: ServerEvent::new(thread),
            map_view,
        }
    }
    pub fn map(&self) -> Handle {
        self.map_view
    }
}

event!(PluginDisableEvent: PluginEvent, async = base, cancel = none, {
});
impl PluginDisableEvent {
    pub fn new(thread: DispatchThread, plugin: Handle) -> Self {
        Self {
            base: PluginEvent::new(thread, plugin),
        }
    }
}

event!(PluginEnableEvent: PluginEvent, async = base, cancel = none, {
});
impl PluginEnableEvent {
    pub fn new(thread: DispatchThread, plugin: Handle) -> Self {
        Self {
            base: PluginEvent::new(thread, plugin),
        }
    }
}

event!(PluginEvent: ServerEvent, async = base, cancel = none, {
    plugin: Handle,
});
impl PluginEvent {
    pub(crate) fn new(thread: DispatchThread, plugin: Handle) -> Self {
        Self {
            base: ServerEvent::new(thread),
            plugin,
        }
    }
    pub fn plugin(&self) -> Handle {
        self.plugin
    }
}

event!(RemoteServerCommandEvent: ServerCommandEvent, async = base, cancel = yes(base), {
});
impl RemoteServerCommandEvent {
    pub fn new(thread: DispatchThread, sender: Handle, command: String) -> Self {
        Self {
            base: ServerCommandEvent::new(thread, sender, command),
        }
    }
}

event!(ServerCommandEvent: ServerEvent, async = base, cancel = yes(flag), {
    sender: Handle,
    command: String,
    cancelled: bool,
});
impl ServerCommandEvent {
    pub fn new(thread: DispatchThread, sender: Handle, command: String) -> Self {
        Self {
            base: ServerEvent::new(thread),
            sender,
            command,
            cancelled: false,
        }
    }
    pub fn sender(&self) -> Handle {
        self.sender
    }
    pub fn command(&self) -> &str {
        &self.command
    }
    pub fn set_command(&mut self, value: String) {
        self.command = value;
    }
}

event!(ServerEvent, async = field, cancel = none, {
    asynchronous: bool,
});
impl ServerEvent {
    pub(crate) fn new(thread: DispatchThread) -> Self {
        Self::with_async(!thread.is_primary())
    }
    pub(crate) fn with_async(asynchronous: bool) -> Self {
        Self { asynchronous }
    }
}

event!(ServerListPingEvent: ServerEvent, async = base, cancel = none, {
    hostname: String,
    address: SocketAddr,
    num_players: i32,
    motd: Component,
    max_players: i32,
    players: Option<Vec<Handle>>,
    icon: Option<Handle>,
});
impl ServerListPingEvent {
    pub fn hostname(&self) -> &str {
        &self.hostname
    }
    pub fn socket_address(&self) -> SocketAddr {
        self.address
    }
    pub fn motd(&self) -> &Component {
        &self.motd
    }
    pub fn set_motd(&mut self, value: Component) {
        self.motd = value;
    }
    pub fn max_players(&self) -> i32 {
        self.max_players
    }
    pub fn set_max_players(&mut self, value: i32) {
        self.max_players = value;
    }
    pub fn new(
        hostname: String,
        address: SocketAddr,
        motd: Component,
        num_players: i32,
        max_players: i32,
    ) -> Self {
        Self {
            base: ServerEvent::with_async(true),
            hostname,
            address,
            motd,
            num_players,
            max_players,
            players: None,
            icon: None,
        }
    }

    /// The server override can derive the visible player count from its player list.
    pub fn with_players(
        hostname: String,
        address: SocketAddr,
        motd: Component,
        players: Vec<Handle>,
        max_players: i32,
    ) -> Self {
        let mut event = Self::new(hostname, address, motd, 0, max_players);
        event.players = Some(players);
        event
    }
    pub fn address(&self) -> IpAddr {
        self.address.ip()
    }
    pub fn num_players(&self) -> i32 {
        self.players
            .as_ref()
            .map_or(self.num_players, |players| players.len() as i32)
    }
    pub fn players(&self) -> Result<&[Handle], PayloadError> {
        self.players
            .as_deref()
            .ok_or(PayloadError::UnsupportedOperation)
    }
    pub fn players_mut(&mut self) -> Result<&mut Vec<Handle>, PayloadError> {
        self.players
            .as_mut()
            .ok_or(PayloadError::UnsupportedOperation)
    }
    pub fn should_send_chat_previews(&self) -> bool {
        false
    }
    pub fn set_server_icon(&mut self, icon: Handle) -> Result<(), PayloadError> {
        if self.players.is_none() {
            return Err(PayloadError::UnsupportedOperation);
        }
        self.icon = Some(icon);
        Ok(())
    }
    pub fn server_icon(&self) -> Option<Handle> {
        self.icon
    }
}

event!(ServiceEvent: ServerEvent, async = base, cancel = none, {
    provider: Handle,
});
impl ServiceEvent {
    pub fn new(thread: DispatchThread, provider: Handle) -> Self {
        Self {
            base: ServerEvent::new(thread),
            provider,
        }
    }
    pub fn provider(&self) -> Handle {
        self.provider
    }
}

event!(TabCompleteEvent, async = sync, cancel = yes(flag), {
    sender: Handle,
    buffer: String,
    is_command: bool,
    location: Option<Location>,
    completions: Vec<String>,
    cancelled: bool,
});
impl TabCompleteEvent {
    pub fn new(
        sender: Handle,
        buffer: String,
        completions: Vec<String>,
        is_command: bool,
        location: Option<Location>,
    ) -> Self {
        Self {
            sender,
            buffer,
            is_command,
            location,
            completions,
            cancelled: false,
        }
    }
    pub fn sender(&self) -> Handle {
        self.sender
    }
    pub fn buffer(&self) -> &str {
        &self.buffer
    }
    pub fn completions(&self) -> &[String] {
        &self.completions
    }
    pub fn completions_mut(&mut self) -> &mut Vec<String> {
        &mut self.completions
    }
    pub fn is_command(&self) -> bool {
        self.is_command
    }
    pub fn new_for_sender(
        sender: Handle,
        is_console: bool,
        buffer: String,
        completions: Vec<String>,
    ) -> Self {
        let is_command = is_console || buffer.starts_with('/');
        Self::new(sender, buffer, completions, is_command, None)
    }
    pub fn set_completions(&mut self, completions: Vec<String>) {
        self.completions = completions;
    }
    pub fn location(&self) -> Option<Location> {
        self.location
    }
}
