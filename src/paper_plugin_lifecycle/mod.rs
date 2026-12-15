//! Paper plugin startup and lifecycle policy for a handle-based JVM host.
//!
//! Archives, Java objects and class definition belong to the host adapter.
//! World operations go through the server's existing ownership and scheduling API.

#![forbid(unsafe_code)]

pub mod classloading;
pub mod dependency;
pub mod event;
pub mod host;
pub mod metadata;
pub mod permission;
pub mod source;
pub mod storage;

#[cfg(test)]
mod tests;
