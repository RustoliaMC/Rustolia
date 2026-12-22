use super::*;
use crate::chunk::ChunkData;
use crate::chunk_wire::ChunkAntiXray;
use crate::lighting;
use std::collections::{HashMap, VecDeque};
use std::sync::{OnceLock, Weak};

use crate::protocol::PreparedFrame;

pub(super) struct Delivery {
    light: LightPacket,
    // Compression is fixed for the lifetime of this server. The frame
    // contains neither a player ID nor any connection-specific ciphertext.
    chunk: OnceLock<Arc<PreparedFrame>>,
}

impl Delivery {
    fn new(light: &crate::lighting::ChunkLight) -> Self {
        Self::from_packet(LightPacket::new(light))
    }

    fn from_packet(light: LightPacket) -> Self {
        Self {
            light,
            chunk: OnceLock::new(),
        }
    }

    fn prepare_chunk(
        &self,
        source: &ChunkData,
        registry: &RegistrySnapshot,
        compression: Option<i32>,
        anti_xray: Option<ChunkAntiXray<'_>>,
    ) -> io::Result<Arc<PreparedFrame>> {
        if anti_xray.is_some() {
            // Obfuscated packets use a fresh seed and never enter the shared cache.
            let payload = self
                .light
                .chunk_with_anti_xray(source, registry, anti_xray)?;
            return Ok(Arc::new(PreparedFrame::chunk(compression, &payload)?));
        }
        if let Some(frame) = self.chunk.get() {
            return Ok(frame.clone());
        }
        let frame = Arc::new(PreparedFrame::chunk(
            compression,
            &self.light.chunk_with_anti_xray(source, registry, registry.anti_xray(source))?,
        )?);
        Ok(self.chunk.get_or_init(|| frame).clone())
    }
}

type Packets = HashMap<ChunkPos, Arc<Delivery>>;
type Batch = Arc<OnceLock<io::Result<Arc<Packets>>>>;

struct Entry {
    inputs: Vec<Weak<ChunkData>>,
    batch: Batch,
}

/// A world's registry and dimension are fixed. Only share results when all
/// input snapshots match, including the neighbor fringe. Weak pointers keep
/// allocation identities distinct across unloads without pinning chunk data.
#[derive(Default)]
pub(in crate::play) struct ViewLights(Mutex<VecDeque<Entry>>);

impl ViewLights {
    fn batch(&self, chunks: &[Arc<ChunkData>]) -> Batch {
        let mut sorted = chunks.iter().collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|chunk| chunk.pos());
        let inputs = sorted.into_iter().map(Arc::downgrade).collect::<Vec<_>>();
        let mut recent = self.0.lock().unwrap();
        if let Some(entry) = recent.iter().find(|entry| {
            entry.inputs.len() == inputs.len()
                && entry.inputs.iter().zip(&inputs).all(|(a, b)| a.ptr_eq(b))
        }) {
            return entry.batch.clone();
        }
        recent.retain(|entry| entry.inputs.iter().all(|input| input.strong_count() != 0));
        if recent.len() == MAX_PLAYERS {
            recent.pop_front();
        }
        let batch = Batch::default();
        recent.push_back(Entry {
            inputs,
            batch: batch.clone(),
        });
        batch
    }

    fn packets(
        &self,
        inputs: &[Arc<ChunkData>],
        registry: &RegistrySnapshot,
        world: &World,
    ) -> io::Result<Arc<Packets>> {
        let batch = self.batch(inputs);
        match batch.get_or_init(|| compute_packets(inputs, registry, world).map(Arc::new)) {
            Ok(packets) => Ok(packets.clone()),
            Err(error) => {
                self.0
                    .lock()
                    .unwrap()
                    .retain(|entry| !Arc::ptr_eq(&entry.batch, &batch));
                Err(io::Error::new(error.kind(), error.to_string()))
            }
        }
    }
}

