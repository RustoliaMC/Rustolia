use super::*;
use crate::auxiliary::{Auxiliary, EntityChunk};
use crate::chunk::ChunkData;
use crate::random::XoroshiroRandomSource;
use std::collections::HashSet;

pub(super) const NETHER: &str = "minecraft:the_nether";

/// Controlled streams for exactly one destination. Use the same generator
/// seed for the entire dimension. Each chunk derives its own starting state
/// so replaying its receipt cannot shift a neighboring chunk's UUIDs.
/// This reproduces the comparison harness, not Canvas's global RNG ordering.
#[derive(Clone, Debug)]
pub struct ChunkRandom {
    destination: ChunkPos,
    level: XoroshiroRandomSource,
    identities: XoroshiroRandomSource,
}

impl ChunkRandom {
    pub fn new(seed: i64, destination: ChunkPos) -> Self {
        let key = seed ^ destination.packed();
        Self {
            destination,
            level: XoroshiroRandomSource::new(key),
            identities: XoroshiroRandomSource::new(!key),
        }
    }

    pub fn level(&self) -> &XoroshiroRandomSource {
        &self.level
    }

    pub fn identities(&self) -> &XoroshiroRandomSource {
        &self.identities
    }
}

/// A persisted snapshot ready for handoff. Only roots associated with this
/// structure are eligible for activation, never unrelated saved entities.
#[derive(Debug)]
pub struct Promotion {
    pub(super) chunk: EntityChunk,
    pub(super) world: [u8; 16],
    pub(super) roots: Vec<[u8; 16]>,
    spawned: usize,
}

impl Promotion {
    pub fn chunk(&self) -> &EntityChunk {
        &self.chunk
    }

    /// Zero on replay, even when the saved chunk still contains live brutes.
    pub fn spawned(&self) -> usize {
        self.spawned
    }
}

fn requests(terrain: &ChunkData) -> io::Result<Vec<Request<'_>>> {
    let mut positions = HashSet::new();
    let mut result = Vec::new();
    for raw in terrain.bastion_spawns().map_err(|_| invalid())? {
        let Tag::Compound(entry) = raw else {
            return Err(invalid());
        };
        let Some(Tag::String(id)) = entry.get("id") else {
            return Err(invalid());
        };
        if *id != ID {
            // A damaged outer identifier must not hide a brute request.
            if matches!(entry.get("entity"), Some(Tag::Compound(data)) if data.get("id") == Some(&string(ID)))
            {
                return Err(invalid());
            }
            continue;
        }
        let request = parse(entry, terrain.pos())?;
        let [x, y, z] = request.block;
        if terrain.block(x, y, z).is_none() || !positions.insert(request.block) {
            return Err(invalid());
        }
        result.push(request);
    }
    Ok(result)
}

// Mth.createInsecureUUID uses the shared entity random, independently of
// the level random used by Mob.finalizeSpawn.
fn next_uuid(random: &mut impl RandomSource) -> [u8; 16] {
    let most = (random.next_long() & !0xf000) | 0x4000;
    let least = (random.next_long() & 0x3fff_ffff_ffff_ffff) | i64::MIN;
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&most.to_be_bytes());
    bytes[8..].copy_from_slice(&least.to_be_bytes());
    bytes
}

