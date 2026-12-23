//! Entity-specific command execution. Resolve each selector once, preserve
//! the issuing camera's origin, then queue work against individual logins.
use super::super::{
    execute,
    targets::{self, Target},
};
use super::*;
use crate::commands::view::{
    Action as Input, Animation, IconEdit, Post, Request as ViewRequest, Turn,
};
use crate::play::dimensions::Worlds;
use team::translated;
mod display;
mod ride;
pub(in crate::play) use display::list_waypoints;

#[derive(Clone)]
enum Operation {
    Ride(Option<Target>),
    Post(Post),
    Waypoint(IconEdit),
    Animate(Animation),
    Spectate(Option<Target>),
}

#[derive(Clone)]
pub(in crate::play) struct Task {
    selected: Target,
    operation: Operation,
}

fn success(action: Animation, target: &Target) -> Reply {
    match action {
        Animation::Rotate(_) => {
            translated("commands.rotate.success", "Rotated %s", [target.label()])
        }
        Animation::Swing(_) => translated(
            "commands.swing.success.single",
            "Made %s swing an arm",
            [target.label()],
        ),
    }
}

impl Task {
    pub(super) fn apply(
        &self,
        player: &mut Player,
        session: &mut Session<'_>,
    ) -> io::Result<Reply> {
        if session.slot.id != self.selected.actor.id
            || session.slot.profile_id != self.selected.actor.uuid
        {
            return Ok(missing_entity());
        }
        let reply = match &self.operation {
            Operation::Ride(vehicle) => {
                let state = if self.selected.dimension != session.world.dimension() {
                    crate::commands::view::RideResult::Missing
                } else {
                    player.command_ride(session, vehicle.as_ref().map(|t| t.actor))?
                };
                ride::feedback(&self.selected, vehicle.as_ref(), state)
            }
            Operation::Post(action) => {
                display::post(&mut player.post_effects, action, self.selected.label())
            }
            Operation::Waypoint(edit) => {
                if player.waypoint.opaque {
                    return Ok(failure("Unsupported saved waypoint data"));
                }
                player.waypoint.apply(edit);
                session.slot.remember_waypoint(&player.waypoint);
                display::modified(edit)
            }
            Operation::Animate(action) => {
                match *action {
                    Animation::Rotate(turn) => {
                        let old = player.pose.rotation;
                        let angles = turn.rotation(player.pose.pos, old);
                        if !angles.iter().all(|n| n.is_finite()) {
                            return Ok(failure("Invalid rotation"));
                        }
                        let (packet, body) = turn.packet(old);
                        player.pose.rotation = angles;
                        session.conn.send(packet, &body)?;
                        if !player.waiting {
                            session.publish(player);
                            player.confirm_pose(session.world);
                        }
                    }
                    Animation::Swing(swing) => {
                        player.swing_animation(session, swing, false, false)?
                    }
                }
                success(*action, &self.selected)
            }
            Operation::Spectate(target) => {
                if target
                    .as_ref()
                    .is_some_and(|t| t.actor.id == session.slot.id)
                {
                    return Ok(failure("Cannot spectate yourself"));
                }
                if player.abilities.mode != crate::commands::GameMode::Spectator {
                    return Ok(failure(format!(
                        "{} is not in spectator mode",
                        self.selected.label().1
                    )));
                }
                if !player.command_camera(session, target.as_ref())? {
                    return Ok(target.as_ref().map_or_else(missing_entity, |t| {
                        failure(format!("{} cannot be spectated", t.label().1))
                    }));
                }
                if let Some(t) = target {
                    translated(
                        "commands.spectate.success.started",
                        "Now spectating %s",
                        [t.label()],
                    )
                } else {
                    translated(
                        "commands.spectate.success.stopped",
                        "No longer spectating an entity",
                        [],
                    )
                }
            }
        };
        Ok(reply)
    }
}

