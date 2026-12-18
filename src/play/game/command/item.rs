//! ItemCommands. Resolve entity identities once, read all slot sources and
//! only then distribute the copies. Player tasks run on their own connection.
mod holders;
mod inventory;
pub(in crate::play) mod loot;
mod mount;
mod response;

use super::{Player, Roster, Session, World, mailbox, targets, team};
use crate::commands::item::{self, Mode, Modifier, Request, Slots, Source, Target};
use crate::level::BuiltinDimension;
use crate::play::dimensions::Worlds;
use crate::player_data::Item;
use crate::registry::RegistrySnapshot;
use std::{
    io,
    sync::{Arc, OnceLock},
};
use team::{Reply, failure};

type Stack = Option<Item>;
type Read = Arc<OnceLock<Vec<Stack>>>;
type Jobs = Vec<(String, Task)>;

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}

#[derive(Clone)]
enum Holder {
    Entity(targets::Target),
    Block(BuiltinDimension, [i32; 3]),
}

impl Holder {
    fn player(&self) -> Option<(i32, &str)> {
        if let Self::Entity(t) = self {
            return t.player.as_deref().map(|name| (t.actor.id, name));
        }
        None
    }

    fn level<'a>(&self, worlds: &'a Worlds) -> io::Result<&'a World> {
        let dim = match self {
            Self::Entity(t) => t.dimension,
            Self::Block(dim, _) => *dim,
        };
        Ok(&worlds
            .get(dim)
            .ok_or_else(|| invalid("World unavailable"))?
            .world)
    }
}

#[derive(Clone)]
pub(in crate::play) enum Task {
    Read(i32, Arc<Slots>, Read),
    Write(i32, Arc<Edit>),
}

pub(in crate::play) struct Edit {
    slots: Slots,
    mode: Mode,
    items: Vec<Stack>,
    modifier: Vec<Modifier>,
    known: bool,
    loot: Option<loot::Assignment>,
}

impl Edit {
    /// Called only for applicable slots, in SlotRanges order. Source
    /// iteration restarts separately for each target, even on partial writes.
    fn get(&self, i: usize, old: &Stack, registry: &RegistrySnapshot) -> io::Result<Option<Stack>> {
        Ok(match self.mode {
            Mode::Replace => self.items.get(i).cloned(),
            Mode::Fill => Some(self.items[i % self.items.len()].clone()),
            Mode::Override => Some(self.items.get(i).cloned().flatten()),
            Mode::Modify if old.is_some() => {
                Some(item::apply(old.clone(), &self.modifier, registry)?)
            }
            Mode::Modify => None,
        })
    }

    fn select(
        &self,
        slots: &mut Vec<(u16, Stack)>,
        registry: &RegistrySnapshot,
    ) -> io::Result<usize> {
        let mut selected = 0;
        let mut count = 0;
        for i in 0..slots.len() {
            let (slot, old) = &slots[i];
            // LootCommand advances the source even over missing SlotAccess
            // entries. ItemCommands advances only over applicable slots.
            let source = if self.loot.is_some() {
                usize::from(slot - self.slots.ids[0])
            } else {
                i
            };
            let Some(new) = self.get(source, old, registry)? else {
                continue;
            };
            selected += 1;
            // LivingEntity.createEquipmentSlotAccess leaves head and
            // hands unrestricted, chest / legs / feet require the right slot.
            if (100..=102).contains(slot)
                && let Some(item) = &new
                && crate::menu::metadata(registry, item)?.equipment_slot != Some((*slot - 98) as u8)
            {
                continue;
            }
            let id = *slot;
            slots[count] = (id, new);
            count += 1;
        }
        slots.truncate(count);
        if count == 0 && self.loot.is_none() {
            return Err(if selected == 0 {
                unknown(&self.slots, false)
            } else {
                invalid("No targets accepted items into specified slots")
            });
        }
        Ok(count)
    }
}

fn unknown(slots: &Slots, source: bool) -> io::Error {
    let side = if source { "source" } else { "target" };
    invalid(format!("The {side} does not have slot {}", slots.name))
}

pub(super) struct Reads {
    target: Vec<Holder>,
    edit: Edit,
    slots: Option<Arc<Slots>>,
    inputs: Vec<Read>,
    error: Option<Reply>,
}

pub(super) enum Stage {
    Read(Reads),
    Write(response::Results),
    Loot(loot::Results),
}

impl Stage {
    pub(super) fn track(&mut self, reply: Reply) {
        match self {
            Self::Read(p) if reply.failed && p.error.is_none() => p.error = Some(reply),
            Self::Read(_) => {}
            Self::Write(p) => p.track(reply),
            Self::Loot(p) => p.track(reply),
        }
    }
}

struct Context<'a> {
    worlds: &'a Worlds,
    world: &'a World,
    roster: &'a Roster,
    sender: Option<i32>,
    origin: [f64; 3],
}

