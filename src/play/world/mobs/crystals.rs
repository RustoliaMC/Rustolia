//! A generated spike's pending spawn remains in the immutable terrain.
//! Record destroyed slots separately so reloading a column cannot respawn it.
use super::*;
use crate::auxiliary::{EntityRecord, EntityTags, EventData};
use crate::commands::data::Candidate;
use crate::level::{BuiltinDimension, saved};
use crate::nbt::{Compound, Tag};
use crate::registry::CollisionBox;
use crate::terrain::SPIKE_CENTERS;

mod ritual;

const FILE: &str = "spike_crystals.dat";
const SLOTS: usize = SPIKE_CENTERS.len();

#[derive(Clone, Copy)]
pub(in crate::play) struct Crystal {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub showing_base: bool,
    pub beam: Option<[i32; 3]>,
    pub invulnerable: bool,
    pub fire_ticks: i16,
}

impl Crystal {
    fn from_spike_record(id: i32, fields: &Compound) -> io::Result<Self> {
        let record = EntityRecord::read(fields)?;
        if record.id != "minecraft:end_crystal" {
            return Err(invalid("invalid spike crystal type"));
        }
        Ok(Self {
            id,
            uuid: record.uuid,
            pose: record.pose,
            showing_base: !matches!(fields.get("ShowBottom"), Some(Tag::Byte(0))),
            beam: super::placed_crystals::beam(fields)?,
            invulnerable: record.state.invulnerable,
            fire_ticks: record.state.fire_ticks as i16,
        })
    }

    fn spike_record(self, edit: Option<&Compound>) -> io::Result<Compound> {
        let mut fields = edit.cloned().unwrap_or_default();
        for (key, value) in EntityRecord::create("minecraft:end_crystal", self.uuid, self.pose)?.iter() {
            fields.insert(key.clone(), value.clone());
        }
        fields.insert("ShowBottom", Tag::Byte(self.showing_base.into()));
        fields.insert("Invulnerable", Tag::Byte(self.invulnerable.into()));
        fields.insert("Fire", Tag::Short(self.fire_ticks));
        fields.remove("BeamTarget");
        if let Some(beam) = self.beam {
            fields.insert("beam_target", Tag::IntArray(beam.to_vec()));
        } else {
            fields.remove("beam_target");
        }
        if edit.is_none() {
            fields.insert("Paper.GeneratedByDragonFight", Tag::Byte(1));
        }
        Ok(fields)
    }

    pub(in crate::play::world) fn bounds(self) -> CollisionBox {
        let [x, y, z] = self.pose.pos;
        CollisionBox {
            min: [x - 1., y, z - 1.],
            max: [x + 1., y + 2., z + 1.],
        }
    }
}

pub(super) struct Spikes {
    live: [Option<Crystal>; SLOTS],
    uuids: [[u8; 16]; SLOTS],
    destroyed: u16,
    restored: u16,
    saved: Option<Compound>,
    edits: [Option<Compound>; SLOTS],
    heights: [i32; SLOTS],
    radii: [i32; SLOTS],
}

