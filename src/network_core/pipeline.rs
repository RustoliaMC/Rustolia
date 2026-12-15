use super::{
    NetworkError, PacketSendListener, Result,
    protocol::{
        ConnectionProtocol, Packet, PacketFlow, PacketMetadata, ProtocolInfo,
        common::ClientboundDisconnectPacket,
    },
};
use crate::chat::Component;
use std::sync::{
    Arc,
    atomic::{AtomicI32, Ordering},
};

pub struct HandlerNames;

impl HandlerNames {
    pub const DECOMPRESS: &str = "decompress";
    pub const COMPRESS: &str = "compress";
    pub const DECODER: &str = "decoder";
    pub const ENCODER: &str = "encoder";
    pub const INBOUND_CONFIG: &str = "inbound_config";
    pub const OUTBOUND_CONFIG: &str = "outbound_config";
    pub const SPLITTER: &str = "splitter";
    pub const PREPENDER: &str = "prepender";
    pub const DECRYPT: &str = "decrypt";
    pub const ENCRYPT: &str = "encrypt";
    pub const UNBUNDLER: &str = "unbundler";
    pub const BUNDLER: &str = "bundler";
    pub const PACKET_HANDLER: &str = "packet_handler";
    pub const TIMEOUT: &str = "timeout";
    pub const LEGACY_QUERY: &str = "legacy_query";
    pub const LATENCY: &str = "latency";
}

/// A frame marked for local transport without exposing it to byte-frame handlers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HiddenByteBuf(Arc<[u8]>);

impl HiddenByteBuf {
    pub fn pack(contents: impl Into<Arc<[u8]>>) -> Self {
        Self(contents.into())
    }

    pub fn unpack(self) -> Arc<[u8]> {
        self.0
    }

    pub fn contents(&self) -> &[u8] {
        &self.0
    }

    pub fn ref_count(&self) -> usize {
        Arc::strong_count(&self.0)
    }
}

pub struct BandwidthDebugMonitor {
    bytes_received: AtomicI32,
    log_sample: Box<dyn Fn(i64) + Send + Sync>,
}

impl BandwidthDebugMonitor {
    pub fn new(log_sample: impl Fn(i64) + Send + Sync + 'static) -> Self {
        Self {
            bytes_received: AtomicI32::new(0),
            log_sample: Box::new(log_sample),
        }
    }

    pub fn on_receive(&self, bytes: i32) {
        self.bytes_received.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn tick(&self) -> i32 {
        let bytes = self.bytes_received.swap(0, Ordering::Relaxed);
        (self.log_sample)(i64::from(bytes));
        bytes
    }
}

pub struct MonitoredLocalFrameDecoder<'a> {
    monitor: &'a BandwidthDebugMonitor,
}

impl<'a> MonitoredLocalFrameDecoder<'a> {
    pub fn new(monitor: &'a BandwidthDebugMonitor) -> Self {
        Self { monitor }
    }

    pub fn decode_hidden(&self, frame: HiddenByteBuf) -> Arc<[u8]> {
        self.decode(frame.unpack())
    }

    pub fn decode(&self, frame: Arc<[u8]>) -> Arc<[u8]> {
        self.monitor.on_receive(frame.len() as i32);
        frame
    }
}

pub struct RateKickingConnection {
    rate_limit: i32,
    received_packets: i32,
    average_received_packets: f32,
    read_only: bool,
}

pub struct RateKick {
    pub packet: ClientboundDisconnectPacket,
    pub completion: PacketSendListener<ClientboundDisconnectPacket>,
}

impl RateKickingConnection {
    pub const FLOW: PacketFlow = PacketFlow::Serverbound;
    pub const EXCEED_REASON: &str = "disconnect.exceeded_packet_rate";

    pub fn new(rate_limit_packets_per_second: i32) -> Self {
        Self {
            rate_limit: rate_limit_packets_per_second,
            received_packets: 0,
            average_received_packets: 0.0,
            read_only: false,
        }
    }

