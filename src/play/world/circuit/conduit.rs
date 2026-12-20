//! ConduitBlockEntity.serverTick runs on redstone time. The client
//! rebuilds the same frame and draws its own nautilus particles. Updating
//! the Target UUID supplies the stream from the conduit to its victim.
use super::*;
use crate::chunk::CONDUIT;
use crate::nbt::{Tag, write_network};
use crate::protocol::{Packet, pack_position, put_varint};
use crate::random::RandomSource;

#[derive(Clone, Copy)]
pub(super) struct Clock {
    pos: Pos,
    active: bool,
    short_sound: i64,
}

impl Clock {
    fn new(pos: Pos) -> Self {
        Self {
            pos,
            active: false,
            short_sound: 0,
        }
    }
}

impl Queue {
    // Each chunk is scanned only once, then insertions and removals preserve
    // the unrelated conduits' timers. Waterlogging keeps the same entity.
    pub(in crate::play::world) fn conduit_change(&mut self, pos: Pos, placed: bool) {
        let Some(group) = self.conduits.take() else {
            return;
        };
        let mut clocks = group.into_vec();
        clocks.retain(|c| c.pos != pos);
        if placed {
            clocks.push(Clock::new(pos));
        }
        self.conduits = Some(clocks.into_boxed_slice());
    }
}

fn scan(data: &ChunkData) -> Box<[Clock]> {
    let mut clocks = Vec::new();
    if let Ok(entries) = data.block_entities() {
        for tag in entries {
            let Tag::Compound(fields) = tag else { continue };
            if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == CONDUIT) {
                continue;
            }
            let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            else {
                continue;
            };
            let pos = [x, y, z];
            if chunk(pos) == data.pos() && data.conduit_target(pos).is_ok() {
                clocks.push(Clock::new(pos));
            }
        }
    }
    clocks.into_boxed_slice()
}

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;

fn frame(terrain: &Terrain, registry: &RegistrySnapshot, pos: Pos) -> Option<i32> {
    let at = |x, y, z| {
        let p = [pos[0] + x, pos[1] + y, pos[2] + z];
        terrain.get(&chunk(p))?.block(p[0], p[1], p[2])
    };
    // LevelReader.isWaterAt tests the fluid tag, not just Blocks.WATER.
    // This includes the conduit itself, waterlogged blocks, bubbles and flows.
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                let meta = registry.chunk_metadata(at(x, y, z)?)?;
                let fluid = registry.fluid_state(meta.fluid_state)?;
                if !matches!(
                    fluid.name.as_str(),
                    "minecraft:water" | "minecraft:flowing_water"
                ) {
                    return Some(0);
                }
            }
        }
    }
    let mut count = 0;
    for x in -2i32..=2 {
        for y in -2i32..=2 {
            for z in -2i32..=2 {
                // The three 5x5 ring perimeters have six shared points.
                if !(x == 0 || y == 0 || z == 0) || x.abs().max(y.abs()).max(z.abs()) != 2 {
                    continue;
                }
                let name = at(x, y, z)?.name();
                if *name == "minecraft:prismarine"
                    || *name == "minecraft:prismarine_bricks"
                    || *name == "minecraft:sea_lantern"
                    || *name == "minecraft:dark_prismarine"
                {
                    count += 1;
                }
            }
        }
    }
    Some(count)
}

