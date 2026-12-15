use super::{
    ConnectionProtocol, Packet, PacketFlow, PacketType, ProtocolInfoBuilder, SimpleUnboundProtocol,
    common::{
        ClientboundClearDialogPacket, ClientboundDisconnectPacket, ClientboundUpdateTagsPacket,
        CommonPacketTypes, custom,
    },
    configuration::{
        ClientboundResetChatPacket, ClientboundUpdateEnabledFeaturesPacket,
        ConfigurationPacketTypes,
    },
    login::{ClientboundCustomQueryPacket, LoginPacketTypes, ServerboundCustomQueryAnswerPacket},
    packet_types,
};
use crate::network_core::{NetworkError, Result, codec::StreamCodec};

/// Assemble a phase in Canvas registration order. The caller supplies codecs
/// for packets owned by the surrounding protocol implementation. Reserved
/// entries still occupy their wire ID when the callback returns no codec.
pub fn non_game_protocol(
    phase: ConnectionProtocol,
    flow: PacketFlow,
    mut external_codec: impl FnMut(PacketType) -> Option<StreamCodec<Box<dyn Packet>>>,
) -> Result<SimpleUnboundProtocol<Box<dyn Packet>>> {
    let order = packet_types(phase, flow);
    if order.is_empty() {
        return Err(NetworkError::Unconfigured(flow));
    }
    let mut builder = ProtocolInfoBuilder::new(phase, flow);
    for &packet_type in order {
        match packet_type {
            CommonPacketTypes::CLIENTBOUND_CLEAR_DIALOG => {
                builder.add_wire_packet::<ClientboundClearDialogPacket>();
            }
            CommonPacketTypes::CLIENTBOUND_DISCONNECT => {
                builder.add_wire_packet::<ClientboundDisconnectPacket>();
            }
            CommonPacketTypes::CLIENTBOUND_UPDATE_TAGS => {
                builder.add_wire_packet::<ClientboundUpdateTagsPacket>();
            }
            ConfigurationPacketTypes::CLIENTBOUND_RESET_CHAT => {
                builder.add_wire_packet::<ClientboundResetChatPacket>();
            }
            ConfigurationPacketTypes::CLIENTBOUND_UPDATE_ENABLED_FEATURES => {
                builder.add_wire_packet::<ClientboundUpdateEnabledFeaturesPacket>();
            }
            LoginPacketTypes::CLIENTBOUND_CUSTOM_QUERY => {
                builder.add_wire_packet::<ClientboundCustomQueryPacket>();
            }
            LoginPacketTypes::SERVERBOUND_CUSTOM_QUERY_ANSWER => {
                builder.add_wire_packet::<ServerboundCustomQueryAnswerPacket>();
            }
            CommonPacketTypes::CLIENTBOUND_CUSTOM_PAYLOAD
            | CommonPacketTypes::SERVERBOUND_CUSTOM_PAYLOAD => {
                builder.add_typed_codec(
                    packet_type,
                    custom::CustomPayloadPacket::stream_codec(flow)?,
                );
            }
            _ => {
                let codec = external_codec(packet_type).unwrap_or_else(|| {
                    StreamCodec::new(
                        move |_| Err(NetworkError::UnknownType(packet_type.to_string())),
                        move |_, _| Err(NetworkError::UnknownType(packet_type.to_string())),
                    )
                });
                builder.add_packet(packet_type, codec);
            }
        }
    }
    Ok(builder.build_unbound_with_context(()))
}
