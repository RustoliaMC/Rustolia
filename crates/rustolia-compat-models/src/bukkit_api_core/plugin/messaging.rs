//! Plugin channel registration, dispatch, and outgoing message validation.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use super::{Plugin, PluginId};

pub const MAX_MESSAGE_SIZE: usize = 1_048_576;
pub const MAX_CHANNEL_SIZE: usize = i16::MAX as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginChannelDirection {
    Incoming,
    Outgoing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelNameTooLongException {
    pub length: usize,
    pub channel: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChannelNotRegisteredException(pub String);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MessageTooLargeException(pub usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReservedChannelException(pub String);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MessagingError {
    ChannelNameTooLong(ChannelNameTooLongException),
    ChannelNotRegistered(ChannelNotRegisteredException),
    MessageTooLarge(MessageTooLargeException),
    ReservedChannel(ReservedChannelException),
    MissingSeparator,
    UppercaseChannel,
    PluginDisabled,
    DuplicateRegistration,
}

impl fmt::Display for MessagingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ChannelNameTooLong(error) => {
                write!(f, "channel {:?} has length {}", error.channel, error.length)
            }
            Self::ChannelNotRegistered(error) => {
                write!(f, "outgoing channel {:?} is unregistered", error.0)
            }
            Self::MessageTooLarge(error) => write!(
                f,
                "message has {} bytes, maximum is {MAX_MESSAGE_SIZE}",
                error.0
            ),
            Self::ReservedChannel(error) => write!(f, "channel {:?} is reserved", error.0),
            Self::MissingSeparator => f.write_str("channel must contain a colon"),
            Self::UppercaseChannel => f.write_str("channel must be entirely lowercase"),
            Self::PluginDisabled => f.write_str("plugin must be enabled to send messages"),
            Self::DuplicateRegistration => f.write_str("listener is already registered"),
        }
    }
}

impl std::error::Error for MessagingError {}

pub trait PluginMessageListener<S>: Send + Sync {
    fn on_plugin_message_received(
        &self,
        channel: &str,
        source: &S,
        message: &[u8],
    ) -> Result<(), String>;
}

impl<S, F> PluginMessageListener<S> for F
where
    F: Fn(&str, &S, &[u8]) -> Result<(), String> + Send + Sync,
{
    fn on_plugin_message_received(
        &self,
        channel: &str,
        source: &S,
        message: &[u8],
    ) -> Result<(), String> {
        self(channel, source, message)
    }
}

pub trait PluginMessageRecipient {
    type Error;
    fn listening_channels(&self) -> BTreeSet<String>;
    fn send_plugin_message(
        &mut self,
        source: &dyn Plugin,
        channel: &str,
        message: &[u8],
    ) -> Result<(), Self::Error>;
}

pub struct PluginMessageListenerRegistration<S> {
    plugin: PluginId,
    channel: String,
    listener: Arc<dyn PluginMessageListener<S>>,
    owner: Arc<()>,
}

impl<S> Clone for PluginMessageListenerRegistration<S> {
    fn clone(&self) -> Self {
        Self {
            plugin: self.plugin.clone(),
            channel: self.channel.clone(),
            listener: Arc::clone(&self.listener),
            owner: Arc::clone(&self.owner),
        }
    }
}

impl<S> PluginMessageListenerRegistration<S> {
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }
    pub fn channel(&self) -> &str {
        &self.channel
    }
    pub fn listener(&self) -> &Arc<dyn PluginMessageListener<S>> {
        &self.listener
    }
}

pub trait Messenger<S> {
    fn register_outgoing(&mut self, plugin: PluginId, channel: &str) -> Result<(), MessagingError>;
    fn register_incoming(
        &mut self,
        plugin: PluginId,
        channel: &str,
        listener: Arc<dyn PluginMessageListener<S>>,
    ) -> Result<PluginMessageListenerRegistration<S>, MessagingError>;
    fn unregister_outgoing(
        &mut self,
        plugin: &PluginId,
        channel: Option<&str>,
    ) -> Result<(), MessagingError>;
    fn unregister_incoming(
        &mut self,
        plugin: &PluginId,
        channel: Option<&str>,
        listener: Option<&Arc<dyn PluginMessageListener<S>>>,
    ) -> Result<(), MessagingError>;
    fn is_outgoing_channel_registered(
        &self,
        plugin: &PluginId,
        channel: &str,
    ) -> Result<bool, MessagingError>;
    fn is_incoming_channel_registered(
        &self,
        plugin: &PluginId,
        channel: &str,
    ) -> Result<bool, MessagingError>;
    fn dispatch_incoming(
        &self,
        source: &S,
        channel: &str,
        message: &[u8],
    ) -> Result<Vec<(PluginId, String)>, MessagingError>;
}

