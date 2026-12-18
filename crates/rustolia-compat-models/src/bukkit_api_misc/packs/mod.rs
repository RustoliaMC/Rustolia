//! `org.bukkit.packs` resource-pack contracts.

/// A resource pack offered to players (`org.bukkit.packs.ResourcePack`).
///
/// The server hands out opaque id/hash/url data; here the fields are plain
/// values so the contract is usable without a live server.
pub trait ResourcePack {
    /// The pack id used to track application state.
    fn id(&self) -> &str;
    /// The download URL the client fetches.
    fn url(&self) -> &str;
    /// The optional SHA-1 hash of the pack.
    fn hash(&self) -> Option<&str>;
    /// The optional prompt shown when the pack is required.
    fn prompt(&self) -> Option<&str>;
    /// Whether the client must accept the pack to play.
    fn is_required(&self) -> bool;
}
