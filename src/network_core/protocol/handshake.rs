//! Handshake protocol types and listeners.

super::define_packet_types! {
    HandshakePacketTypes;
    CLIENT_INTENTION: Serverbound = "intention",
}

impl HandshakePacketTypes {
    pub const SERVERBOUND_CLIENT_INTENTION: super::PacketType = Self::CLIENT_INTENTION;
}
