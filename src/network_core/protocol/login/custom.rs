//! Login query payloads and the Paper byte-preserving answer representation.

use crate::network_core::{Identifier, PacketWriter, Result};

pub const MAX_PAYLOAD_SIZE: usize = 1_048_576;

pub trait CustomQueryPayload {
    fn id(&self) -> &Identifier;
    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()>;
}

pub trait CustomQueryAnswerPayload {
    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscardedQueryPayload {
    pub id: Identifier,
}

impl CustomQueryPayload for DiscardedQueryPayload {
    fn id(&self) -> &Identifier {
        &self.id
    }

    fn write(&self, _: &mut PacketWriter<'_>) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DiscardedQueryAnswerPayload;

impl DiscardedQueryAnswerPayload {
    pub const INSTANCE: Self = Self;
}

impl CustomQueryAnswerPayload for DiscardedQueryAnswerPayload {
    fn write(&self, _: &mut PacketWriter<'_>) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerInfoChannelPayload {
    pub id: Identifier,
    pub bytes: Vec<u8>,
}

impl CustomQueryPayload for PlayerInfoChannelPayload {
    fn id(&self) -> &Identifier {
        &self.id
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_bytes(&self.bytes);
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QueryPayload {
    Discarded(DiscardedQueryPayload),
    PlayerInfo(PlayerInfoChannelPayload),
}

impl CustomQueryPayload for QueryPayload {
    fn id(&self) -> &Identifier {
        match self {
            Self::Discarded(value) => value.id(),
            Self::PlayerInfo(value) => value.id(),
        }
    }

    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        match self {
            Self::Discarded(value) => value.write(output),
            Self::PlayerInfo(value) => value.write(output),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct QueryAnswerPayload {
    pub bytes: Vec<u8>,
}

impl CustomQueryAnswerPayload for QueryAnswerPayload {
    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()> {
        output.write_bytes(&self.bytes);
        Ok(())
    }
}
