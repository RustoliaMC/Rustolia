//! Ping protocol types and listeners.

super::define_packet_types! {
    PingPacketTypes;
    CLIENTBOUND_PONG_RESPONSE: Clientbound = "pong_response",
    SERVERBOUND_PING_REQUEST: Serverbound = "ping_request",
}

use crate::network_core::{PacketListener, Result};

pub trait ClientPongPacketListener: PacketListener {
    fn handle_pong_response(&mut self, time: i64) -> Result<()>;
}

pub trait ServerPingPacketListener: PacketListener {
    fn handle_ping_request(&mut self, time: i64) -> Result<()>;
}
