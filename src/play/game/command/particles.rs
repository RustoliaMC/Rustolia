use super::{
    Roster, World, mailbox, targets,
    team::{Arg, Reply, argument_error, failure, string, translated},
};
use crate::commands::particle::Particle;
use crate::play::{dimensions::Worlds, roster::Slot};
use crate::region::ChunkPos;
use std::collections::HashMap;

pub(in crate::play) fn execute(
    worlds: &Worlds,
    world: &World,
    roster: &Roster,
    sender: Option<i32>,
    origin: [f64; 3],
    rotation: [f32; 2],
    mut request: Particle,
) -> Reply {
    let viewers = if let Some(selector) = request.viewers.take() {
        let recipients: HashMap<_, _> =
            targets::select(worlds, world, roster, sender, origin, &selector.0)
                .into_iter()
                .filter(|t| t.player.is_some())
                .map(|t| (t.actor.id, t.actor.uuid))
                .collect();
        if recipients.is_empty() {
            return mailbox::missing_player();
        }
        Some(recipients)
    } else {
        None
    };
    let name = std::mem::take(&mut request.name);
    let radius = if request.force { 512. } else { 32. };
    let (pos, packet) = request.packet(origin, rotation);
    let failed = || {
        argument_error(
            "commands.particle.failed",
            Vec::new(),
            "The particle was not visible for anybody".into(),
        )
    };
    if !crate::play::game::allowed(pos) {
        return failed();
    }
    let chunk = ChunkPos::new((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4);
    if world.live.owner(chunk).is_none() {
        return failed();
    }
    let players = roster.entities_for(world.dimension());
    let live = world.live.clone();
    let count = Slot::on_region(&world.live, chunk, move || {
        players.command_particles(&live, pos, radius, packet, viewers.as_ref())
    });
    match count {
        Err(err) => failure(err.to_string()),
        Ok(0) => failed(),
        Ok(n) => {
            let mut reply = translated(
                "commands.particle.success",
                "Displaying particle %s",
                [Arg(string(&name), name)],
            );
            reply.value = n;
            reply
        }
    }
}
