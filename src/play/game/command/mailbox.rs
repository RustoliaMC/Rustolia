//! Player state is exclusive to its connection. Send remote commands to a
//! bounded queue tied to that login, and perform each operation on the
//! current entity owner. Two players targeting each other never wait on
//! each other's connection or hold a region thread open for a response.
use super::{
    Player, Roster, Session, World, advancement, effect, enchant, recipe, sounds, team, title,
};
use crate::commands::{ExperienceAction, ExperienceUnit, RegionBar};
use crate::{
    play::{GameModeCause, PluginVital},
    player_data::BarPlacement,
};
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use team::{Reply, argument_error, failure};
pub(in crate::play) mod harm;
pub(in crate::play) mod mode;
mod player_state;
mod teleport;
pub(in crate::play) mod view;
pub(in crate::play) use teleport::Teleport;

pub(in crate::play) const CAPACITY: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(in crate::play) enum Action {
    Attribute(Box<super::attribute::Task>),
    Item(Box<super::item::Task>),
    Mode(mode::Change),
    Harm(Box<harm::Task>),
    View(Box<view::Task>),
    Data(Box<super::data::PlayerTask>),
    Advancement(Arc<advancement::Selection>),
    Recipe(bool, Arc<[String]>),
    Sound(Arc<sounds::Request>),
    TellRaw(Arc<crate::nbt::Tag>, Option<String>),
    Title(Arc<crate::commands::TitleAction>, Option<String>),
    Teleport(
        Option<String>,
        crate::level::BuiltinDimension,
        crate::play::PlayerLocation,
    ),
    Clear(Option<String>, i32),
    Enchant(String, i32),
    Effect(crate::commands::EffectAction, Option<i32>),
    Experience(ExperienceAction, ExperienceUnit),
    Give(Box<Option<crate::player_data::Item>>, u32),
    RegionBar(RegionBar, Option<BarPlacement>),
}

pub(in crate::play) enum Request {
    Camera(Option<i32>),
    Equip(Box<crate::play::world::farming::Wear>),
    EnforceMode(crate::commands::GameMode),
    PluginMode(crate::commands::GameMode),
    AcceptedMode(crate::commands::GameMode),
    PluginSetVital(PluginVital),
    PluginDamage(crate::play::roster::player_state::Damage),
    PluginState(crate::play::roster::player_state::Edit),
    PluginSwing(bool),
    PluginAnimation(crate::commands::view::Swing),
    PluginCooldown {
        group: String,
        ticks: Option<i32>,
    },
    PluginUpdateInventory,
    PluginEffects(Arc<crate::play::roster::player_state::EffectBatch>),
    PluginInventory,
    PluginOpenMenu {
        token: i32,
        kind: crate::menu::PluginMenuKind,
        title: crate::nbt::Tag,
        contents: Vec<Option<crate::player_data::Item>>,
        callback: crate::play::roster::PluginMenuCallback,
    },
    PluginCloseMenu(i32),
    TransferServer(Arc<[u8]>),
    Target(Action, Receipt),
    Teleport(Teleport),
    Whisper(Arc<[u8]>),
    Dialog([u8; 16], u32, Arc<[u8]>),
    CommandFeedback(Reply),
    // SpreadPlayersCommand acknowledges scheduling once per command.
    // The target has no separate success feedback to send or wait for.
    Spread {
        level: crate::level::BuiltinDimension,
        pos: [f64; 3],
        until: Instant,
    },
}

pub(in crate::play) struct Receipt {
    until: Instant,
    active: Arc<Mutex<bool>>,
    send: mpsc::Sender<Reply>,
}

// Bound the queue by commands. A single @a operation has at most one
// response per active login and shares the same deadline across targets.
pub(in crate::play::game) struct PendingReplies {
    queue: VecDeque<Pending>,
    pub(super) admin_feedback: Option<(crate::level::BuiltinDimension, String)>,
    // Region bars reply for each player. Tracked commands reduce the
    // bounded set of per-login acknowledgements to a single response.
    tracker: Option<Tracker>,
}

enum Tracker {
    Items(Box<super::item::Stage>),
    Harm(harm::Results),
    View(view::Results),
    Effect(effect::Tracker),
    Enchant(Option<Reply>, i32),
    Advancement(advancement::Tracker),
    Recipe(recipe::Tracker),
    Sound(sounds::Tracker),
    Silent(Option<Reply>),
    Title(title::Tracker),
}

