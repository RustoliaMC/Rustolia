//! Packet-related notifications.
use super::*;

payload! { ClientTickEndEvent { player: Handle } }
payload! { PlayerChunkLoadEvent { chunk: ChunkSnapshot, player: Handle } }
payload! { PlayerChunkUnloadEvent { chunk: ChunkSnapshot, player: Handle } }
