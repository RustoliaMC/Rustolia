//! Typed play packets over the live connection's framing and compression.
#![forbid(unsafe_code)]

use super::{Connection, Packet, invalid};
use crate::network_core::PacketWriter;
use crate::protocol_game::{
    ClientboundGamePacket, CreativeStackValidator, GameProtocolContext, ServerboundGamePacket,
};
use std::io::{self, Read, Write};

pub(crate) fn put_varint(output: &mut Vec<u8>, value: usize) {
    PacketWriter::new(output).write_var_i64(value as i64);
}

impl Packet {
    pub fn decode_serverbound_game(
        &self,
        context: GameProtocolContext,
        validator: Option<&dyn CreativeStackValidator>,
    ) -> io::Result<ServerboundGamePacket> {
        let id = i32::try_from(self.id).map_err(|_| invalid("invalid play packet id"))?;
        ServerboundGamePacket::decode(id, &self.payload, context, validator)
    }

    pub fn decode_clientbound_game(&self) -> io::Result<ClientboundGamePacket> {
        let id = i32::try_from(self.id).map_err(|_| invalid("invalid play packet id"))?;
        ClientboundGamePacket::decode(id, &self.payload)
    }
}

impl<S: Read + Write> Connection<S> {
    pub fn receive_game(
        &mut self,
        context: GameProtocolContext,
        validator: Option<&dyn CreativeStackValidator>,
    ) -> io::Result<ServerboundGamePacket> {
        self.receive()?.decode_serverbound_game(context, validator)
    }

    pub fn send_game(&mut self, packet: &ClientboundGamePacket) -> io::Result<()> {
        self.send(packet.id() as u32, &packet.encode()?)
    }
}