// The pinned template validation fixes every field except position and turn.
// Compare those in queue order, independently of NBT compound key order.
fn signatures(requests: &[Request<'_>]) -> Vec<Tag> {
    requests
        .iter()
        .map(|r| {
            fields([
                ("Pos", Tag::List(r.pose.pos.map(double).to_vec())),
                ("Yaw", Tag::Float(r.pose.rotation[0].to_bits())),
            ])
        })
        .collect()
}

fn replay(
    receipt: &Tag,
    chunk: &EntityChunk,
    world: [u8; 16],
    pending: &[Request<'_>],
) -> io::Result<Vec<[u8; 16]>> {
    let Tag::Compound(fields) = receipt else {
        return Err(invalid());
    };
    let (Some(Tag::List(ids)), Some(Tag::List(saved))) =
        (fields.get("UUIDs"), fields.get("Requests"))
    else {
        return Err(invalid());
    };
    if fields.len() != 3
        || fields.get("World") != Some(&Tag::ByteArray(world.to_vec()))
        || ids.is_empty()
        || ids.len() != saved.len()
        || (!pending.is_empty() && *saved != signatures(pending))
    {
        return Err(invalid());
    }
    let mut seen = HashSet::new();
    let mut positions = HashSet::new();
    let mut roots = Vec::new();
    for (raw, signature) in ids.iter().zip(saved) {
        let (Tag::ByteArray(bytes), Tag::Compound(spawn)) = (raw, signature) else {
            return Err(invalid());
        };
        let (_, block) = position(spawn.get("Pos"), chunk.pos())?;
        if spawn.len() != 2
            || !positions.insert(block)
            || !matches!(spawn.get("Yaw"), Some(Tag::Float(yaw)) if matches!(f32::from_bits(*yaw), 0. | 90. | 180. | 270.))
        {
            return Err(invalid());
        }
        let id: [u8; 16] = bytes.as_slice().try_into().map_err(|_| invalid())?;
        if id[6] >> 4 != 4 || id[8] >> 6 != 2 || !seen.insert(id) {
            return Err(invalid());
        }
        // Moved or dead brutes must remain absent, even if a generator or
        // interrupted terrain checkpoint supplies the full queue again.
        if let Some(record) = chunk.find(id) {
            if record.id != ID
                || record.world_uuid != Some(world)
                || !chunk.entities().iter().any(|root| root.uuid == id)
            {
                return Err(invalid());
            }
            roots.push(id);
        }
    }
    Ok(roots)
}

/// Commit all brute requests for a generated Nether bastion chunk in one locked
/// entity-region replacement. A save worker can call this before publishing
/// the terrain. On failure the caller retains its queue and both RNG states.
/// On restart the entity chunk is authoritative, including after removals.
/// Use a separate [ChunkRandom] for every chunk. This harness accepts
/// supplied terrain, without verifying it against a copied terrain region.
pub fn promote(
    store: &mut Auxiliary<'_>,
    terrain: &mut ChunkData,
    random: &mut ChunkRandom,
) -> io::Result<Promotion> {
    let pos = terrain.pos();
    if random.destination != pos {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "brute random streams belong to another chunk",
        ));
    }
    super::super::Generator::validate(pos)?;
    let pending = requests(terrain)?;
    let world = store.checked_world_uuid(NETHER)?;
    let mut chunk = store
        .entities(pos)?
        .unwrap_or_else(|| EntityChunk::new(pos));
    let mut spawned = 0;
    let roots = if let Some(receipt) = chunk.as_nbt().get(EntityChunk::BASTION_BRUTES) {
        replay(receipt, &chunk, world, &pending)?
    } else if pending.is_empty() {
        Vec::new()
    } else {
        let mut staged = random.clone();
        let mut ids = Vec::with_capacity(pending.len());
        let signatures = signatures(&pending);
        for request in pending {
            let id = next_uuid(&mut staged.identities);
            chunk.insert(finish(request, id, world, &mut staged.level)?)?;
            ids.push(id);
        }
        let uuids = ids.iter().map(|id| Tag::ByteArray(id.to_vec())).collect();
        chunk.mark_bastion_brutes(
            [
                ("World", Tag::ByteArray(world.to_vec())),
                ("Requests", Tag::List(signatures)),
                ("UUIDs", Tag::List(uuids)),
            ]
            .into_iter()
            .collect(),
        );
        store.save_entities(&mut chunk)?;
        *random = staged;
        spawned = ids.len();
        ids
    };
    terrain.consume_structure_spawns(ID);
    Ok(Promotion {
        chunk,
        world,
        roots,
        spawned,
    })
}