impl Spikes {
    fn load(root: &std::path::Path, seed: i64) -> io::Result<Self> {
        use crate::random::{LegacyRandomSource, RandomSource};
        let mut uuids = [[0; 16]; SLOTS];
        let saved = saved::read_saved_in(root, "rustolia", FILE)?;
        let mut edits = std::array::from_fn(|_| None);
        let (destroyed, restored) = if let Some(record) = &saved {
            let info = saved::data(record)?;
            let (Some(&Tag::Int(mask)), Some(Tag::ByteArray(bytes))) =
                (info.get("destroyed"), info.get("uuids"))
            else {
                return Err(invalid("invalid spike crystal data"));
            };
            if !(0..(1 << SLOTS)).contains(&mask)
                || bytes.len() != 16 * SLOTS
                || info.get("seed") != Some(&Tag::Long(seed))
            {
                return Err(invalid("spike crystals do not match this End"));
            }
            let mut unique = HashSet::new();
            for (uuid, input) in uuids.iter_mut().zip(bytes.as_chunks::<16>().0) {
                uuid.copy_from_slice(input);
                if *uuid == [0; 16] || !unique.insert(*uuid) {
                    return Err(invalid("duplicate spike crystal identity"));
                }
            }
            let restored = match info.get("regenerated") {
                None => 0,
                Some(&Tag::Int(n)) if (1..(1 << SLOTS)).contains(&n) => n as u16,
                _ => return Err(invalid("invalid regenerated crystal mask")),
            };
            if let Some(records) = info.get("entities") {
                let Tag::List(records) = records else {
                    return Err(invalid("invalid edited spike crystals"));
                };
                for entry in records {
                    let Tag::Compound(fields) = entry else {
                        return Err(invalid("invalid edited spike crystal"));
                    };
                    let crystal = Crystal::from_spike_record(1, fields)?;
                    let i = uuids.iter().position(|&uuid| uuid == crystal.uuid)
                        .filter(|&i| mask & (1 << i) == 0 && edits[i].is_none())
                        .ok_or_else(|| invalid("invalid edited spike crystal identity"))?;
                    edits[i] = Some(fields.clone());
                }
            }
            (mask as u16, restored)
        } else {
            for uuid in &mut uuids {
                getrandom::fill(uuid).map_err(io::Error::other)?;
                uuid[6] = (uuid[6] & 15) | 64;
                uuid[8] = (uuid[8] & 63) | 128;
            }
            (0, 0)
        };
        let mut layout = LegacyRandomSource::new(LegacyRandomSource::new(seed).next_long() & 65535);
        let mut order: [i32; SLOTS] = std::array::from_fn(|i| i as i32);
        for n in (2..=SLOTS).rev() {
            order.swap(n - 1, layout.next_bounded(n as i32) as usize);
        }
        Ok(Self {
            live: [None; SLOTS],
            uuids,
            destroyed,
            restored,
            saved,
            edits,
            heights: order.map(|i| 77 + 3 * i),
            radii: order.map(|i| 2 + i / 3),
        })
    }

    fn record(&self, seed: i64) -> io::Result<Compound> {
        let mut data = Compound::new();
        data.insert("seed", Tag::Long(seed));
        data.insert("destroyed", Tag::Int(self.destroyed.into()));
        if self.restored != 0 {
            data.insert("regenerated", Tag::Int(self.restored.into()));
        }
        data.insert("uuids", Tag::ByteArray(self.uuids.as_flattened().to_vec()));
        let mut entities = Vec::new();
        for (crystal, edit) in self.live.iter().zip(&self.edits) {
            if let (Some(crystal), Some(edit)) = (crystal, edit) {
                entities.push(Tag::Compound(crystal.spike_record(Some(edit))?));
            }
        }
        if !entities.is_empty() {
            data.insert("entities", Tag::List(entities));
        }
        let mut root = Compound::new();
        root.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
        root.insert("data", Tag::Compound(data));
        Ok(root)
    }

    fn find(&self, id: i32, matches: impl Fn(Crystal) -> bool) -> Option<(usize, Crystal)> {
        self.live.iter().enumerate().find_map(|(i, crystal)| {
            crystal.filter(|c| c.id == id && matches(*c)).map(|c| (i, c))
        })
    }
}

#[derive(Default)]
pub(super) struct Chain {
    sequence: u64,
    pending: HashMap<ChunkPos, Vec<(u64, Crystal, i32)>>,
}

impl Simulation {
    pub(super) fn spike_fields(&self, target: Candidate) -> io::Result<Option<Compound>> {
        let spikes = self.spikes.lock().unwrap();
        let Some(state) = spikes.as_ref() else { return Ok(None) };
        state.find(target.id, |c| c.uuid == target.uuid && c.pose.chunk() == target.chunk())
            .map(|(i, crystal)| crystal.spike_record(state.edits[i].as_ref()))
            .transpose()
    }

    pub(super) fn reload_spike(&self, target: Candidate, fields: &Compound) -> io::Result<bool> {
        let mut spikes = self.spikes.lock().unwrap();
        let Some(state) = spikes.as_mut() else { return Ok(false) };
        let Some((i, crystal)) = state.find(target.id, |c| c.uuid == target.uuid
            && c.pose.chunk() == target.chunk()) else { return Ok(false) };
        state.live[i] = Some(Crystal::from_spike_record(crystal.id, fields)?);
        state.edits[i] = Some(fields.clone());
        Ok(true)
    }

