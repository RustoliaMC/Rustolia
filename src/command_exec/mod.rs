//! Command execution, function compilation, and command tree synchronization.
//!
//! Dispatchers supply parsed command chains and sources. The queue owns execution
//! order and quotas. Host registries and suggestion sources supply live data.

pub mod core;
pub mod execution;
pub mod functions;
pub mod sync;
pub mod tasks;

#[cfg(test)]
mod tests;