impl Tracker {
    fn for_action(action: &Action) -> Option<Self> {
        match action {
            Action::Enchant(..) => Some(Self::Enchant(None, 0)),
            Action::Sound(request) => Some(Self::Sound(sounds::Tracker::new(request.clone()))),
            Action::TellRaw(..) => Some(Self::Silent(None)),
            Action::Title(action, _) => Some(Self::Title(title::Tracker::new(action.clone()))),
            Action::Recipe(give, _) => Some(Self::Recipe(recipe::Tracker::new(*give))),
            Action::Effect(command, _) => Some(Self::Effect(effect::Tracker::new(command.clone()))),
            Action::Advancement(selection) => Some(Self::Advancement(advancement::Tracker::new(
                selection.clone(),
            ))),
            _ => None,
        }
    }

    fn track(&mut self, reply: Reply) {
        match self {
            Self::Items(stage) => stage.track(reply),
            Self::Silent(result) => {
                if result.as_ref().is_none_or(|r| r.failed) {
                    *result = Some(reply);
                }
            }
            Self::Harm(results) => results.track(reply),
            Self::View(results) => results.track(reply),
            Self::Sound(tracker) => tracker.track(reply),
            Self::Title(tracker) => tracker.track(reply),
            Self::Recipe(tracker) => tracker.track(reply),
            Self::Enchant(first, count) => {
                if !reply.failed {
                    *count += 1;
                }
                if first.as_ref().is_none_or(|old| old.failed && !reply.failed) {
                    *first = Some(reply);
                }
            }
            Self::Effect(tracker) => tracker.track(reply),
            Self::Advancement(tracker) => tracker.track(reply),
        }
    }

    fn finish(self) -> Reply {
        match self {
            Self::Items(_) => unreachable!("item sources resume on the issuer's connection"),
            Self::Silent(result) => result.unwrap_or_else(missing_player),
            Self::Harm(results) => results.finish(),
            Self::View(results) => results.finish(),
            Self::Sound(tracker) => tracker.finish(),
            Self::Title(tracker) => tracker.finish(),
            Self::Recipe(tracker) => tracker.finish(),
            Self::Enchant(first, count) => {
                if count < 2 {
                    return first.unwrap_or_else(|| failure(enchant::RETIRED));
                }
                Reply::plain(format!("Applied enchantment to {count} entities"))
            }
            Self::Effect(tracker) => tracker.finish(),
            Self::Advancement(tracker) => tracker.finish(),
        }
    }
}

impl From<VecDeque<Pending>> for PendingReplies {
    fn from(queue: VecDeque<Pending>) -> Self {
        Self {
            queue,
            tracker: None,
            admin_feedback: None,
        }
    }
}

pub(in crate::play::game) struct Pending {
    until: Instant,
    active: Arc<Mutex<bool>>,
    recv: mpsc::Receiver<Reply>,
    expired: fn() -> Reply,
}

fn channel(until: Instant, expired: fn() -> Reply) -> (Receipt, Pending) {
    let active = Arc::new(Mutex::new(true));
    let (send, recv) = mpsc::channel();
    (
        Receipt {
            until,
            active: active.clone(),
            send,
        },
        Pending {
            until,
            active,
            recv,
            expired,
        },
    )
}

impl Receipt {
    pub(super) fn pending(&self) -> bool {
        *self.active.lock().unwrap()
            && Arc::strong_count(&self.active) > 1
            && Instant::now() < self.until
    }

    // Serialize cancellation and the decision to keep the staged change.
    // No owner calls, rollback, encoding or socket writes under this lock.
    pub(super) fn accept(&self, reply: Reply, rollback: impl FnOnce()) -> bool {
        {
            let mut active = self.active.lock().unwrap();
            if *active && Instant::now() < self.until && self.send.send(reply).is_ok() {
                *active = false;
                return true;
            }
        }
        rollback();
        false
    }
}

impl Pending {
    fn cancel(self) -> Reply {
        *self.active.lock().unwrap() = false;
        self.recv.try_recv().unwrap_or_else(|_| (self.expired)())
    }

    pub(super) fn wait(self) -> Reply {
        self.recv
            .recv_timeout(self.until.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| self.cancel())
    }
}

pub(super) fn missing_player() -> Reply {
    argument_error(
        "argument.entity.notfound.player",
        vec![],
        "No player was found".into(),
    )
}

pub(super) fn missing_entity() -> Reply {
    argument_error(
        "argument.entity.notfound.entity",
        vec![],
        "No entity was found".into(),
    )
}

