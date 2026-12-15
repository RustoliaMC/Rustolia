//! Login protocol types and listeners.

super::define_packet_types! {
    LoginPacketTypes;
    CLIENTBOUND_CUSTOM_QUERY: Clientbound = "custom_query",
    CLIENTBOUND_LOGIN_FINISHED: Clientbound = "login_finished",
    CLIENTBOUND_HELLO: Clientbound = "hello",
    CLIENTBOUND_LOGIN_COMPRESSION: Clientbound = "login_compression",
    CLIENTBOUND_LOGIN_DISCONNECT: Clientbound = "login_disconnect",
    SERVERBOUND_CUSTOM_QUERY_ANSWER: Serverbound = "custom_query_answer",
    SERVERBOUND_HELLO: Serverbound = "hello",
    SERVERBOUND_KEY: Serverbound = "key",
    SERVERBOUND_LOGIN_ACKNOWLEDGED: Serverbound = "login_acknowledged",
}

pub mod custom;

use super::{
    ClientboundBody, ConnectionProtocol, Packet, PacketMetadata, PacketType, ServerboundBody,
    WirePacket,
    cookie::{ClientCookiePacketListener, ServerCookiePacketListener},
};
use crate::network_core::{PacketReader, PacketWriter, Result};
use custom::{
    CustomQueryAnswerPayload, CustomQueryPayload, DiscardedQueryPayload, QueryAnswerPayload,
    QueryPayload,
};

pub trait ClientLoginPacketListener: ClientCookiePacketListener {
    const PROTOCOL: ConnectionProtocol = ConnectionProtocol::Login;

    fn handle_hello(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_login_finished(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_disconnect(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_compression(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_custom_query(&mut self, packet: ClientboundCustomQueryPacket) -> Result<()>;
}

pub trait ServerLoginPacketListener: ServerCookiePacketListener {
    const PROTOCOL: ConnectionProtocol = ConnectionProtocol::Login;

    fn handle_hello(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
    fn handle_key(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
    fn handle_custom_query_packet(
        &mut self,
        packet: ServerboundCustomQueryAnswerPacket,
    ) -> Result<()>;
    fn handle_login_acknowledgement(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientboundCustomQueryPacket<P = QueryPayload> {
    pub transaction_id: i32,
    pub payload: P,
}

impl<P: CustomQueryPayload> ClientboundCustomQueryPacket<P> {
    pub const MAX_PAYLOAD_SIZE: usize = custom::MAX_PAYLOAD_SIZE;

    pub fn write_payload(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_var_i32(self.transaction_id);
        output.write_identifier(self.payload.id())?;
        self.payload.write(output)
    }
}

impl ClientboundCustomQueryPacket {
    pub fn handle(self, listener: &mut impl ClientLoginPacketListener) -> Result<()> {
        listener.handle_custom_query(self)
    }
}

impl<P: Send + Sync + 'static> Packet for ClientboundCustomQueryPacket<P> {
    fn metadata(&self) -> PacketMetadata {
        PacketMetadata::new(LoginPacketTypes::CLIENTBOUND_CUSTOM_QUERY)
    }
}

impl WirePacket for ClientboundCustomQueryPacket {
    const TYPE: PacketType = LoginPacketTypes::CLIENTBOUND_CUSTOM_QUERY;

    fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        let transaction_id = input.read_var_i32()?;
        let id = input.read_identifier()?;
        input.read_remaining(Self::MAX_PAYLOAD_SIZE)?;
        Ok(Self {
            transaction_id,
            payload: QueryPayload::Discarded(DiscardedQueryPayload { id }),
        })
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        self.write_payload(output)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerboundCustomQueryAnswerPacket<P = QueryAnswerPayload> {
    pub transaction_id: i32,
    pub payload: Option<P>,
}

impl<P: CustomQueryAnswerPayload> ServerboundCustomQueryAnswerPacket<P> {
    pub const MAX_PAYLOAD_SIZE: usize = custom::MAX_PAYLOAD_SIZE;

    pub fn write_payload(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_var_i32(self.transaction_id);
        output.write_nullable(self.payload.as_ref(), |output, value| value.write(output))
    }
}

impl ServerboundCustomQueryAnswerPacket {
    pub fn handle(self, listener: &mut impl ServerLoginPacketListener) -> Result<()> {
        listener.handle_custom_query_packet(self)
    }
}

impl<P: Send + Sync + 'static> Packet for ServerboundCustomQueryAnswerPacket<P> {
    fn metadata(&self) -> PacketMetadata {
        PacketMetadata::new(LoginPacketTypes::SERVERBOUND_CUSTOM_QUERY_ANSWER)
    }
}

impl WirePacket for ServerboundCustomQueryAnswerPacket {
    const TYPE: PacketType = LoginPacketTypes::SERVERBOUND_CUSTOM_QUERY_ANSWER;

    fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        let transaction_id = input.read_var_i32()?;
        let payload = input.read_nullable(|input| {
            Ok(QueryAnswerPayload {
                bytes: input.read_remaining(Self::MAX_PAYLOAD_SIZE)?.to_vec(),
            })
        })?;
        Ok(Self {
            transaction_id,
            payload,
        })
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        self.write_payload(output)
    }
}