    pub(super) fn spike_tags(
        &self,
        live: &TickWorld,
        id: i32,
        hash: i32,
        replacement: Option<&EntityTags>,
    ) -> Option<Result<EntityTags, PluginBlockError>> {
        let mut spikes = self.spikes.lock().unwrap();
        let state = spikes.as_mut()?;
        let (i, crystal) = state.find(id, |c| EventData::key(id, c.uuid).1 == hash)?;
        if let Some(next) = replacement {
            if !live.owns(crystal.pose.chunk()) {
                return Some(Err(PluginBlockError::WrongOwner));
            }
            if state.edits[i].is_none() {
                let Ok(fields) = crystal.spike_record(None) else {
                    return Some(Err(PluginBlockError::Unavailable));
                };
                state.edits[i] = Some(fields);
            }
            next.write(state.edits[i].as_mut().unwrap());
            return Some(Ok(next.clone()));
        }
        Some(Ok(state.edits[i].as_ref().map(EntityTags::read).unwrap_or_default()))
    }

    pub(in crate::play::world) fn spike_crystals(&self) -> Vec<Crystal> {
        self.spikes
            .lock()
            .unwrap()
            .as_ref()
            .map_or_else(Vec::new, |s| s.live.iter().flatten().copied().collect())
    }

    pub(in crate::play::world) fn all_crystals(&self) -> Vec<Crystal> {
        let mut out = self.spike_crystals();
        out.extend(self.placed_crystals.lock().unwrap().entities().copied());
        out
    }

    pub(in crate::play::world) fn alive_crystals(&self) -> usize {
        let (generated, radii) = {
            let state = self.spikes.lock().unwrap();
            let Some(spikes) = state.as_ref() else {
                return 0;
            };
            (spikes.live, spikes.radii)
        };
        let placed = self.placed_crystals.lock().unwrap();
        generated.iter().flatten().chain(placed.entities()).filter(|c| {
            let body = c.bounds();
            SPIKE_CENTERS.iter().zip(radii).any(|(&[x, z], r)| {
                body.max[0] > f64::from(x - r)
                    && body.min[0] < f64::from(x + r + 1)
                    && body.max[2] > f64::from(z - r)
                    && body.min[2] < f64::from(z + r + 1)
            })
        }).count()
    }

    pub(in crate::play::world) fn nearest_crystal(
        &self,
        position: [f64; 3],
        radius: f64,
    ) -> Option<(i32, [f64; 3])> {
        let distance = |p: [f64; 3]| {
            (0..3)
                .map(|axis| (p[axis] - position[axis]).powi(2))
                .sum::<f64>()
        };
        self.all_crystals()
            .into_iter()
            .filter(|c| {
                // EnderDragon.checkCrystals queries the inflated body box before
                // selecting by distance. A crystal at a corner is still eligible.
                let [x, y, z] = c.pose.pos;
                (x - position[0]).abs() < 9. + radius
                    && (z - position[2]).abs() < 9. + radius
                    && y - position[1] > -radius - 2.
                    && y - position[1] < 8. + radius
            })
            .min_by(|a, b| {
                distance(a.pose.pos)
                    .total_cmp(&distance(b.pose.pos))
                    .then(a.id.cmp(&b.id))
            })
            .map(|c| (c.id, c.pose.pos))
    }

    pub(super) fn blast_crystals(
        &self,
        gust: &Gust<'_>,
        live: &TickWorld,
        source: farming::blast::BlastSource,
    ) {
        use farming::blast::BlastSource;
        let attacker = match source {
            BlastSource::Crystal { attacker, .. } => attacker,
            BlastSource::Fireball { shot, .. } => {
                if shot.player() {
                    shot.owner
                } else {
                    -1
                }
            }
            BlastSource::Tnt { source, .. } => source.player,
            BlastSource::Pillar
            | BlastSource::Plugin { .. }
            | BlastSource::Block { .. }
            | BlastSource::Creeper { .. } => -1,
        };
        let reach = f64::from(gust.radius * 2.).powi(2);
        let chain = self.reload.get(self.chain_end_crystal_explosions, |s| {
            s.chain_end_crystal_explosions
        });
        for c in self.all_crystals() {
            let key = c.pose.chunk();
            if gust.affects(c.id, c.uuid) && (chain || !c.invulnerable)
                && live.owns(key)
                && gust.loaded(key)
                && (0..3)
                    .map(|i| (c.pose.pos[i] - gust.center[i]).powi(2))
                    .sum::<f64>()
                    <= reach
            {
                if chain {
                    let mut chain = self.crystal_chain.lock().unwrap();
                    let order = chain.sequence;
                    chain.sequence += 1;
                    chain
                        .pending
                        .entry(key)
                        .or_default()
                        .push((order, c, attacker));
                } else if self.remove_crystal(c.id) {
                    self.dragon_crystal_destroyed(c.id, c.pose.pos, attacker);
                }
            }
        }
    }

