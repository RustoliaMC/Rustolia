use super::*;
use crate::commands::vanilla::{Debug, Dialog, ProfileQuery, Schedule};
use crate::data_core::Identifier;
use crate::nbt::{Compound, Tag};
use std::collections::BTreeMap;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

const PERF_WINDOW: Duration = Duration::from_secs(10);
const CLEAR_DIALOG: u32 = 142;
const SHOW_DIALOG: u32 = 143;

#[derive(Default)]
pub(in crate::play) struct Runtime {
    scheduler: Mutex<Scheduler>,
    debug: Mutex<Option<Sample>>,
    perf: Mutex<Option<Perf>>,
    profiles: Mutex<BTreeMap<[u8; 16], CachedProfile>>,
    stop: AtomicBool,
}

struct CachedProfile {
    profile: Profile,
    observed: bool,
    expires_at: Option<i64>,
}

#[derive(Default)]
struct Scheduler {
    tick: u64,
    pending: BTreeMap<u64, Vec<crate::commands::FunctionCall>>,
}

impl Scheduler {
    fn clear(&mut self, id: &Identifier) -> usize {
        let mut removed = 0;
        self.pending.retain(|_, calls| {
            let before = calls.len();
            calls.retain(|call| &call.id != id || call.tag);
            removed += before - calls.len();
            !calls.is_empty()
        });
        removed
    }

    fn schedule(&mut self, call: crate::commands::FunctionCall, ticks: i32, replace: bool) -> u64 {
        if replace {
            for calls in self.pending.values_mut() {
                calls.retain(|other| other.id != call.id || other.tag != call.tag);
            }
            self.pending.retain(|_, calls| !calls.is_empty());
        }
        let due = self.tick + ticks as u64;
        let calls = self.pending.entry(due).or_default();
        if !calls
            .iter()
            .any(|other| other.id == call.id && other.tag == call.tag)
        {
            calls.push(call);
        }
        due
    }

    fn advance(&mut self, tick: u64) {
        self.tick = tick;
    }

    fn ready(&mut self, tick: u64) -> Vec<crate::commands::FunctionCall> {
        let mut ready = Vec::new();
        while self
            .pending
            .first_key_value()
            .is_some_and(|(&due, _)| due <= tick)
        {
            if let Some((_, calls)) = self.pending.pop_first() {
                ready.extend(calls);
            }
        }
        ready
    }
}

#[derive(Clone, Copy)]
struct Sample {
    start: Instant,
    ticks: i64,
}

struct Perf {
    sample: Sample,
    destination: Option<mpsc::SyncSender<mailbox::Request>>,
}

impl Sample {
    fn elapsed(self, end: Instant, tick: i64) -> (i64, f64, f64) {
        let ticks = tick.saturating_sub(self.ticks).max(0);
        let seconds = end.saturating_duration_since(self.start).as_secs_f64();
        let tps = if seconds > 0.0 {
            ticks as f64 / seconds
        } else {
            0.0
        };
        (ticks, seconds, tps)
    }
}

impl Runtime {
    pub(in crate::play) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn stop(&self, live: &crate::scheduler::TickWorld) {
        self.stop.store(true, Ordering::Release);
        live.request_stop();
    }

    pub(in crate::play) fn advance(&self, tick: u64, global_tick: i64) {
        self.scheduler.lock().unwrap().advance(tick);
        if let Some(perf) = self.take_finished_perf(Instant::now())
            && let Some(destination) = perf.destination
        {
            let reply = timing_reply("perf", perf.sample, Instant::now(), global_tick);
            let _ = destination.try_send(mailbox::Request::CommandFeedback(reply));
        }
    }