pub(super) fn target(roster: &Roster, name: &str, action: Action) -> Result<Pending, Reply> {
    let queue = roster.command_target(name).ok_or_else(|| match action {
        Action::Attribute(_) | Action::Item(_) | Action::View(_) => missing_entity(),
        Action::Harm(..)
        | Action::Teleport(..)
        | Action::Effect(..)
        | Action::Enchant(..)
        | Action::Data(..) => missing_entity(),
        Action::Mode(_)
        | Action::Sound(..)
        | Action::TellRaw(..)
        | Action::Title(..)
        | Action::Recipe(..)
        | Action::Advancement(..)
        | Action::Clear(..)
        | Action::Experience(..)
        | Action::Give(..)
        | Action::RegionBar(..) => missing_player(),
    })?;
    enqueue(&queue, action, Instant::now() + TIMEOUT)
}

fn enqueue(
    queue: &mpsc::SyncSender<Request>,
    action: Action,
    deadline: Instant,
) -> Result<Pending, Reply> {
    let (receipt, pending) = channel(
        deadline,
        match action {
            // A retired target leaves the clear command tracker empty.
            Action::Clear(..) => || failure("No items were found on 0 players"),
            Action::Enchant(..) => || failure(enchant::RETIRED),
            Action::Attribute(_) | Action::Item(_) | Action::View(_) => missing_entity,
            Action::Harm(..) | Action::Effect(..) | Action::Teleport(..) | Action::Data(..) => {
                missing_entity
            }
            Action::Mode(_)
            | Action::Sound(..)
            | Action::TellRaw(..)
            | Action::Title(..)
            | Action::Recipe(..)
            | Action::Advancement(..)
            | Action::Experience(..)
            | Action::Give(..)
            | Action::RegionBar(..) => missing_player,
        },
    );
    queue
        .try_send(Request::Target(action, receipt))
        .map_err(|_| failure("Could not queue the command for this player"))?;
    Ok(pending)
}

pub(super) fn console_items(
    roster: &Roster,
    jobs: Vec<(String, super::item::Task)>,
    mut track: impl FnMut(Reply),
) {
    let until = Instant::now() + TIMEOUT;
    let queue: Vec<_> = jobs
        .into_iter()
        .map(|(name, task)| {
            let sender = roster.command_target(&name).ok_or_else(missing_entity)?;
            enqueue(&sender, Action::Item(Box::new(task)), until)
        })
        .collect();
    for job in queue {
        track(job.map_or_else(|e| e, Pending::wait));
    }
}

pub(super) fn items(
    player: &mut Player,
    session: &mut Session<'_>,
    mut stage: super::item::Stage,
    jobs: Vec<(String, super::item::Task)>,
) -> io::Result<()> {
    if session.command_replies.len() >= CAPACITY {
        return session.command_reply(failure("Too many pending player commands"));
    }
    let until = Instant::now() + TIMEOUT;
    let mut queue = VecDeque::new();
    for (name, task) in jobs {
        if name == session.slot.name {
            let (receipt, pending) = channel(until, missing_entity);
            super::item::task(player, session, task, receipt)?;
            stage.track(pending.recv.try_recv().unwrap_or_else(|_| pending.cancel()));
        } else if let Some(sender) = session.slot.roster.command_target(&name) {
            match enqueue(&sender, Action::Item(Box::new(task)), until) {
                Ok(pending) => queue.push_back(pending),
                Err(error) => stage.track(error),
            }
        } else {
            stage.track(missing_entity());
        }
    }
    if queue.is_empty() {
        return super::item::resume(player, session, stage);
    }
    session.command_replies.push_back(PendingReplies {
        queue,
        tracker: Some(Tracker::Items(Box::new(stage))),
        admin_feedback: session.command_feedback.clone(),
    });
    Ok(())
}

fn living(action: &Action) -> bool {
    matches!(action, Action::Effect(..) | Action::Enchant(..))
}