    pub(super) fn hit_direct_crystal(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        target: Crystal,
        damage: f32,
        attacker: i32,
        bolt: Option<LightningSource>,
    ) -> Option<(f32, bool)> {
        let key = target.pose.chunk();
        let cell = chunks.get(&key).filter(|cell| {
            live.owns(key) && self.gameplay_editable(cell) && cell.writing.strong_count() == 0
        })?;
        let spike = self.spikes.lock().unwrap().as_ref().and_then(|spikes| {
            spikes
                .live
                .iter()
                .flatten()
                .find(|c| c.id == target.id)
                .copied()
        });
        let c = spike.or_else(|| self.placed_crystals.lock().unwrap().get(target.id))?;
        if c.uuid != target.uuid || c.pose.chunk() != key {
            return None;
        }
        let owner = self.owner.upgrade()?;
        if let Some(bolt) = bolt {
            let event = |damage| {
                self.bolt_event(
                    &owner,
                    cell,
                    bolt,
                    LightningAction::Crystal {
                        id: c.id,
                        uuid: c.uuid,
                        pose: c.pose,
                        showing_base: c.showing_base,
                        damage,
                    },
                )
            };
            let mut ticks = c.fire_ticks.saturating_add(1);
            if ticks == 0 {
                ticks = event(None)
                    .filter(|seconds| seconds.is_finite())
                    .map_or(-1, |seconds| (seconds.max(0.) * 20.).floor() as i16);
            }
            let updated = {
                let mut guard = self.spikes.lock().unwrap();
                guard.as_mut().and_then(|s| {
                    s.live.iter_mut().flatten().find(|crystal| crystal.id == c.id)
                }).map(|spike| spike.fire_ticks = ticks).is_some()
            };
            if !updated {
                self.placed_crystals
                    .lock()
                    .unwrap()
                    .set_fire_ticks(c.id, ticks);
            }
            if !c.invulnerable {
                event(Some(damage))?;
            }
        }
        if c.invulnerable {
            return None;
        }
        if self.crystal_hit_events.as_ref().is_some_and(|event| {
            !event(crate::play::CrystalHitEvent {
                entity: c.id,
                uuid: c.uuid,
                attacker,
                center: c.pose.pos,
                dimension: self.dimension,
                showing_base: c.showing_base,
                damage,
                owner: owner.clone(),
            })
        }) {
            return None;
        }
        let prime = self.prime_crystal(chunks, c, (attacker > 0).then_some((attacker, damage)))?;
        self.remove_crystal(c.id).then_some(prime)
    }

    pub(super) fn prime_crystal(
        &self,
        chunks: &Chunks,
        c: Crystal,
        direct_hit: Option<(i32, f32)>,
    ) -> Option<(f32, bool)> {
        let Some(callback) = &self.crystal_prime_events else {
            return Some((6., false));
        };
        let chunk = chunks.get(&c.pose.chunk())?.chunk.read().unwrap().clone();
        callback(crate::play::CrystalPrimeEvent {
            entity: c.id,
            uuid: c.uuid,
            center: c.pose.pos,
            dimension: self.dimension,
            showing_base: c.showing_base,
            direct_hit,
            chunk,
            owner: self.owner.upgrade()?,
        })
        .filter(|(radius, _)| (0.0..=16.).contains(radius))
    }

