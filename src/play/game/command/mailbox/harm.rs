use super::super::targets::{Target, select};
use super::*;
use crate::commands::{Harm, data::Selector};
use crate::nbt::Tag;
use crate::play::dimensions::Worlds;
use std::collections::HashMap;
use team::{Arg, translated};

#[derive(Clone)]
pub(in crate::play) struct Hit {
    pub kind: &'static str,
    pub amount: f32,
    pub kill: bool,
    pub direct: Option<Target>,
    pub cause: Option<Target>,
    pub at: Option<[f64; 3]>,
}

impl Hit {
    pub fn origin(&self) -> Option<[f64; 3]> {
        self.at
            .or_else(|| self.direct.as_ref().map(|t| t.actor.pos))
    }

    pub fn cause_player(&self) -> Option<&Target> {
        self.cause.as_ref().filter(|t| t.player.is_some())
    }

    pub fn event(&self) -> crate::play::CommandDamageSource {
        let actor = |t: &Target| (t.actor.id, t.actor.uuid, t.actor.kind, t.actor.pos);
        crate::play::CommandDamageSource {
            at: self.at,
            direct: self.direct.as_ref().map(actor),
            cause: self.cause.as_ref().map(actor),
        }
    }

    fn reply(&self, target: &Target, accepted: bool) -> Reply {
        if !self.kill && !accepted {
            return argument_error(
                "commands.damage.invulnerable",
                vec![],
                "Target is invulnerable to the given damage type".into(),
            );
        }
        let label = target.label();
        if self.kill {
            translated("commands.kill.success.single", "Killed %s", [label])
        } else {
            translated(
                "commands.damage.success",
                "Applied %s damage to %s",
                [
                    Arg(
                        Tag::Float(self.amount.to_bits()),
                        format!("{:?}", self.amount),
                    ),
                    label,
                ],
            )
        }
    }
}

#[derive(Clone)]
pub(in crate::play) struct Task {
    selected: Target,
    source: Arc<Hit>,
}

impl Task {
    pub(super) fn apply(
        &self,
        player: &mut Player,
        session: &mut Session<'_>,
    ) -> io::Result<Reply> {
        if self.selected.actor.id != session.slot.id
            || self.selected.actor.uuid != session.slot.profile_id
        {
            return Ok(missing_entity());
        }
        let accepted = player.command_damage(session, &self.source)?;
        Ok(self.source.reply(&self.selected, accepted))
    }
}

#[derive(Default)]
pub(super) struct Results {
    hits: usize,
    single: Option<Reply>,
}

impl Results {
    fn entity(&mut self, source: &Hit, target: &Target, result: io::Result<Option<bool>>) {
        match result {
            // Only the first successful kill needs its translated label.
            Ok(Some(_)) if source.kill && self.hits > 0 => self.hits += 1,
            Ok(Some(accepted)) => self.track(source.reply(target, accepted)),
            Ok(None) => self.track(missing_entity()),
            Err(e) => self.track(failure(e.to_string())),
        }
    }

    pub(super) fn track(&mut self, reply: Reply) {
        if !reply.failed {
            self.hits += 1;
        }
        if self.single.as_ref().is_none_or(|r| r.failed) {
            self.single = Some(reply);
        }
    }

    pub(super) fn finish(self) -> Reply {
        if self.hits < 2 {
            return self.single.unwrap_or_else(missing_entity);
        }
        let mut reply = translated(
            "commands.kill.success.multiple",
            "Killed %s entities",
            [team::count(self.hits)],
        );
        reply.value = self.hits as i32;
        reply
    }
}

struct Batch {
    queue: VecDeque<Pending>,
    results: Results,
    local: Option<Task>,
}

