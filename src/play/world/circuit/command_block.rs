//! Region ticks sample power and enqueue work. Only the command worker may
//! wait for another owner, including when a chain crosses a region boundary.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::redstone::{direction, offset};

pub(super) const TILE: &str = "minecraft:command_block";
const REPEAT: &str = "minecraft:repeating_command_block";
const CHAIN: &str = "minecraft:chain_command_block";
const LIMIT: usize = 65_536;

pub(super) fn named(name: &str) -> bool {
    matches!(name, TILE | REPEAT | CHAIN)
}

pub(super) fn signal(fields: &Compound) -> u8 {
    match fields.get("SuccessCount") {
        Some(Tag::Int(n)) => (*n).clamp(0, 15) as u8,
        _ => 0,
    }
}

fn flag(fields: &Compound, key: &str) -> bool {
    matches!(fields.get(key), Some(Tag::Byte(1)))
}

#[derive(Default)]
pub(super) struct Devices {
    revision: Option<u64>,
    positions: Vec<Pos>,
    automatic: HashSet<Pos>,
    pending: HashSet<Pos>,
}

impl Devices {
    fn refresh(&mut self, published: &Snapshot) {
        if self.revision == Some(published.revision()) {
            return;
        }
        let restoring = self.revision.is_none();
        let data = published.read().unwrap();
        self.revision = Some(published.revision());
        self.positions.clear();
        for entry in data.block_entities().unwrap_or_default() {
            let Tag::Compound(fields) = entry else {
                continue;
            };
            if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == TILE) {
                continue;
            }
            if let (Some(&Tag::Int(x)), Some(&Tag::Int(y)), Some(&Tag::Int(z))) =
                (fields.get("x"), fields.get("y"), fields.get("z"))
            {
                let pos = [x, y, z];
                if chunk(pos) == data.pos() {
                    self.positions.push(pos);
                    if restoring && flag(fields, "auto") && fields.get("LastExecution").is_some() {
                        self.automatic.insert(pos);
                    }
                }
            }
        }
        self.positions.sort_unstable();
        self.positions.dedup();
        self.automatic
            .retain(|pos| self.positions.binary_search(pos).is_ok());
        self.pending
            .retain(|pos| self.positions.binary_search(pos).is_ok());
    }

    fn sample(&mut self, pos: Pos, mode: &str, fields: &Compound, powered: bool) {
        let auto = flag(fields, "auto");
        let rising_auto = if auto {
            self.automatic.insert(pos)
        } else {
            self.automatic.remove(&pos);
            false
        };
        let rising_power = powered && !flag(fields, "powered");
        match mode {
            TILE if rising_auto || (!auto && rising_power) => {
                self.pending.insert(pos);
            }
            REPEAT if auto || powered => {
                self.pending.insert(pos);
            }
            TILE => {}
            _ => {
                self.pending.remove(&pos);
            }
        }
    }
}

pub(super) struct Invocation {
    pos: Pos,
    id: u32,
    snapshot: Weak<Snapshot>,
    input: String,
    name: String,
    next: Pos,
    tick: i64,
}

impl Invocation {
    // Queue entries can outlive an operator edit or removal. Inspect only
    // the published snapshot here, and revalidate on the owner at commit.
    fn current(&self, sim: &Simulation) -> bool {
        let Some(snapshot) = self.snapshot.upgrade() else {
            return false;
        };
        let data = snapshot.read().unwrap();
        let [x, y, z] = self.pos;
        data.block(x, y, z)
            .and_then(|state| sim.registry.block_id(state))
            == Some(self.id)
            && data
                .tile_record(self.pos, TILE)
                .is_ok_and(|fields| self.matches(fields))
    }

    fn matches(&self, fields: &Compound) -> bool {
        matches!(fields.get("Command"), Some(Tag::String(s)) if *s == self.input.as_str())
    }
}

fn condition(
    pos: Pos,
    facing: usize,
    conditional: bool,
    read: impl FnOnce(Pos) -> Option<u8>,
) -> bool {
    !conditional || read(offset(pos, facing ^ 1)).is_some_and(|success| success > 0)
}

fn active(mode: &str, fields: &Compound, enabled: bool) -> bool {
    enabled && (mode == TILE || flag(fields, "auto") || flag(fields, "powered"))
}

