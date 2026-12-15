//! Minecraft 26.3 management RPC, OpenRPC discovery and WebSocket transport.
#![forbid(unsafe_code)]
#![expect(
    clippy::result_large_err,
    reason = "Preserve the public RpcError::Remote fields and error return types"
)]

pub mod api;
pub mod connection;
pub mod dataprovider;
pub mod errors;
mod instant;
pub mod internalapi;
pub mod methods;
pub mod notifications;
pub mod protocol;
pub mod registry;
pub mod security;
pub mod server;
pub mod websocket;

pub use connection::{Connection, JsonRpcLogger, PendingRpcRequest};
pub use notifications::JsonRpcNotificationService;
pub use server::{JsonRpc, ManagementServer};

#[cfg(test)]
mod tests;
