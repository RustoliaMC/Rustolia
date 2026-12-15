//! Identifier-dispatched custom payload codecs.

use crate::network_core::{
    Identifier, NetworkError, Result, Utf8String,
    codec::{StreamCodec, StreamDecoder, StreamMemberEncoder},
};
use std::{any::Any, collections::HashMap, sync::Arc};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Type {
    pub id: Identifier,
}

impl Type {
    pub fn create_type(path: &str) -> Result<Self> {
        Ok(Self {
            id: Identifier::parse(&format!("minecraft:{path}"))?,
        })
    }
}

pub trait CustomPacketPayload: Any + Send + Sync {
    fn payload_type(&self) -> Type;
}

pub type Payload = Box<dyn CustomPacketPayload>;
pub type FallbackProvider = dyn Fn(&Identifier) -> StreamCodec<Payload> + Send + Sync;

pub fn codec<T: CustomPacketPayload>(
    writer: impl StreamMemberEncoder<T> + 'static,
    reader: impl StreamDecoder<T> + 'static,
) -> StreamCodec<T> {
    StreamCodec::of_member(writer, reader)
}

pub struct TypeAndCodec {
    pub payload_type: Type,
    pub codec: StreamCodec<Payload>,
}

impl TypeAndCodec {
    pub fn new<T: CustomPacketPayload>(payload_type: Type, codec: StreamCodec<T>) -> Self {
        let decoder = codec.clone();
        let codec = StreamCodec::new(
            move |input| Ok(Box::new(decoder.decode(input)?) as Payload),
            move |output, value: &Payload| {
                let value = (value.as_ref() as &dyn Any).downcast_ref::<T>().ok_or(
                    NetworkError::Invalid("wrong concrete type for custom payload codec"),
                )?;
                codec.encode(output, value)
            },
        );
        Self {
            payload_type,
            codec,
        }
    }
}

pub const CLIENTBOUND_MAX_PAYLOAD_SIZE: usize = 1_048_576;
pub const SERVERBOUND_MAX_PAYLOAD_SIZE: usize = 32_767;

pub fn dispatch_codec(
    fallback: impl Fn(&Identifier) -> StreamCodec<Payload> + Send + Sync + 'static,
    types: impl IntoIterator<Item = TypeAndCodec>,
) -> Result<StreamCodec<Payload>> {
    let mut by_id = HashMap::new();
    for entry in types {
        let id = entry.payload_type.id;
        if by_id.insert(id.clone(), entry.codec).is_some() {
            return Err(NetworkError::DuplicateType(id.to_string()));
        }
    }
    let by_id = Arc::new(by_id);
    let decoder_codecs = by_id.clone();
    let fallback: Arc<FallbackProvider> = Arc::new(fallback);
    let decode_fallback = fallback.clone();
    Ok(StreamCodec::new(
        move |input| {
            let id = input.read_identifier()?;
            let codec = decoder_codecs
                .get(&id)
                .cloned()
                .unwrap_or_else(|| decode_fallback(&id));
            codec.decode(input)
        },
        move |output, value: &Payload| {
            let Type { id } = value.payload_type();
            output.write_identifier(&id)?;
            let codec = by_id.get(&id).cloned().unwrap_or_else(|| fallback(&id));
            codec.encode(output, value)
        },
    ))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscardedPayload {
    pub id: Identifier,
    pub data: Vec<u8>,
}

impl CustomPacketPayload for DiscardedPayload {
    fn payload_type(&self) -> Type {
        Type {
            id: self.id.clone(),
        }
    }
}

impl DiscardedPayload {
    pub fn fallback(id: &Identifier, max_size: usize) -> StreamCodec<Payload> {
        let payload_type = Type { id: id.clone() };
        let id = id.clone();
        let codec = StreamCodec::new(
            move |input| {
                Ok(Self {
                    id: id.clone(),
                    data: input.read_remaining(max_size)?.to_vec(),
                })
            },
            |output, payload: &Self| {
                output.write_bytes(&payload.data);
                Ok(())
            },
        );
        TypeAndCodec::new(payload_type, codec).codec
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrandPayload(pub String);

impl CustomPacketPayload for BrandPayload {
    fn payload_type(&self) -> Type {
        Type {
            id: Identifier::from_static("minecraft:brand"),
        }
    }
}

pub fn clientbound_codec() -> Result<StreamCodec<Payload>> {
    let brand_type = Type::create_type("brand")?;
    let brand_codec = StreamCodec::new(
        |input| {
            input
                .read_utf(Utf8String::DEFAULT_MAX_LENGTH)
                .map(BrandPayload)
        },
        |output, value: &BrandPayload| output.write_utf(&value.0, Utf8String::DEFAULT_MAX_LENGTH),
    );
    dispatch_codec(
        |id| DiscardedPayload::fallback(id, CLIENTBOUND_MAX_PAYLOAD_SIZE),
        [TypeAndCodec::new(brand_type, brand_codec)],
    )
}

pub fn serverbound_codec() -> Result<StreamCodec<Payload>> {
    // Canvas delivers all serverbound payloads as byte-preserving fallbacks.
    dispatch_codec(
        |id| DiscardedPayload::fallback(id, SERVERBOUND_MAX_PAYLOAD_SIZE),
        [],
    )
}

use super::{ClientCommonPacketListener, CommonPacketTypes, ServerCommonPacketListener};
use crate::network_core::protocol::{Packet, PacketFlow, PacketMetadata};

pub struct CustomPayloadPacket {
    flow: PacketFlow,
    pub payload: Payload,
}

impl CustomPayloadPacket {
    pub fn clientbound(payload: Payload) -> Self {
        Self {
            flow: PacketFlow::Clientbound,
            payload,
        }
    }

    pub fn serverbound(payload: Payload) -> Self {
        Self {
            flow: PacketFlow::Serverbound,
            payload,
        }
    }

    pub fn stream_codec(flow: PacketFlow) -> Result<StreamCodec<Self>> {
        let codec = match flow {
            PacketFlow::Clientbound => clientbound_codec()?,
            PacketFlow::Serverbound => serverbound_codec()?,
        };
        let decoder = codec.clone();
        Ok(StreamCodec::new(
            move |input| decoder.decode(input).map(|payload| Self { flow, payload }),
            move |output, packet: &Self| {
                if packet.flow != flow {
                    return Err(NetworkError::WrongFlow(packet.metadata().packet_type));
                }
                codec.encode(output, &packet.payload)
            },
        ))
    }

    pub fn handle_clientbound(self, listener: &mut impl ClientCommonPacketListener) -> Result<()> {
        if self.flow != PacketFlow::Clientbound {
            return Err(NetworkError::WrongFlow(self.metadata().packet_type));
        }
        listener.handle_custom_payload(self.payload)
    }

    pub fn handle_serverbound(self, listener: &mut impl ServerCommonPacketListener) -> Result<()> {
        if self.flow != PacketFlow::Serverbound {
            return Err(NetworkError::WrongFlow(self.metadata().packet_type));
        }
        listener.handle_custom_payload(self.payload)
    }
}

impl Packet for CustomPayloadPacket {
    fn metadata(&self) -> PacketMetadata {
        PacketMetadata::new(match self.flow {
            PacketFlow::Clientbound => CommonPacketTypes::CLIENTBOUND_CUSTOM_PAYLOAD,
            PacketFlow::Serverbound => CommonPacketTypes::SERVERBOUND_CUSTOM_PAYLOAD,
        })
    }
}