// Resolve once before editing anything. Remote players share a deadline and
// one pending-reply slot, regardless of the size of the selection.
fn selected(
    worlds: Option<&crate::play::dimensions::Worlds>,
    world: &World,
    roster: &Roster,
    targets: Vec<super::targets::Target>,
    action: &Action,
    connection: Option<i32>,
) -> Result<(PendingReplies, bool), Reply> {
    if targets.is_empty() {
        return Err(if living(action) {
            missing_entity()
        } else {
            missing_player()
        });
    }
    let mut tracker = Tracker::for_action(action);
    let mut queue = VecDeque::new();
    let mut local = false;
    let until = Instant::now() + TIMEOUT;
    for target in targets {
        let actor = target.actor;
        let reply = if let Some(name) = &target.player {
            if Some(actor.id) == connection {
                local = true;
                continue;
            }
            let result = roster
                .selector_state(actor.id, actor.uuid)
                .and_then(|_| roster.command_target(name))
                .ok_or_else(missing_player)
                .and_then(|sender| enqueue(&sender, action.clone(), until));
            match result {
                Ok(pending) => {
                    queue.push_back(pending);
                    continue;
                }
                Err(reply) => reply,
            }
        } else {
            let Some(owner) = target.world(worlds, world) else {
                continue;
            };
            match action {
                Action::Effect(effect, _) => {
                    let access = owner.access();
                    let change = effect.clone();
                    let changed = crate::play::roster::Slot::on_region(
                        &owner.live,
                        actor.chunk(),
                        move || {
                            access
                                .command_mob_effect(actor.id, actor.uuid, &change)
                                .unwrap_or(false)
                        },
                    )
                    .unwrap_or(false);
                    if !changed {
                        continue;
                    }
                    effect::success(effect, target.label(), false)
                }
                Action::Enchant(id, level) => enchant::entity(owner, &target, id.clone(), *level),
                _ => continue,
            }
        };
        if let Some(tracker) = &mut tracker {
            tracker.track(reply);
        } else {
            // Preserve an enqueue error without abandoning later recipients.
            let (receipt, pending) = channel(until, missing_player);
            receipt.accept(reply, || {});
            queue.push_back(pending);
        }
    }
    Ok((PendingReplies { queue, tracker, admin_feedback: None }, local))
}

pub(in crate::play) fn console_selected(
    worlds: &crate::play::dimensions::Worlds,
    world: &World,
    roster: &Roster,
    source: &super::execute::Source,
    environment: super::execute::Environment<'_>,
    raw: &str,
    action: Action,
) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::other(
            "cannot wait for a command on a tick owner",
        ));
    }
    if matches!(action, Action::Enchant(..)) && world.anvils.is_none() {
        return Err(io::Error::other("Enchantment tables are unavailable"));
    }
    let targets = source.select_in(environment, raw, !living(&action));
    let (mut batch, _) = match selected(Some(worlds), world, roster, targets, &action, None) {
        Ok(batch) => batch,
        Err(reply) => return reply.console(),
    };
    let mut lines = Vec::new();
    let mut error = None;
    for pending in batch.queue {
        let reply = pending.wait();
        if let Some(tracker) = &mut batch.tracker {
            tracker.track(reply);
        } else {
            match reply.console() {
                Ok(line) => lines.push(line),
                Err(e) => error = Some(e),
            }
        }
    }
    if let Some(tracker) = batch.tracker {
        return tracker.finish().console();
    }
    if lines.is_empty() {
        return Err(error.unwrap_or_else(|| io::Error::other("No player was found")));
    }
    Ok(lines.join("\n"))
}

pub(in crate::play) fn console(
    world: &World,
    roster: &Roster,
    name: &str,
    action: Action,
) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cannot wait for a player command on a tick owner",
        ));
    }
    if name == "@a"
        && let Action::RegionBar(bar, placement) = action
    {
        let until = Instant::now() + TIMEOUT;
        let requests: Vec<_> = roster
            .command_recipients(None)
            .iter()
            .map(|sender| enqueue(sender, Action::RegionBar(bar, placement), until))
            .collect();
        if requests.is_empty() {
            return missing_player().console();
        }
        let mut lines = Vec::with_capacity(requests.len());
        let mut failed = false;
        for request in requests {
            match request.map_or_else(Reply::console, |pending| pending.wait().console()) {
                Ok(line) => lines.push(line),
                Err(error) => {
                    failed = true;
                    lines.push(error.to_string());
                }
            }
        }
        let text = lines.join("\n");
        return if failed {
            Err(io::Error::other(text))
        } else {
            Ok(text)
        };
    }
    target(roster, name, action).map_or_else(Reply::console, |pending| pending.wait().console())
}

