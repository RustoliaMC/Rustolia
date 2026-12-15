//! Configuration protocol types and listeners.

super::define_packet_types! {
    ConfigurationPacketTypes;
    CLIENTBOUND_CODE_OF_CONDUCT: Clientbound = "code_of_conduct",
    CLIENTBOUND_FINISH_CONFIGURATION: Clientbound = "finish_configuration",
    CLIENTBOUND_REGISTRY_DATA: Clientbound = "registry_data",
    CLIENTBOUND_RESET_CHAT: Clientbound = "reset_chat",
    CLIENTBOUND_SELECT_KNOWN_PACKS: Clientbound = "select_known_packs",
    CLIENTBOUND_UPDATE_ENABLED_FEATURES: Clientbound = "update_enabled_features",
    SERVERBOUND_ACCEPT_CODE_OF_CONDUCT: Serverbound = "accept_code_of_conduct",
    SERVERBOUND_FINISH_CONFIGURATION: Serverbound = "finish_configuration",
    SERVERBOUND_SELECT_KNOWN_PACKS: Serverbound = "select_known_packs",
}

use super::{
    ClientboundBody, ConnectionProtocol, PacketType, WirePacket, common::ClientCommonPacketListener,
};
use crate::network_core::{Identifier, PacketReader, PacketWriter, Result};
use std::collections::BTreeSet;

pub trait ClientConfigurationPacketListener: ClientCommonPacketListener {
    const PROTOCOL: ConnectionProtocol = ConnectionProtocol::Configuration;

    fn handle_code_of_conduct(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_configuration_finished(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_registry_data(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_enabled_features(
        &mut self,
        packet: ClientboundUpdateEnabledFeaturesPacket,
    ) -> Result<()>;
    fn handle_select_known_packs(&mut self, packet: ClientboundBody<'_>) -> Result<()>;
    fn handle_reset_chat(&mut self, packet: ClientboundResetChatPacket) -> Result<()>;
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ClientboundResetChatPacket;

impl ClientboundResetChatPacket {
    pub const INSTANCE: Self = Self;

    pub fn handle(self, listener: &mut impl ClientConfigurationPacketListener) -> Result<()> {
        listener.handle_reset_chat(self)
    }
}

super::packet_metadata!(ClientboundResetChatPacket);

impl WirePacket for ClientboundResetChatPacket {
    const TYPE: PacketType = ConfigurationPacketTypes::CLIENTBOUND_RESET_CHAT;

    fn read(_: &mut PacketReader<'_>) -> Result<Self> {
        Ok(Self::INSTANCE)
    }

    fn write(&self, _: &mut PacketWriter<'_>) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ClientboundUpdateEnabledFeaturesPacket {
    pub features: BTreeSet<Identifier>,
}

impl ClientboundUpdateEnabledFeaturesPacket {
    pub fn handle(self, listener: &mut impl ClientConfigurationPacketListener) -> Result<()> {
        listener.handle_enabled_features(self)
    }
}

super::packet_metadata!(ClientboundUpdateEnabledFeaturesPacket);

impl WirePacket for ClientboundUpdateEnabledFeaturesPacket {
    const TYPE: PacketType = ConfigurationPacketTypes::CLIENTBOUND_UPDATE_ENABLED_FEATURES;

    fn read(input: &mut PacketReader<'_>) -> Result<Self> {
        let mut features = BTreeSet::new();
        for _ in 0..input.read_count("features", i32::MAX as usize)? {
            features.insert(input.read_identifier()?);
        }
        Ok(Self { features })
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_count("features", self.features.len(), i32::MAX as usize)?;
        for id in &self.features {
            output.write_identifier(id)?;
        }
        Ok(())
    }
}
