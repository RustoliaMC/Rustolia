//! Common protocol types and listeners.

super::define_packet_types! {
    CommonPacketTypes;
    CLIENTBOUND_CLEAR_DIALOG: Clientbound = "clear_dialog",
    CLIENTBOUND_CUSTOM_PAYLOAD: Clientbound = "custom_payload",
    CLIENTBOUND_CUSTOM_REPORT_DETAILS: Clientbound = "custom_report_details",
    CLIENTBOUND_DISCONNECT: Clientbound = "disconnect",
    CLIENTBOUND_KEEP_ALIVE: Clientbound = "keep_alive",
    CLIENTBOUND_PING: Clientbound = "ping",
    CLIENTBOUND_RESOURCE_PACK_POP: Clientbound = "resource_pack_pop",
    CLIENTBOUND_RESOURCE_PACK_PUSH: Clientbound = "resource_pack_push",
    CLIENTBOUND_POST_EFFECTS: Clientbound = "post_effects",
    CLIENTBOUND_SERVER_LINKS: Clientbound = "server_links",
    CLIENTBOUND_SHOW_DIALOG: Clientbound = "show_dialog",
    CLIENTBOUND_STORE_COOKIE: Clientbound = "store_cookie",
    CLIENTBOUND_TRANSFER: Clientbound = "transfer",
    CLIENTBOUND_UPDATE_TAGS: Clientbound = "update_tags",
    SERVERBOUND_CLIENT_INFORMATION: Serverbound = "client_information",
    SERVERBOUND_CUSTOM_PAYLOAD: Serverbound = "custom_payload",
    SERVERBOUND_KEEP_ALIVE: Serverbound = "keep_alive",
    SERVERBOUND_PONG: Serverbound = "pong",
    SERVERBOUND_RESOURCE_PACK: Serverbound = "resource_pack",
    SERVERBOUND_CUSTOM_CLICK_ACTION: Serverbound = "custom_click_action",
}

pub mod custom;

use super::{
    ClientboundBody, PacketType, ServerboundBody, WirePacket,
    cookie::{ClientCookiePacketListener, ServerCookiePacketListener},
};
use crate::{
    chat::Component,
    network_core::{Identifier, PacketReader, PacketWriter, Result, component_wire},
};
use std::collections::BTreeMap;

pub trait ClientCommonPacketListener: ClientCookiePacketListener {
    fn handle_keep_alive(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_ping(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_custom_payload(&mut self, payload: custom::Payload) -> Result<()>;
    fn handle_disconnect(&mut self, packet: ClientboundDisconnectPacket) -> Result<()>;
    fn handle_resource_pack_push(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_resource_pack_pop(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_post_effects(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_update_tags(&mut self, packet: ClientboundUpdateTagsPacket) -> Result<()>;
    fn handle_store_cookie(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_transfer(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_custom_report_details(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_server_links(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_clear_dialog(&mut self, packet: ClientboundClearDialogPacket) -> Result<()>;
    fn handle_show_dialog(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
}

pub trait ServerCommonPacketListener: ServerCookiePacketListener {
    fn handle_keep_alive(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
    fn handle_pong(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
    fn handle_custom_payload(&mut self, payload: custom::Payload) -> Result<()>;
    fn handle_resource_pack_response(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
    fn handle_client_information(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
    fn handle_custom_click_action(&mut self, packet: ServerboundBody<'_>) -> Result<()>;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ClientboundClearDialogPacket;

impl ClientboundClearDialogPacket {
    pub const INSTANCE: Self = Self;

    pub fn handle(self, listener: &mut impl ClientCommonPacketListener) -> Result<()> {
        listener.handle_clear_dialog(self)
    }
}

super::packet_metadata!(ClientboundClearDialogPacket);

impl WirePacket for ClientboundClearDialogPacket {
    const TYPE: PacketType = CommonPacketTypes::CLIENTBOUND_CLEAR_DIALOG;

    fn read(_: &mut PacketReader<'_>) -> Result<Self> {
        Ok(Self::INSTANCE)
    }

    fn write(&self, _: &mut PacketWriter<'_>) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientboundDisconnectPacket {
    pub reason: Component,
}

impl ClientboundDisconnectPacket {
    pub fn handle(self, listener: &mut impl ClientCommonPacketListener) -> Result<()> {
        listener.handle_disconnect(self)
    }
}

super::packet_metadata!(ClientboundDisconnectPacket);

impl WirePacket for ClientboundDisconnectPacket {
    const TYPE: PacketType = CommonPacketTypes::CLIENTBOUND_DISCONNECT;

    fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        Ok(Self {
            reason: component_wire::read(input)?,
        })
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        component_wire::write(output, &self.reason)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NetworkPayload {
    pub tags: BTreeMap<Identifier, Vec<i32>>,
}

impl NetworkPayload {
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tags.len()
    }

    pub fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        let mut tags = BTreeMap::new();
        for _ in 0..input.read_count("tag map", i32::MAX as usize)? {
            let id = input.read_identifier()?;
            let mut entries = Vec::new();
            for _ in 0..input.read_count("tag values", i32::MAX as usize)? {
                entries.push(input.read_var_i32()?);
            }
            tags.insert(id, entries);
        }
        Ok(Self { tags })
    }

    pub fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_count("tag map", self.tags.len(), i32::MAX as usize)?;
        for (tag, entries) in &self.tags {
            output.write_identifier(tag)?;
            output.write_count("tag values", entries.len(), i32::MAX as usize)?;
            for id in entries {
                output.write_var_i32(*id);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ClientboundUpdateTagsPacket {
    pub tags: BTreeMap<Identifier, NetworkPayload>,
}

impl ClientboundUpdateTagsPacket {
    pub fn handle(self, listener: &mut impl ClientCommonPacketListener) -> Result<()> {
        listener.handle_update_tags(self)
    }
}

super::packet_metadata!(ClientboundUpdateTagsPacket);

impl WirePacket for ClientboundUpdateTagsPacket {
    const TYPE: PacketType = CommonPacketTypes::CLIENTBOUND_UPDATE_TAGS;

    fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        let mut tags = BTreeMap::new();
        for _ in 0..input.read_count("tag registries", i32::MAX as usize)? {
            let registry = input.read_identifier()?;
            tags.insert(registry, NetworkPayload::read(input)?);
        }
        Ok(Self { tags })
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_count("tag registries", self.tags.len(), i32::MAX as usize)?;
        for (registry, tags) in &self.tags {
            output.write_identifier(registry)?;
            tags.write(output)?;
        }
        Ok(())
    }
}