impl Session<'_> {
    /// Terrain searches run away from both the network connection
    /// and region owners. Replies stay attached to this login.
    pub(super) fn defer_lookup(
        &mut self,
        job: impl FnOnce(&dyn Fn() -> bool) -> Reply + Send + 'static,
    ) -> io::Result<()> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ACTIVE: AtomicUsize = AtomicUsize::new(0);
        struct Permit;
        impl Drop for Permit {
            fn drop(&mut self) {
                ACTIVE.fetch_sub(1, Ordering::Relaxed);
            }
        }

        if self.command_replies.len() >= CAPACITY
            || ACTIVE
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < 2).then_some(n + 1)
                })
                .is_err()
        {
            return self.command_reply(failure("Too many pending searches"));
        }
        let permit = Permit;
        let (receipt, pending) = channel(Instant::now() + Duration::from_secs(60), || {
            failure("Terrain search interrupted")
        });
        let worker = std::thread::Builder::new()
            .name("terrain-search".into())
            .spawn(move || {
                let _permit = permit;
                // Pending drops when the connection ends or the deadline expires.
                let active =
                    || Arc::strong_count(&receipt.active) > 1 && Instant::now() < receipt.until;
                let reply = job(&active);
                receipt.accept(reply, || {});
            });
        if worker.is_err() {
            return self.command_reply(failure("Could not start terrain search"));
        }
        self.command_replies
            .push_back(VecDeque::from([pending]).into());
        Ok(())
    }

    pub(super) fn command_reply(&mut self, reply: Reply) -> io::Result<()> {
        self.command_result = (!reply.failed).then_some(reply.value);
        if reply.failed {
            self.system_message(reply.component)
        } else if !reply.silent() {
            self.command_success(reply.component, Some(&reply.text))
        } else {
            Ok(())
        }
    }
}

impl Player {
    pub(super) fn selected_command(
        &mut self,
        session: &mut Session<'_>,
        source: &super::execute::Source,
        raw: &str,
        action: Action,
    ) -> io::Result<()> {
        let targets = source.select(session, raw, !living(&action));
        if matches!(targets.as_slice(), [target] if target.player.is_some() && target.actor.id == session.slot.id)
        {
            return self.apply_targeted(session, action, None);
        }
        if session.command_replies.len() >= CAPACITY {
            return session.command_reply(failure("Too many pending player commands"));
        }
        let count = targets.len();
        let (mut batch, local) = match selected(
            session.worlds,
            session.world,
            &session.slot.roster,
            targets,
            &action,
            Some(session.slot.id),
        ) {
            Ok(batch) => batch,
            Err(reply) => return session.command_reply(reply),
        };
        if local {
            let (receipt, pending) = channel(Instant::now() + TIMEOUT, missing_player);
            self.apply_targeted(session, action, Some(receipt))?;
            batch.queue.push_front(pending);
        }
        if batch.queue.is_empty() {
            if let Some(tracker) = batch.tracker {
                return session.command_reply(tracker.finish());
            }
        } else {
            session.command_replies.push_back(batch);
        }
        session.command_result = Some(count as i32);
        Ok(())
    }

    pub(super) fn target_command(
        &mut self,
        session: &mut Session<'_>,
        name: &str,
        action: Action,
    ) -> io::Result<()> {
        if name == "@s" || name.eq_ignore_ascii_case(&session.slot.name) {
            return self.apply_targeted(session, action, None);
        }
        if session.command_replies.len() >= CAPACITY {
            return session.command_reply(failure("Too many pending player commands"));
        }
        if name == "@a"
            && let Action::RegionBar(bar, placement) = action
        {
            let mut replies = VecDeque::new();
            let until = Instant::now() + TIMEOUT;
            for sender in session
                .slot
                .roster
                .command_recipients(Some(session.slot.id))
            {
                match enqueue(&sender, Action::RegionBar(bar, placement), until) {
                    Ok(pending) => replies.push_back(pending),
                    Err(error) => session.command_reply(error)?,
                }
            }
            if !replies.is_empty() {
                session.command_replies.push_back(replies.into());
            }
            return self.apply_targeted(session, action, None);
        }
        match target(&session.slot.roster, name, action) {
            Ok(pending) => session
                .command_replies
                .push_back(VecDeque::from([pending]).into()),
            Err(error) => session.command_reply(error)?,
        }
        Ok(())
    }