#[derive(Default)]
pub(super) struct Results {
    count: usize,
    first: Option<Reply>,
    post: Option<Post>,
}

impl Results {
    pub(super) fn track(&mut self, reply: Reply) {
        if !reply.failed {
            self.count += 1;
        }
        if self.first.as_ref().is_none_or(|r| r.failed) {
            self.first = Some(reply)
        }
    }
    pub(super) fn finish(self) -> Reply {
        if self.count < 2 {
            return self
                .first
                .unwrap_or_else(|| failure("No living entities were found to swing"));
        }
        if let Some(action) = self.post {
            let mut reply = display::success(&action, team::count(self.count), true);
            reply.value = self.count as i32;
            return reply;
        }
        let mut result = translated(
            "commands.swing.success.multiple",
            "Made %s entities swing their arms",
            [team::count(self.count)],
        );
        result.value = self.count as i32;
        result
    }
}

#[derive(Default)]
struct Batch {
    queue: VecDeque<Pending>,
    results: Results,
    local: Option<Task>,
}

fn dispatch(
    worlds: &Worlds,
    roster: &Roster,
    local: Option<i32>,
    resolve: impl Fn(&crate::commands::data::Selector, bool) -> Vec<Target>,
    rotation: [f32; 2],
    request: ViewRequest,
) -> Result<Batch, Reply> {
    let one = |selector: &crate::commands::data::Selector| {
        resolve(selector, false)
            .into_iter()
            .next()
            .ok_or_else(missing_entity)
    };
    let operation = match &request.action {
        Input::Ride(vehicle) => Operation::Ride(vehicle.as_ref().map(one).transpose()?),
        Input::Post(action) => Operation::Post(action.clone()),
        Input::Waypoint(edit) => Operation::Waypoint(edit.clone()),
        Input::Spectate(target) => {
            let target = target.as_ref().map(one).transpose()?;
            if !request.explicit && local.is_none() {
                return Err(argument_error(
                    "permissions.requires.player",
                    vec![],
                    "A player is required to run this command here".into(),
                ));
            }
            Operation::Spectate(target)
        }
        Input::Facing(other, eyes) => {
            let facing = one(other)?;
            let actor = facing.actor;
            let mut pos = actor.pos;
            if *eyes {
                let height = if facing.player.is_some() {
                    roster
                        .entities_for(facing.dimension)
                        .state(actor.id)
                        .map(|p| p.eye_height)
                } else {
                    let center = crate::auxiliary::EntityPose {
                        pos,
                        ..Default::default()
                    }
                    .chunk();
                    worlds
                        .get(facing.dimension)
                        .and_then(|m| {
                            m.world
                                .camera_entity(Some(center), actor.id, Some(actor.uuid))
                        })
                        .map(|(_, height, _)| height)
                };
                pos[1] += height.unwrap_or(0.);
            }
            Operation::Animate(Animation::Rotate(Turn::Facing(
                pos,
                Some((actor.id, *eyes)),
            )))
        }
        Input::Swing(swing) => {
            if !request.explicit && local.is_none() {
                return Err(argument_error(
                    "permissions.requires.entity",
                    vec![],
                    "An entity is required to run this command here".into(),
                ));
            }
            Operation::Animate(Animation::Swing(*swing))
        }
        _ => Operation::Animate(Animation::Rotate(
            request.action.turn(rotation).ok_or_else(missing_entity)?,
        )),
    };
    let targets = resolve(
        &request.targets,
        matches!(operation, Operation::Spectate(_) | Operation::Post(_)),
    );
    if targets.is_empty() {
        return Err(
            if matches!(operation, Operation::Spectate(_) | Operation::Post(_)) {
                missing_player()
            } else {
                missing_entity()
            },
        );
    }
    let mut batch = Batch::default();
    if let Operation::Post(post) = &operation {
        batch.results.post = Some(post.clone());
    }
    let deadline = Instant::now() + TIMEOUT;
    for selected in targets {
        if let Operation::Ride(Some(vehicle)) = &operation
            && selected.dimension != vehicle.dimension
        {
            return Err(failure("Cannot mount entities cross-region"));
        }
        if let Some(name) = &selected.player {
            if Some(selected.actor.id) == local {
                batch.local = Some(Task {
                    selected,
                    operation: operation.clone(),
                });
                continue;
            }
            let queue = roster.command_target(name);
            let task = Task {
                selected,
                operation: operation.clone(),
            };
            match queue
                .ok_or_else(missing_entity)
                .and_then(|q| enqueue(&q, Action::View(Box::new(task)), deadline))
            {
                Ok(pending) => batch.queue.push_back(pending),
                Err(reply) => batch.results.track(reply),
            }
        } else if let Operation::Ride(vehicle) = &operation {
            let mount = worlds.get(selected.dimension).ok_or_else(missing_entity)?;
            let reply = match mount
                .world
                .command_ride_mob(selected.actor, vehicle.as_ref().map(|t| t.actor))
            {
                Ok(state) => ride::feedback(&selected, vehicle.as_ref(), state),
                Err(error) => failure(error.to_string()),
            };
            batch.results.track(reply);
        } else if let Operation::Waypoint(edit) = &operation {
            let mount = worlds.get(selected.dimension).ok_or_else(missing_entity)?;
            let reply = match mount.world.modify_waypoint(selected.actor, edit.clone()) {
                Ok(true) => display::modified(edit),
                Ok(false) => argument_error(
                    "argument.waypoint.invalid",
                    vec![],
                    "Selected entity is not a waypoint".into(),
                ),
                Err(error) => failure(error.to_string()),
            };
            batch.results.track(reply);
        } else if let Operation::Animate(animation) = operation {
            let mount = worlds.get(selected.dimension).ok_or_else(missing_entity)?;
            match mount.world.animate_entity(selected.actor, animation) {
                Ok(true) => batch.results.track(success(animation, &selected)),
                Ok(false) if matches!(animation, Animation::Swing(_)) => {}
                Ok(false) => batch.results.track(missing_entity()),
                Err(e) => batch.results.track(failure(e.to_string())),
            }
        } else {
            return Err(missing_player());
        }
    }
    Ok(batch)
}

