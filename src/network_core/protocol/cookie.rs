//! Cookie protocol types and listeners.

super::define_packet_types! {
    CookiePacketTypes;
    CLIENTBOUND_COOKIE_REQUEST: Clientbound = "cookie_request",
    SERVERBOUND_COOKIE_RESPONSE: Serverbound = "cookie_response",
}

use super::{ClientboundBody, ServerboundBody};
use crate::network_core::{ClientboundPacketListener, Result, ServerboundPacketListener};

pub trait ClientCookiePacketListener: ClientboundPacketListener {
    fn handle_request_cookie(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
}

pub trait ServerCookiePacketListener: ServerboundPacketListener {
    fn handle_cookie_response(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
}