fn record_execution(fields: &mut Compound, tick: i64) -> bool {
    if fields.get("UpdateLastExecution") == Some(&Tag::Byte(0)) {
        fields.remove("LastExecution");
    } else if fields.get("LastExecution") == Some(&Tag::Long(tick)) {
        return false;
    } else {
        fields.insert("LastExecution", Tag::Long(tick));
    }
    true
}

fn record_result(fields: &mut Compound, result: io::Result<String>, feedback: bool) {
    let success = result.is_ok();
    fields.insert("SuccessCount", Tag::Int(i32::from(success)));
    fields.remove("LastOutput");
    if fields.get("TrackOutput") != Some(&Tag::Byte(0)) && (!success || feedback) {
        let output = result.unwrap_or_else(|err| err.to_string());
        let tag = Tag::String(output.into());
        if crate::nbt::write_network(&tag).is_ok() {
            fields.insert("LastOutput", tag);
        }
    }
}

impl Simulation {
    fn command_fields(&self, chunks: &Chunks, pos: Pos) -> Option<Compound> {
        let loaded = chunks.get(&chunk(pos))?;
        if !loaded.editable || !self.allows_chunk(loaded) || loaded.writing.strong_count() != 0 {
            return None;
        }
        loaded
            .chunk
            .read()
            .unwrap()
            .tile_record(pos, TILE)
            .ok()
            .cloned()
    }

    fn store_command(&self, chunks: &mut Chunks, pos: Pos, fields: Compound) -> Option<()> {
        let loaded = chunks.get_mut(&chunk(pos))?;
        let changed = {
            let mut data = loaded.chunk.write().unwrap();
            let old = data.tile_record(pos, TILE).ok()?;
            if old == &fields {
                return Some(());
            }
            let changed = signal(old) != signal(&fields);
            Arc::make_mut(&mut data)
                .replace_tile_record(pos, TILE, fields)
                .ok()?;
            changed
        };
        if changed {
            loaded.container_changed(pos);
        }
        self.dirty.mark(chunk(pos), loaded);
        Some(())
    }

    pub(super) fn sample_command(&self, chunks: &mut Chunks, pos: Pos) {
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
        else {
            return;
        };
        if !named(&state.name) {
            return;
        }
        let Some(mut fields) = self.command_fields(chunks, pos) else {
            return;
        };
        // A missing neighbor is not a falling edge.
        let powered = self
            .supply_at(chunks, pos)
            .unwrap_or_else(|| flag(&fields, "powered"));
        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
        loaded
            .circuit
            .commands
            .sample(pos, &state.name, &fields, powered);
        if powered != flag(&fields, "powered") {
            fields.insert("powered", Tag::Byte(i8::from(powered)));
            self.store_command(chunks, pos, fields);
        }
    }

    pub(super) fn tick_commands(&self, chunks: &mut Chunks, keys: &[ChunkPos]) {
        let mut positions = Vec::new();
        for key in keys {
            let Some(loaded) = chunks.get_mut(key) else {
                continue;
            };
            let devices = &mut loaded.circuit.commands;
            devices.refresh(&loaded.chunk);
            positions.extend_from_slice(&devices.positions);
        }
        if positions.is_empty() {
            return;
        }
        let Some(time) = &self.time else { return };
        let tick = time.game_time();
        let enabled = time.rules().command_blocks_work;
        positions.sort_unstable();
        for pos in positions {
            let due = chunks
                .get_mut(&chunk(pos))
                .unwrap()
                .circuit
                .commands
                .pending
                .remove(&pos);
            self.sample_command(chunks, pos);
            if due && let Some(job) = self.prepare_command(chunks, pos, tick, false, enabled) {
                let mut queue = self.commands.lock().unwrap();
                if queue.len() < ticks::MAX_TICKS {
                    queue.push(job);
                } else {
                    // Retry next tick without making the owner wait for worker capacity.
                    chunks
                        .get_mut(&chunk(pos))
                        .unwrap()
                        .circuit
                        .commands
                        .pending
                        .insert(pos);
                }
            }
        }
    }