pub struct StandardMessenger<S = u128> {
    max_channel_size: usize,
    outgoing: BTreeMap<PluginId, BTreeSet<String>>,
    incoming: BTreeMap<String, Vec<PluginMessageListenerRegistration<S>>>,
    owner: Arc<()>,
}

impl<S> Default for StandardMessenger<S> {
    fn default() -> Self {
        Self::with_max_channel_size(MAX_CHANNEL_SIZE)
    }
}

pub fn validate_and_correct_channel(channel: &str) -> Result<Cow<'_, str>, MessagingError> {
    validate(channel, MAX_CHANNEL_SIZE)
}

fn validate(channel: &str, max_length: usize) -> Result<Cow<'_, str>, MessagingError> {
    match channel {
        "BungeeCord" => return Ok(Cow::Borrowed("bungeecord:main")),
        "bungeecord:main" => return Ok(Cow::Borrowed("BungeeCord")),
        _ => {}
    }
    let length = channel.encode_utf16().count();
    if length > max_length {
        return Err(MessagingError::ChannelNameTooLong(
            ChannelNameTooLongException {
                length,
                channel: channel.chars().take(100).collect(),
            },
        ));
    }
    if !channel.contains(':') {
        return Err(MessagingError::MissingSeparator);
    }
    if channel.to_lowercase() != channel {
        return Err(MessagingError::UppercaseChannel);
    }
    Ok(Cow::Borrowed(channel))
}

impl<S> StandardMessenger<S> {
    pub fn with_max_channel_size(max_channel_size: usize) -> Self {
        Self {
            max_channel_size,
            outgoing: BTreeMap::new(),
            incoming: BTreeMap::new(),
            owner: Arc::new(()),
        }
    }

    pub fn is_reserved_channel(&self, channel: &str) -> Result<bool, MessagingError> {
        Ok(matches!(
            validate(channel, self.max_channel_size)?.as_ref(),
            "minecraft:register" | "minecraft:unregister"
        ))
    }

    fn registration_channel(&self, channel: &str) -> Result<String, MessagingError> {
        let channel = validate(channel, self.max_channel_size)?;
        if self.is_reserved_channel(&channel)? {
            return Err(MessagingError::ReservedChannel(ReservedChannelException(
                channel.into_owned(),
            )));
        }
        Ok(channel.into_owned())
    }

    pub fn incoming_channels(&self, plugin: Option<&PluginId>) -> BTreeSet<String> {
        self.incoming
            .iter()
            .filter(|(_, entries)| {
                entries
                    .iter()
                    .any(|entry| plugin.is_none_or(|plugin| plugin == &entry.plugin))
            })
            .map(|(channel, _)| channel.clone())
            .collect()
    }

    pub fn outgoing_channels(&self, plugin: Option<&PluginId>) -> BTreeSet<String> {
        self.outgoing
            .iter()
            .filter(|(registered, _)| plugin.is_none_or(|plugin| plugin == *registered))
            .flat_map(|(_, channels)| channels.iter().cloned())
            .collect()
    }

    pub fn registrations(
        &self,
        plugin: Option<&PluginId>,
        channel: Option<&str>,
    ) -> Result<Vec<PluginMessageListenerRegistration<S>>, MessagingError> {
        let channel = channel
            .map(|channel| validate(channel, self.max_channel_size))
            .transpose()?;
        Ok(self
            .incoming
            .iter()
            .filter(|(key, _)| channel.as_ref().is_none_or(|channel| channel == *key))
            .flat_map(|(_, entries)| entries)
            .filter(|entry| plugin.is_none_or(|plugin| plugin == &entry.plugin))
            .cloned()
            .collect())
    }

    pub fn is_registration_valid(
        &self,
        registration: &PluginMessageListenerRegistration<S>,
    ) -> bool {
        Arc::ptr_eq(&registration.owner, &self.owner)
            && self
                .incoming
                .get(&registration.channel)
                .is_some_and(|entries| {
                    entries.iter().any(|entry| {
                        entry.plugin == registration.plugin
                            && Arc::ptr_eq(&entry.listener, &registration.listener)
                    })
                })
    }

