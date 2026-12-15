use super::{Key, connection::ConnectionHandle};
use std::net::SocketAddr;

pub trait ChannelInitializeListener<C> {
    fn after_init(&mut self, channel: C);
}

impl<C, F: FnMut(C)> ChannelInitializeListener<C> for F {
    fn after_init(&mut self, channel: C) {
        self(channel);
    }
}

pub type ChannelListener<C> = Box<dyn ChannelInitializeListener<C>>;
pub struct ChannelInitializeListenerHolder<C>(Vec<(Key, ChannelListener<C>)>);

impl<C> Default for ChannelInitializeListenerHolder<C> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<C: Copy> ChannelInitializeListenerHolder<C> {
    pub fn listeners(&self) -> impl Iterator<Item = &Key> {
        self.0.iter().map(|(id, _)| id)
    }
    pub fn has_listener(&self, key: &Key) -> bool {
        self.0.iter().any(|(id, _)| id == key)
    }
    pub fn add_listener(&mut self, key: Key, listener: ChannelListener<C>) {
        if let Some((_, current)) = self.0.iter_mut().find(|(id, _)| id == &key) {
            *current = listener;
        } else {
            self.0.push((key, listener));
        }
    }
    pub fn remove_listener(&mut self, key: &Key) -> Option<ChannelListener<C>> {
        let index = self.0.iter().position(|(id, _)| id == key)?;
        Some(self.0.remove(index).1)
    }
    pub fn call_listeners(&mut self, channel: C) {
        for (_, listener) in &mut self.0 {
            listener.after_init(channel);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectionEvent {
    pub connection: ConnectionHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusClient {
    pub address: SocketAddr,
    pub virtual_host: Option<SocketAddr>,
    pub protocol_version: i32,
    pub legacy: bool,
}

impl StatusClient {
    /// Legacy ping responses contain the first line of the MOTD.
    pub fn legacy_motd(motd: &str) -> &str {
        motd.split_once('\n').map_or(motd, |(line, _)| line)
    }

    pub fn legacy_unformatted_motd(plain: &str) -> String {
        Self::legacy_motd(plain).replace('§', "")
    }
}
