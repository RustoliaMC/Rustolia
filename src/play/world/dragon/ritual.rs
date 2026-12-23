//! EnderDragonFight.tryRespawn and DragonRespawnStage. The center owner
//! advances the animation. A connection supplies the windows and durable
//! transactions needed to unlight the podium or rebuild a distant spike.
use super::*;
type Pos = [i32; 3];
type Id = [u8; 16];
const BEAM: Pos = [0, 128, 0];
const MARKER: &str = "rustolia:respawn";

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Start,
    Prepare,
    Pillars,
    Dragon,
    End,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Prepare => "preparing_to_summon_pillars",
            Self::Pillars => "summoning_pillars",
            Self::Dragon => "summoning_dragon",
            Self::End => "end",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Work {
    Begin,
    Spike(usize),
    Finish,
    Abort,
}

#[derive(Clone)]
pub(super) struct Sequence {
    stage: Stage,
    time: i32,
    ids: Vec<Id>,
    entities: Vec<i32>,
    work: Option<Work>,
}

impl Sequence {
    fn advance(&mut self, next: Stage) {
        self.stage = next;
        self.time = 0;
    }
}

#[derive(Default)]
struct State {
    anchor: Option<Pos>,
    sequence: Option<Sequence>,
}
#[derive(Default)]
pub(super) struct Ritual(Mutex<State>);

/// Java saves active respawn stages without the native recovery marker.
pub(super) fn recognized(root: Option<&Compound>, data: &Compound) -> bool {
    if data.get("respawn_stage").is_some() || root.is_some_and(|doc| doc.get(MARKER).is_some()) {
        return matches!(data.get("dragon_killed"), Some(Tag::Byte(1)))
            && matches!(data.get("needs_state_scanning"), Some(Tag::Byte(0)))
            && root.is_some_and(|doc| doc.get(ENTITY).is_none())
            && data.get("exit_portal_location").is_some()
            && matches!(restore(root), Ok(Some(_)));
    }
    // Completion and abort clear the stage and timer, not the references.
    // Validate the saved UUIDs without arming them as participants.
    matches!(data.get("respawn_time"), None | Some(Tag::Int(0))) && crystal_ids(data).is_ok()
}

fn crystal_ids(data: &Compound) -> io::Result<Vec<Id>> {
    let bad = || invalid("invalid dragon respawn crystals");
    let refs = match data.get("respawn_crystals") {
        None => return Ok(Vec::new()),
        Some(Tag::List(refs)) => refs,
        _ => return Err(bad()),
    };
    refs.iter()
        .map(|tag| {
            let Tag::IntArray(v) = tag else {
                return Err(bad());
            };
            let ints: [i32; 4] = v.as_slice().try_into().map_err(|_| bad())?;
            Ok(ints
                .map(i32::to_be_bytes)
                .as_flattened()
                .try_into()
                .unwrap())
        })
        .collect()
}

pub(super) fn restore(root: Option<&Compound>) -> io::Result<Option<Sequence>> {
    let Some(root) = root else {
        return Ok(None);
    };
    let data = saved::data(root)?;
    let mark = match root.get(MARKER) {
        None if data.get("respawn_stage").is_some() => &Tag::Byte(1),
        None => return Ok(None),
        Some(mark) => mark,
    };
    let bad = || invalid("invalid dragon respawn data");
    let work = match mark {
        Tag::Byte(1) => Work::Begin,
        Tag::Byte(2) => Work::Abort,
        _ => return Err(bad()),
    };
    let Some(Tag::String(name)) = data.get("respawn_stage") else {
        return Err(bad());
    };
    let time = match data.get("respawn_time") {
        None => 0,
        Some(&Tag::Int(time)) => time,
        _ => return Err(bad()),
    };
    let stage = [
        Stage::Start,
        Stage::Prepare,
        Stage::Pillars,
        Stage::Dragon,
        Stage::End,
    ]
    .into_iter()
    .find(|s| *name == s.name())
    .ok_or_else(bad)?;
    let last = match stage {
        Stage::Start => 0,
        Stage::Pillars => 400,
        Stage::End => i32::MAX,
        _ => 100,
    };
    if !(0..=last).contains(&time) {
        return Err(bad());
    }
    let ids = crystal_ids(data)?;
    // Paper permits starting with an empty list. Its transient permission is
    // not saved, so the first tick after reload aborts an empty ritual.
    let work = if ids.is_empty() { Work::Abort } else { work };
    Ok(Some(Sequence {
        stage,
        time,
        ids,
        entities: Vec::new(),
        work: Some(work),
    }))
}