    fn apply_targeted(
        &mut self,
        session: &mut Session<'_>,
        action: Action,
        receipt: Option<Receipt>,
    ) -> io::Result<()> {
        match action {
            Action::Attribute(task) => {
                super::attribute::apply_player(self, session, *task, receipt)
            }
            Action::Item(task) => {
                if let Some(receipt) = receipt {
                    super::item::task(self, session, *task, receipt)?;
                }
                Ok(())
            }
            Action::Mode(change) => {
                if receipt.as_ref().is_some_and(|r| !r.pending()) {
                    return Ok(());
                }
                let reply = change.apply(self, session)?;
                if let Some(receipt) = receipt {
                    receipt.accept(reply, || {});
                    Ok(())
                } else {
                    session.command_reply(reply)
                }
            }
            Action::View(task) => {
                if receipt.as_ref().is_some_and(|r| !r.pending()) {
                    return Ok(());
                }
                let reply = task.apply(self, session)?;
                if let Some(receipt) = receipt {
                    receipt.accept(reply, || {});
                    Ok(())
                } else {
                    session.command_reply(reply)
                }
            }
            Action::Harm(task) => {
                if receipt.as_ref().is_some_and(|r| !r.pending()) {
                    return Ok(());
                }
                let reply = task.apply(self, session)?;
                if let Some(receipt) = receipt {
                    receipt.accept(reply, || {});
                    Ok(())
                } else {
                    session.command_reply(reply)
                }
            }
            Action::Data(task) => {
                if receipt.as_ref().is_some_and(|r| !r.pending()) {
                    return Ok(());
                }
                let reply = super::data::read_player(self, session, *task);
                if let Some(receipt) = receipt {
                    receipt.accept(reply, || {});
                    Ok(())
                } else {
                    session.command_reply(reply)
                }
            }
            Action::Teleport(destination, dimension, to) => {
                let teams = session.time.teams();
                let member = |name: &str| team::member(name, true, teams.by_member(name));
                let reply = if let Some(destination) = destination {
                    team::translated(
                        "commands.teleport.success.entity.single",
                        "Teleported %s to %s",
                        [member(&session.slot.name), member(&destination)],
                    )
                } else {
                    let [x, y, z] = to.pos.map(|v| {
                        let text = format!("{v:.6}");
                        team::Arg(team::string(&text), text)
                    });
                    team::translated(
                        "commands.teleport.success.location.single",
                        "Teleported %s to %s, %s, %s",
                        [member(&session.slot.name), x, y, z],
                    )
                };
                // Folia acknowledges the scheduled operation. A subsequent
                // plugin veto cannot undo feedback, but an expired mailbox
                // request must never move the player.
                if let Some(receipt) = receipt {
                    if !receipt.accept(reply, || {}) {
                        return Ok(());
                    }
                } else {
                    session.command_reply(reply)?;
                }
                if !self.dead() && !self.waiting && self.ride.is_none() && self.confirmed.is_some()
                {
                    self.controlled_teleport_to(
                        session,
                        dimension,
                        to,
                        crate::play::TeleportCause::Command,
                    )?;
                }
                Ok(())
            }
            Action::RegionBar(bar, placement) => {
                self.apply_region_bar(session, bar, placement, receipt)
            }
            Action::Clear(item, max_count) => self.apply_clear(session, item, max_count, receipt),
            Action::Sound(request) => self.apply_sound(session, request, receipt),
            Action::TellRaw(message, source) => title::tellraw(session, message, source, receipt),
            Action::Title(action, source) => self.apply_title(session, action, source, receipt),
            Action::Recipe(give, names) => self.apply_recipes(session, give, names, receipt),
            Action::Advancement(selection) => self.apply_advancement(session, selection, receipt),
            Action::Effect(action, source) => {
                self.apply_effect_command(session, action, source, receipt)
            }
            Action::Enchant(id, level) => self.apply_enchant(session, id, level, receipt),
            Action::Give(item, count) => self.apply_give(session, *item, count, receipt),
            Action::Experience(action, unit) => {
                self.apply_experience(session, action, unit, receipt)
            }
        }
    }

    fn apply_plugin_vital(
        &mut self,
        session: &mut Session<'_>,
        vital: PluginVital,
    ) -> io::Result<()> {
        // Health bounds can change between submission and mailbox delivery.
        if let PluginVital::Health(health) = vital
            && (self.dead() || !(health > 0. && health <= self.max_health()))
        {
            return Ok(());
        }
        let state = &mut self.life.state;
        match vital {
            PluginVital::Health(health) => state.health = health,
            PluginVital::Food(food) => state.food = food,
            PluginVital::Saturation(saturation) => state.saturation = saturation,
            PluginVital::Exhaustion(exhaustion) => state.exhaustion = exhaustion,
        }
        // Natural food ticks only sync saturation when it crosses zero.
        // Explicit plugin edits send the exact saturation to the client.
        self.life.sent = None;
        session.publish(self);
        self.sync_health(session)
    }

