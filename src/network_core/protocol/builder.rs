use super::{BundlerInfo, ConnectionProtocol, Packet, PacketFlow, PacketType, WirePacket};
use crate::network_core::{
    NetworkError, PacketReader, PacketWriter, RegistryFriendlyByteBuf, RegistryLookup, Result,
    codec::{IdDispatchBuilder, IdDispatchCodec, StreamCodec},
};
use std::{any::Any, sync::Arc};

pub type CodecModifier<P, C> = dyn Fn(StreamCodec<P>, &C) -> StreamCodec<P> + Send + Sync;

pub struct ProtocolCodecBuilder<P> {
    flow: PacketFlow,
    dispatch: IdDispatchBuilder<P, PacketType>,
}

impl<P: Packet> ProtocolCodecBuilder<P> {
    pub fn new(flow: PacketFlow) -> Self {
        Self {
            flow,
            dispatch: IdDispatchCodec::builder(|packet: &P| packet.metadata().packet_type),
        }
    }

    pub fn add(&mut self, packet_type: PacketType, codec: StreamCodec<P>) -> Result<&mut Self> {
        if packet_type.flow != self.flow {
            return Err(NetworkError::WrongFlow(packet_type));
        }
        self.dispatch.add(packet_type, codec);
        Ok(self)
    }