    pub(in crate::play) fn schedule(
        &self,
        library: &functions::Library,
        request: Schedule,
    ) -> team::Reply {
        match request {
            Schedule::Function {
                call,
                ticks,
                replace,
            } => {
                if let Err(error) = library.validate_schedule(&call) {
                    team::failure(error.to_string())
                } else {
                    let name = format!("{}{}", if call.tag { "#" } else { "" }, call.id);
                    let due = self
                        .scheduler
                        .lock()
                        .unwrap()
                        .schedule(call, ticks, replace);
                    let mut reply = team::translated(
                        if name.starts_with('#') {
                            "commands.schedule.created.tag"
                        } else {
                            "commands.schedule.created.function"
                        },
                        "Scheduled %s in %s ticks at tick %s",
                        [arg(name), arg(ticks.to_string()), arg(due.to_string())],
                    );
                    reply.value = (due % i32::MAX as u64) as i32;
                    reply
                }
            }
            Schedule::Clear(id) => {
                let count = self.scheduler.lock().unwrap().clear(&id);
                if count == 0 {
                    team::argument_error(
                        "commands.schedule.cleared.failure",
                        vec![Tag::String(id.to_string().into())],
                        format!("No schedules for {id}"),
                    )
                } else {
                    let mut reply = team::translated(
                        "commands.schedule.cleared.success",
                        "Removed %s schedules for %s",
                        [arg(count.to_string()), arg(id.to_string())],
                    );
                    reply.value = count.min(i32::MAX as usize) as i32;
                    reply
                }
            }
        }
    }