fn dispatch(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    origin: [f64; 3],
    rotation: [f32; 2],
    request: Harm,
) -> Result<Batch, Reply> {
    let resolve = |s: &Selector| select(worlds, world, roster, sender, origin, s);
    let targets = resolve(&request.targets);
    if targets.is_empty() {
        return Err(missing_entity());
    }
    let one = |s: &Selector| resolve(s).into_iter().next().ok_or_else(missing_entity);
    let direct = request.direct.as_ref().map(one).transpose()?;
    let cause = request
        .cause
        .as_ref()
        .map(one)
        .transpose()?
        .or_else(|| direct.clone());
    let source = Arc::new(Hit {
        kind: request.kind,
        amount: request.amount,
        kill: request.kill,
        direct,
        cause,
        at: request.position(rotation),
    });
    let mut batch = Batch {
        queue: VecDeque::new(),
        results: Results::default(),
        local: None,
    };
    let deadline = Instant::now() + TIMEOUT;
    let mut groups: Vec<Vec<Target>> = Vec::new();
    let mut by_chunk = HashMap::new();
    let single = targets.len() == 1;
    for selected in targets {
        if let Some(name) = &selected.player {
            if Some(selected.actor.id) == sender {
                batch.local = Some(Task {
                    selected,
                    source: source.clone(),
                });
                continue;
            }
            let queue = roster.command_target(name);
            let job = Task {
                selected,
                source: source.clone(),
            };
            match queue
                .ok_or_else(missing_entity)
                .and_then(|q| enqueue(&q, Action::Harm(Box::new(job)), deadline))
            {
                Ok(pending) => batch.queue.push_back(pending),
                Err(reply) => batch.results.track(reply),
            }
        } else if single || selected.actor.kind == "minecraft:ender_dragon" {
            // The dragon belongs to the fight owner, independent of its position.
            if let Some(mount) = worlds.get(selected.dimension) {
                let result = mount.world.harm_entity(selected.actor, source.clone());
                batch.results.entity(&source, &selected, result);
            }
        } else {
            let key = (selected.dimension.id(), selected.actor.chunk());
            let group = by_chunk.entry(key).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[*group].push(selected);
        }
    }
    for group in groups {
        let Some(mount) = worlds.get(group[0].dimension) else {
            continue;
        };
        let actors = group.iter().map(|target| target.actor).collect();
        match mount.world.harm_entities(actors, source.clone()) {
            Ok(results) => {
                for (target, result) in group.iter().zip(results) {
                    batch.results.entity(&source, target, result);
                }
            }
            Err(error) => batch.results.track(failure(error.to_string())),
        }
    }
    Ok(batch)
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    origin: [f64; 3],
    request: Harm,
) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cannot wait for a player command on a tick owner",
        ));
    }
    let mut batch = match dispatch(worlds, world, roster, None, origin, [0.; 2], request) {
        Ok(batch) => batch,
        Err(reply) => return reply.console(),
    };
    for pending in batch.queue {
        batch.results.track(pending.wait());
    }
    batch.results.finish().console()
}

pub(in crate::play::game) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    request: Harm,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.command_reply(missing_entity());
    };
    if session.command_replies.len() >= CAPACITY {
        return session.command_reply(failure("Too many pending player commands"));
    }
    let mut batch = match dispatch(
        worlds,
        session.world,
        &session.slot.roster,
        Some(session.slot.id),
        player.pose.pos,
        player.pose.rotation,
        request,
    ) {
        Ok(batch) => batch,
        Err(reply) => return session.command_reply(reply),
    };
    if let Some(job) = batch.local {
        batch.results.track(job.apply(player, session)?);
    }
    if batch.queue.is_empty() {
        session.command_reply(batch.results.finish())
    } else {
        session.command_replies.push_back(PendingReplies {
            queue: batch.queue,
            tracker: Some(Tracker::Harm(batch.results)),
        });
        Ok(())
    }
}

#[test]
fn harm_results_count_only_resolved_targets_and_keep_the_single_label() -> io::Result<()> {
    let mut actor = None;
    Selector::Uuid([1; 16]).consider(
        &mut actor,
        [0.; 3],
        [0.; 3],
        1,
        [1; 16],
        "minecraft:bat",
        None,
    );
    let bat = Target {
        actor: actor.unwrap(),
        player: None,
        dimension: crate::level::BuiltinDimension::Overworld,
    };
    let mut source = Hit {
        kind: "minecraft:generic_kill",
        amount: f32::MAX,
        kill: true,
        direct: None,
        cause: None,
        at: None,
    };
    let mut single = Results::default();
    single.entity(&source, &bat, Ok(None));
    single.entity(&source, &bat, Ok(Some(true)));
    single.entity(&source, &bat, Ok(None));
    let reply = single.finish();
    assert_eq!(reply.value, 1);
    assert_eq!(reply.console()?, "Killed Bat");

    let mut multiple = Results::default();
    multiple.entity(&source, &bat, Ok(Some(true)));
    multiple.entity(&source, &bat, Ok(None));
    multiple.entity(&source, &bat, Ok(Some(true)));
    let reply = multiple.finish();
    assert_eq!(reply.value, 2);
    assert_eq!(reply.console()?, "Killed 2 entities");

    source.kill = false;
    source.kind = "minecraft:generic";
    source.amount = 1.;
    let mut damage = Results::default();
    damage.entity(&source, &bat, Ok(Some(false)));
    assert!(damage.finish().failed);
    Ok(())
}