/// Paper sends one empty center chunk to release the terrain screen if
/// a player reconnects while dead. This is outside normal batch tracking.
pub(super) fn dead_join_chunk(
    pos: ChunkPos,
    registry: &RegistrySnapshot,
    dimension: crate::level::BuiltinDimension,
) -> io::Result<Vec<u8>> {
    let empty = ChunkData::new_flat(
        pos,
        dimension.min_section(),
        dimension.sections(),
        &[],
        "minecraft:plains",
    )
    .map_err(io::Error::other)?;
    Ok(crate::chunk_wire::encode_chunk_with(
        &empty,
        registry,
        dimension.sections(),
        crate::chunk_wire::Lighting::Stored,
    )?)
}

// Compute both sides of a split with one column of overlap for incoming
// light. A 7x7 Overworld input exceeds the engine's temporary section budget,
// while each half and its halo fit. The packet cache key covers both bands.
fn compute_packets(
    inputs: &[Arc<ChunkData>],
    registry: &RegistrySnapshot,
    world: &world::World,
) -> io::Result<Packets> {
    let dimension = world.dimension();
    let layers = usize::from(dimension.sections()) + 2;
    let split = inputs.len() * layers > lighting::MAX_LIGHT_SECTIONS;
    let mid = inputs.iter().map(|c| c.pos().z).min().unwrap_or_default()
        + i32::from(world::VIEW_RADIUS)
        + 1;
    let mut packets = Packets::with_capacity(inputs.len());
    for upper in [false, true] {
        let band = inputs
            .iter()
            .filter(|c| {
                !split
                    || if upper {
                        c.pos().z >= mid
                    } else {
                        c.pos().z <= mid + 1
                    }
            })
            .collect::<Vec<_>>();
        let lights = lighting::compute(
            band.iter().copied().map(AsRef::as_ref),
            registry,
            dimension.sections(),
            dimension.skylight(),
        )?;
        world.publish_light(band.into_iter(), &lights);
        for light in &lights {
            if !split || (light.pos().z > mid) == upper {
                packets.insert(light.pos(), Arc::new(Delivery::new(light)));
            }
        }
        if !split {
            break;
        }
    }
    Ok(packets)
}

struct PreparedLights {
    columns: Vec<(ChunkPos, u64, Arc<Delivery>, Arc<PreparedFrame>)>,
    updates: Vec<(ChunkPos, Arc<Delivery>, PreparedFrame)>,
    lids: Vec<crate::protocol::Packet>,
}