impl Context<'_> {
    fn holders(&self, target: &Target) -> io::Result<Vec<Holder>> {
        match target {
            Target::Block(pos) => Ok(vec![Holder::Block(self.world.dimension(), *pos)]),
            Target::Entity(selector) => {
                let targets = targets::select(
                    self.worlds,
                    self.world,
                    self.roster,
                    self.sender,
                    self.origin,
                    selector,
                );
                if targets.is_empty() {
                    return Err(invalid("No entity was found"));
                }
                Ok(targets.into_iter().map(Holder::Entity).collect())
            }
        }
    }

    /// Expand loaded item modifier names from the active data packs.
    fn resolve_modifiers(&self, modifiers: Vec<Modifier>) -> io::Result<Vec<Modifier>> {
        item::resolve_references(modifiers, |id| self.world.item_modifier(id))
            .map_err(|error| invalid(error.to_string()))
    }

    fn read(&self, request: Request) -> io::Result<(Reads, Jobs)> {
        let Request {
            target,
            slots,
            mode,
            source,
        } = request;
        let mut result = Reads {
            target: self.holders(&target)?,
            edit: Edit {
                slots,
                mode,
                items: Vec::new(),
                modifier: Vec::new(),
                known: false,
                loot: None,
            },
            inputs: Vec::new(),
            slots: None,
            error: None,
        };
        let mut jobs = Vec::new();
        match source {
            Source::With(item) => {
                result.edit.known = true;
                result.edit.items.push(item);
            }
            Source::Modify(function) => result.edit.modifier = self.resolve_modifiers(function)?,
            Source::From(source, slots, modifier) => {
                let slots = Arc::new(slots);
                let holders = self.holders(&source)?;
                if holders.len().saturating_mul(slots.ids.len()) > 32768 {
                    return Err(invalid("Too many source slots"));
                }
                for holder in holders {
                    let input = Read::default();
                    if let Some((id, name)) = holder.player() {
                        jobs.push((name.into(), Task::Read(id, slots.clone(), input.clone())));
                    } else {
                        let values = holder.read(self.worlds, slots.clone())?;
                        let _ = input.set(values);
                    }
                    result.inputs.push(input);
                }
                result.slots = Some(slots);
                result.edit.modifier = self.resolve_modifiers(modifier)?;
            }
        }
        Ok((result, jobs))
    }
}

impl Reads {
    fn write(
        mut self,
        worlds: &Worlds,
        registry: &RegistrySnapshot,
    ) -> Result<(response::Results, Jobs), Reply> {
        if let Some(reply) = self.error {
            return Err(reply);
        }
        if let Some(slots) = self.slots {
            for input in self.inputs {
                let values = input.get().ok_or_else(mailbox::missing_entity)?;
                for old in values {
                    self.edit.items.push(
                        item::apply(old.clone(), &self.edit.modifier, registry)
                            .map_err(|e| failure(e.to_string()))?,
                    );
                }
            }
            if self.edit.items.is_empty() {
                return Err(failure(unknown(&slots, true).to_string()));
            }
        }
        let edit = Arc::new(self.edit);
        let mut results = response::Results::new(&edit, registry);
        let mut jobs = Vec::new();
        for holder in self.target {
            if let Some((id, name)) = holder.player() {
                jobs.push((name.into(), Task::Write(id, edit.clone())));
            } else {
                let reply = holder
                    .write(worlds, edit.clone())
                    .unwrap_or_else(|error| failure(error.to_string()));
                results.track(reply);
            }
        }
        Ok((results, jobs))
    }
}

pub(super) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    request: Request,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.command_reply(failure("World unavailable"));
    };
    let context = Context {
        worlds,
        world: session.world,
        roster: &session.slot.roster,
        sender: Some(session.slot.id),
        origin: player.pose.pos,
    };
    match context.read(request) {
        Ok((plan, jobs)) => mailbox::items(player, session, Stage::Read(plan), jobs),
        Err(error) => session.command_reply(failure(error.to_string())),
    }
}

pub(super) fn resume(
    player: &mut Player,
    session: &mut Session<'_>,
    stage: Stage,
) -> io::Result<()> {
    match stage {
        Stage::Read(p) => {
            let Some(worlds) = session.worlds else {
                return session.command_reply(failure("World unavailable"));
            };
            match p.write(worlds, session.registry) {
                Ok((results, jobs)) => mailbox::items(player, session, Stage::Write(results), jobs),
                Err(reply) => session.command_reply(reply),
            }
        }
        Stage::Write(p) => session.command_reply(p.finish()),
        Stage::Loot(p) => session.command_reply(p.finish()),
    }
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    origin: [f64; 3],
    request: Request,
) -> io::Result<String> {
    let registry = world
        .registry
        .as_deref()
        .ok_or_else(|| invalid("Missing item registry"))?;
    let context = Context {
        worlds,
        world,
        roster,
        sender: None,
        origin,
    };
    let (mut plan, jobs) = context.read(request)?;
    mailbox::console_items(roster, jobs, |r| {
        if r.failed && plan.error.is_none() {
            plan.error = Some(r)
        }
    });
    let (mut results, jobs) = match plan.write(worlds, registry) {
        Ok(pair) => pair,
        Err(reply) => return reply.console(),
    };
    mailbox::console_items(roster, jobs, |r| results.track(r));
    results.finish().console()
}

pub(super) fn task(
    player: &mut Player,
    session: &mut Session<'_>,
    task: Task,
    receipt: mailbox::Receipt,
) -> io::Result<()> {
    if !receipt.pending() {
        return Ok(());
    }
    let reply = match task {
        Task::Read(id, slots, sink) if session.slot.id == id => {
            let items = inventory::read(player, &slots);
            let handle = session.slot.entity_handle();
            let center = session.view.center;
            if matches!(
                session.slot.on_owner(&session.world.live, move || {
                    handle.while_attached(center, || sink.set(items).is_ok())
                }),
                Ok(Some(true))
            ) {
                Reply::plain(String::new())
            } else {
                mailbox::missing_entity()
            }
        }
        Task::Write(id, edit) if session.slot.id == id => {
            return inventory::write(player, session, edit, receipt);
        }
        _ => mailbox::missing_entity(),
    };
    receipt.accept(reply, || {});
    Ok(())
}
