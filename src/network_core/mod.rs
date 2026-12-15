//! Canvas 26.3 network primitives and Protocol 777 packet codecs.
#![forbid(unsafe_code)]

mod buffer;
pub mod codec;
mod component_wire;
mod hashed;
mod lp_vec3;
mod pipeline;
mod processor;
pub mod protocol;
pub mod syncher;
mod utf8;

pub use buffer::{Identifier, PacketReader, PacketWriter, RegistryFriendlyByteBuf, RegistryLookup};
pub use hashed::{ActualItem, HashGenerator, HashedPatchMap, HashedStack, ItemStackRef};
pub use lp_vec3::LpVec3;
pub use pipeline::*;
pub use processor::*;
pub use utf8::Utf8String;

use protocol::PacketType;
use std::{error::Error, fmt, io};

pub type Result<T> = std::result::Result<T, NetworkError>;

#[derive(Debug)]
pub enum NetworkError {
    Truncated {
        needed: usize,
        remaining: usize,
    },
    NegativeLength(i32),
    Limit {
        field: &'static str,
        actual: usize,
        max: usize,
    },
    VarIntTooLong,
    InvalidIdentifier(String),
    MissingRegistryContext,
    UnknownRegistryId {
        registry: &'static str,
        id: i32,
    },
    UnknownRegistryEntry {
        registry: &'static str,
        entry: Identifier,
    },
    DuplicateType(String),
    UnknownPacketId(i32),
    UnknownType(String),
    WrongFlow(PacketType),
    Codec {
        encoding: bool,
        key: String,
        cause: Box<Self>,
    },
    Undecorated(Box<Self>),
    SkipPacketDecoder(Box<Self>),
    SkipPacketEncoder(Box<Self>),
    TrailingBytes {
        packet: PacketType,
        count: usize,
    },
    PacketTooLarge {
        packet: PacketType,
        length: usize,
    },
    BundleClosed,
    Unconfigured(protocol::PacketFlow),
    ProcessorClosed,
    WrongThread,
    UnsupportedScheduling,
    Poisoned,
    Reported(Box<PacketCrashReport>),
    Invalid(&'static str),
    Io(io::Error),
}

impl NetworkError {
    pub(crate) fn check_limit(field: &'static str, actual: usize, max: usize) -> Result<()> {
        if actual > max {
            return Err(Self::Limit { field, actual, max });
        }
        Ok(())
    }

    pub fn is_skip_packet(&self) -> bool {
        matches!(
            self,
            Self::SkipPacketDecoder(_) | Self::SkipPacketEncoder(_)
        )
    }

    pub fn dont_decorate(&self) -> bool {
        self.is_skip_packet() || matches!(self, Self::Undecorated(_))
    }

    pub(crate) fn decorate(self, encoding: bool, key: impl fmt::Display) -> Self {
        if self.dont_decorate() {
            self
        } else {
            Self::Codec {
                encoding,
                key: key.to_string(),
                cause: Box::new(self),
            }
        }
    }
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { needed, remaining } => {
                write!(f, "need {needed} bytes, only {remaining} remain")
            }
            Self::NegativeLength(n) => write!(f, "negative length {n}"),
            Self::Limit { field, actual, max } => {
                write!(f, "{field} length {actual} exceeds {max}")
            }
            Self::VarIntTooLong => f.write_str("VarInt or VarLong is too long"),
            Self::InvalidIdentifier(id) => write!(f, "invalid identifier {id:?}"),
            Self::MissingRegistryContext => f.write_str("registry access is required"),
            Self::UnknownRegistryId { registry, id } => write!(f, "unknown {registry} ID {id}"),
            Self::UnknownRegistryEntry { registry, entry } => {
                write!(f, "unknown {registry} entry {entry}")
            }
            Self::DuplicateType(key) => write!(f, "duplicate registration for {key}"),
            Self::UnknownPacketId(id) => write!(f, "received unknown packet ID {id}"),
            Self::UnknownType(key) => write!(f, "sending unknown type {key}"),
            Self::WrongFlow(packet) => write!(f, "{packet} has the wrong packet flow"),
            Self::Codec {
                encoding,
                key,
                cause,
            } => {
                let action = if *encoding { "encode" } else { "decode" };
                write!(f, "failed to {action} {key}: {cause}")
            }
            Self::Undecorated(cause) => cause.fmt(f),
            Self::SkipPacketDecoder(cause) => write!(f, "skipping packet on decode: {cause}"),
            Self::SkipPacketEncoder(cause) => write!(f, "skipping packet on encode: {cause}"),
            Self::TrailingBytes { packet, count } => {
                write!(f, "{packet} has {count} trailing bytes")
            }
            Self::PacketTooLarge { packet, length } => {
                write!(f, "{packet} is too large ({length} bytes)")
            }
            Self::BundleClosed => f.write_str("packet bundle is already closed"),
            Self::Unconfigured(flow) => write!(f, "pipeline has no {flow} protocol configured"),
            Self::ProcessorClosed => f.write_str("packet processor is shut down"),
            Self::WrongThread => f.write_str("packet was scheduled on the owning thread"),
            Self::UnsupportedScheduling => f.write_str("listener has no packet scheduling route"),
            Self::Poisoned => f.write_str("packet processor lock was poisoned"),
            Self::Reported(report) => write!(f, "{}: {}", report.title, report.cause),
            Self::Invalid(message) => f.write_str(message),
            Self::Io(error) => error.fmt(f),
        }
    }
}

impl Error for NetworkError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Codec { cause, .. }
            | Self::Undecorated(cause)
            | Self::SkipPacketDecoder(cause)
            | Self::SkipPacketEncoder(cause) => Some(cause),
            Self::Reported(report) => Some(&report.cause),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for NetworkError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[cfg(test)]
mod tests;