    fn prepare_command(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        tick: i64,
        chain: bool,
        enabled: bool,
    ) -> Option<Invocation> {
        let id = self.read(chunks, pos)?;
        let state = self.registry.block_state(id)?;
        if !named(&state.name) || chain != (state.name == CHAIN) {
            return None;
        }
        let mut fields = self.command_fields(chunks, pos)?;
        if !active(&state.name, &fields, enabled) {
            return None;
        }
        let facing = direction(state);
        let conditional = state
            .pairs()
            .any(|(k, v)| k == "conditional" && v == "true");
        let met = condition(pos, facing, conditional, |behind| {
            let prior = self.registry.block_state(self.read(chunks, behind)?)?;
            if !named(&prior.name) {
                return None;
            }
            Some(signal(&self.command_fields(chunks, behind)?))
        });
        fields.insert("conditionMet", Tag::Byte(i8::from(met)));
        if !met {
            fields.insert("SuccessCount", Tag::Int(0));
            self.store_command(chunks, pos, fields)?;
            return None;
        }
        if !record_execution(&mut fields, tick) {
            return None;
        }
        let input = match fields.get("Command") {
            Some(Tag::String(s)) => s.to_string_lossy().to_string(),
            _ => String::new(),
        };
        let name = fields
            .get("CustomName")
            .and_then(|tag| crate::chat::ComponentSerialization::from_nbt(tag).ok())
            .map_or_else(|| "@".to_owned(), |name| name.get_string());
        self.store_command(chunks, pos, fields)?;
        Some(Invocation {
            pos,
            id,
            input,
            name,
            tick,
            snapshot: Arc::downgrade(&chunks[&chunk(pos)].chunk),
            next: offset(pos, facing),
        })
    }

    fn complete_command(
        &self,
        chunks: &mut Chunks,
        job: Invocation,
        result: io::Result<String>,
        feedback: bool,
    ) -> Option<Pos> {
        let pos = job.pos;
        if self.read(chunks, pos)? != job.id
            || !Arc::ptr_eq(&job.snapshot.upgrade()?, &chunks[&chunk(pos)].chunk)
        {
            return None;
        }
        let mut fields = self.command_fields(chunks, pos)?;
        if !job.matches(&fields) {
            return None;
        }
        record_result(&mut fields, result, feedback);
        self.store_command(chunks, pos, fields)?;
        // If the neighbor belongs to another owner, let that owner inspect it.
        if let Some(id) = self.read(chunks, job.next) {
            return (self.registry.block_state(id)?.name == CHAIN).then_some(job.next);
        }
        let live = self.owner.upgrade()?;
        let key = chunk(job.next);
        (!live.owns(key) && live.ticket_level(key) <= crate::ticket::FULL_CHUNK_LEVEL)
            .then_some(job.next)
    }
}

fn follow(visited: &mut HashSet<Pos>, pos: Pos, limit: usize) -> bool {
    visited.len() < limit.min(LIMIT) && visited.insert(pos)
}

