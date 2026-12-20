//! Keep the transient beam and entry lock on the same owner as the block.
//! Transfer calculations run on the connection after the owner replies.
use super::*;
use crate::nbt::Tag;
use crate::protocol::{Packet, pack_position, put_varint};
use crate::ticket::FULL_CHUNK_LEVEL;

type Pos = [i32; 3];
const GATEWAY: &str = "minecraft:end_gateway";
const COOLDOWN: u8 = 40;

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

struct Clock {
    pos: Pos,
    age: i64,
    // Resident physics shares the region's terrain while it visits blocks.
    // The region owner alone advances and arms this transient timer.
    cooldown: std::sync::atomic::AtomicU8,
}

#[derive(Default)]
pub(super) struct Clocks {
    current: bool,
    clocks: Vec<Clock>,
}

impl Clocks {
    pub(super) fn invalidate(&mut self) {
        self.current = false;
    }

    pub(super) fn needs_tick(&self) -> bool {
        !self.current || self.active()
    }

    pub(super) fn active(&self) -> bool {
        !self.clocks.is_empty()
    }

    fn refresh(&mut self, data: &ChunkData, copied: bool) {
        if self.current {
            return;
        }
        self.current = true;
        let mut previous = std::mem::take(&mut self.clocks);
        let Ok(entities) = data.block_entities() else {
            return;
        };
        for tag in entities {
            let Tag::Compound(fields) = tag else {
                continue;
            };
            if !matches!(fields.get("id"),Some(Tag::String(id)) if *id==GATEWAY) {
                continue;
            }
            let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            else {
                continue;
            };
            let pos = [x, y, z];
            if cell(pos) != data.pos() {
                continue;
            }
            let Ok(age) = data.gateway_age(pos) else {
                continue;
            };
            if data.gateway_exit(pos).is_err() {
                continue;
            }
            // An unrelated block edit can replace the chunk Arc while a
            // gateway is cooling down. Preserve its transient timer.
            let clock = if let Some(index) = previous.iter().position(|c| c.pos == pos) {
                let mut old = previous.swap_remove(index);
                if !copied {
                    old.age = age;
                }
                old
            } else {
                Clock {
                    pos,
                    age,
                    cooldown: Default::default(),
                }
            };
            self.clocks.push(clock);
        }
    }
}

fn blink(loaded: &Loaded, pos: Pos) {
    let Some(players) = loaded.effects.recipients.get() else {
        return;
    };
    let Some(block) = loaded
        .registry
        .as_ref()
        .and_then(|r| r.id("minecraft:block", GATEWAY))
    else {
        return;
    };
    let mut payload = pack_position(pos).to_be_bytes().to_vec();
    payload.extend([1, 0]); // TheEndGatewayBlockEntity.EVENT_COOLDOWN
    put_varint(&mut payload, block as usize);
    players.broadcast(pos.map(f64::from), 64., Packet { id: 7, payload });
}

impl Loaded {
    /// Shared between the connection path and the projectile tick.
    pub(super) fn ready_gateway(&mut self, snapshot: &ChunkData, pos: Pos) -> Option<Gateway> {
        if self.writing.strong_count() != 0 {
            return None;
        }
        self.gateways.refresh(snapshot, self.copied);
        self.open_gateway(snapshot, pos)
    }

    pub(super) fn open_gateway(&self, snapshot: &ChunkData, pos: Pos) -> Option<Gateway> {
        if self.writing.strong_count() != 0 {
            return None;
        }
        self.gateways
            .clocks
            .iter()
            .find(|c| c.pos == pos && c.cooldown.load(Ordering::Relaxed) == 0)?;
        Some(Gateway {
            from: pos,
            exit: snapshot.gateway_exit(pos).ok()?,
        })
    }

    pub(super) fn enter_gateway(&self, pos: Pos, dirty: &Dirty) {
        if let Some(clock) = self.gateways.clocks.iter().find(|c| c.pos == pos) {
            clock.cooldown.store(COOLDOWN, Ordering::Relaxed);
            if self.editable && !self.copied {
                dirty.mark(cell(pos), self);
            }
            blink(self, pos);
        }
    }

