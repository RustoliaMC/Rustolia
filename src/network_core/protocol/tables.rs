//! Protocol 777 registration order. Play entries cover the packet suites shared with non-game phases.

use super::{
    ConnectionProtocol, PacketFlow, PacketType, common::CommonPacketTypes,
    configuration::ConfigurationPacketTypes, cookie::CookiePacketTypes,
    handshake::HandshakePacketTypes, login::LoginPacketTypes, ping::PingPacketTypes,
    status::StatusPacketTypes,
};

const HANDSHAKE_SERVERBOUND: &[PacketType] = &[HandshakePacketTypes::CLIENT_INTENTION];

const STATUS_SERVERBOUND: &[PacketType] = &[
    StatusPacketTypes::SERVERBOUND_STATUS_REQUEST,
    PingPacketTypes::SERVERBOUND_PING_REQUEST,
];

const STATUS_CLIENTBOUND: &[PacketType] = &[
    StatusPacketTypes::CLIENTBOUND_STATUS_RESPONSE,
    PingPacketTypes::CLIENTBOUND_PONG_RESPONSE,
];

const LOGIN_SERVERBOUND: &[PacketType] = &[
    LoginPacketTypes::SERVERBOUND_HELLO,
    LoginPacketTypes::SERVERBOUND_KEY,
    LoginPacketTypes::SERVERBOUND_CUSTOM_QUERY_ANSWER,
    LoginPacketTypes::SERVERBOUND_LOGIN_ACKNOWLEDGED,
    CookiePacketTypes::SERVERBOUND_COOKIE_RESPONSE,
];

const LOGIN_CLIENTBOUND: &[PacketType] = &[
    LoginPacketTypes::CLIENTBOUND_LOGIN_DISCONNECT,
    LoginPacketTypes::CLIENTBOUND_HELLO,
    LoginPacketTypes::CLIENTBOUND_LOGIN_FINISHED,
    LoginPacketTypes::CLIENTBOUND_LOGIN_COMPRESSION,
    LoginPacketTypes::CLIENTBOUND_CUSTOM_QUERY,
    CookiePacketTypes::CLIENTBOUND_COOKIE_REQUEST,
];

const CONFIGURATION_SERVERBOUND: &[PacketType] = &[
    CommonPacketTypes::SERVERBOUND_CLIENT_INFORMATION,
    CookiePacketTypes::SERVERBOUND_COOKIE_RESPONSE,
    CommonPacketTypes::SERVERBOUND_CUSTOM_PAYLOAD,
    ConfigurationPacketTypes::SERVERBOUND_FINISH_CONFIGURATION,
    CommonPacketTypes::SERVERBOUND_KEEP_ALIVE,
    CommonPacketTypes::SERVERBOUND_PONG,
    CommonPacketTypes::SERVERBOUND_RESOURCE_PACK,
    ConfigurationPacketTypes::SERVERBOUND_SELECT_KNOWN_PACKS,
    CommonPacketTypes::SERVERBOUND_CUSTOM_CLICK_ACTION,
    ConfigurationPacketTypes::SERVERBOUND_ACCEPT_CODE_OF_CONDUCT,
];

const CONFIGURATION_CLIENTBOUND: &[PacketType] = &[
    CookiePacketTypes::CLIENTBOUND_COOKIE_REQUEST,
    CommonPacketTypes::CLIENTBOUND_CUSTOM_PAYLOAD,
    CommonPacketTypes::CLIENTBOUND_DISCONNECT,
    ConfigurationPacketTypes::CLIENTBOUND_FINISH_CONFIGURATION,
    CommonPacketTypes::CLIENTBOUND_KEEP_ALIVE,
    CommonPacketTypes::CLIENTBOUND_PING,
    ConfigurationPacketTypes::CLIENTBOUND_RESET_CHAT,
    ConfigurationPacketTypes::CLIENTBOUND_REGISTRY_DATA,
    CommonPacketTypes::CLIENTBOUND_RESOURCE_PACK_POP,
    CommonPacketTypes::CLIENTBOUND_RESOURCE_PACK_PUSH,
    CommonPacketTypes::CLIENTBOUND_POST_EFFECTS,
    CommonPacketTypes::CLIENTBOUND_STORE_COOKIE,
    CommonPacketTypes::CLIENTBOUND_TRANSFER,
    ConfigurationPacketTypes::CLIENTBOUND_UPDATE_ENABLED_FEATURES,
    CommonPacketTypes::CLIENTBOUND_UPDATE_TAGS,
    ConfigurationPacketTypes::CLIENTBOUND_SELECT_KNOWN_PACKS,
    CommonPacketTypes::CLIENTBOUND_CUSTOM_REPORT_DETAILS,
    CommonPacketTypes::CLIENTBOUND_SERVER_LINKS,
    CommonPacketTypes::CLIENTBOUND_CLEAR_DIALOG,
    CommonPacketTypes::CLIENTBOUND_SHOW_DIALOG,
    ConfigurationPacketTypes::CLIENTBOUND_CODE_OF_CONDUCT,
];