impl World {
    pub(in crate::play) fn run_block_commands(
        &self,
        time: &time::Time,
        mut execute: impl FnMut(Pos, &str, &str) -> io::Result<String>,
    ) {
        let Some(sim) = self.circuit.get() else {
            return;
        };
        let jobs = std::mem::take(&mut *sim.commands.lock().unwrap());
        let mode = RequestMode::FullColumn(crate::queue::Priority::Normal);
        for mut job in jobs {
            let mut visited = HashSet::new();
            let tick = job.tick;
            let limit = time.rules().max_command_sequence_length as usize;
            loop {
                let rules = time.rules();
                if !rules.command_blocks_work || self.live.is_stopped() || !job.current(sim) {
                    break;
                }
                let result = if job.input.is_empty() {
                    Err(io::Error::other("Empty command"))
                } else {
                    execute(job.pos, &job.input, &job.name)
                };
                let circuits = self.circuit.clone();
                let Ok(Some(next)) = self.dispatch(chunk(job.pos), mode, move |chunks| {
                    circuits.get()?.complete_command(
                        chunks,
                        job,
                        result,
                        rules.send_command_feedback,
                    )
                }) else {
                    break;
                };
                if !follow(&mut visited, next, limit) {
                    break;
                }
                let circuits = self.circuit.clone();
                let Ok(Some(follower)) = self.dispatch(chunk(next), mode, move |chunks| {
                    let sim = circuits.get()?;
                    sim.sample_command(chunks, next);
                    sim.prepare_command(
                        chunks,
                        next,
                        tick,
                        true,
                        sim.time.as_ref()?.rules().command_blocks_work,
                    )
                }) else {
                    break;
                };
                job = follower;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: Pos = [10, 64, 10];

    #[test]
    fn impulse_latches_short_pulses_and_auto_transitions() {
        let mut devices = Devices::default();
        let mut fields = Compound::new();
        let mut sample = |power: bool, auto: bool| {
            fields.insert("auto", Tag::Byte(i8::from(auto)));
            devices.sample(ORIGIN, TILE, &fields, power);
            fields.insert("powered", Tag::Byte(i8::from(power)));
            devices.pending.remove(&ORIGIN)
        };
        assert!(!sample(false, false));
        assert!(sample(true, false));
        assert!(!sample(true, false));
        assert!(!sample(false, false));
        assert!(sample(true, false));
        assert!(sample(true, true));
        assert!(!sample(false, true));
        assert!(!sample(true, true));
        assert!(!sample(true, false));
        assert!(sample(true, true));
    }

    #[test]
    fn conditional_reads_only_the_block_behind_its_own_facing() {
        assert!(condition(ORIGIN, 5, false, |_| panic!()));
        assert!(condition(ORIGIN, 5, true, |pos| {
            assert_eq!(pos, [9, 64, 10]);
            Some(1)
        }));
        assert!(!condition(ORIGIN, 1, true, |pos| {
            assert_eq!(pos, [10, 63, 10]);
            Some(0)
        }));
        assert!(!condition(ORIGIN, 3, true, |_| None));
    }

    #[test]
    fn chain_turns_in_order_and_stops_at_cycle_or_limit() {
        let mut seen = HashSet::new();
        let mut pos = ORIGIN;
        let mut path = Vec::new();
        for facing in [5, 3, 4, 2, 5, 3] {
            pos = offset(pos, facing);
            if !follow(&mut seen, pos, LIMIT) {
                break;
            }
            path.push(pos);
        }
        assert_eq!(path, [[11, 64, 10], [11, 64, 11], [10, 64, 11], ORIGIN]);
        assert!(!follow(&mut seen, [12, 64, 10], 4));
        assert!(!follow(&mut HashSet::new(), ORIGIN, 0));
        let mut devices = Devices::default();
        let mut fields = Compound::new();
        assert!(!active(CHAIN, &fields, true));
        fields.insert("auto", Tag::Byte(1));
        devices.sample(ORIGIN, CHAIN, &fields, true);
        assert!(devices.pending.is_empty());
        assert!(active(CHAIN, &fields, true));
    }

    #[test]
    fn repeating_requires_power_or_auto_and_enabled_rule() {
        let mut fields = Compound::new();
        let mut devices = Devices::default();
        assert!(!active(REPEAT, &fields, true));
        fields.insert("powered", Tag::Byte(1));
        for tick in 1..=3 {
            devices.sample(ORIGIN, REPEAT, &fields, true);
            assert!(devices.pending.remove(&ORIGIN));
            assert!(active(REPEAT, &fields, true));
            assert!(record_execution(&mut fields, tick));
            assert!(!record_execution(&mut fields, tick));
        }
        fields.insert("powered", Tag::Byte(0));
        fields.insert("auto", Tag::Byte(1));
        assert!(active(REPEAT, &fields, true));
        assert!(!active(REPEAT, &fields, false));
        fields.insert("UpdateLastExecution", Tag::Byte(0));
        assert!(record_execution(&mut fields, 3));
        assert!(fields.get("LastExecution").is_none());
    }

    #[test]
    fn result_updates_success_and_respects_feedback_and_tracking() {
        let mut fields = Compound::new();
        record_result(&mut fields, Ok("done".into()), true);
        assert_eq!(signal(&fields), 1);
        assert_eq!(fields.get("LastOutput"), Some(&Tag::String("done".into())));
        record_result(&mut fields, Ok("hidden".into()), false);
        assert!(fields.get("LastOutput").is_none());
        record_result(&mut fields, Err(io::Error::other("failed")), false);
        assert_eq!(signal(&fields), 0);
        assert_eq!(
            fields.get("LastOutput"),
            Some(&Tag::String("failed".into()))
        );
        fields.insert("TrackOutput", Tag::Byte(0));
        record_result(&mut fields, Ok("hidden".into()), true);
        assert!(fields.get("LastOutput").is_none());
    }

    #[test]
    fn comparator_clamps_success_count() {
        let mut fields = Compound::new();
        assert_eq!(signal(&fields), 0);
        for (count, expected) in [(-1, 0), (0, 0), (6, 6), (15, 15), (99, 15)] {
            fields.insert("SuccessCount", Tag::Int(count));
            assert_eq!(signal(&fields), expected);
        }
    }
}