    pub(super) fn tick_gateways(&mut self, key: ChunkPos, live: &TickWorld, dirty: &Dirty) {
        if (self.gateways.current && !self.gateways.active())
            || self.writing.strong_count() != 0
            || !live.tick_readiness(key).is_some_and(|s| {
                matches!(
                    s.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
            })
        {
            return;
        }
        if !self.gateways.current {
            self.gateways
                .refresh(&self.chunk.read().unwrap(), self.copied);
        }
        if !self.gateways.active() {
            return;
        }
        let writable = self.editable && !self.copied;
        let mut changed = false;
        let mut pulse = Vec::new();
        {
            let mut data = writable.then(|| self.chunk.write().unwrap());
            for clock in &mut self.gateways.clocks {
                let spawning = clock.age < 200;
                let cooldown = clock.cooldown.get_mut();
                let cooling = *cooldown != 0;
                clock.age = clock.age.wrapping_add(1);
                if cooling {
                    *cooldown -= 1;
                } else if clock.age % 2400 == 0 {
                    *cooldown = COOLDOWN;
                    pulse.push(clock.pos);
                }
                changed |= spawning != (clock.age < 200) || cooling != (*cooldown != 0);
                if let Some(chunk) = data.as_deref_mut()
                    && Arc::make_mut(chunk)
                        .set_gateway_age(clock.pos, clock.age)
                        .is_err()
                {
                    self.gateways.current = false;
                }
            }
        }
        if writable && changed {
            dirty.mark(key, self);
        }
        for pos in pulse {
            blink(self, pos);
        }
    }
}

pub(in crate::play) struct Gateway {
    pub from: Pos,
    pub exit: Option<(Pos, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::play) enum PortalBlock {
    Nether,
    End,
    Gateway,
}

pub(in crate::play) enum PortalEntry {
    Nether(Pos),
    End(Pos),
    Gateway(Gateway),
}

impl PortalBlock {
    fn name(self) -> &'static str {
        match self {
            Self::Nether => "minecraft:nether_portal",
            Self::End => "minecraft:end_portal",
            Self::Gateway => GATEWAY,
        }
    }

    fn inside(self, pos: Pos) -> PlayerControl {
        match self {
            Self::Nether => PlayerControl::PortalInside(pos),
            Self::End => PlayerControl::EndPortalInside(pos),
            Self::Gateway => PlayerControl::GatewayInside(pos),
        }
    }

    fn enter(self, pos: Pos) -> PlayerControl {
        match self {
            Self::Nether => PlayerControl::PortalEnter(pos),
            Self::End => PlayerControl::EndPortalEnter(pos),
            Self::Gateway => PlayerControl::GatewayEnter(pos),
        }
    }
}

#[derive(Default)]
pub(super) struct Searches {
    closed: bool,
    active: HashMap<Pos, std::thread::JoinHandle<()>>,
}

impl World {
    /// Keep gateway disk/generation work off the tick owner. Hold no
    /// locks through the search or the final destination callback.
    pub(super) fn gateway_job(
        self: &Arc<Self>,
        from: Pos,
        run: impl FnOnce(&World) -> io::Result<()> + Send + 'static,
    ) -> io::Result<()> {
        let mut searches = self.gateway_searches.lock().unwrap();
        searches.active.retain(|_, job| !job.is_finished());
        if searches.closed || searches.active.contains_key(&from) {
            return Ok(());
        }
        let world = self.clone();
        let job = std::thread::Builder::new()
            .name("end-gateway".into())
            .spawn(move || {
                if let Err(err) = run(&world) {
                    eprintln!("End gateway {from:?} failed: {err}");
                }
            })?;
        searches.active.insert(from, job);
        Ok(())
    }

    pub(in crate::play) fn finish_gateway_searches(&self) -> io::Result<()> {
        let jobs = {
            let mut searches = self.gateway_searches.lock().unwrap();
            searches.closed = true;
            std::mem::take(&mut searches.active)
        };
        let mut result = Ok(());
        for job in jobs.into_values() {
            if job.join().is_err() {
                result = Err(io::Error::other("End gateway search failed"));
            }
        }
        result
    }