    pub fn on_receive(&mut self) {
        self.received_packets = self.received_packets.wrapping_add(1);
    }

    pub fn average_received_packets(&self) -> f32 {
        self.average_received_packets
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn tick_second(
        &mut self,
        disconnect: impl FnOnce(Component) + Send + 'static,
    ) -> Option<RateKick> {
        let received = std::mem::take(&mut self.received_packets) as f32;
        self.average_received_packets =
            received + 0.75 * (self.average_received_packets - received);
        if self.average_received_packets > self.rate_limit as f32 {
            let reason = Component::translatable(Self::EXCEED_REASON, Vec::new());
            let packet = ClientboundDisconnectPacket {
                reason: reason.clone(),
            };
            let completion = PacketSendListener::then_run(move || disconnect(reason));
            self.read_only = true;
            return Some(RateKick { packet, completion });
        }
        None
    }
}

pub struct PacketDecoder<P> {
    protocol: ProtocolInfo<P>,
}

impl<P: Packet> PacketDecoder<P> {
    pub fn new(protocol: ProtocolInfo<P>) -> Self {
        Self { protocol }
    }

    /// Decode one complete frame, including its VarInt packet ID.
    /// Skip errors discard the frame as a unit.
    pub fn decode(
        &self,
        frame: &[u8],
        observe: impl FnOnce(ConnectionProtocol, PacketMetadata, usize),
    ) -> Result<P> {
        let mut input = self.protocol.reader(frame);
        let packet = self.protocol.codec().decode(&mut input)?;
        let metadata = packet.metadata();
        observe(self.protocol.id(), metadata, frame.len());
        if input.remaining() != 0 {
            return Err(NetworkError::TrailingBytes {
                packet: metadata.packet_type,
                count: input.remaining(),
            });
        }
        Ok(packet)
    }
}

pub struct PacketEncoder<P> {
    protocol: ProtocolInfo<P>,
}

impl<P: Packet> PacketEncoder<P> {
    pub const MAX_FINAL_PACKET_SIZE: usize = (1 << 21) - 1;
    pub const MAX_PACKET_SIZE: usize = 8_388_608;

    pub fn new(protocol: ProtocolInfo<P>) -> Self {
        Self { protocol }
    }

    fn encode_with_state(
        &self,
        packet: &P,
        observe: impl FnOnce(ConnectionProtocol, PacketMetadata, usize),
    ) -> (Result<Vec<u8>>, bool) {
        let metadata = packet.metadata();
        let mut body = Vec::new();
        let result = self
            .protocol
            .codec()
            .encode(&mut self.protocol.writer(&mut body), packet);
        if result.is_ok() {
            observe(self.protocol.id(), metadata, body.len());
        }
        if body.len() > Self::MAX_PACKET_SIZE
            || body.len() > Self::MAX_FINAL_PACKET_SIZE && metadata.large_packet_fallback
        {
            return (
                Err(NetworkError::PacketTooLarge {
                    packet: metadata.packet_type,
                    length: body.len(),
                }),
                false,
            );
        }
        let result = result.map(|()| body).map_err(|cause| {
            if metadata.skippable {
                NetworkError::SkipPacketEncoder(Box::new(cause))
            } else {
                cause
            }
        });
        (result, metadata.terminal)
    }

    pub fn encode(
        &self,
        packet: &P,
        observe: impl FnOnce(ConnectionProtocol, PacketMetadata, usize),
    ) -> Result<Vec<u8>> {
        self.encode_with_state(packet, observe).0
    }
}

pub struct ProtocolSwapHandler;

impl ProtocolSwapHandler {
    pub fn handle_inbound_terminal_packet<I, O>(
        pipeline: &mut UnconfiguredPipelineHandler<I, O>,
        packet: PacketMetadata,
    ) {
        if packet.terminal {
            pipeline.auto_read = false;
            pipeline.inbound = None;
        }
    }