const GAME_SERVERBOUND: &[(i32, PacketType)] = &[
    (14, CommonPacketTypes::SERVERBOUND_CLIENT_INFORMATION),
    (21, CookiePacketTypes::SERVERBOUND_COOKIE_RESPONSE),
    (22, CommonPacketTypes::SERVERBOUND_CUSTOM_PAYLOAD),
    (28, CommonPacketTypes::SERVERBOUND_KEEP_ALIVE),
    (38, PingPacketTypes::SERVERBOUND_PING_REQUEST),
    (45, CommonPacketTypes::SERVERBOUND_PONG),
    (50, CommonPacketTypes::SERVERBOUND_RESOURCE_PACK),
    (68, CommonPacketTypes::SERVERBOUND_CUSTOM_CLICK_ACTION),
];

const GAME_CLIENTBOUND: &[(i32, PacketType)] = &[
    (21, CookiePacketTypes::CLIENTBOUND_COOKIE_REQUEST),
    (24, CommonPacketTypes::CLIENTBOUND_CUSTOM_PAYLOAD),
    (32, CommonPacketTypes::CLIENTBOUND_DISCONNECT),
    (45, CommonPacketTypes::CLIENTBOUND_KEEP_ALIVE),
    (62, CommonPacketTypes::CLIENTBOUND_PING),
    (63, PingPacketTypes::CLIENTBOUND_PONG_RESPONSE),
    (81, CommonPacketTypes::CLIENTBOUND_RESOURCE_PACK_POP),
    (82, CommonPacketTypes::CLIENTBOUND_RESOURCE_PACK_PUSH),
    (83, CommonPacketTypes::CLIENTBOUND_POST_EFFECTS),
    (122, CommonPacketTypes::CLIENTBOUND_STORE_COOKIE),
    (132, CommonPacketTypes::CLIENTBOUND_TRANSFER),
    (137, CommonPacketTypes::CLIENTBOUND_UPDATE_TAGS),
    (139, CommonPacketTypes::CLIENTBOUND_CUSTOM_REPORT_DETAILS),
    (140, CommonPacketTypes::CLIENTBOUND_SERVER_LINKS),
    (142, CommonPacketTypes::CLIENTBOUND_CLEAR_DIALOG),
    (143, CommonPacketTypes::CLIENTBOUND_SHOW_DIALOG),
];

/// The dense registration table for a non-game protocol and packet flow.
pub fn packet_types(protocol: ConnectionProtocol, flow: PacketFlow) -> &'static [PacketType] {
    match (protocol, flow) {
        (ConnectionProtocol::Handshaking, PacketFlow::Serverbound) => HANDSHAKE_SERVERBOUND,
        (ConnectionProtocol::Status, PacketFlow::Serverbound) => STATUS_SERVERBOUND,
        (ConnectionProtocol::Status, PacketFlow::Clientbound) => STATUS_CLIENTBOUND,
        (ConnectionProtocol::Login, PacketFlow::Serverbound) => LOGIN_SERVERBOUND,
        (ConnectionProtocol::Login, PacketFlow::Clientbound) => LOGIN_CLIENTBOUND,
        (ConnectionProtocol::Configuration, PacketFlow::Serverbound) => CONFIGURATION_SERVERBOUND,
        (ConnectionProtocol::Configuration, PacketFlow::Clientbound) => CONFIGURATION_CLIENTBOUND,
        _ => &[],
    }
}

fn shared_play_types(flow: PacketFlow) -> &'static [(i32, PacketType)] {
    match flow {
        PacketFlow::Serverbound => GAME_SERVERBOUND,
        PacketFlow::Clientbound => GAME_CLIENTBOUND,
    }
}

pub(super) fn network_id(protocol: ConnectionProtocol, packet: PacketType) -> Option<i32> {
    if protocol == ConnectionProtocol::Play {
        return shared_play_types(packet.flow)
            .iter()
            .find_map(|(id, ty)| (*ty == packet).then_some(*id));
    }
    packet_types(protocol, packet.flow)
        .iter()
        .position(|ty| *ty == packet)
        .map(|id| id as i32)
}

pub(super) fn type_by_id(
    protocol: ConnectionProtocol,
    flow: PacketFlow,
    id: i32,
) -> Option<PacketType> {
    if protocol == ConnectionProtocol::Play {
        return shared_play_types(flow)
            .iter()
            .find_map(|(number, packet)| (*number == id).then_some(*packet));
    }
    packet_types(protocol, flow)
        .get(usize::try_from(id).ok()?)
        .copied()
}