    /// All contenders see the same cooldown. Run both events and the
    /// cooldown assignment on one task, including during player cooldown.
    pub(in crate::play) fn portal_contact(
        &self,
        slot: &roster::Slot,
        center: ChunkPos,
        cells: Vec<(Pos, PortalBlock)>,
        eligible: bool,
        events: Option<PlayerControls>,
    ) -> io::Result<(Option<PortalEntry>, Vec<String>)> {
        if TickWorld::is_worker() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "cannot wait for portal contact on a tick worker",
            ));
        }
        let actor = slot.entity_handle();
        let id = slot.id;
        let key = self.data_key.clone();
        let live = Arc::downgrade(&self.live);
        let dirty = self.dirty.clone();
        let (send, reply) = mpsc::channel();
        let task = self
            .live
            .queue_task_with_data(
                center,
                crate::queue::QueueKind::Chunk,
                crate::queue::Priority::Normal,
                move |mut data| {
                    let mut result = None;
                    let mut messages = Vec::new();
                    if let Some(live) = live.upgrade()
                        && live.owns(center)
                        && actor.attached_chunk().is_some_and(|p| live.owns(p))
                        && !actor.is_retired()
                    {
                        let storage = data.get_or_create(&key);
                        let mut current = None;
                        for (pos, kind) in cells {
                            let p = cell(pos);
                            if !visible(center, p) || !live.owns(p) {
                                continue;
                            }
                            let snapshot = {
                                let chunks = storage.lock();
                                let Some(loaded) = chunks.get(&p) else {
                                    continue;
                                };
                                loaded.chunk.read().unwrap().clone()
                            };
                            if snapshot
                                .block(pos[0], pos[1], pos[2])
                                .is_none_or(|b| *b.name() != kind.name())
                            {
                                continue;
                            }
                            // Callbacks can inspect owner data. Release the storage
                            // lock before invoking them, then validate before entry.
                            if let Some(callback) = &events {
                                let inside = callback(id, kind.inside(pos));
                                messages.extend(inside.messages);
                                if inside.cancelled {
                                    continue;
                                }
                            }
                            if !eligible {
                                continue;
                            }
                            let entry = match kind {
                                PortalBlock::Nether => PortalEntry::Nether(pos),
                                PortalBlock::End => PortalEntry::End(pos),
                                PortalBlock::Gateway => {
                                    let Some(gate) = storage
                                        .lock()
                                        .get_mut(&p)
                                        .and_then(|loaded| loaded.ready_gateway(&snapshot, pos))
                                    else {
                                        continue;
                                    };
                                    PortalEntry::Gateway(gate)
                                }
                            };
                            if let Some(callback) = &events {
                                let enter = callback(id, kind.enter(pos));
                                messages.extend(enter.messages);
                                if enter.cancelled {
                                    continue;
                                }
                            }
                            if actor.is_retired()
                                || actor.attached_chunk().is_none_or(|p| !live.owns(p))
                            {
                                break;
                            }
                            let chunks = storage.lock();
                            let Some(loaded) = chunks.get(&p) else {
                                continue;
                            };
                            let [x, y, z] = pos;
                            let current_snapshot = loaded.chunk.read().unwrap();
                            if current_snapshot.block(x, y, z) != snapshot.block(x, y, z) {
                                continue;
                            }
                            if let PortalEntry::Gateway(gate) = &entry
                                && loaded
                                    .open_gateway(&current_snapshot, pos)
                                    .is_none_or(|now| now.exit != gate.exit)
                            {
                                continue;
                            }
                            drop(current_snapshot);
                            if kind == PortalBlock::Gateway {
                                loaded.enter_gateway(pos, &dirty);
                            }
                            // Entity.setAsInsidePortal keeps the first cell
                            // until an approved contact changes portal type.
                            if current != Some(kind) {
                                current = Some(kind);
                                result = Some(entry);
                            }
                        }
                    }
                    let _ = send.send((result, messages));
                },
            )
            .map_err(io::Error::other)?;
        reply.recv_timeout(Duration::from_secs(5)).map_err(|error| {
            task.cancel();
            io::Error::other(error)
        })
    }

    /// Folia loads the destination before its adjustment callback. Sample
    /// the published destination, even when the source owner cannot see it.
    pub(in crate::play) fn gateway_landing(
        &self,
        exit: Pos,
        exact: bool,
    ) -> io::Result<Option<(PortalSnapshot, Pos)>> {
        let [x, _, z] = exit;
        let r = if exact { 0 } else { 5 };
        let mut columns = Vec::new();
        for cx in ((x - r) >> 4)..=((x + r) >> 4) {
            for cz in ((z - r) >> 4)..=((z + r) >> 4) {
                columns.push((ChunkPos::new(cx, cz), FULL_CHUNK_LEVEL));
            }
        }
        let ready = self.portal_columns(cell(exit), columns)?;
        if ready.columns.iter().any(|(p, _)| ready.chunk(*p).is_none()) {
            return Ok(None);
        }
        if exact {
            return Ok(Some((ready, exit)));
        }
        let Some(registry) = self.registry.as_ref() else {
            return Ok(None);
        };
        let height = self.dimension().build_range();
        let mut tallest: Option<Pos> = None;
        for dx in -5..=5 {
            for dz in -5..=5 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let floor = tallest.map_or(height.start, |p| p[1]);
                let x = x + dx;
                let z = z + dz;
                let Some(data) = ready.chunk(ChunkPos::new(x >> 4, z >> 4)) else {
                    return Ok(None);
                };
                for y in (floor + 1..height.end).rev() {
                    let Some(state) = data.block(x, y, z) else {
                        continue;
                    };
                    if *state.name() == "minecraft:bedrock" || *state.name() == "minecraft:air" {
                        continue;
                    }
                    let Some(meta) = registry.chunk_metadata(state) else {
                        return Ok(None);
                    };
                    if meta.full_collision {
                        tallest = Some([x, y, z]);
                        break;
                    }
                }
            }
        }
        // findExitPosition starts two above the link, then returns above().
        let [x, y, z] = tallest.unwrap_or([x, exit[1] + 2, z]);
        Ok(Some((ready, [x, y + 1, z])))
    }
}