    pub fn handle_outbound_terminal_packet<I, O>(
        pipeline: &mut UnconfiguredPipelineHandler<I, O>,
        packet: PacketMetadata,
    ) {
        if packet.terminal {
            pipeline.outbound = None;
        }
    }
}

/// Owns the configured codecs and the transitions between protocol phases.
pub struct UnconfiguredPipelineHandler<I, O> {
    inbound: Option<PacketDecoder<I>>,
    outbound: Option<PacketEncoder<O>>,
    receiving: PacketFlow,
    auto_read: bool,
}

impl<I: Packet, O: Packet> UnconfiguredPipelineHandler<I, O> {
    pub fn new(receiving: PacketFlow) -> Self {
        Self {
            inbound: None,
            outbound: None,
            receiving,
            auto_read: true,
        }
    }

    pub fn setup_inbound_protocol(&mut self, protocol: ProtocolInfo<I>) -> Result<()> {
        if protocol.flow() != self.receiving {
            return Err(NetworkError::Invalid(
                "inbound protocol has the wrong packet flow",
            ));
        }
        self.inbound = Some(PacketDecoder::new(protocol));
        self.auto_read = true;
        Ok(())
    }

    pub fn setup_outbound_protocol(&mut self, protocol: ProtocolInfo<O>) -> Result<()> {
        if protocol.flow() != self.receiving.opposite() {
            return Err(NetworkError::Invalid(
                "outbound protocol has the wrong packet flow",
            ));
        }
        self.outbound = Some(PacketEncoder::new(protocol));
        Ok(())
    }

    pub fn auto_read(&self) -> bool {
        self.auto_read
    }

    pub fn inbound_handler_name(&self) -> &'static str {
        if self.inbound.is_some() {
            HandlerNames::DECODER
        } else {
            HandlerNames::INBOUND_CONFIG
        }
    }

    pub fn outbound_handler_name(&self) -> &'static str {
        if self.outbound.is_some() {
            HandlerNames::ENCODER
        } else {
            HandlerNames::OUTBOUND_CONFIG
        }
    }

    pub fn decode(
        &mut self,
        frame: &[u8],
        observe: impl FnOnce(ConnectionProtocol, PacketMetadata, usize),
    ) -> Result<I> {
        let decoder = self
            .inbound
            .as_ref()
            .ok_or(NetworkError::Unconfigured(self.receiving))?;
        let packet = decoder.decode(frame, observe)?;
        ProtocolSwapHandler::handle_inbound_terminal_packet(self, packet.metadata());
        Ok(packet)
    }

    pub fn encode(
        &mut self,
        packet: &O,
        observe: impl FnOnce(ConnectionProtocol, PacketMetadata, usize),
    ) -> Result<Vec<u8>> {
        let encoder = self
            .outbound
            .as_ref()
            .ok_or(NetworkError::Unconfigured(self.receiving.opposite()))?;
        let (result, swap) = encoder.encode_with_state(packet, observe);
        if swap {
            ProtocolSwapHandler::handle_outbound_terminal_packet(self, packet.metadata());
        }
        result
    }
}

type ConfigurePipeline<I, O> =
    dyn FnOnce(&mut UnconfiguredPipelineHandler<I, O>) -> Result<()> + Send;

pub struct ConfigurationTask<I, O>(Box<ConfigurePipeline<I, O>>);

impl<I: Packet, O: Packet> ConfigurationTask<I, O> {
    pub fn inbound(protocol: ProtocolInfo<I>) -> Self {
        Self(Box::new(move |pipeline| {
            pipeline.setup_inbound_protocol(protocol)
        }))
    }

    pub fn outbound(protocol: ProtocolInfo<O>) -> Self {
        Self(Box::new(move |pipeline| {
            pipeline.setup_outbound_protocol(protocol)
        }))
    }

    pub fn and_then(self, next: Self) -> Self {
        Self(Box::new(move |pipeline| {
            self.run(pipeline)?;
            next.run(pipeline)
        }))
    }

    pub fn run(self, pipeline: &mut UnconfiguredPipelineHandler<I, O>) -> Result<()> {
        (self.0)(pipeline)
    }
}
