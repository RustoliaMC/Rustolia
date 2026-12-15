//! Packet identity, protocol registration, bundles, and non-game packet suites.

mod builder;
mod bundle;
pub mod common;
pub mod configuration;
pub mod cookie;
pub mod handshake;
pub mod login;
pub mod ping;
pub mod status;
mod suites;
mod tables;

pub use super::PacketUtils;
pub use builder::*;
pub use bundle::*;
pub use suites::non_game_protocol;
pub use tables::packet_types;

use super::{PacketReader, PacketWriter, Result, codec::StreamCodec};
use std::{any::Any, fmt};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PacketFlow {
    Serverbound,
    Clientbound,
}

impl PacketFlow {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Serverbound => Self::Clientbound,
            Self::Clientbound => Self::Serverbound,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Serverbound => "serverbound",
            Self::Clientbound => "clientbound",
        }
    }
}

impl fmt::Display for PacketFlow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ConnectionProtocol {
    Handshaking,
    Play,
    Status,
    Login,
    Configuration,
}

impl ConnectionProtocol {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Handshaking => "handshake",
            Self::Play => "play",
            Self::Status => "status",
            Self::Login => "login",
            Self::Configuration => "configuration",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PacketType {
    pub flow: PacketFlow,
    pub id: &'static str,
}

impl PacketType {
    pub const fn new(flow: PacketFlow, id: &'static str) -> Self {
        Self { flow, id }
    }

    pub fn network_id(self, protocol: ConnectionProtocol) -> Option<i32> {
        tables::network_id(protocol, self)
    }

    pub fn from_network_id(
        protocol: ConnectionProtocol,
        flow: PacketFlow,
        id: i32,
    ) -> Option<Self> {
        tables::type_by_id(protocol, flow, id)
    }
}

impl fmt::Display for PacketType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.flow, self.id)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PacketMetadata {
    pub packet_type: PacketType,
    pub terminal: bool,
    pub skippable: bool,
    pub large_packet_fallback: bool,
}

impl PacketMetadata {
    pub const fn new(packet_type: PacketType) -> Self {
        Self {
            packet_type,
            terminal: false,
            skippable: false,
            large_packet_fallback: false,
        }
    }
}

pub trait Packet: Any + Send + Sync {
    fn metadata(&self) -> PacketMetadata;
}

impl Packet for Box<dyn Packet> {
    fn metadata(&self) -> PacketMetadata {
        (**self).metadata()
    }
}

pub trait WirePacket: Packet + Sized {
    const TYPE: PacketType;
    fn read(input: &mut PacketReader<'_>) -> Result<Self>;
    fn write(&self, output: &mut PacketWriter<'_>) -> Result<()>;

    fn stream_codec() -> StreamCodec<Self> {
        StreamCodec::new(
            |input| Self::read(input),
            |output, value: &Self| value.write(output),
        )
    }
}

macro_rules! packet_metadata {
    ($name:ident) => {
        impl super::Packet for $name {
            fn metadata(&self) -> super::PacketMetadata {
                super::PacketMetadata::new(<Self as super::WirePacket>::TYPE)
            }
        }
    };
}
use packet_metadata;

/// Borrowed body of an already mapped packet, for listeners that bridge to another protocol module.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PacketBody<'a, const SERVERBOUND: bool> {
    pub packet_type: PacketType,
    pub bytes: &'a [u8],
}

pub type ClientboundBody<'a> = PacketBody<'a, false>;
pub type ServerboundBody<'a> = PacketBody<'a, true>;

macro_rules! define_packet_types {
    ($suite:ident; $($constant:ident: $flow:ident = $path:literal),+ $(,)?) => {
        pub struct $suite;

        impl $suite {
            $(pub const $constant: super::PacketType =
                super::PacketType::new(super::PacketFlow::$flow, concat!("minecraft:", $path));)+

            pub const ALL: &'static [super::PacketType] = &[$(Self::$constant),+];
        }
    };
}
use define_packet_types;
