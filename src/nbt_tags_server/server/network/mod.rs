//! Server text moderation and network configuration lifecycle.
pub mod config;
pub mod text_filter;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientIntent {
    Status,
    Login,
    Transfer,
}

pub trait MemoryConnection {
    fn is_connected(&self) -> bool;
    fn setup_inbound_login(&mut self, transferred: bool);
    fn setup_outbound_login(&mut self);
}

pub struct MemoryServerHandshakePacketListenerImpl<C> {
    pub connection: C,
}

impl<C: MemoryConnection> MemoryServerHandshakePacketListenerImpl<C> {
    pub fn handle_intention(&mut self, intention: ClientIntent) -> Result<(), ClientIntent> {
        if intention != ClientIntent::Login {
            return Err(intention);
        }
        self.connection.setup_inbound_login(false);
        self.connection.setup_outbound_login();
        Ok(())
    }

    pub fn is_accepting_messages(&self) -> bool {
        self.connection.is_connected()
    }

    pub fn on_disconnect(&mut self) {}
}
