//! Region ticks sample power and enqueue work. Only the command worker may
//! wait for another owner, including when a chain crosses a region boundary.
use super::*;
use crate::commands::Command;
use crate::gamerules::GameRules;
use crate::nbt::{Compound, Tag};
use crate::redstone::{direction, offset};

pub(super) const TILE: &str = "minecraft:command_block";
const REPEAT: &str = "minecraft:repeating_command_block";
const CHAIN: &str = "minecraft:chain_command_block";

pub(super) fn scheduled(name: &str) -> bool {
    matches!(name, TILE | REPEAT)
}

pub(super) fn named(name: &str) -> bool {
    scheduled(name) || name == CHAIN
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
    }

    fn sample(&mut self, pos: Pos, mode: &str, fields: &Compound, powered: bool) -> bool {
        let auto = flag(fields, "auto");
        let rising_auto = if auto {
            self.automatic.insert(pos)
        } else {
            self.automatic.remove(&pos);
            false
        };
        let rising_power = powered && !flag(fields, "powered");
        match mode {
            TILE => (rising_auto && !flag(fields, "powered")) || (!auto && rising_power),
            REPEAT => auto || powered,
            _ => false,
        }
    }
}

// A disabled or failed conditional link still redirects the chain along
// its own facing. Only the worker follows it, outside the region lock.
enum Step {
    Run(Invocation),
    Skip(Link),
}

#[derive(Clone, Copy)]
struct Link {
    from: Pos,
    success: u8,
    next: Pos,
}

pub(super) struct Invocation {
    pos: Pos,
    id: u32,
    snapshot: Weak<Snapshot>,
    input: String,
    name: String,
    next: Pos,
    facing: usize,
    tick: i64,
}

impl Invocation {
    // The shared console callback already supplies this world's block
    // center and level-2 permissions. Its default yaw is south. Preserve
    // the source yaw for redirects and resolve local position arguments
    // before dispatch without touching selectors, messages or SNBT.
    fn oriented_input(&self) -> std::borrow::Cow<'_, str> {
        let body = self
            .input
            .trim_start_matches('/')
            .trim_start_matches("minecraft:");
        let yaw = match self.facing {
            2 => 180.,
            4 => 90.,
            5 => -90.,
            _ => 0.,
        };
        if let Some(args) = body.strip_prefix("execute ")
            && yaw != 0.
        {
            return format!("execute rotated {yaw} 0 {args}").into();
        }
        if let Some(command) = local_position(body, self.pos, yaw) {
            return command.into();
        }
        body.into()
    }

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
        match fields.get("Command") {
            Some(Tag::String(s)) => *s == self.input.as_str(),
            _ => self.input.is_empty(),
        }
    }
}