impl Ritual {
    pub(super) fn arm(&self, pos: Pos, sequence: Option<Sequence>) {
        *self.0.lock().unwrap() = State {
            anchor: Some(pos),
            sequence,
        };
    }

    pub(super) fn plugin_state(&self) -> (&'static str, Vec<i32>) {
        self.0.lock().unwrap().sequence.as_ref().map_or(("none", Vec::new()), |sequence| {
            (sequence.stage.name(), sequence.entities.clone())
        })
    }

    pub(super) fn active(&self) -> bool {
        self.0.lock().unwrap().sequence.is_some()
    }
    pub(super) fn pending(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .sequence
            .as_ref()
            .is_some_and(|s| s.work.is_some())
    }
    pub(super) fn destroyed(&self, id: i32) -> bool {
        let mut state = self.0.lock().unwrap();
        let Some(s) = &mut state.sequence else {
            return false;
        };
        if s.entities.contains(&id) {
            s.work = Some(Work::Abort);
        }
        true
    }

    pub(super) fn store(&self, root: &mut Compound, killed: bool) {
        let state = self.0.lock().unwrap();
        let Some(Tag::Compound(data)) = root.get_mut("data") else {
            return;
        };
        if let Some(s) = state.sequence.as_ref().filter(|_| killed) {
            data.insert("respawn_stage", Tag::String(s.stage.name().into()));
            data.insert("respawn_time", Tag::Int(s.time));
            data.insert(
                "respawn_crystals",
                Tag::List(
                    s.ids
                        .iter()
                        .map(|id| {
                            Tag::IntArray(
                                id.as_chunks::<4>()
                                    .0
                                    .iter()
                                    .copied()
                                    .map(i32::from_be_bytes)
                                    .collect(),
                            )
                        })
                        .collect(),
                ),
            );
            root.insert(
                MARKER,
                Tag::Byte(if s.work == Some(Work::Abort) { 2 } else { 1 }),
            );
        } else {
            data.remove("respawn_stage");
            data.insert("respawn_time", Tag::Int(0));
            root.remove(MARKER);
        }
    }

    pub(super) fn tick(&self, chunks: &Chunks, sim: &mobs::Simulation) {
        let mut state = self.0.lock().unwrap();
        let Some(s) = state.sequence.as_mut().filter(|s| s.work.is_none()) else {
            return;
        };
        let time = s.time;

        let mut beam = None;
        let mut roar = false;
        match s.stage {
            Stage::Start => {
                beam = Some(BEAM);
                s.advance(Stage::Prepare);
            }
            Stage::Prepare if time == 100 => s.advance(Stage::Pillars),
            Stage::Prepare => {
                roar = matches!(time, 0 | 50..=52 | 95..);
                s.time += 1;
            }
            Stage::Pillars if time == 400 => s.advance(Stage::Dragon),
            Stage::Pillars => {
                let index = (time / 40) as usize;
                if time % 40 == 39 {
                    s.work = Some(Work::Spike(index));
                    return;
                }
                if time % 40 == 0 {
                    beam = sim.respawn_spikes().map(|spikes| spikes[index]);
                }
                s.time += 1;
            }
            // setRespawnStage(END) normally clears the stage immediately.
            // A literal "end" in the codec has an empty tick method.
            Stage::End => s.time = time.wrapping_add(1),
            Stage::Dragon if time == 100 => s.work = Some(Work::Finish),
            Stage::Dragon => {
                if time == 0 {
                    beam = Some(BEAM);
                }
                roar = matches!(time, 1..=4 | 80..);
                s.time += 1;
            }
        }
        let ids = beam.map(|p| (s.ids.clone(), p));
        drop(state);
        if let Some((ids, beam)) = ids {
            sim.set_respawn_beams(&ids, Some(beam));
        }
        if roar {
            chunks[&CENTER].effects.level_event(BEAM, 3001);
        }
    }
}

