use super::super::Simulation;
use crate::chunk::Spawner;
use crate::chunk_wire::ChunkIds;
use crate::nbt::write_network;
use crate::protocol::{Packet, invalid, pack_position, put_varint};
use crate::region::ChunkPos;
use std::io;

impl Simulation {
    /// Encode both packets before committing the egg edit. Only the block
    /// entity changed, so the unchanged state carries no new block revision.
    pub(in crate::play::world) fn spawner_changed(
        &self,
        spawner: &Spawner,
    ) -> io::Result<impl FnOnce() + Send + 'static + use<>> {
        let state = self
            .registry
            .default_block_state("minecraft:spawner")
            .ok_or_else(|| invalid("missing spawner block state"))?;
        let kind = self
            .registry
            .block_entity_id("minecraft:mob_spawner")
            .ok_or_else(|| invalid("missing spawner block entity"))?;
        let tag = spawner
            .update_tag()
            .ok_or_else(|| invalid("invalid spawner update"))?;
        let [x, _, z] = spawner.pos;
        let cell = ChunkPos::new(x >> 4, z >> 4);
        let mut block = pack_position(spawner.pos).to_be_bytes().to_vec();
        let mut data = block.clone();
        put_varint(&mut block, state as usize);
        put_varint(&mut data, kind as usize);
        data.extend(write_network(&tag).map_err(|_| invalid("invalid spawner tag"))?);
        let players = self.players.clone();
        Ok(move || {
            players.broadcast_chunk(
                cell,
                [
                    Packet {
                        id: 8,
                        payload: block,
                    },
                    Packet {
                        id: 6,
                        payload: data,
                    },
                ],
            )
        })
    }

    pub(in crate::play::world) fn spawner_reset(&self, pos: [i32; 3]) {
        let Some(block) = self.registry.id("minecraft:block", "minecraft:spawner") else {
            return;
        };
        let mut payload = pack_position(pos).to_be_bytes().to_vec();
        payload.extend([1, 0]); // BaseSpawner.EVENT_SPAWN, parameter zero
        put_varint(&mut payload, block as usize);
        self.players
            .broadcast(pos.map(f64::from), 64., Packet { id: 7, payload });
    }

    /// The mob's own entity event follows pairing in the observer tracker.
    pub(in crate::play::world) fn spawner_success(&self, pos: [i32; 3]) {
        let mut payload = 2004i32.to_be_bytes().to_vec(); // PARTICLES_MOBBLOCK_SPAWN
        payload.extend(pack_position(pos).to_be_bytes());
        payload.extend([0; 5]); // data=0, local event
        self.players
            .broadcast(pos.map(f64::from), 64., Packet { id: 47, payload });
    }
}