fn local_position(input: &str, pos: Pos, yaw: f32) -> Option<String> {
    let (root, args) = input.split_once(' ')?;
    let coords = match root {
        "setblock" => args,
        "summon" | "particle" => args.split_once(' ')?.1,
        _ => return None,
    };
    let mut parts = coords.splitn(4, ' ');
    let mut local = [0.; 3];
    for value in &mut local {
        let raw = parts.next()?.strip_prefix('^')?;
        if !raw.is_empty() {
            *value = raw.parse::<f64>().ok().filter(|v| v.is_finite())?;
        }
    }
    let origin = pos.map(|v| f64::from(v) + 0.5);
    let point = crate::commands::execute::Position::Local(local).resolve(origin, [yaw, 0.], 0.);
    let [x, y, z] = if root == "setblock" {
        point.map(f64::floor)
    } else {
        point
    };
    let prefix = &input[..input.len() - coords.len()];
    let mut command = format!("{prefix}{x} {y} {z}");
    if let Some(tail) = parts.next() {
        command.push(' ');
        command.push_str(tail);
    }
    Some(command)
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

fn record_result(fields: &mut Compound, result: io::Result<String>, rules: GameRules) {
    let success = result.is_ok();
    fields.insert("SuccessCount", Tag::Int(i32::from(success)));
    fields.remove("LastOutput");
    if rules.command_block_output
        && fields.get("TrackOutput") != Some(&Tag::Byte(0))
        && (!success || rules.send_command_feedback)
    {
        let output = result.unwrap_or_else(|err| err.to_string());
        let tag = Tag::String(output.into());
        if crate::nbt::write_network(&tag).is_ok() {
            fields.insert("LastOutput", tag);
        }
    }
}

impl Command {
    // Only send administrative success messages. In particular, /say,
    // private messages and queries have their own output destinations.
    pub(in crate::play) fn broadcasts_admin_success(&self) -> bool {
        use crate::commands::{BossBarCommand, BorderCommand, ExperienceAction, ForceLoad};
        use crate::commands::{ScoreboardCommand, TeamCommand, tags};
        match self {
            Self::Data(request) => request.writable(),
            Self::Clock { action, .. } => !matches!(
                action,
                crate::commands::ClockAction::QueryTime
                    | crate::commands::ClockAction::QueryTimeline { .. }
            ),
            Self::Attribute(request) => request.action.writes(),
            Self::EntityTag(request) => !matches!(request.action, tags::Action::List),
            Self::Scoreboard(
                ScoreboardCommand::ListObjectives
                | ScoreboardCommand::ListPlayers(_)
                | ScoreboardCommand::Get(..),
            )
            | Self::Team(TeamCommand::List(_))
            | Self::BossBar(BossBarCommand::List | BossBarCommand::Get(..))
            | Self::WorldBorder(BorderCommand::Get)
            | Self::ForceLoad(ForceLoad::List | ForceLoad::Query(_))
            | Self::Experience { action: ExperienceAction::Query, .. } => false,
            Self::SetBlock { .. } | Self::SetBlockWith { .. } | Self::Fill(_)
            | Self::FillBiome(_) | Self::Clone(_) | Self::Place(_) | Self::ForceLoad(_)
            | Self::Summon { .. } | Self::Harm(_) | Self::View(_) | Self::Teleport(_)
            | Self::TeleportTo { .. } | Self::TeleportTargets(_) | Self::SpreadPlayers(_)
            | Self::SpawnPoint { .. } | Self::SetWorldSpawn { .. } | Self::TimeSet(_)
            | Self::TimeMarker(_) | Self::Weather(..) | Self::Difficulty(Some(_))
            | Self::GameRule(_, Some(_)) | Self::WorldBorder(_) | Self::GameModeTargets(..)
            | Self::DefaultGameMode(_) | Self::GameMode(_) | Self::Admin(_)
            | Self::Give { .. } | Self::Clear { .. }
            | Self::Item(_) | Self::Loot(_) | Self::Enchant { .. } | Self::Experience { .. }
            | Self::Effect { .. } | Self::Advancement { .. } | Self::Recipe { .. }
            | Self::Scoreboard(_) | Self::Team(_) | Self::BossBar(_) | Self::Schedule(_)
            | Self::Particle(_) | Self::Sound { .. } | Self::Title { .. } => true,
            _ => false,
        }
    }
}

impl Roster {
    pub(in crate::play) fn block_feedback(&self, rules: GameRules, name: &str, text: &str) {
        let (broadcast, log) = rules.admin_feedback(true);
        if text.is_empty() {
            return;
        }
        let message = format!("[{name}: {text}]");
        if log {
            crate::util_runtime::eventlog::log_info(&message);
        }
        if broadcast && let Some(operators) = &self.operators {
            let players = self.entities();
            for player in self.snapshots() {
                if operators.level(player.uuid).is_some() {
                    players.plugin_messages(player.id, vec![message.clone()]);
                }
            }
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

    fn command_condition(
        &self,
        chunks: &Chunks,
        pos: Pos,
        state: &crate::registry::BlockState,
        previous: Option<Link>,
    ) -> bool {
        let conditional = state.pairs().any(|pair| pair == ("conditional", "true"));
        condition(pos, direction(state), conditional, |behind| {
            // The predecessor may have committed on a different region.
            // A turn still checks the cell behind this block's own facing.
            if let Some(link) = previous.filter(|link| link.from == behind)
                && !chunks.contains_key(&chunk(behind))
            {
                return Some(link.success);
            }
            let prior = self.registry.block_state(self.read(chunks, behind)?)?;
            named(&prior.name).then_some(())?;
            Some(signal(&self.command_fields(chunks, behind)?))
        })
    }

    pub(super) fn sample_command(&self, chunks: &mut Chunks, pos: Pos) -> io::Result<()> {
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
            .filter(|s| named(&s.name))
        else {
            return Ok(());
        };
        let Some(mut fields) = self.command_fields(chunks, pos) else {
            return Ok(());
        };
        let old = flag(&fields, "powered");
        let mut powered = self.supply_at(chunks, pos).unwrap_or(old);
        if powered != old {
            let next = if powered { 15 } else { 0 };
            if self.dispatch(chunks, &Batch::default(), pos, 15 - next, next) != i32::from(next) {
                powered = old;
            }
        }
        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
        let schedule = loaded
            .circuit
            .commands
            .sample(pos, &state.name, &fields, powered)
            && !loaded.has_scheduled_tick(pos, &state.name)?;
        if powered != old {
            fields.insert("powered", Tag::Byte(i8::from(powered)));
        }
        if schedule {
            // Latch the condition at the edge. A short pulse or a change to
            // the preceding block cannot revoke this saved tick.
            let met = self.command_condition(chunks, pos, state, None);
            fields.insert("conditionMet", Tag::Byte(i8::from(met)));
            chunks
                .get_mut(&chunk(pos))
                .unwrap()
                .schedule(pos, &state.name, 1, 0, self)?;
        }
        if schedule || powered != old {
            self.store_command(chunks, pos, fields);
        }
        Ok(())
    }

    // Operator edits can enable auto without a block-state transition.
    // Scan changed snapshots even when the last scheduled tick has drained.
    pub(super) fn scan_commands(&self, chunks: &mut Chunks) -> io::Result<()> {
        if self.time.is_none() {
            return Ok(());
        }
        let mut positions = Vec::new();
        for key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(key) else {
                continue;
            };
            if !loaded.editable || !self.allows_chunk(loaded) || loaded.writing.strong_count() != 0
            {
                continue;
            }
            let devices = &mut loaded.circuit.commands;
            if devices.revision == Some(loaded.chunk.revision()) {
                continue;
            }
            devices.refresh(&loaded.chunk);
            positions.extend_from_slice(&devices.positions);
        }
        positions.sort_unstable();
        for pos in positions {
            self.sample_command(chunks, pos)?;
        }
        Ok(())
    }

    pub(super) fn command_tick(&self, chunks: &mut Chunks, pos: Pos, mode: &str) -> io::Result<()> {
        let Some(time) = &self.time else {
            return Ok(());
        };
        let mut queue = self.commands.lock().unwrap();
        if queue.len() >= ticks::MAX_TICKS {
            return chunks
                .get_mut(&chunk(pos))
                .unwrap()
                .schedule(pos, mode, 1, 0, self);
        }
        if let Some(Step::Run(job)) = self.prepare_command(
            chunks,
            pos,
            time.game_time(),
            None,
            time.rules().command_blocks_work,
        ) {
            queue.push(job);
        }
        drop(queue);
        if mode == REPEAT {
            self.sample_command(chunks, pos)?;
        }
        Ok(())
    }

    fn prepare_command(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        tick: i64,
        previous: Option<Link>,
        enabled: bool,
    ) -> Option<Step> {
        let chain = previous.is_some();
        let id = self.read(chunks, pos)?;
        let state = self.registry.block_state(id)?;
        if !enabled || !named(&state.name) || chain != (state.name == CHAIN) {
            return None;
        }
        let mut fields = self.command_fields(chunks, pos)?;
        let facing = direction(state);
        let next = offset(pos, facing);
        if !active(&state.name, &fields, enabled) {
            return chain.then(|| {
                Step::Skip(Link {
                    from: pos,
                    success: signal(&fields),
                    next,
                })
            });
        }
        let met = if chain || fields.get("conditionMet").is_none() {
            let met = self.command_condition(chunks, pos, state, previous);
            fields.insert("conditionMet", Tag::Byte(i8::from(met)));
            met
        } else {
            flag(&fields, "conditionMet")
        };
        if !met {
            fields.insert("SuccessCount", Tag::Int(0));
            self.store_command(chunks, pos, fields)?;
            return chain.then_some(Step::Skip(Link {
                from: pos,
                success: 0,
                next,
            }));
        }
        let input = match fields.get("Command") {
            Some(Tag::String(s)) => s.to_string_lossy().to_string(),
            _ => String::new(),
        };
        if (chain || !input.is_empty()) && !record_execution(&mut fields, tick) {
            return None;
        }
        let name = fields
            .get("CustomName")
            .and_then(|tag| crate::chat::ComponentSerialization::from_nbt(tag).ok())
            .map_or_else(|| "@".to_owned(), |name| name.get_string());
        self.store_command(chunks, pos, fields)?;
        Some(Step::Run(Invocation {
            pos,
            id,
            input,
            name,
            tick,
            facing,
            next,
            snapshot: Arc::downgrade(&chunks[&chunk(pos)].chunk),
        }))
    }

    fn complete_command(
        &self,
        chunks: &mut Chunks,
        job: Invocation,
        result: io::Result<String>,
        rules: GameRules,
    ) -> Option<Link> {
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
        if job.input.is_empty() {
            fields.insert("SuccessCount", Tag::Int(0));
        } else {
            record_result(&mut fields, result, rules);
        }
        let success = signal(&fields);
        self.store_command(chunks, pos, fields)?;
        Some(Link {
            from: pos,
            success,
            next: job.next,
        })
    }
}

impl World {
    // A command worker only needs one full column. Publish its comparator
    // changes on that owner before following the next link or returning.
    fn command_on_owner<T: Send + 'static>(
        &self,
        pos: Pos,
        action: impl FnOnce(&Simulation, &mut Chunks) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let key = chunk(pos);
        if self.live.ticket_level(key) > crate::ticket::FULL_CHUNK_LEVEL {
            return None;
        }
        let circuits = self.circuit.clone();
        let ground = self.ground.clone();
        let mode = RequestMode::FullColumn(crate::queue::Priority::Normal);
        self.dispatch(key, mode, move |chunks| {
            let sim = circuits.get()?;
            let result = action(sim, chunks);
            if let Some(ground) = ground.get()
                && let Err(error) = sim.flush_container_changes(chunks, ground)
            {
                eprintln!("Command block comparator update failed at {pos:?}: {error}");
            }
            result
        })
        .ok()?
    }

    pub(in crate::play) fn run_block_commands(
        &self,
        time: &time::Time,
        mut execute: impl FnMut(Pos, &str, &str) -> io::Result<String>,
    ) {
        let Some(sim) = self.circuit.get() else {
            return;
        };
        let jobs = std::mem::take(&mut *sim.commands.lock().unwrap());
        for job in jobs {
            let tick = job.tick;
            let mut step = Step::Run(job);
            let mut remaining = time.rules().max_command_sequence_length.max(0);
            let mut skipped = HashSet::new();
            loop {
                let rules = time.rules();
                if !rules.command_blocks_work || self.live.is_stopped() {
                    break;
                }
                let link = match step {
                    Step::Skip(link) => {
                        if !skipped.insert(link.next) {
                            break;
                        }
                        link
                    }
                    Step::Run(job) => {
                        skipped.clear();
                        if !job.current(sim) {
                            break;
                        }
                        let result = if job.input.is_empty() {
                            Ok(String::new())
                        } else {
                            execute(job.pos, &job.oriented_input(), &job.name)
                        };
                        // The command itself may have changed its level's output rules.
                        let rules = time.rules();
                        let Some(next) = self.command_on_owner(job.pos, move |sim, chunks| {
                            sim.complete_command(chunks, job, result, rules)
                        }) else {
                            break;
                        };
                        next
                    }
                };
                // Count every chain link, including skipped blocks. LastExecution
                // stops same-tick loops unless explicitly disabled by the map.
                if remaining == 0 {
                    break;
                }
                remaining -= 1;
                let next = link.next;
                let Some(follower) = self.command_on_owner(next, move |sim, chunks| {
                    if sim.registry.block_state(sim.read(chunks, next)?)?.name != CHAIN {
                        return None;
                    }
                    sim.sample_command(chunks, next).ok()?;
                    sim.prepare_command(
                        chunks,
                        next,
                        tick,
                        Some(link),
                        sim.time.as_ref()?.rules().command_blocks_work,
                    )
                }) else {
                    break;
                };
                step = follower;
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
            let scheduled = devices.sample(ORIGIN, TILE, &fields, power);
            fields.insert("powered", Tag::Byte(i8::from(power)));
            scheduled
        };
        assert!(!sample(false, false));
        assert!(sample(true, false));
        assert!(!sample(true, false));
        assert!(!sample(false, false));
        assert!(sample(true, false));
        assert!(!sample(true, true));
        assert!(!sample(false, true));
        assert!(!sample(true, true));
        assert!(!sample(true, false));
        assert!(!sample(true, true));
        assert!(!sample(false, false));
        assert!(sample(false, true));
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
    fn chain_never_self_schedules() {
        let mut devices = Devices::default();
        let mut fields = Compound::new();
        assert!(!active(CHAIN, &fields, true));
        fields.insert("auto", Tag::Byte(1));
        assert!(!devices.sample(ORIGIN, CHAIN, &fields, true));
        assert!(active(CHAIN, &fields, true));
    }

    #[test]
    fn repeating_requires_power_or_auto_and_enabled_rule() {
        let mut fields = Compound::new();
        let mut devices = Devices::default();
        assert!(!active(REPEAT, &fields, true));
        fields.insert("powered", Tag::Byte(1));
        for tick in 1..=3 {
            assert!(devices.sample(ORIGIN, REPEAT, &fields, true));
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
        let mut rules = GameRules::default();
        record_result(&mut fields, Ok("done".into()), rules);
        assert_eq!(signal(&fields), 1);
        assert_eq!(fields.get("LastOutput"), Some(&Tag::String("done".into())));
        rules.send_command_feedback = false;
        record_result(&mut fields, Ok("hidden".into()), rules);
        assert!(fields.get("LastOutput").is_none());
        record_result(&mut fields, Err(io::Error::other("failed")), rules);
        assert_eq!(signal(&fields), 0);
        assert_eq!(
            fields.get("LastOutput"),
            Some(&Tag::String("failed".into()))
        );
        fields.insert("TrackOutput", Tag::Byte(0));
        rules.send_command_feedback = true;
        record_result(&mut fields, Ok("hidden".into()), rules);
        assert!(fields.get("LastOutput").is_none());
    }

    #[test]
    fn command_block_output_clears_stale_text_without_changing_chain_success() {
        use crate::gamerules::{Rule, Value};

        let mut fields = Compound::new();
        fields.insert("TrackOutput", Tag::Byte(1));
        let mut rules = GameRules::default();
        for success in [true, false] {
            fields.insert("LastOutput", Tag::String("previous".into()));
            rules.set(Rule::CommandBlockOutput, Value::Bool(false)).unwrap();
            let result = if success {
                Ok("done".into())
            } else {
                Err(io::Error::other("failed"))
            };
            record_result(&mut fields, result, rules);
            assert_eq!(signal(&fields), u8::from(success));
            assert!(fields.get("LastOutput").is_none());
            assert!(flag(&fields, "TrackOutput"));
        }
        rules.set(Rule::CommandBlockOutput, Value::Bool(true)).unwrap();
        record_result(&mut fields, Ok("back".into()), rules);
        assert_eq!(fields.get("LastOutput"), Some(&Tag::String("back".into())));
    }

    #[test]
    fn command_block_admin_feedback_requires_both_rules_and_operator_status() -> io::Result<()> {
        use crate::gamerules::{Rule, Value};
        use crate::play::operators::Operators;

        assert!(Command::GameRule(Rule::Pvp, Some(Value::Bool(false))).broadcasts_admin_success());
        assert!(!Command::GameRule(Rule::Pvp, None).broadcasts_admin_success());
        assert!(!Command::Say("hello".into()).broadcasts_admin_success());
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let (_view, _) = world.watch(CENTER)?;
        let mut roster = Roster::default();
        let ops = Arc::new(Operators::empty(4));
        roster.operators = Some(ops.clone());
        let profile = crate::play::Profile {
            name: "Reader".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        slot.stage(
            Default::default(),
            Default::default(),
            crate::properties::GameMode::Survival,
            Default::default(),
        );
        let (send, receive) = std::sync::mpsc::channel();
        assert!(slot.entity_handle().execute(
            2,
            move |_| {
                let _ = send.send(());
            },
            None
        ));
        receive
            .recv_timeout(Duration::from_secs(5))
            .map_err(io::Error::other)?;
        let mut rules = GameRules {
            log_admin_commands: false,
            ..Default::default()
        };
        roster.block_feedback(rules, "@", "ordinary");
        assert!(ops.set_player(&roster.entities(), slot.id, profile.id, true)?);
        rules.command_block_output = false;
        roster.block_feedback(rules, "@", "hidden");
        rules.command_block_output = true;
        rules.send_command_feedback = false;
        roster.block_feedback(rules, "@", "silent");
        rules.send_command_feedback = true;
        roster.block_feedback(rules, "@", "done");
        assert!(slot.inbox.try_iter().eq(["[@: done]"]));
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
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