    pub(super) fn scheduled_ids(&self) -> Vec<String> {
        self.scheduler
            .lock()
            .unwrap()
            .pending
            .values()
            .flatten()
            .filter(|call| !call.tag)
            .map(|call| call.id.to_string())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(in crate::play) fn ready(&self, tick: u64) -> Vec<crate::commands::FunctionCall> {
        self.scheduler.lock().unwrap().ready(tick)
    }

    pub(in crate::play) fn remember(&self, profile: &Profile) {
        self.cache_profile(profile.clone(), true, None);
    }

    fn cache_profile(&self, profile: Profile, observed: bool, expires_at: Option<i64>) {
        let mut profiles = self.profiles.lock().unwrap();
        profiles.retain(|id, previous| {
            *id == profile.id || !previous.profile.name.eq_ignore_ascii_case(&profile.name)
        });
        profiles.insert(
            profile.id,
            CachedProfile {
                profile,
                observed,
                expires_at,
            },
        );
    }

    fn profile(&self, query: &ProfileQuery) -> Option<Profile> {
        let profiles = self.profiles.lock().unwrap();
        match query {
            ProfileQuery::Name(query) => profiles
                .values()
                .find(|cached| cached.profile.name.eq_ignore_ascii_case(query)),
            ProfileQuery::Id(id) => profiles.get(id),
            ProfileQuery::Entity(_) => None,
        }
        .map(|cached| cached.profile.clone())
    }

    pub(in crate::play) fn cached_verified_profile(&self, name: &str) -> Option<Profile> {
        // A shared usercache.json can contain offline-mode UUIDs. Only a
        // login observed by this server can vouch for a version 3 UUID.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs() as i64;
        self.profiles
            .lock()
            .unwrap()
            .values()
            .find(|cached| {
                cached.profile.name.eq_ignore_ascii_case(name)
                    && (cached.observed || cached.profile.id[6] >> 4 != 3)
                    && cached.expires_at.is_none_or(|expiry| expiry > now)
            })
            .map(|cached| cached.profile.clone())
    }

    pub(in crate::play) fn load_profiles(&self, cache_file: &std::path::Path) {
        use crate::server_services::players::NameAndId;
        use serde_json::Value;
        let Ok(file) = std::fs::File::open(cache_file) else {
            return;
        };
        if file
            .metadata()
            .map_or(true, |metadata| metadata.len() > 4 * 1024 * 1024)
        {
            return;
        }
        let Ok(rows) = serde_json::from_reader::<_, Vec<serde_json::Map<String, Value>>>(
            std::io::BufReader::new(file),
        ) else {
            return;
        };
        for row in rows.iter().rev() {
            let Some(entry) = NameAndId::from_json(row) else {
                continue;
            };
            let expires_at = row
                .get("expiresOn")
                .map(|_| NameAndId::cache_expiry(row).unwrap_or(i64::MIN));
            self.cache_profile(
                Profile {
                    id: entry.id,
                    name: entry.name,
                    properties: Vec::new(),
                },
                false,
                expires_at,
            );
        }
    }

    fn take_finished_perf(&self, now: Instant) -> Option<Perf> {
        let mut perf = self.perf.lock().unwrap();
        if perf
            .as_ref()
            .is_some_and(|perf| now.saturating_duration_since(perf.sample.start) >= PERF_WINDOW)
        {
            perf.take()
        } else {
            None
        }
    }
}

fn timing_reply(kind: &str, sample: Sample, end: Instant, tick: i64) -> team::Reply {
    let (ticks, seconds, tps) = sample.elapsed(end, tick);
    let mut reply = team::translated(
        &format!("commands.{kind}.stopped"),
        "Stopped profiling after %s seconds and %s ticks (%s ticks per second)",
        [
            arg(format!("{seconds:.2}")),
            arg(ticks.to_string()),
            arg(format!("{tps:.2}")),
        ],
    );
    if kind == "debug" {
        reply.value = tps as i32;
    } else {
        reply.value = 0;
    }
    reply
}

fn arg(text: String) -> team::Arg {
    team::Arg(Tag::String(text.clone().into()), text)
}

fn feedback(text: String, value: i32) -> team::Reply {
    let mut reply = team::Reply::plain(text);
    reply.value = value;
    reply
}

fn profile_reply(query: &ProfileQuery, profile: Option<Profile>) -> team::Reply {
    let (kind, input) = match query {
        ProfileQuery::Name(name) => ("name", name.clone()),
        ProfileQuery::Id(id) => ("id", crate::play::operators::format_uuid(*id)),
        ProfileQuery::Entity(_) => ("entity", "selected entity".into()),
    };
    let Some(profile) = profile else {
        let key = if kind == "entity" {
            "commands.fetchprofile.no_profile".into()
        } else {
            format!("commands.fetchprofile.{kind}.failure")
        };
        return team::argument_error(
            &key,
            vec![Tag::String(input.clone().into())],
            format!("Could not find a profile for {input}"),
        );
    };
    let mut data = Compound::new();
    data.insert("name", Tag::String(profile.name.clone().into()));
    let uuid = crate::play::operators::format_uuid(profile.id);
    let number = u128::from_be_bytes(profile.id);
    data.insert(
        "id",
        Tag::IntArray([96, 64, 32, 0].map(|shift| (number >> shift) as i32).into()),
    );
    if !profile.properties.is_empty() {
        data.insert(
            "properties",
            Tag::List(
                profile
                    .properties
                    .into_iter()
                    .map(|p| {
                        let mut fields = Compound::new();
                        fields.insert("name", Tag::String(p.name.into()));
                        fields.insert("value", Tag::String(p.value.into()));
                        if let Some(signature) = p.signature {
                            fields.insert("signature", Tag::String(signature.into()));
                        }
                        Tag::Compound(fields)
                    })
                    .collect(),
            ),
        );
    }
    let mut copy = Compound::new();
    copy.insert("action", Tag::String("copy_to_clipboard".into()));
    let encoded = match crate::nbt::snbt::pretty(&Tag::Compound(data)) {
        Ok(encoded) => encoded,
        Err(error) => {
            return team::argument_error(
                "commands.fetchprofile.failed_to_serialize",
                vec![Tag::String(error.to_string().into())],
                error.to_string(),
            );
        }
    };
    copy.insert("value", Tag::String(encoded.into()));
    let output = format!("{} ({uuid})", profile.name);
    let mut component = Compound::new();
    component.insert("text", Tag::String(output.clone().into()));
    component.insert("click_event", Tag::Compound(copy));
    team::translated(
        &format!("commands.fetchprofile.{kind}.success"),
        "Profile for %s: %s",
        [arg(input), team::Arg(Tag::Compound(component), output)],
    )
}

fn dialog_packet(dialog: &str, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
    use crate::dialog::{Dialog, DialogHolder, Dialogs};
    let holder = if dialog.starts_with('{') {
        let tag = Tag::Compound(crate::nbt::snbt::compound(dialog)?);
        DialogHolder::Inline(Box::new(
            Dialog::from_nbt_with(&tag, registry).map_err(io::Error::other)?,
        ))
    } else if registry.id(Dialogs::REGISTRY, dialog).is_some() {
        DialogHolder::Reference(dialog.into())
    } else {
        DialogHolder::Inline(Box::new(
            Dialogs::bootstrap()
                .into_iter()
                .find_map(|(id, value)| (id == dialog).then_some(value))
                .ok_or_else(|| io::Error::other(format!("Unknown dialog {dialog}")))?,
        ))
    };
    holder.write_network(registry).map_err(io::Error::other)
}

impl Player {
    pub(super) fn vanilla_command(
        &mut self,
        session: &mut Session<'_>,
        command: Command,
        source: &super::execute::Source,
        run: &mut functions::Run,
    ) -> io::Result<()> {
        let Some(runtime) = session.vanilla else {
            return session.command_reply(team::failure("Server command runtime is unavailable"));
        };
        let primary = session
            .worlds
            .map_or(session.world, |worlds| worlds.primary().as_ref());
        let now = Instant::now();
        let tick = session.time.global_tick();
        let reply = match command {
            Command::Stop => {
                session.command_reply(team::translated(
                    "commands.stop.stopping",
                    "Stopping the server",
                    [],
                ))?;
                runtime.stop(&primary.live);
                return Ok(());
            }
            Command::Schedule(request) => runtime.schedule(&primary.function_library(), request),
            Command::Debug(Debug::Start) => {
                let mut state = runtime.debug.lock().unwrap();
                if state.is_some() {
                    team::failure("Debug profiling is already running")
                } else {
                    *state = Some(Sample {
                        start: now,
                        ticks: tick,
                    });
                    let mut reply =
                        team::translated("commands.debug.started", "Started debug profiling", []);
                    reply.value = 0;
                    reply
                }
            }
            Command::Debug(Debug::Stop) => runtime.debug.lock().unwrap().take().map_or_else(
                || team::failure("Debug profiling is not running"),
                |sample| timing_reply("debug", sample, now, tick),
            ),
            Command::Debug(Debug::Function(call)) => {
                let name = format!("{}{}", if call.tag { "#" } else { "" }, call.id);
                let sample = Sample {
                    start: now,
                    ticks: tick,
                };
                match self.run_datapack_at(session, call, run, source) {
                    Ok(count) => {
                        let (ticks, seconds, _) =
                            sample.elapsed(Instant::now(), session.time.global_tick());
                        feedback(
                            format!(
                                "Traced {name}: {count} commands, {ticks} ticks, {:.2} ms",
                                seconds * 1000.0
                            ),
                            count as i32,
                        )
                    }
                    Err(error) => team::failure(error.to_string()),
                }
            }
            Command::Perf(start) => {
                if let Some(perf) = runtime.take_finished_perf(now) {
                    let reply = timing_reply("perf", perf.sample, now, tick);
                    if let Some(destination) = perf.destination {
                        let _ = destination.try_send(mailbox::Request::CommandFeedback(reply));
                    }
                }
                let mut state = runtime.perf.lock().unwrap();
                if start {
                    if state.is_some() {
                        team::failure("Performance profiling is already running")
                    } else {
                        *state = Some(Perf {
                            sample: Sample {
                                start: now,
                                ticks: tick,
                            },
                            destination: session.slot.roster.command_target(&session.slot.name),
                        });
                        let mut reply = team::translated(
                            "commands.perf.started",
                            "Started performance profiling for 10 seconds",
                            [],
                        );
                        reply.value = 0;
                        reply
                    }
                } else {
                    state.take().map_or_else(
                        || team::failure("Performance profiling is not running"),
                        |perf| timing_reply("perf", perf.sample, now, tick),
                    )
                }
            }
            Command::Dialog(dialog) => {
                let (selector, packet, body, action) = match dialog {
                    Dialog::Show(selector, dialog) => {
                        match dialog_packet(&dialog, session.registry) {
                            Ok(body) => (selector, SHOW_DIALOG, body, "show"),
                            Err(error) => {
                                return session.command_reply(team::failure(error.to_string()));
                            }
                        }
                    }
                    Dialog::Clear(selector) => (selector, CLEAR_DIALOG, Vec::new(), "clear"),
                };
                let roster = &session.slot.roster;
                let body: Arc<[u8]> = body.into();
                let mut recipients = Vec::new();
                for target in source.select_arg(session, &selector.0, true) {
                    if let Some(name) = target.player {
                        if target.actor.id == session.slot.id {
                            session.conn.send(packet, &body)?;
                            recipients.push(name);
                        } else if let Some(queue) = roster.command_target(&name)
                            && queue
                                .try_send(mailbox::Request::Dialog(
                                    target.actor.uuid,
                                    packet,
                                    body.clone(),
                                ))
                                .is_ok()
                        {
                            recipients.push(name);
                        }
                    }
                }
                match recipients.as_slice() {
                    [] => mailbox::missing_player(),
                    [name] => team::translated(
                        &format!("commands.dialog.{action}.single"),
                        if action == "show" {
                            "Opened dialog for %s"
                        } else {
                            "Cleared dialog for %s"
                        },
                        [arg(name.clone())],
                    ),
                    _ => {
                        let mut reply = team::translated(
                            &format!("commands.dialog.{action}.multiple"),
                            if action == "show" {
                                "Opened dialog for %s players"
                            } else {
                                "Cleared dialog for %s players"
                            },
                            [arg(recipients.len().to_string())],
                        );
                        reply.value = recipients.len() as i32;
                        reply
                    }
                }
            }
            Command::FetchProfile(query) => {
                let profile = match &query {
                    ProfileQuery::Entity(selector) => session.worlds.and_then(|worlds| {
                        targets::select(
                            worlds,
                            session.world,
                            &session.slot.roster,
                            Some(session.slot.id),
                            self.pose.pos,
                            &selector.0,
                        )
                        .into_iter()
                        .next()
                        .filter(|target| target.player.is_some())
                        .and_then(|target| runtime.profile(&ProfileQuery::Id(target.actor.uuid)))
                    }),
                    _ => runtime.profile(&query),
                };
                profile_reply(&query, profile)
            }
            Command::Test(test) => test_reply(test),
            _ => unreachable!("non-vanilla command routed to vanilla handler"),
        };
        session.command_reply(reply)
    }
}

fn test_reply(test: crate::gametest::TestCommand) -> team::Reply {
    use crate::gametest::{PositionSelection, TestCommand};
    match test {
        TestCommand::Run { .. } | TestCommand::RunMultiple { .. } | TestCommand::Verify(_) => {
            team::failure("GameTest execution is unavailable in this server world")
        }
        TestCommand::Clear(PositionSelection::Around(radius)) => team::failure(format!(
            "GameTest clearing is unavailable within {radius} blocks"
        )),
        TestCommand::Pos { .. } => {
            team::failure("No GameTest structure was found at the target position")
        }
        TestCommand::Locate(_) => {
            team::failure("GameTest structure lookup is unavailable in this server world")
        }
        _ => team::failure("The server world has no active GameTest runtime"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_gates_and_stop_request() -> io::Result<()> {
        use CommandKind::*;
        let dir = tempfile::tempdir()?;
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        for level in 0..=4 {
            let commands = available(&world, Some(level), false);
            for kind in [Schedule, Return, Dialog, FetchProfile, Test] {
                assert_eq!(commands.contains(kind), level >= 2, "{kind:?}");
            }
            assert_eq!(commands.contains(Debug), level >= 3);
            assert_eq!(commands.contains(Perf), level >= 4);
            assert_eq!(commands.contains(Stop), level >= 4);
        }
        let runtime = Runtime::default();
        assert!(!runtime.stopped());
        runtime.stop(&world.live);
        assert!(runtime.stopped());
        assert!(world.live.is_stopped());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn schedule_deduplicates_replaces_clears_and_orders_due_functions() {
        let mut scheduler = Scheduler::default();
        scheduler.advance(5);
        let call = |tag| crate::commands::FunctionCall {
            id: Identifier::parse("demo:task").unwrap(),
            tag,
            arguments: crate::commands::FunctionArguments::None,
        };
        assert_eq!(scheduler.schedule(call(false), 4, false), 9);
        scheduler.schedule(call(false), 4, false);
        scheduler.schedule(call(false), 7, false);
        scheduler.schedule(call(true), 5, false);
        assert!(scheduler.ready(8).is_empty());
        assert_eq!(scheduler.ready(9), [call(false)]);
        scheduler.schedule(call(false), 15, true);
        assert_eq!(scheduler.clear(&call(false).id), 1);
        assert_eq!(scheduler.clear(&call(false).id), 0);
        assert_eq!(scheduler.ready(99), [call(true)]);
        assert!(scheduler.ready(99).is_empty());
    }

    #[test]
    fn profiling_accumulates_ticks_and_expires_once() {
        let runtime = Runtime::default();
        let now = Instant::now();
        let sample = Sample {
            start: now,
            ticks: 7,
        };
        let debug = timing_reply("debug", sample, now + Duration::from_secs(2), 47);
        assert_eq!(debug.value, 20);
        assert!(debug.console().unwrap().contains("40 ticks"));
        let (destination, feedback) = mpsc::sync_channel(1);
        *runtime.perf.lock().unwrap() = Some(Perf {
            sample,
            destination: Some(destination),
        });
        assert!(
            runtime
                .take_finished_perf(now + PERF_WINDOW - Duration::from_millis(1))
                .is_none()
        );
        let end = now + PERF_WINDOW;
        let perf = runtime.take_finished_perf(end).unwrap();
        assert!(runtime.take_finished_perf(end).is_none());
        perf.destination
            .unwrap()
            .send(mailbox::Request::CommandFeedback(timing_reply(
                "perf",
                perf.sample,
                end,
                207,
            )))
            .unwrap();
        let mailbox::Request::CommandFeedback(reply) = feedback.try_recv().unwrap() else {
            panic!("expected profiling feedback");
        };
        assert_eq!(reply.value, 0);
        assert!(reply.console().unwrap().contains("200 ticks"));
    }

    #[test]
    fn dialog_encodes_inline_and_builtin_holders_and_reports_unknown_ids() -> io::Result<()> {
        let registry = crate::registry::terrain_registry(&[]);
        for dialog in ["minecraft:server_links", r#"{type:"notice",title:"Hello"}"#] {
            let packet = dialog_packet(dialog, &registry)?;
            let mut data = packet.as_slice();
            assert!(matches!(
                crate::dialog::DialogHolder::read_network(
                    &mut data,
                    &registry,
                    crate::nbt::Limits::default()
                ),
                Ok(crate::dialog::DialogHolder::Inline(_))
            ));
            assert!(data.is_empty());
        }
        assert!(
            dialog_packet("demo:missing", &registry)
                .unwrap_err()
                .to_string()
                .contains("Unknown dialog")
        );
        Ok(())
    }

    #[test]
    fn fetchprofile_resolves_cached_and_seen_profiles() -> io::Result<()> {
        let runtime = Runtime::default();
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("usercache.json");
        std::fs::write(
            &file,
            r#"[{"name":"Alex","uuid":"01010101-0101-0101-0101-010101010101"}]"#,
        )?;
        runtime.load_profiles(&file);
        let query = ProfileQuery::Name("aLeX".into());
        let alex = runtime.profile(&query).unwrap();
        assert_eq!(alex.id, [1; 16]);
        let reply = profile_reply(&query, Some(alex));
        assert!(!reply.failed);
        assert!(
            reply
                .console()?
                .contains("Alex (01010101-0101-0101-0101-010101010101)")
        );
        let id = ProfileQuery::Id([2; 16]);
        assert!(profile_reply(&id, runtime.profile(&id)).failed);
        runtime.remember(&Profile {
            id: [2; 16],
            name: "Steve".into(),
            properties: vec![],
        });
        assert!(!profile_reply(&id, runtime.profile(&id)).failed);
        Ok(())
    }

    #[test]
    fn gametest_subcommands_return_structured_feedback_on_live_worlds() -> io::Result<()> {
        for command in [
            "test run *",
            "test clearall 50",
            "test pos location",
            "test locate demo:test",
        ] {
            let request = crate::gametest::TestCommand::parse(command, false)?;
            assert!(test_reply(request).failed, "{command}");
        }
        Ok(())
    }
}