    pub fn validate_plugin_message(
        &self,
        plugin: &dyn Plugin,
        channel: &str,
        message: &[u8],
    ) -> Result<(), MessagingError> {
        if !plugin.is_enabled() {
            return Err(MessagingError::PluginDisabled);
        }
        if !self.is_outgoing_channel_registered(plugin.id(), channel)? {
            return Err(MessagingError::ChannelNotRegistered(
                ChannelNotRegisteredException(channel.to_owned()),
            ));
        }
        if message.len() > MAX_MESSAGE_SIZE {
            return Err(MessagingError::MessageTooLarge(MessageTooLargeException(
                message.len(),
            )));
        }
        Ok(())
    }
}

impl<S> Messenger<S> for StandardMessenger<S> {
    fn register_outgoing(&mut self, plugin: PluginId, channel: &str) -> Result<(), MessagingError> {
        let channel = self.registration_channel(channel)?;
        self.outgoing.entry(plugin).or_default().insert(channel);
        Ok(())
    }

    fn register_incoming(
        &mut self,
        plugin: PluginId,
        channel: &str,
        listener: Arc<dyn PluginMessageListener<S>>,
    ) -> Result<PluginMessageListenerRegistration<S>, MessagingError> {
        let channel = self.registration_channel(channel)?;
        let registration = PluginMessageListenerRegistration {
            plugin,
            channel,
            listener,
            owner: Arc::clone(&self.owner),
        };
        if self.is_registration_valid(&registration) {
            return Err(MessagingError::DuplicateRegistration);
        }
        self.incoming
            .entry(registration.channel.clone())
            .or_default()
            .push(registration.clone());
        Ok(registration)
    }

    fn unregister_outgoing(
        &mut self,
        plugin: &PluginId,
        channel: Option<&str>,
    ) -> Result<(), MessagingError> {
        if let Some(channel) = channel {
            let channel = validate(channel, self.max_channel_size)?;
            if let Some(channels) = self.outgoing.get_mut(plugin) {
                channels.remove(channel.as_ref());
                if channels.is_empty() {
                    self.outgoing.remove(plugin);
                }
            }
        } else {
            self.outgoing.remove(plugin);
        }
        Ok(())
    }

    fn unregister_incoming(
        &mut self,
        plugin: &PluginId,
        channel: Option<&str>,
        listener: Option<&Arc<dyn PluginMessageListener<S>>>,
    ) -> Result<(), MessagingError> {
        let channel = channel
            .map(|channel| validate(channel, self.max_channel_size))
            .transpose()?;
        self.incoming.retain(|key, entries| {
            if channel.as_ref().is_none_or(|channel| channel == key) {
                entries.retain(|entry| {
                    &entry.plugin != plugin
                        || listener.is_some_and(|listener| !Arc::ptr_eq(&entry.listener, listener))
                });
            }
            !entries.is_empty()
        });
        Ok(())
    }

    fn is_outgoing_channel_registered(
        &self,
        plugin: &PluginId,
        channel: &str,
    ) -> Result<bool, MessagingError> {
        let channel = validate(channel, self.max_channel_size)?;
        Ok(self
            .outgoing
            .get(plugin)
            .is_some_and(|channels| channels.contains(channel.as_ref())))
    }

    fn is_incoming_channel_registered(
        &self,
        plugin: &PluginId,
        channel: &str,
    ) -> Result<bool, MessagingError> {
        let channel = validate(channel, self.max_channel_size)?;
        Ok(self
            .incoming
            .get(channel.as_ref())
            .is_some_and(|entries| entries.iter().any(|entry| &entry.plugin == plugin)))
    }

    fn dispatch_incoming(
        &self,
        source: &S,
        channel: &str,
        message: &[u8],
    ) -> Result<Vec<(PluginId, String)>, MessagingError> {
        let channel = validate(channel, self.max_channel_size)?;
        Ok(self
            .registrations(None, Some(&channel))?
            .iter()
            .filter_map(|entry| {
                entry
                    .listener
                    .on_plugin_message_received(&channel, source, message)
                    .err()
                    .map(|error| (entry.plugin.clone(), error))
            })
            .collect())
    }
}