impl Simulation {
    pub(in crate::play::world) fn tick_conduits(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        time: i64,
    ) -> io::Result<()> {
        let refresh = time % 40 == 0;
        let mut due = Vec::new();
        let mut geysers = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !loaded.editable || !self.allows_chunk(loaded) || loaded.writing.strong_count() != 0
            {
                continue;
            }
            let group = loaded
                .circuit
                .conduits
                .get_or_insert_with(|| scan(&loaded.chunk.read().unwrap()));
            let vents = loaded
                .circuit
                .sulfur
                .get_or_insert_with(|| sulfur::scan(&loaded.chunk.read().unwrap()));
            if group.is_empty() && vents.is_empty()
                || !live.owns(key)
                || !live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                continue;
            }
            geysers.extend_from_slice(vents);
            for (index, &clock) in group.iter().enumerate() {
                if refresh || clock.active && time > clock.short_sound {
                    due.push((key, index, clock));
                }
            }
        }
        for (key, index, mut clock) in due {
            let pos = clock.pos;
            if refresh {
                let mut terrain = Terrain::with_capacity(9);
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        let cell = ChunkPos::new(key.x + dx, key.z + dz);
                        if let Some(l) = chunks.get(&cell).filter(|_| live.owns(cell)) {
                            terrain.insert(cell, l.chunk.read().unwrap().clone());
                        }
                    }
                }
                let Ok(target) = terrain[&key].conduit_target(pos) else {
                    continue;
                };
                // An unavailable seam is not evidence of a frame being broken.
                let Some(count) = frame(&terrain, &self.registry, pos) else {
                    continue;
                };
                let active = count >= 16;
                if active != clock.active {
                    self.conduit_sound(
                        &chunks[&key],
                        pos,
                        if active {
                            "minecraft:block.conduit.activate"
                        } else {
                            "minecraft:block.conduit.deactivate"
                        },
                    );
                    clock.active = active;
                }
                if active {
                    sim.players.conduit_power(pos, count / 7 * 16);
                    let next = if count >= 42 {
                        sim.conduit_attack(chunks, live, ground, pos, &terrain, target)?
                    } else {
                        None
                    };
                    drop(terrain);
                    if next != target {
                        self.conduit_update(chunks.get_mut(&key).unwrap(), sim, pos, next)?;
                    }
                }
            }
            if clock.active {
                if time % 80 == 0 {
                    self.conduit_sound(&chunks[&key], pos, "minecraft:block.conduit.ambient");
                }
                if time > clock.short_sound {
                    let delay =
                        farming::precipitation::with_level_random(|r| Ok(60 + r.next_bounded(40)))?;
                    clock.short_sound = time.wrapping_add(i64::from(delay));
                    self.conduit_sound(&chunks[&key], pos, "minecraft:block.conduit.ambient.short");
                }
            }
            chunks
                .get_mut(&key)
                .unwrap()
                .circuit
                .conduits
                .as_deref_mut()
                .unwrap()[index] = clock;
        }
        for pos in geysers {
            self.sulfur_tick(chunks, live, sim, ground, pos)?;
        }
        if time % 20 == 0 && sim.dimension.skylight() {
            self.tick_detectors(chunks, live, sim, ground)?;
        }
        self.tick_crafters(chunks, live, ground)?;
        self.tick_beacons(chunks, live, sim, time)
    }

    fn conduit_sound(&self, loaded: &Loaded, pos: Pos, sound: &str) {
        if let Some(id) = self.registry.id("minecraft:sound_event", sound) {
            loaded.effects.block_sound(pos, id, 1., 1., None);
        }
    }

    fn conduit_update(
        &self,
        loaded: &mut Loaded,
        sim: &mobs::Simulation,
        pos: Pos,
        target: Option<[u8; 16]>,
    ) -> io::Result<()> {
        let key = chunk(pos);
        let id = self
            .registry
            .block_entity_id(CONDUIT)
            .ok_or_else(|| invalid("missing conduit type"))?;
        let mut block = pack_position(pos).to_be_bytes().to_vec();
        let mut tag = block.clone();
        {
            let mut snapshot = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut snapshot);
            let state = data
                .block(pos[0], pos[1], pos[2])
                .and_then(|s| self.registry.block_id(s))
                .ok_or_else(|| invalid("missing conduit state"))?;
            data.set_conduit_target(pos, target)?;
            put_varint(&mut block, state as usize);
            put_varint(&mut tag, id as usize);
            tag.extend(
                write_network(&data.conduit_update(pos)?)
                    .map_err(|_| invalid("invalid conduit tag"))?,
            );
        }
        self.dirty.mark(key, loaded);
        sim.players.broadcast_chunk(
            key,
            [
                Packet {
                    id: 8,
                    payload: block,
                },
                Packet {
                    id: 6,
                    payload: tag,
                },
            ],
        );
        Ok(())
    }
}