fn near_podium([cx, h, cz]: Pos, [x, y, z]: Pos) -> bool {
    let dx = x.abs_diff(cx);
    let dz = z.abs_diff(cz);
    (h..=h + 1).contains(&y) && (dx <= 1 && dz <= 4 || dz <= 1 && dx <= 4)
}

impl mobs::Simulation {
    pub(in crate::play::world) fn try_respawn_dragon(&self, [x, y, z]: Pos) {
        let Some(runtime) = self.dragon.upgrade() else {
            return;
        };
        let mut state = runtime.ritual.0.lock().unwrap();
        let Some([cx, h, cz]) = state.anchor else {
            return;
        };
        if state.sequence.is_some()
            || !near_podium([cx, h, cz], [x, y, z])
            || !self.owner.upgrade().is_some_and(|live| live.owns(CENTER))
        {
            return;
        }
        let crystals = self.all_crystals();
        let mut ids = Vec::new();
        let mut entities = Vec::new();
        // Direction.Plane.HORIZONTAL order. A crystal is two blocks wide.
        for [x, z] in [[0, -3], [3, 0], [0, 3], [-3, 0]] {
            let min = [cx + x, h + 1, cz + z].map(f64::from);
            let n = ids.len();
            for crystal in &crystals {
                let b = crystal.bounds();
                if (0..3).all(|i| min[i] < b.max[i] && min[i] + 1. > b.min[i]) {
                    ids.push(crystal.uuid);
                    entities.push(crystal.id);
                }
            }
            if ids.len() == n {
                return;
            }
        }
        state.sequence = Some(Sequence {
            stage: Stage::Start,
            time: 0,
            ids,
            entities,
            work: Some(Work::Begin),
        });
    }
}

impl mobs::Simulation {
    pub(in crate::play::world) fn rebuilding_spike(&self, index: usize) -> bool {
        self.dragon.upgrade().is_some_and(|runtime| {
            runtime
                .ritual
                .0
                .lock()
                .unwrap()
                .sequence
                .as_ref()
                .is_some_and(|s| s.work == Some(Work::Spike(index)))
        })
    }
}

impl World {
    /// Just after a restart, reconstruct transient IDs and beams. The fight
    /// file refers to crystals by UUID, never by a previous login's live ID.
    fn prepare_ritual(&self, anchor: Pos, start: bool) -> io::Result<()> {
        let Some(sim) = self.mobs.get() else {
            return Ok(());
        };
        if sim.respawn_spikes().is_none() {
            let mut columns = vec![(CENTER, crate::ticket::FULL_CHUNK_LEVEL)];
            for [x, z] in crate::terrain::SPIKE_CENTERS {
                let cell = (
                    ChunkPos::new(x >> 4, z >> 4),
                    crate::ticket::FULL_CHUNK_LEVEL,
                );
                if !columns.contains(&cell) {
                    columns.push(cell);
                }
            }
            self.activate_crystals(&self.portal_columns(CENTER, columns)?)?;
        }
        if start && !self.respawn_podium(anchor, false)? {
            return Ok(());
        }
        let runtime = self.dragon.clone();
        let residents = self.mobs.clone();
        self.call(CENTER, move |_| {
            let Some(sim) = residents.get() else {
                return;
            };
            let Some(points) = sim.respawn_spikes() else {
                return;
            };
            let crystals = sim.all_crystals();
            let mut state = runtime.ritual.0.lock().unwrap();
            let Some(s) = state
                .sequence
                .as_mut()
                .filter(|p| p.work == Some(Work::Begin))
            else {
                return;
            };
            s.entities = crystals
                .iter()
                .filter(|c| s.ids.contains(&c.uuid))
                .map(|c| c.id)
                .collect();
            if s.entities.is_empty() {
                s.work = Some(Work::Abort);
                return;
            }
            s.ids.retain(|id| crystals.iter().any(|c| &c.uuid == id));
            if s.stage == Stage::End {
                s.work = None;
                return;
            }
            let completed = match s.stage {
                Stage::Pillars => s.time as usize / 40,
                Stage::Dragon => 10,
                _ => 0,
            };
            let beam = match s.stage {
                Stage::Start => None,
                Stage::Pillars if s.time > 0 => Some(points[(s.time as usize - 1) / 40]),
                Stage::Dragon if s.time == 0 => Some(points[9]),
                _ => Some(BEAM),
            };
            let ids = s.ids.clone();
            s.work = None;
            drop(state);
            sim.restore_spike_crystals(completed);
            sim.set_respawn_beams(&ids, beam);
        })
    }