    pub(in crate::play::game) fn apply_inventory_batch(
        &mut self,
        batch: &crate::play::roster::InventoryBatch,
    ) {
        if let Some((token, cursor)) = &batch.cursor
            && *token == self.menus.token()
        {
            self.menus.active.reset_drag();
            self.menus.active.set_plugin_cursor(cursor.clone());
        }
        if batch.writes.is_empty() {
            return;
        }
        let mut inventory = self.inventory.clone();
        for (slot, item, _) in &batch.writes {
            if *slot < 41 {
                inventory[*slot].clone_from(item);
            } else {
                self.hidden_equipment[*slot - 41].clone_from(item);
            }
        }
        self.menus.queue_equipment(&self.inventory, &inventory);
        self.inventory = inventory;
    }

    fn commit_inventory_batch(
        &mut self,
        session: &mut Session<'_>,
        mut batch: crate::play::roster::InventoryBatch,
    ) -> io::Result<()> {
        if let Some((token, slots)) = batch.menu_slots.take() {
            return self.edit_native_menu_slots(session, token, slots);
        }
        self.apply_inventory_batch(&batch);
        if let Some(selected) = batch.selected {
            self.select_hotbar(session, selected)?;
        }
        session.publish(self);
        if batch
            .cursor
            .as_ref()
            .is_some_and(|(token, _)| *token == self.menus.token())
        {
            session.conn.send(
                crate::menu::SET_CURSOR_ITEM,
                &self.menus.active.cursor_sync(session.registry)?,
            )?;
        }
        let mut changed = [false; 43];
        for (slot, item, silent) in batch.writes {
            changed[slot] = true;
            if let Some(item) = item {
                self.plugin_equip_sound(session, slot, &item, silent)?;
            }
        }
        for (slot, changed) in changed.into_iter().enumerate() {
            if !changed {
                continue;
            }
            if slot >= 41 {
                self.send_slot_value(
                    session.conn,
                    session.registry,
                    slot,
                    self.hidden_equipment[slot - 41].as_ref(),
                )?;
                continue;
            }
            if self.inventory[slot]
                .as_ref()
                .is_some_and(|item| !item.components().is_empty())
            {
                let menu_slot = match slot {
                    0..=8 => 36 + slot,
                    36..=39 => 44 - slot,
                    40 => 45,
                    _ => slot,
                };
                let blocking = self.blocking_sword();
                self.sync_inventory_slot(session, menu_slot, blocking)?;
                let active = &mut self.menus.active;
                if active.id() != 0 {
                    if let Some(index) = (0..active.slot_count())
                        .find(|&index| active.player_index(index) == Some(slot))
                    {
                        let packet = active.slot_sync_blocking(
                            index,
                            &self.inventory,
                            session.registry,
                            blocking,
                        )?;
                        session.conn.send(crate::menu::SET_SLOT, &packet)?;
                    } else {
                        self.send_slot(session.conn, session.registry, slot)?;
                    }
                }
            } else {
                self.send_slot(session.conn, session.registry, slot)?;
            }
        }
        if let Some(selected) = batch.selected {
            session.conn.send(107, &[selected as u8])?;
        }
        Ok(())
    }

