//! Regionized server lifecycle and scheduling contracts.

pub mod scheduler {
    pub use super::super::scheduler::*;
}

/// Fired after world initialization and before regionized ticking starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionizedServerInitEvent;