    /// Only the connection thread takes the durable fight guard. The owner
    /// pauses at the current tick while a terrain transaction is outstanding.
    pub(super) fn drive_ritual(&self) -> io::Result<()> {
        let Ok(mut guard) = self.dragon_fight.try_lock() else {
            return Ok(());
        };
        let Some(fight) = guard.as_mut().filter(|f| f.killed) else {
            return Ok(());
        };
        let Some(anchor) = fight.location else {
            return Ok(());
        };
        let Some(request) = self.dragon.ritual.0.lock().unwrap().sequence.clone() else {
            return Ok(());
        };
        let Some(work) = request.work else {
            return Ok(());
        };
        let Some(sim) = self.mobs.get() else {
            return Ok(());
        };
        let _window = self.window(CENTER, None)?;
        match work {
            Work::Begin => {
                sim.save_placed_crystals(self.save.root())?;
                self.prepare_ritual(anchor, request.stage == Stage::Start)?;
            }
            Work::Spike(index) => {
                let Some(spikes) = sim.respawn_spikes() else {
                    return Ok(());
                };
                if !self.rebuild_spike(spikes[index])? {
                    return Ok(());
                }
                self.save_spike_crystals()?;
                let mut state = self.dragon.ritual.0.lock().unwrap();
                if let Some(s) = state.sequence.as_mut().filter(|s| s.work == Some(work)) {
                    s.time += 1;
                    s.work = None;
                }
            }
            Work::Abort => {
                if !self.respawn_podium(anchor, true)? {
                    return Ok(());
                }
                let residents = self.mobs.clone();
                self.call(CENTER, move |_| {
                    if let Some(sim) = residents.get() {
                        sim.reset_spike_crystals();
                    }
                })?;
                sim.save_placed_crystals(self.save.root())?;
                self.dragon.ritual.arm(anchor, None);
            }
            Work::Finish => {
                let actor = Actor::load(self, fight)?;
                let runtime = self.dragon.clone();
                let live = self.live.clone();
                let residents = self.mobs.clone();
                let ground = self.ground.clone();
                let liquid = self.liquid.clone();
                let result = self.call(CENTER, move |chunks| {
                    let (Some(sim), Some(ground)) = (residents.get(), ground.get()) else {
                        return None;
                    };
                    let mut state = runtime.ritual.0.lock().unwrap();
                    if !state
                        .sequence
                        .as_ref()
                        .is_some_and(|s| s.work == Some(work))
                    {
                        return None;
                    }
                    if !grid(CENTER).all(|c| live.owns(c) && chunks.contains_key(&c)) {
                        return None;
                    }
                    *state = State::default();
                    drop(state);
                    sim.reset_spike_crystals();
                    sim.set_respawn_beams(&request.ids, None);
                    *runtime.actor.lock().unwrap() = Some(actor);
                    sim.players.summoned(&live, "minecraft:ender_dragon", None);
                    Some(sim.consume_crystals(&request.ids, chunks, ground, liquid.get()))
                })?;
                let Some(outcome) = result else {
                    return Ok(());
                };
                fight.killed = false;
                let entity = self
                    .dragon
                    .actor
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(Actor::record)
                    .transpose()?;
                sim.save_placed_crystals(self.save.root())?;
                fight.write(self, entity)?;
                return outcome;
            }
        }
        fight.write(self, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(killed: bool, stage: Option<(&str, i32)>) -> Compound {
        let mut data: Compound = [
            ("needs_state_scanning", Tag::Byte(0)),
            ("dragon_killed", Tag::Byte(killed.into())),
            ("previously_killed", Tag::Byte(1)),
            ("dragon_uuid", Tag::IntArray(vec![1, 2, 3, 4])),
            ("exit_portal_location", Tag::IntArray(vec![0, 64, 0])),
            ("respawn_time", Tag::Int(0)),
            (
                "respawn_crystals",
                Tag::List((1..=4).map(|i| Tag::IntArray(vec![5, 6, 7, i])).collect()),
            ),
        ]
        .into_iter()
        .collect();
        if let Some((name, time)) = stage {
            data.insert("respawn_stage", Tag::String(name.into()));
            data.insert("respawn_time", Tag::Int(time));
        }
        [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("data", Tag::Compound(data)),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn crystal_range_follows_a_recovered_off_center_fountain() {
        let at = [-14, 72, 3];
        for pos in [[-14, 73, 0], [-11, 72, 3], [-14, 73, 6], [-17, 73, 3]] {
            assert!(near_podium(at, pos));
        }
        for pos in [[0, 73, 3], [-14, 74, 0], [-12, 72, 5]] {
            assert!(!near_podium(at, pos));
        }
    }

    #[test]
    fn canvas_active_ritual_keeps_previous_dragon_and_stage() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        for (name, time) in [
            ("start", 0),
            ("preparing_to_summon_pillars", 100),
            ("summoning_pillars", 159),
            ("summoning_pillars", 400),
            ("summoning_dragon", 100),
            ("end", 0),
        ] {
            let root = canvas(true, Some((name, time)));
            saved::write_saved(world.save.root(), FILE, &root)?;
            let mut fight = Fight::open(Some(&root), 9).unwrap();
            assert!(fight.external_uuid().is_none());
            let sequence = restore(Some(&root))?.unwrap();
            assert_eq!(
                (sequence.stage.name(), sequence.time, sequence.ids.len()),
                (name, time, 4)
            );
            world
                .dragon
                .ritual
                .arm(fight.location.unwrap(), Some(sequence));
            fight.write(&world, None)?;
            let next = saved::read_saved(world.save.root(), FILE)?.unwrap();
            for key in [
                "dragon_uuid",
                "respawn_crystals",
                "respawn_stage",
                "respawn_time",
            ] {
                assert_eq!(saved::data(&next)?.get(key), saved::data(&root)?.get(key));
            }
            assert!(Fight::open(Some(&next), 9).is_some());
        }
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn canvas_completed_and_aborted_ritual_crystals_stay_inactive() -> io::Result<()> {
        for killed in [false, true] {
            let root = canvas(killed, None);
            let fight = Fight::open(Some(&root), 9).unwrap();
            assert_eq!(fight.killed, killed);
            assert_eq!(fight.external_uuid().is_some(), !killed);
            let ritual = Ritual::default();
            ritual.arm(fight.location.unwrap(), restore(Some(&root))?);
            assert!(!ritual.active() && !ritual.pending() && !ritual.destroyed(1));
            let mut next = fight.store(Some(&root));
            ritual.store(&mut next, killed);
            assert_eq!(
                saved::data(&next)?.get("respawn_crystals"),
                saved::data(&root)?.get("respawn_crystals")
            );
            assert!(restore(Some(&next))?.is_none());
            assert!(Fight::open(Some(&next), 9).is_some());
        }
        Ok(())
    }

    #[test]
    fn canvas_empty_ritual_defaults_to_abort_on_reload() -> io::Result<()> {
        let mut root = canvas(true, Some(("start", 0)));
        let Some(Tag::Compound(data)) = root.get_mut("data") else {
            unreachable!()
        };
        data.remove("respawn_time");
        data.remove("respawn_crystals");
        data.remove("dragon_uuid");
        assert!(Fight::open(Some(&root), 9).is_some());
        let sequence = restore(Some(&root))?.unwrap();
        assert!(sequence.ids.is_empty() && sequence.work == Some(Work::Abort));
        Ok(())
    }

    #[test]
    fn malformed_crystal_references_and_invalid_stages_are_rejected() {
        for stage in [None, Some(("start", 0))] {
            let mut root = canvas(true, stage);
            let Some(Tag::Compound(data)) = root.get_mut("data") else {
                unreachable!()
            };
            data.insert(
                "respawn_crystals",
                Tag::List(vec![Tag::IntArray(vec![1, 2, 3])]),
            );
            assert!(Fight::open(Some(&root), 9).is_none());
        }
        for stage in [("unknown", 0), ("summoning_pillars", 401)] {
            assert!(Fight::open(Some(&canvas(true, Some(stage))), 9).is_none());
        }
    }
}