    pub(in crate::play::game) fn poll_commands(
        &mut self,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        // At most one incoming owner task per pass. Preserve outgoing
        // remote command response order without blocking this connection.
        if session.slot.kick_message().is_none()
            && let Ok(request) = session.slot.command_requests.try_recv()
        {
            match request {
                Request::Equip(request) => self.dispenser_equip(session, *request)?,
                Request::TransferServer(payload) => {
                    session.conn.send(132, &payload)?;
                }
                Request::EnforceMode(mode) => {
                    self.apply_game_mode(mode, session, GameModeCause::Default)?;
                }
                Request::PluginMode(mode) => {
                    self.apply_game_mode(mode, session, GameModeCause::Plugin)?;
                }
                Request::AcceptedMode(mode) => {
                    session.slot.retire_mode();
                    self.commit_game_mode(mode, session)?;
                }
                Request::PluginSetVital(vital) => self.apply_plugin_vital(session, vital)?,
                Request::PluginDamage(damage) => self.apply_plugin_damage(session, damage)?,
                Request::PluginEffects(batch) => {
                    for edit in batch.take() {
                        self.apply_plugin_effect(session, edit)?;
                    }
                }
                Request::PluginState(edit) => self.apply_plugin_state(session, edit)?,
                Request::PluginAnimation(swing) => self.apply_swing(session, swing, false, false)?,
                Request::PluginSwing(offhand) => {
                    let swing = self.held_swing(offhand);
                    // API swings are server initiated, not inbound arm actions.
                    self.apply_swing(session, swing, false, false)?;
                }
                Request::PluginCooldown { group, ticks } => {
                    self.apply_plugin_cooldown(session, &group, ticks)?;
                }
                Request::PluginUpdateInventory => self.sync_contents(session)?,
                Request::PluginInventory => {
                    if let Some(batch) = session.slot.take_inventory_batch() {
                        self.commit_inventory_batch(session, batch)?;
                    }
                }
                Request::PluginOpenMenu {
                    token,
                    kind,
                    title,
                    contents,
                    callback,
                } => {
                    self.open_plugin_menu(session, token, kind, title, contents, callback)?;
                }
                Request::PluginCloseMenu(token) => self.close_plugin_menu(session, token)?,
                Request::Dialog(uuid, packet, body) => {
                    if uuid == session.slot.profile_id {
                        session.conn.send(packet, &body)?;
                    }
                }
                Request::CommandFeedback(reply) => session.command_reply(reply)?,
                Request::Whisper(packet) => super::message::receive(session, &packet)?,
                Request::Teleport(request) => request.apply(self, session)?,
                Request::Camera(target) => self.camera_request(session, target)?,
                Request::Target(action, receipt) if Instant::now() < receipt.until => {
                    self.apply_targeted(session, action, Some(receipt))?
                }
                Request::Spread { level, pos, until }
                    if Instant::now() < until
                        && !self.dead()
                        && !self.waiting
                        && self.ride.is_none()
                        && self.confirmed.is_some()
                        && session
                            .resolve_world(level.id())
                            .is_some_and(|world| super::spread::inside(world, pos)) =>
                {
                    self.controlled_teleport_to(
                        session,
                        level,
                        crate::play::PlayerLocation {
                            pos,
                            rotation: self.pose.rotation,
                        },
                        crate::play::TeleportCause::Command,
                    )?;
                }
                _ => {}
            }
        }
        while let Some(mut replies) = session.command_replies.pop_front() {
            while let Some(pending) = replies.queue.pop_front() {
                let reply = match pending.recv.try_recv() {
                    Ok(reply) => reply,
                    Err(mpsc::TryRecvError::Empty) if Instant::now() < pending.until => {
                        replies.queue.push_front(pending);
                        session.command_replies.push_front(replies);
                        return Ok(());
                    }
                    _ => pending.cancel(),
                };
                if let Some(tracker) = &mut replies.tracker {
                    tracker.track(reply);
                } else {
                    session.command_feedback = replies.admin_feedback.clone();
                    let result = session.command_reply(reply);
                    session.command_feedback = None;
                    result?;
                }
            }
            session.command_feedback = replies.admin_feedback;
            let result = match replies.tracker {
                Some(Tracker::Items(stage)) => super::item::resume(self, session, *stage),
                Some(tracker) => session.command_reply(tracker.finish()),
                None => Ok(()),
            };
            session.command_feedback = None;
            result?;
        }
        Ok(())
    }
}

#[test]
fn enchant_expiry_and_disconnected_sender_reject_staged_edit() {
    use crate::player_data::Item;
    let rejected = |receipt: Receipt| {
        let original = Item::new("iron_pickaxe", 1).unwrap();
        let mut slot = Some(Item::new("diamond_pickaxe", 1).unwrap());
        let success = team::translated("success", "changed", []);
        assert!(!receipt.accept(success, || slot = Some(original.clone())));
        assert_eq!(slot, Some(original));
    };
    let (late, pending) = channel(Instant::now(), || failure(enchant::RETIRED));
    rejected(late);
    assert_eq!(
        pending.wait().console().unwrap_err().to_string(),
        enchant::RETIRED
    );
    let (abandoned, pending) = channel(Instant::now() + TIMEOUT, missing_player);
    drop(pending);
    rejected(abandoned);
    let (cancelled, pending) = channel(Instant::now() + TIMEOUT, missing_player);
    assert_eq!(
        pending.cancel().console().unwrap_err().to_string(),
        "No player was found"
    );
    rejected(cancelled);
}

#[test]
fn experience_accepted_before_timeout_prevents_rollback() {
    let (receipt, pending) = channel(Instant::now() + TIMEOUT, missing_player);
    let reply = team::translated("success", "done", []);
    assert!(receipt.accept(reply, || panic!("rolled back valid edit")));
    // The command may have committed in the window between a console
    // receive timeout and taking the cancellation lock.
    assert_eq!(pending.cancel().console().unwrap(), "done");
}