    pub fn build(self) -> Result<IdDispatchCodec<P, PacketType>> {
        self.dispatch.build()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolDetails {
    pub id: ConnectionProtocol,
    pub flow: PacketFlow,
    packet_types: Vec<PacketType>,
}

impl ProtocolDetails {
    pub fn list_packets(&self, mut visitor: impl FnMut(PacketType, i32)) {
        for (id, packet_type) in self.packet_types.iter().enumerate() {
            visitor(*packet_type, id as i32);
        }
    }

    pub fn packet_types(&self) -> &[PacketType] {
        &self.packet_types
    }
}

pub trait DetailsProvider {
    fn details(&self) -> &ProtocolDetails;
}

pub struct ProtocolInfo<P> {
    details: ProtocolDetails,
    codec: IdDispatchCodec<P, PacketType>,
    bundler: Option<Arc<BundlerInfo<P>>>,
    registries: Option<Arc<dyn RegistryLookup>>,
}

impl<P> DetailsProvider for ProtocolInfo<P> {
    fn details(&self) -> &ProtocolDetails {
        &self.details
    }
}

impl<P: Packet> ProtocolInfo<P> {
    pub fn id(&self) -> ConnectionProtocol {
        self.details.id
    }

    pub fn flow(&self) -> PacketFlow {
        self.details.flow
    }

    pub fn codec(&self) -> &IdDispatchCodec<P, PacketType> {
        &self.codec
    }

    pub fn bundler_info(&self) -> Option<&BundlerInfo<P>> {
        self.bundler.as_deref()
    }

    pub fn reader<'a>(&'a self, data: &'a [u8]) -> PacketReader<'a> {
        self.registries.as_deref().map_or_else(
            || PacketReader::new(data),
            |lookup| RegistryFriendlyByteBuf::decorator(lookup).reader(data),
        )
    }

    pub fn writer<'a>(&'a self, data: &'a mut Vec<u8>) -> PacketWriter<'a> {
        match self.registries.as_deref() {
            Some(lookup) => RegistryFriendlyByteBuf::decorator(lookup).writer(data),
            None => PacketWriter::new(data),
        }
    }
}

struct CodecEntry<P, C> {
    packet_type: PacketType,
    codec: StreamCodec<P>,
    modifier: Option<Arc<CodecModifier<P, C>>>,
}

pub struct ProtocolInfoBuilder<P, C = ()> {
    protocol: ConnectionProtocol,
    flow: PacketFlow,
    codecs: Vec<CodecEntry<P, C>>,
    bundler: Option<Arc<BundlerInfo<P>>>,
}

impl<P: Packet, C> ProtocolInfoBuilder<P, C> {
    pub fn new(protocol: ConnectionProtocol, flow: PacketFlow) -> Self {
        Self {
            protocol,
            flow,
            codecs: Vec::new(),
            bundler: None,
        }
    }

    pub fn add_packet(&mut self, packet_type: PacketType, codec: StreamCodec<P>) -> &mut Self {
        self.codecs.push(CodecEntry {
            packet_type,
            codec,
            modifier: None,
        });
        self
    }

    pub fn add_modified_packet(
        &mut self,
        packet_type: PacketType,
        codec: StreamCodec<P>,
        modifier: impl Fn(StreamCodec<P>, &C) -> StreamCodec<P> + Send + Sync + 'static,
    ) -> &mut Self {
        self.codecs.push(CodecEntry {
            packet_type,
            codec,
            modifier: Some(Arc::new(modifier)),
        });
        self
    }

    pub fn with_bundle_packet(&mut self, info: BundlerInfo<P>) -> &mut Self
    where
        P: Clone,
    {
        let packet_type = info.delimiter().metadata().packet_type;
        let delimiter = info.delimiter().clone();
        let check = info.clone();
        self.add_packet(
            packet_type,
            StreamCodec::new(
                move |_| Ok(delimiter.clone()),
                move |_, packet| {
                    if check.is_delimiter(packet) {
                        Ok(())
                    } else {
                        Err(NetworkError::Invalid("incorrect bundle delimiter"))
                    }
                },
            ),
        );
        self.bundler = Some(Arc::new(info));
        self
    }

    pub fn build_unbound(self) -> UnboundProtocol<P, C> {
        let packet_types = self.codecs.iter().map(|entry| entry.packet_type).collect();
        UnboundProtocol {
            details: ProtocolDetails {
                id: self.protocol,
                flow: self.flow,
                packet_types,
            },
            codecs: self.codecs,
            bundler: self.bundler,
        }
    }

    pub fn build_unbound_with_context(self, context: C) -> SimpleUnboundProtocol<P, C> {
        SimpleUnboundProtocol {
            protocol: self.build_unbound(),
            context,
        }
    }

    pub fn build(
        self,
        registries: Option<Arc<dyn RegistryLookup>>,
        context: &C,
    ) -> Result<ProtocolInfo<P>> {
        self.build_unbound().into_bound(registries, context)
    }
}

impl<C> ProtocolInfoBuilder<Box<dyn Packet>, C> {
    pub fn add_wire_packet<T: WirePacket>(&mut self) -> &mut Self {
        self.add_typed_codec(T::TYPE, T::stream_codec())
    }

    pub fn add_typed_codec<T: Packet>(
        &mut self,
        packet_type: PacketType,
        codec: StreamCodec<T>,
    ) -> &mut Self {
        let decoder = codec.clone();
        self.add_packet(
            packet_type,
            StreamCodec::new(
                move |input| Ok(Box::new(decoder.decode(input)?) as Box<dyn Packet>),
                move |output, value: &Box<dyn Packet>| {
                    let value = (value.as_ref() as &dyn Any).downcast_ref::<T>().ok_or(
                        NetworkError::Invalid("wrong concrete type for packet codec"),
                    )?;
                    codec.encode(output, value)
                },
            ),
        )
    }
}

pub struct UnboundProtocol<P, C> {
    details: ProtocolDetails,
    codecs: Vec<CodecEntry<P, C>>,
    bundler: Option<Arc<BundlerInfo<P>>>,
}

impl<P, C> DetailsProvider for UnboundProtocol<P, C> {
    fn details(&self) -> &ProtocolDetails {
        &self.details
    }
}

impl<P: Packet, C> UnboundProtocol<P, C> {
    fn build_codec(&self, context: &C) -> Result<IdDispatchCodec<P, PacketType>> {
        let mut builder = ProtocolCodecBuilder::<P>::new(self.details.flow);
        for entry in &self.codecs {
            let codec = entry.codec.clone();
            let codec = match &entry.modifier {
                Some(modifier) => modifier(codec, context),
                None => codec,
            };
            builder.add(entry.packet_type, codec)?;
        }
        builder.build()
    }

    pub fn bind(
        &self,
        registries: Option<Arc<dyn RegistryLookup>>,
        context: &C,
    ) -> Result<ProtocolInfo<P>> {
        Ok(ProtocolInfo {
            codec: self.build_codec(context)?,
            details: self.details.clone(),
            bundler: self.bundler.clone(),
            registries,
        })
    }

    pub fn into_bound(
        self,
        registries: Option<Arc<dyn RegistryLookup>>,
        context: &C,
    ) -> Result<ProtocolInfo<P>> {
        Ok(ProtocolInfo {
            codec: self.build_codec(context)?,
            details: self.details,
            bundler: self.bundler,
            registries,
        })
    }
}

pub struct SimpleUnboundProtocol<P, C = ()> {
    protocol: UnboundProtocol<P, C>,
    context: C,
}

impl<P, C> DetailsProvider for SimpleUnboundProtocol<P, C> {
    fn details(&self) -> &ProtocolDetails {
        self.protocol.details()
    }
}

impl<P: Packet, C> SimpleUnboundProtocol<P, C> {
    pub fn bind(&self, registries: Option<Arc<dyn RegistryLookup>>) -> Result<ProtocolInfo<P>> {
        self.protocol.bind(registries, &self.context)
    }

    pub fn into_bound(
        self,
        registries: Option<Arc<dyn RegistryLookup>>,
    ) -> Result<ProtocolInfo<P>> {
        self.protocol.into_bound(registries, &self.context)
    }
}

pub fn context_serverbound_protocol<P: Packet, C>(
    id: ConnectionProtocol,
    configure: impl FnOnce(&mut ProtocolInfoBuilder<P, C>),
) -> UnboundProtocol<P, C> {
    let mut builder = ProtocolInfoBuilder::new(id, PacketFlow::Serverbound);
    configure(&mut builder);
    builder.build_unbound()
}

pub fn context_clientbound_protocol<P: Packet, C>(
    id: ConnectionProtocol,
    configure: impl FnOnce(&mut ProtocolInfoBuilder<P, C>),
) -> UnboundProtocol<P, C> {
    let mut builder = ProtocolInfoBuilder::new(id, PacketFlow::Clientbound);
    configure(&mut builder);
    builder.build_unbound()
}

pub fn serverbound_protocol<P: Packet>(
    id: ConnectionProtocol,
    configure: impl FnOnce(&mut ProtocolInfoBuilder<P>),
) -> SimpleUnboundProtocol<P> {
    SimpleUnboundProtocol {
        protocol: context_serverbound_protocol(id, configure),
        context: (),
    }
}

pub fn clientbound_protocol<P: Packet>(
    id: ConnectionProtocol,
    configure: impl FnOnce(&mut ProtocolInfoBuilder<P>),
) -> SimpleUnboundProtocol<P> {
    SimpleUnboundProtocol {
        protocol: context_clientbound_protocol(id, configure),
        context: (),
    }
}