    pub(super) fn tick_crystal_chain(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        // The Canvas branch in ServerExplosion schedules a task at the
        // victim. Detach one wave before priming, leaving new hits for
        // the next region turn, including after a region merge or split.
        let mut due = Vec::new();
        {
            let mut chain = self.crystal_chain.lock().unwrap();
            if chain.pending.is_empty() {
                return Ok(());
            }
            for &key in chunks.entity_ticking_keys().iter() {
                if chain.pending.contains_key(&key) && chunks.ticks_entities(live, key) {
                    due.extend(chain.pending.remove(&key).unwrap());
                }
            }
        }
        due.sort_unstable_by_key(|hit| hit.0);
        for (_, target, attacker) in due {
            let Some(c) = self
                .local_crystals(chunks)
                .into_iter()
                .find(|c| c.id == target.id && c.uuid == target.uuid)
            else {
                continue;
            };
            let Some(prime) = self.prime_crystal(chunks, c, None) else {
                continue;
            };
            // The queued path bypasses EndCrystal.hurtServer, including
            // its direct damage event and dragon fight notification.
            if self.remove_crystal(c.id) {
                farming::blast::crystal(
                    self, chunks, ground, flow, c.pose.pos, &c, attacker, prime,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn remove_crystal(&self, id: i32) -> bool {
        if let Some(spikes) = self.spikes.lock().unwrap().as_mut()
            && let Some(i) = spikes
                .live
                .iter()
                .position(|c| c.is_some_and(|c| c.id == id))
        {
            spikes.live[i] = None;
            spikes.edits[i] = None;
            spikes.destroyed |= 1 << i;
            return true;
        }
        self.placed_crystals.lock().unwrap().remove(id)
    }
}

impl World {
    pub(in crate::play::world) fn activate_crystals(
        &self,
        arena: &PortalSnapshot,
    ) -> io::Result<()> {
        if self.copied() && !self.in_place_java()
            || self.dimension() != BuiltinDimension::End
            || !Arc::ptr_eq(&self.live, &arena.live)
        {
            return Ok(());
        }
        let (Some(sim), Some(seed)) = (self.mobs.get(), self.seed()) else {
            return Ok(());
        };
        if sim.spikes.lock().unwrap().is_some() {
            return Ok(());
        }
        let mut state = Spikes::load(self.save.root(), seed)?;
        for (i, center @ [x, z]) in SPIKE_CENTERS.into_iter().enumerate() {
            if state.destroyed & (1 << i) != 0 {
                continue;
            }
            if let Some(fields) = &state.edits[i] {
                state.live[i] = Some(Crystal::from_spike_record(sim.allocate()?, fields)?);
                continue;
            }
            let data = arena
                .chunk(ChunkPos::new(x >> 4, z >> 4))
                .ok_or_else(|| invalid("spike column was not captured"))?;
            let spawn = if state.restored & (1 << i) != 0 {
                Some(crate::terrain::GeneratedCrystal {
                    pos: [x, state.heights[i], z],
                    yaw_bits: 0,
                })
            } else {
                data.spike_crystal(center)?
            };
            if let Some(spawn) = spawn {
                state.live[i] = Some(Crystal {
                    id: sim.allocate()?,
                    uuid: state.uuids[i],
                    showing_base: true,
                    beam: None,
                    invulnerable: false,
                    fire_ticks: 0,
                    pose: EntityPose {
                        pos: [
                            f64::from(x) + 0.5,
                            f64::from(spawn.pos[1]),
                            f64::from(z) + 0.5,
                        ],
                        rotation: [f32::from_bits(spawn.yaw_bits), 0.],
                        ..Default::default()
                    },
                });
            }
        }
        sim.spikes.lock().unwrap().get_or_insert(state);
        self.save_spike_crystals()
    }

    pub(in crate::play::world) fn save_spike_crystals(&self) -> io::Result<()> {
        if self.dimension() != BuiltinDimension::End || (self.copied() && !self.in_place_java()) {
            return Ok(());
        }
        let (Some(sim), Some(seed)) = (self.mobs.get(), self.seed()) else {
            return Ok(());
        };
        // Serialize file replacements with the existing native entity store.
        // Never retain a live entity lock through file I/O.
        let _store = sim.store.lock().unwrap();
        let (current, previous) = {
            let state = sim.spikes.lock().unwrap();
            let Some(spikes) = state.as_ref() else {
                return Ok(());
            };
            let current = spikes.record(seed)?;
            if spikes.saved.as_ref() == Some(&current) {
                return Ok(());
            }
            (current, spikes.saved.clone())
        };
        if saved::read_saved_in(self.save.root(), "rustolia", FILE)? != previous {
            return Err(invalid("spike crystal data changed outside the server"));
        }
        saved::write_saved_in(self.save.root(), "rustolia", FILE, &current)?;
        if let Some(state) = sim.spikes.lock().unwrap().as_mut() {
            state.saved = Some(current);
        }
        Ok(())
    }

    pub(in crate::play) fn crystals(&self) -> Vec<Crystal> {
        self.mobs
            .get()
            .map_or_else(Vec::new, Simulation::all_crystals)
    }

    pub(in crate::play) fn crystal(&self, id: i32) -> Option<Crystal> {
        self.crystals().into_iter().find(|c| c.id == id)
    }

    pub(in crate::play) fn attack_crystal(
        &self,
        view: &View,
        slot: &roster::Slot,
        target: Crystal,
        eye: [f64; 3],
        reach: f64,
        damage: f32,
    ) -> io::Result<bool> {
        let key = target.pose.chunk();
        if !visible(view.center, key)
            || !roster::combat::reachable(eye, &target.bounds(), reach)
            || !damage.is_finite()
            || damage <= 0.
        {
            return Ok(false);
        }
        let owner = self.live.clone();
        let simulation = self.mobs.clone();
        let liquid = self.liquid.clone();
        let attacker = slot.id;
        let [x, _, z] = target.pose.pos;
        let Some(sim) = simulation.get() else {
            return Ok(false);
        };
        let border = self.border_at(sim.clock.game_time());
        if (x.floor() - border.center_x).abs() >= border.size / 2.
            || (z.floor() - border.center_z).abs() >= border.size / 2.
        {
            return Ok(false);
        }
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(false);
            };
            let covered = (-1..=1).all(|dx| {
                (-1..=1).all(|dz| {
                    let pos = ChunkPos::new(key.x + dx, key.z + dz);
                    owner.owns(pos)
                        && chunks.get(&pos).is_some_and(|c| {
                            sim.gameplay_editable(c) && c.writing.strong_count() == 0
                        })
                })
            });
            if !covered
                || !sim
                    .all_crystals()
                    .iter()
                    .any(|c| !c.invulnerable && c.id == target.id && c.uuid == target.uuid)
            {
                return claim.respond(false);
            }
            if let Some(hook) = &sim.crystal_hit_events
                && !hook(crate::play::events::CrystalHitEvent {
                    entity: target.id,
                    uuid: target.uuid,
                    attacker,
                    center: target.pose.pos,
                    dimension: sim.dimension,
                    showing_base: target.showing_base,
                    damage,
                    owner: owner.clone(),
                })
            {
                return claim.respond(false);
            }
            let Some(prime) = sim.prime_crystal(chunks, target, Some((attacker, damage))) else {
                return claim.respond(false);
            };
            let mut removed = false;
            claim.commit(|| {
                removed = sim.remove_crystal(target.id);
                Ok(removed)
            })?;
            if removed {
                let result = farming::blast::crystal(
                    sim,
                    chunks,
                    ground,
                    liquid.get(),
                    target.pose.pos,
                    &target,
                    attacker,
                    prime,
                );
                sim.dragon_crystal_destroyed(target.id, target.pose.pos, attacker);
                if let Err(err) = result {
                    eprintln!("End crystal explosion failed after removal: {err}");
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
fn candidate(crystal: Crystal) -> Candidate {
    let mut target = None;
    crate::commands::data::Selector::Uuid(crystal.uuid).consider(
        &mut target, crystal.pose.pos, crystal.pose.pos, crystal.id, crystal.uuid,
        "minecraft:end_crystal", None,
    );
    target.unwrap()
}

#[test]
fn edited_generated_crystal_keeps_live_fields_and_slot_after_reload() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::with_settings(
        root.path(), 0, registry, crate::play::PlaySettings::default(),
    )?;
    let world = &server.world;
    let sim = world.mobs.get().unwrap();
    let mut spikes = Spikes::load(root.path(), 0)?;
    let id = sim.allocate()?;
    let uuid = spikes.uuids[0];
    let pose = EntityPose { pos: [4.5, 100., 4.5], ..Default::default() };
    spikes.live[0] = Some(Crystal::from_spike_record(
        id, &EntityRecord::create("minecraft:end_crystal", uuid, pose)?,
    )?);
    *sim.spikes.lock().unwrap() = Some(spikes);
    let target = candidate(world.crystal(id).unwrap());
    let (_view, _) = world.watch(pose.chunk())?;
    let (_destination, _) = world.watch(ChunkPos::new(1, 0))?;
    world.access_data(target, move |fields| {
        fields.insert("ShowBottom", Tag::Byte(0));
        fields.insert("beam_target", Tag::IntArray(vec![12, 89, 15]));
        fields.insert("Invulnerable", Tag::Byte(1));
        fields.insert("CustomName", Tag::String("anchor".into()));
        fields.insert("UUID", Tag::IntArray(vec![1, 2, 3, 4]));
        let destination = EntityPose { pos: [20.5, 98., 4.5], ..pose };
        let record = EntityRecord::create(target.kind, uuid, destination)?;
        fields.insert("Pos", record.get("Pos").unwrap().clone());
        Ok(())
    })?;
    let current = world.crystal(id).unwrap();
    assert_eq!(current.uuid, uuid);
    assert_eq!(current.pose.pos, [20.5, 98., 4.5]);
    assert_eq!(current.beam, Some([12, 89, 15]));
    assert!(!current.showing_base);
    assert!(current.invulnerable);

    let saved_record = sim.spikes.lock().unwrap().as_ref().unwrap().record(0)?;
    saved::write_saved_in(root.path(), "rustolia", FILE, &saved_record)?;
    let loaded = Spikes::load(root.path(), 0)?;
    assert_eq!(loaded.uuids[0], uuid);
    let fields = loaded.edits[0].as_ref().unwrap();
    assert_eq!(fields.get("CustomName"), Some(&Tag::String("anchor".into())));
    let reloaded = Crystal::from_spike_record(id + 1, fields)?;
    assert_eq!(reloaded.pose, current.pose);
    assert_eq!(reloaded.beam, current.beam);
    assert_eq!(reloaded.showing_base, current.showing_base);
    assert_eq!(reloaded.invulnerable, current.invulnerable);
    assert!(sim.remove_crystal(id));
    let guard = sim.spikes.lock().unwrap();
    let spikes = guard.as_ref().unwrap();
    assert_eq!(spikes.destroyed, 1);
    assert!(spikes.edits[0].is_none());
    Ok(())
}

#[test]
fn generated_crystal_scoreboard_tags_are_live_during_prime_callback() -> io::Result<()> {
    use std::sync::OnceLock;

    let root = tempfile::tempdir()?;
    let access = Arc::new(OnceLock::<WorldAccess>::new());
    let callback_access = access.clone();
    let settings = PlaySettings {
        crystal_prime_events: Some(Arc::new(move |event| {
            let world = callback_access.get().unwrap();
            let (id, hash) = EventData::key(event.entity, event.uuid);
            let read = || world.plugin_scoreboard_tags(id, hash, None, true).ok().unwrap();
            let mut tags = EntityTags::read(&read());
            assert!(tags.names().is_empty());
            assert!(tags.add("primed"));
            let mut fields = Compound::new();
            tags.write(&mut fields);
            assert!(world.plugin_scoreboard_tags(id, hash, Some(fields), true).is_ok());
            assert_eq!(EntityTags::read(&read()).names(), ["primed"]);
            None
        })),
        ..Default::default()
    };
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::with_settings(root.path(), 0, registry, settings)?;
    let world = &server.world;
    assert!(access.set(world.access()).is_ok());
    let sim = world.mobs.clone();
    let crystal = {
        let sim = sim.get().unwrap();
        let mut spikes = Spikes::load(root.path(), 0)?;
        let pose = EntityPose { pos: [4.5, 100., 4.5], ..Default::default() };
        let record = EntityRecord::create("minecraft:end_crystal", spikes.uuids[0], pose)?;
        let crystal = Crystal::from_spike_record(sim.allocate()?, &record)?;
        spikes.live[0] = Some(crystal);
        *sim.spikes.lock().unwrap() = Some(spikes);
        crystal
    };
    let (_view, _) = world.watch(crystal.pose.chunk())?;
    world.call(crystal.pose.chunk(), move |chunks| {
        assert!(sim.get().unwrap().prime_crystal(chunks, crystal, None).is_none());
    })?;
    let target = candidate(crystal);
    let tags = world.access_data(target, |fields| Ok(EntityTags::read(fields)))?;
    assert_eq!(tags.names(), ["primed"]);
    Ok(())
}