pub(in crate::play) fn console(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    origin: [f64; 3],
    request: ViewRequest,
) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cannot wait for a player command on a tick owner",
        ));
    }
    let mut batch = match dispatch(
        worlds,
        roster,
        None,
        |selector, players| {
            targets::select_in(Some(worlds), world, roster, None, origin, selector, players)
        },
        [0.; 2],
        request,
    ) {
        Ok(batch) => batch,
        Err(reply) => return reply.console(),
    };
    for pending in batch.queue {
        batch.results.track(pending.wait());
    }
    batch.results.finish().console()
}

pub(in crate::play::game::command) fn player(
    player: &mut Player,
    session: &mut Session<'_>,
    source: &execute::Source,
    mut request: ViewRequest,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.command_reply(missing_entity());
    };
    if session.command_replies.len() >= CAPACITY {
        return session.command_reply(failure("Too many pending player commands"));
    }
    if let Input::Location(origin, Some(_)) = &mut request.action {
        *origin = source.anchored(session);
    }
    let mut batch = match dispatch(
        worlds,
        &session.slot.roster,
        Some(session.slot.id),
        |selector, players| source.select_arg(session, selector, players),
        source.rotation,
        request,
    ) {
        Ok(batch) => batch,
        Err(reply) => return session.command_reply(reply),
    };
    if let Some(task) = batch.local {
        batch.results.track(task.apply(player, session)?);
    }
    if batch.queue.is_empty() {
        session.command_reply(batch.results.finish())
    } else {
        session.command_replies.push_back(PendingReplies {
            queue: batch.queue,
            admin_feedback: None,
            tracker: Some(Tracker::View(batch.results)),
        });
        Ok(())
    }
}