impl Session<'_> {
    /// A staged column may have been prepared for the startup controller.
    /// Reuse the current tile snapshots and the normal light cache to encode
    /// it with the controller captured for this outgoing batch.
    pub(super) fn prepare_reloaded_column(
        &self,
        pos: ChunkPos,
        inputs: &[Arc<ChunkData>],
        controller: Option<&crate::play::ChunkPacketBlockControllerAntiXray>,
        bypass: bool,
    ) -> io::Result<(Arc<PreparedFrame>, u64)> {
        let packets = self
            .world
            .lights
            .packets(inputs, self.registry, self.world)?;
        let source = inputs
            .iter()
            .find(|chunk| chunk.pos() == pos)
            .ok_or_else(|| invalid("terrain column not prepared"))?;
        let context = controller
            .map(|controller| {
                ChunkAntiXray::from_snapshots(
                    controller,
                    self.world.dimension(),
                    pos,
                    inputs,
                    bypass,
                )
            })
            .transpose()?
            .flatten();
        let packet = packets
            .get(&pos)
            .ok_or_else(|| invalid("terrain light not prepared"))?;
        Ok((
            packet.prepare_chunk(source, self.registry, self.conn.compression(), context)?,
            source.block_revision(),
        ))
    }

    /// Send newly visible terrain and correct the light in overlapping
    /// chunks. The initial chunk packet already contains both light layers.
    /// Keep complete masks so removing the last source also clears clients.
    pub(super) fn relight(&mut self, chunks: &[Arc<ChunkData>]) -> io::Result<()> {
        self.relight_view(chunks, false)
    }

    pub(super) fn refresh_core(&mut self, chunks: &[Arc<ChunkData>]) -> io::Result<()> {
        if self.stream.batch_blocked()
            || self.core_retry_at.is_some_and(|next| Instant::now() < next)
        {
            return Ok(());
        }
        self.relight_view(chunks, true)?;
        self.core_retry_at =
            (!self.core_refresh.is_empty()).then(|| Instant::now() + Duration::from_secs(1));
        Ok(())
    }

    fn relight_view(&mut self, chunks: &[Arc<ChunkData>], refresh: bool) -> io::Result<()> {
        // Only connection workers can wait on the same build. Compute outside
        // the cache lock so an unrelated region can still make progress.
        if self.send_distance() == 0 {
            return Ok(());
        }
        let inputs = self.light_inputs(chunks);
        self.send_lights(chunks, &inputs, refresh)
    }

    pub(super) fn light_inputs(&mut self, chunks: &[Arc<ChunkData>]) -> Vec<Arc<ChunkData>> {
        self.stream
            .fringe
            .sample(self.world, self.view.anchor(), self.slot.tick(), true);
        chunks
            .iter()
            .cloned()
            .chain(self.stream.fringe.inputs())
            .collect()
    }

    /// A newly loaded neighbor or an edited light source can affect the
    /// edge without sending any local block change to this connection.
    pub(super) fn refresh_fringe(&mut self) -> io::Result<()> {
        let changed =
            self.stream
                .fringe
                .sample(self.world, self.view.anchor(), self.slot.tick(), false);
        if changed.is_empty() {
            return Ok(());
        }
        let adjacent = |a: ChunkPos, b: ChunkPos| a.x.abs_diff(b.x).max(a.z.abs_diff(b.z)) <= 1;
        let core: Vec<_> = world::grid(self.view.anchor())
            .filter_map(|p| self.view.chunk(p))
            .collect();
        let edge: Vec<_> = core
            .iter()
            .filter(|c| self.lights.contains_key(&c.pos()))
            .filter(|c| changed.iter().any(|&other| adjacent(c.pos(), other)))
            .cloned()
            .collect();
        let inputs: Vec<_> = core
            .into_iter()
            .chain(self.stream.fringe.inputs())
            .filter(|c| edge.iter().any(|p| adjacent(c.pos(), p.pos())))
            .collect();
        self.send_lights(&edge, &inputs, false)
    }

    pub(super) fn send_lights(
        &mut self,
        chunks: &[Arc<ChunkData>],
        inputs: &[Arc<ChunkData>],
        refresh: bool,
    ) -> io::Result<()> {
        // Movement can outrun ACKs. Queue positions, never prepared frames,
        // so a later flush uses the latest view and discards departed columns.
        let known;
        let chunks = if self.stream.batch_blocked() {
            known = chunks
                .iter()
                .filter(|chunk| {
                    let pos = chunk.pos();
                    if !self.lights.contains_key(&pos) {
                        self.core_refresh.insert(pos);
                        false
                    } else {
                        !refresh || !self.core_refresh.contains(&pos)
                    }
                })
                .cloned()
                .collect::<Vec<_>>();
            &known[..]
        } else {
            chunks
        };
        if chunks.is_empty() {
            return Ok(());
        }
        let prepared = match self.prepare_lights(chunks, inputs, refresh) {
            Ok(prepared) => prepared,
            Err(error) if refresh => {
                streaming::report_terrain_error_at(
                    "Preparing core view refresh",
                    Some(self.view.anchor()),
                    &error,
                );
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if streaming::send_chunk_batch(
            self.conn,
            prepared
                .columns
                .iter()
                .map(|(_, _, _, frame)| frame.as_ref()),
        )? {
            self.stream.sent_batch();
            for (pos, revision, packet, _) in prepared.columns {
                self.revisions.insert(pos, revision);
                self.lights.insert(pos, packet);
                self.core_refresh.remove(&pos);
            }
            for packet in prepared.lids {
                self.conn.send(packet.id, &packet.payload)?;
            }
        }
        for (pos, packet, frame) in prepared.updates {
            self.conn.send_prepared(&frame)?;
            self.lights.insert(pos, packet);
        }
        Ok(())
    }

    fn prepare_lights(
        &self,
        chunks: &[Arc<ChunkData>],
        inputs: &[Arc<ChunkData>],
        refresh: bool,
    ) -> io::Result<PreparedLights> {
        let mut reusable = self.world.reusable_view_lights(chunks, inputs);
        let computed = if reusable.len() == chunks.len() {
            None
        } else {
            // A mixed view needs just the missing columns and their incoming
            // light halo. Cold join batches share the same full-view cache key.
            let subset;
            let sources = if reusable.is_empty() {
                inputs
            } else {
                let missing: Vec<_> = chunks
                    .iter()
                    .map(|c| c.pos())
                    .filter(|p| !reusable.contains_key(p))
                    .collect();
                subset = inputs
                    .iter()
                    .filter(|c| {
                        missing
                            .iter()
                            .any(|p| p.x.abs_diff(c.pos().x).max(p.z.abs_diff(c.pos().z)) <= 1)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                &subset
            };
            Some(
                self.world
                    .lights
                    .packets(sources, self.registry, self.world)?,
            )
        };
        let mut prepared = PreparedLights {
            columns: Vec::new(),
            updates: Vec::new(),
            lids: Vec::new(),
        };
        let full =
            |pos| !self.lights.contains_key(&pos) || (refresh && self.core_refresh.contains(&pos));
        let anti_xray = self.world.current_anti_xray();
        let bypass = if anti_xray.is_some() && chunks.iter().any(|chunk| full(chunk.pos())) {
            self.anti_xray_bypass(anti_xray.as_deref())?
        } else {
            false
        };
        let mut columns = Vec::new();
        for source in chunks {
            let pos = source.pos();
            let packet = reusable
                .remove(&pos)
                .map(|light| Arc::new(Delivery::from_packet(light)))
                .or_else(|| computed.as_ref()?.get(&pos).cloned())
                .ok_or_else(|| invalid("core view light not prepared"))?;
            if full(pos) {
                columns.push((source, packet));
            } else {
                let prev = &self.lights[&pos];
                if !Arc::ptr_eq(prev, &packet) && prev.light.update != packet.light.update {
                    let frame = self.conn.prepare(49, &packet.light.update)?;
                    prepared.updates.push((pos, packet, frame));
                }
            }
        }
        let center = self.view.anchor();
        columns.sort_unstable_by_key(|(source, _)| streaming::distance(center, source.pos()));
        let compression = self.conn.compression();
        let registry = self.registry;
        let dimension = self.world.dimension();
        let encode = |(source, packet): &(&Arc<ChunkData>, Arc<Delivery>)| {
            let context = anti_xray
                .as_deref()
                .map(|controller| {
                    ChunkAntiXray::from_snapshots(
                        controller,
                        dimension,
                        source.pos(),
                        inputs,
                        bypass,
                    )
                })
                .transpose()?
                .flatten();
            packet.prepare_chunk(source, registry, compression, context)
        };
        let frames = if columns.len() >= 4 {
            let workers = columns.len().min(world::streaming::terrain_workers());
            std::thread::scope(|scope| {
                let jobs = columns
                    .chunks(columns.len().div_ceil(workers))
                    .map(|group| scope.spawn(|| group.iter().map(encode).collect::<Vec<_>>()))
                    .collect::<Vec<_>>();
                jobs.into_iter()
                    .flat_map(|job| job.join().unwrap())
                    .collect::<Vec<_>>()
            })
        } else {
            columns.iter().map(encode).collect()
        };
        // Keep connection writes, lid snapshots and revision changes ordered.
        for ((source, packet), frame) in columns.into_iter().zip(frames) {
            let pos = source.pos();
            match frame {
                Ok(frame) => {
                    self.view.opening_lids(source, registry, &mut prepared.lids);
                    prepared
                        .columns
                        .push((pos, source.block_revision(), packet, frame));
                }
                Err(error) if refresh => {
                    streaming::report_terrain_error_at("Preparing core column", Some(pos), &error)
                }
                Err(error) => return Err(error),
            }
        }
        Ok(prepared)
    }

    pub(super) fn anti_xray_bypass(
        &self,
        controller: Option<&crate::play::ChunkPacketBlockControllerAntiXray>,
    ) -> io::Result<bool> {
        if controller.is_none_or(|controller| controller.should_modify(true)) {
            return Ok(false);
        }
        let Some(provider) = self.permissions.cloned() else {
            return Ok(self
                .slot
                .roster
                .operators
                .as_ref()
                .is_some_and(|ops| ops.level(self.slot.profile_id).is_some()));
        };
        let id = self.slot.id;
        self.slot.on_owner(&self.world.live, move || {
            provider(id, "paper.antixray.bypass") == Some(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the vanilla registry snapshot for world clocks"]
    fn send_lights_defers_refresh_and_movement_until_ack() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let settings = PlaySettings::default();
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let profile = Profile {
            name: "AckProbe".into(),
            id: [2; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let center = world.spawn().chunk();
        let (view, chunks) = world.watch_player(&slot, center, None)?;
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.send_join_terrain(&chunks)?;
        assert!(session.stream.batch_blocked());
        session.core_refresh.insert(center);
        session.send_lights(&chunks, &chunks, true)?;
        assert!(session.core_refresh.contains(&center));
        for dx in 1..=2 {
            session.recenter(ChunkPos::new(center.x + dx, center.z))?;
        }
        let edge = ChunkPos::new(center.x + 4, center.z);
        assert!(!session.tracking_view().visible(edge));
        assert!(session.core_refresh.contains(&edge));
        assert!(session.core_retry_at.is_none());
        session.stream.acknowledged(10.);
        session.flush()?;
        assert!(session.core_refresh.is_empty());
        assert!(session.tracking_view().visible(edge));
        assert_eq!(session.revisions.len(), 25);
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot for world clocks"]
    fn recenter_reuses_stored_and_published_light_without_computing() -> io::Result<()> {
        use crate::storage::{Compression, RegionChunk, replace_inline};

        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let published = ChunkPos::new(3, 0);
        for x in -3..=4 {
            for z in -3..=3 {
                let pos = ChunkPos::new(x, z);
                let mut chunk = ChunkData::new_flat(pos, -4, 24, &[], "minecraft:plains")
                    .map_err(io::Error::other)?;
                if pos != published {
                    lighting::compute([&chunk], &registry, 24, true)?
                        .pop()
                        .unwrap()
                        .apply(&mut chunk)?;
                }
                replace_inline(
                    dir.path(),
                    RegionChunk {
                        chunk: pos,
                        timestamp: 1,
                        compression: Compression::Deflate,
                        bytes: &crate::nbt::write_file(&chunk.into_nbt())
                            .map_err(io::Error::other)?,
                    },
                )?;
            }
        }
        let _fringe = [(-1, -1), (2, -1), (-1, 1), (2, 1)]
            .into_iter()
            .map(|(x, z)| world.watch(ChunkPos::new(x, z)))
            .collect::<io::Result<Vec<_>>>()?;
        let halo: Vec<_> = (2..=4)
            .flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(x, z)))
            .map(|pos| world.resident_column(pos).unwrap())
            .collect();
        let lights = lighting::compute(halo.iter().map(Arc::as_ref), &registry, 24, true)?;
        let packet = LightPacket::new(
            lights
                .iter()
                .find(|light| light.pos() == published)
                .unwrap(),
        );
        world.publish_light(halo.iter(), &lights);

        let settings = PlaySettings::default();
        let time = time::Time::start(dir.path(), &registry, &world, None)?;
        let roster = Roster::default();
        let profile = Profile {
            name: "LightProbe".into(),
            id: [1; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, chunks) = world.watch_player(&slot, ChunkPos::new(0, 0), None)?;
        let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        session.relight(&chunks)?;
        assert!(world.lights.0.lock().unwrap().is_empty());
        session.recenter(ChunkPos::new(1, 0))?;
        assert!(
            world.lights.0.lock().unwrap().is_empty(),
            "recenter requested a computed light batch"
        );
        assert_eq!(session.lights[&published].light.update, packet.update);
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn configured_delivery_hides_buried_ore_and_keeps_bypass_frames_plain() -> io::Result<()> {
        use crate::level::BuiltinDimension::Overworld;
        use crate::paper_server_runtime::antixray::BitStorageReader;
        use std::{fs, io::Cursor};

        let registry = crate::registry::terrain_registry(&[
            "minecraft:stone",
            "minecraft:deepslate",
            "minecraft:netherrack",
            "minecraft:end_stone",
            "minecraft:diamond_ore",
        ]);
        let root = tempfile::tempdir()?;
        let config = root.path().join("config");
        let world = root.path().join("world");
        fs::create_dir(&config)?;
        fs::create_dir(&world)?;
        let defaults = config.join("paper-world-defaults.yml");
        let world_config = world.join("paper-world.yml");
        let load = || {
            let canvas = crate::config::CanvasConfig::load(root.path())?;
            let properties = crate::properties::ServerProperties::from_bytes(b"online-mode=false")?;
            let settings = PlaySettings::from_config_at(&properties, &canvas, root.path())?;
            settings.anti_xray_for_world(&world, Overworld, &registry)
        };
        assert!(load()?.is_none());
        fs::write(
            &defaults,
            "anticheat: {anti-xray: {enabled: true, use-permission: true, hidden-blocks: [diamond_ore]}}\n",
        )?;
        let enabled = load()?.expect("Paper world defaults enable Anti-Xray");
        fs::write(&world_config, "anticheat: {anti-xray: {enabled: false}}\n")?;
        assert!(load()?.is_none());
        fs::write(
            &defaults,
            "anticheat: {anti-xray: {enabled: false, use-permission: true, hidden-blocks: [diamond_ore]}}\n",
        )?;
        fs::write(&world_config, "anticheat: {anti-xray: {enabled: true}}\n")?;
        let override_enabled = load()?.expect("the world override enables Anti-Xray");

        let pos = ChunkPos::new(0, 0);
        let mut chunk = ChunkData::new_flat(
            pos,
            0,
            1,
            &[(16, BlockState::new("minecraft:stone"))],
            "minecraft:plains",
        )
        .map_err(io::Error::other)?;
        chunk
            .set_block(8, 8, 8, BlockState::new("minecraft:diamond_ore"))
            .unwrap();
        chunk
            .set_block(9, 15, 8, BlockState::new("minecraft:diamond_ore"))
            .unwrap();
        let lights = lighting::compute([&chunk], &registry, 1, true)?;
        let delivery = Delivery::new(&lights[0]);
        let send = |controller: Option<
            &crate::paper_server_runtime::antixray::ChunkPacketBlockControllerAntiXray,
        >,
                    bypass|
         -> io::Result<Vec<u8>> {
            let mut socket = Connection::new(transport::Transport::Memory(Cursor::default()));
            let frame = delivery.prepare_chunk(
                &chunk,
                &registry,
                socket.compression(),
                controller
                    .map(|controller| {
                        ChunkAntiXray::from_snapshots(controller, Overworld, pos, &[], bypass)
                    })
                    .transpose()?
                    .flatten(),
            )?;
            socket.send_prepared(&frame)?;
            let transport::Transport::Memory(stream) = socket.stream() else {
                unreachable!()
            };
            let packet = Connection::new(Cursor::new(stream.get_ref().clone())).receive()?;
            assert_eq!(packet.id, 46);
            Ok(packet.payload)
        };
        let blocks = |payload: &[u8]| -> io::Result<[u32; 2]> {
            let mut input = &payload[8..];
            for _ in 0..varint(&mut input, 5)? {
                varint(&mut input, 5)?;
                let words = varint(&mut input, 5)? as usize;
                input = &input[words * 8..];
            }
            let bytes = varint(&mut input, 5)? as usize;
            let bits = input[4];
            let mut palette_input = &input[5..bytes];
            let palette = (0..varint(&mut palette_input, 5)?)
                .map(|_| varint(&mut palette_input, 5))
                .collect::<io::Result<Vec<_>>>()?;
            let mut reader = BitStorageReader::new(palette_input, bits, 0).unwrap();
            let mut states = [0; 2];
            for cell in 0..4096 {
                let state = palette[reader.read().unwrap() as usize];
                match cell {
                    2184 => states[0] = state, // (8, 8, 8), surrounded by stone.
                    3977 => states[1] = state, // (9, 15, 8), exposed at the top.
                    _ => {}
                }
            }
            Ok(states)
        };
        let ore = registry
            .default_block_state("minecraft:diamond_ore")
            .unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        // Obfuscated delivery must not initialize the plain frame cache.
        assert_eq!(blocks(&send(Some(&enabled), false)?)?, [stone, ore]);
        assert!(delivery.chunk.get().is_none());
        let plain = send(None, false)?;
        assert_eq!(plain, delivery.light.chunk(&chunk, &registry)?);
        assert_eq!(blocks(&plain)?, [ore, ore]);
        assert_eq!(send(Some(&enabled), true)?, plain);
        assert_eq!(
            blocks(&send(Some(&override_enabled), false)?)?,
            [stone, ore]
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires a registry snapshot and the compiled Canvas classes"]
    fn dead_login_chunk_matches_paper_empty_level_chunk_without_light_layers() {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("empty.bin");
        let result = std::process::Command::new(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        })
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/client_load/dead.gradle",
            ":canvas-server:rustoliaDeadJoin",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()
        .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        let expected = std::fs::read(trace).unwrap();
        let mut actual = vec![46];
        actual.extend(
            dead_join_chunk(
                ChunkPos::new(-102, 98),
                &registry,
                crate::level::BuiltinDimension::Overworld,
            )
            .unwrap(),
        );
        // The Java map has no guaranteed iteration order. Only order the
        // key/value records, keeping every length and packed word intact.
        fn parts(packet: &[u8]) -> (&[u8], std::collections::BTreeMap<u32, &[u8]>, &[u8]) {
            let (header, mut payload) = packet.split_at(9);
            let mut maps = std::collections::BTreeMap::new();
            assert_eq!(varint(&mut payload, 5).unwrap(), 3);
            for _ in 0..3 {
                let key = varint(&mut payload, 5).unwrap();
                let len = varint(&mut payload, 5).unwrap() as usize;
                let map = payload.split_off(..len * 8).unwrap();
                assert!(maps.insert(key, map).is_none());
            }
            (header, maps, payload)
        }
        assert_eq!(parts(&actual), parts(&expected));
    }

    #[test]
    fn same_snapshots_share_a_batch_but_replaced_neighbors_invalidate_it() {
        let cache = ViewLights::default();
        let mut chunks = [0, 1].map(|x| Arc::new(crate::storage::flat_chunk(ChunkPos::new(x, 0))));
        let original = cache.batch(&chunks);
        chunks.reverse();
        assert!(Arc::ptr_eq(&original, &cache.batch(&chunks)));
        assert!(!Arc::ptr_eq(&original, &cache.batch(&chunks[..1])));
        Arc::make_mut(&mut chunks[0])
            .set_block(16, 65, 0, BlockState::new("minecraft:glowstone"))
            .unwrap();
        let next = cache.batch(&chunks);
        assert!(!Arc::ptr_eq(&original, &next));
        chunks[0] = Arc::new((*chunks[0]).clone());
        assert!(!Arc::ptr_eq(&next, &cache.batch(&chunks)));
        assert_eq!(cache.0.lock().unwrap().len(), 1);
        let mut live = Vec::new();
        for _ in 0..MAX_PLAYERS {
            live.push(chunks[0].clone());
            chunks[0] = Arc::new((*chunks[0]).clone());
            cache.batch(&chunks);
        }
        assert_eq!(cache.0.lock().unwrap().len(), MAX_PLAYERS);
        let weak = Arc::downgrade(&chunks[0]);
        drop(chunks);
        assert!(weak.upgrade().is_none());
    }
}
