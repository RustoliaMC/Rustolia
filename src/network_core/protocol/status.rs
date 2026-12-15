//! Status protocol types and listeners.

super::define_packet_types! {
    StatusPacketTypes;
    CLIENTBOUND_STATUS_RESPONSE: Clientbound = "status_response",
    SERVERBOUND_STATUS_REQUEST: Serverbound = "status_request",
}

use super::{ClientboundBody, ConnectionProtocol, ping::ClientPongPacketListener};
use crate::network_core::{ClientboundPacketListener, Result};

pub trait ClientStatusPacketListener: ClientboundPacketListener + ClientPongPacketListener {
    const PROTOCOL: ConnectionProtocol = ConnectionProtocol::Status;

    fn handle_status_response(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
}
