//! Environment callbacks observe the staged block before the change.
use super::{Frame, LiveAccess, live_access};
use crate::commands::Dispatch;
use rustolia::chunk::{BlockState, ChunkData};
use rustolia::chunk_wire::ChunkIds;
use rustolia::play::{
    DecayEvents, EntityChangeBlockEvent, EntityChangeBlockEvents, EntityChangeSource, FormEvents,
};
use rustolia::region::ChunkPos;
use rustolia::scheduler::TickWorld;
use std::sync::Arc;

pub(super) fn note(callback: Dispatch) -> rustolia::play::NoteEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut data = Vec::with_capacity(14);
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        data.extend([event.instrument, event.note]);
        let reply = frame.event_reply(&live.players, callback, -1, 191, data)?;
        let (instrument, note) = reply.strip_prefix("play ")?.split_once(' ')?;
        Some((instrument.parse().ok()?, note.parse().ok()?))
    })
}

pub(super) fn decay(callback: Dispatch) -> DecayEvents {
    Arc::new(move |event| {
        let Some((live, frame)) = prepare(event.pos, &event.old, event.chunk, &event.owner) else {
            return false;
        };
        let proposal = match event.fade {
            Some(state) => live.registry.block_id(&state),
            None => Some(u32::MAX), // LeavesDecayEvent has no proposal.
        };
        proposal
            .and_then(|id| {
                frame.event_reply(&live.players, callback, -1, 32, payload(event.pos, id))
            })
            .as_deref()
            == Some("allow")
    })
}

pub(super) fn destroy(callback: Dispatch) -> rustolia::play::BlockDestroyEvents {
    Arc::new(move |event| {
        let (live, frame) = prepare(event.pos, &event.old, event.chunk, &event.owner)?;
        let mut input = payload(event.pos, live.registry.block_id(&event.new)?);
        input.extend(event.experience.to_be_bytes());
        input.push(u8::from(event.drops));
        let reply = frame.event_reply(&live.players, callback, -1, 251, input)?;
        let mut fields = reply.strip_prefix("destroy ")?.split(' ');
        let effect = match fields.next()? {
            "-" => None,
            value => {
                let id = value.parse().ok()?;
                live.registry.block_state(id)?;
                Some(id)
            }
        };
        let experience = fields.next()?.parse::<i32>().ok()?.max(0);
        let drops = fields.next()?.parse().ok()?;
        if fields.next().is_some() {
            return None;
        }
        Some(rustolia::play::BlockDestroyReply { effect, experience, drops })
    })
}

pub(super) fn form(callback: Dispatch) -> FormEvents {
    Arc::new(move |event| {
        let (live, frame) = prepare(event.pos, &event.old, event.chunk, &event.owner)?;
        let sender = if let Some(uuid) = event.player {
            let player = live.players.get(uuid)?;
            if player.is_retired() || !event.owner.owns(player.attached_chunk()?) {
                return None;
            }
            i32::try_from(player.id()).ok()?
        } else {
            -1
        };
        let proposal = live.registry.block_id(&event.new)?;
        let mut input = payload(event.pos, proposal);
        if let Some((id, mob)) = event.snow_golem.or(event.wither_rose) {
            if sender != -1 || !event.owner.owns(mob.pose.chunk())
                || !(*event.new.name() == "minecraft:wither_rose" && mob.health <= 0.
                    || *event.new.name() == "minecraft:snow" && mob.kind == "minecraft:snow_golem")
            {
                return None;
            }
            input.extend(id.to_be_bytes());
            super::write_mob(&live, &mut input, mob.uuid, mob.kind, mob.pose, mob.health)?;
        }
        let reply = frame.event_reply(&live.players, callback, sender, 33, input)?;
        live.state_reply(&reply, proposal, event.new)
    })
}

pub(super) fn egg(callback: Dispatch) -> rustolia::play::DragonEggFormEvents {
    Arc::new(move |event| {
        let (live, frame) = prepare(event.pos, &event.old, event.chunk, &event.owner)?;
        if frame.dimension()
            != i32::from(super::dimensions::code(
                rustolia::level::BuiltinDimension::End,
            ))
        {
            return None;
        }
        let proposal = live.registry.block_id(&event.new)?;
        let mut data = payload(event.pos, proposal);
        data.push(u8::from(event.cancelled));
        let reply = frame.event_reply(&live.players, callback, -1, 89, data)?;
        live.state_reply(&reply, proposal, event.new)
    })
}

pub(super) fn changing(callback: Dispatch) -> EntityChangeBlockEvents {
    Arc::new(move |event| change(event, callback).as_deref() == Some("allow"))
}

fn change(event: EntityChangeBlockEvent, callback: Dispatch) -> Option<String> {
    if let EntityChangeSource::Player(uuid) = event.source {
        let live = live_access()?;
        let [x, y, z] = event.pos;
        if event.chunk.block(x, y, z)? != &event.old {
            return None;
        }
        let (sender, frame) = Frame::player(&live, uuid, &event.owner, event.chunk)?;
        let mut block = payload(event.pos, live.registry.block_id(&event.new)?);
        block.push(u8::from(event.default_cancelled));
        return frame.event_reply(&live.players, callback, sender, 64, block);
    }
    let (live, frame) = prepare(event.pos, &event.old, event.chunk, &event.owner)?;
    let dimension = frame.dimension();
    let mut block = payload(event.pos, live.registry.block_id(&event.new)?);
    block.push(u8::from(event.default_cancelled));
    let sender = match event.source {
        EntityChangeSource::Falling {
            id,
            uuid,
            pose,
            state,
            start,
            ticks,
        } => {
            if !event.owner.owns(pose.chunk())
                || (ticks == 0 && start != event.pos)
                || (ticks > 0 && state != event.new)
            {
                return None;
            }
            block.push(dimension as u8);
            for value in start {
                block.extend(value.to_be_bytes());
            }
            super::falling(
                &mut block,
                id,
                uuid,
                pose,
                live.registry.block_id(&state)?,
                ticks,
            );
            -1
        }
        EntityChangeSource::Mob(id, mob) => {
            if !event.owner.owns(mob.pose.chunk()) {
                return None;
            }
            block.extend(id.to_be_bytes());
            super::animals::write_mob(&live, &mut block, mob.uuid, mob.kind, mob.pose, mob.health)?;
            -1
        }
        EntityChangeSource::Player(_) => unreachable!(),
        EntityChangeSource::Projectile(impact) => {
            let shot = *impact;
            if !Arc::ptr_eq(&shot.owner, &event.owner)
                || !event.owner.owns(shot.pose.chunk())
                || !matches!(&shot.hit, rustolia::play::PotionHit::Block(pos, _) if *pos == event.pos)
                || (*event.old.name() != "minecraft:decorated_pot" && *event.old.name() != "minecraft:tnt"
                    && *event.old.name() != "minecraft:big_dripleaf")
            {
                return None;
            }
            // Use the same entity snapshots as the preceding impact. The
            // final byte selects the appropriate actor codec on the host.
            let (sender, mut data, tag) = projectile(&live, shot)?;
            data.extend(block);
            data.push(tag);
            return frame.event_reply(&live.players, callback, sender, 170, data);
        }
        EntityChangeSource::Lightning(bolt) => {
            if !event.owner.owns(bolt.2.chunk()) {
                return None;
            }
            let mut data = Vec::with_capacity(93);
            super::entity_pose(&mut data, bolt);
            data.extend(block);
            return frame.event_reply(&live.players, callback, -1, 128, data);
        }
        EntityChangeSource::Potion {
            id,
            uuid,
            pose,
            ticks,
            item,
            shooter,
            shooter_uuid,
            left_shooter,
        } => {
            if !event.owner.owns(pose.chunk()) || item.count != 1 {
                return None;
            }
            let sender = super::animals::shooter(&live, &event.owner, Some(shooter_uuid), shooter);
            let mut data =
                super::animals::impact(id, uuid, pose, ticks, 0, left_shooter, Some(shooter_uuid));
            rustolia::menu::write_stack(&mut data, &live.registry, Some(&item)).ok()?;
            data.extend(block);
            return frame.event_reply(&live.players, callback, sender, 67, data);
        }
    };
    frame.event_reply(&live.players, callback, sender, 64, block)
}

pub(super) fn projectile(
    live: &LiveAccess,
    shot: rustolia::play::BottleImpact,
) -> Option<(i32, Vec<u8>, u8)> {
    let snapshot = match (&shot.arrow, &shot.fireball, &shot.rocket) {
        (Some(arrow), None, None)
            if arrow.id == shot.projectile && arrow.uuid == shot.uuid =>
        {
            (-1, super::arrows::actor(arrow)?, 1)
        }
        (None, Some(fireball), None)
            if fireball.id == shot.projectile && fireball.uuid == shot.uuid =>
        {
            (-1, super::fireballs::actor(fireball)?, 2)
        }
        (None, None, Some(rocket))
            if rocket.id == shot.projectile
                && rocket.uuid == shot.uuid
                && !rocket.attached =>
        {
            let sender = super::animals::shooter(
                live,
                &shot.owner,
                shot.shooter_uuid,
                shot.shooter,
            );
            let mut data = Vec::new();
            crate::commands::rocket_source(&mut data, rocket)?;
            (sender, data, 3)
        }
        (None, None, None) => {
            let (_, sender, data, _) = super::animals::thrown_frame(live, shot, 0)?;
            (sender, data, 0)
        }
        _ => return None,
    };
    Some(snapshot)
}

fn prepare(
    [x, y, z]: [i32; 3],
    old: &BlockState,
    data: Arc<ChunkData>,
    owner: &Arc<TickWorld>,
) -> Option<(Arc<LiveAccess>, Frame)> {
    let live = live_access()?;
    let chunk = ChunkPos::new(x >> 4, z >> 4);
    if data.pos() != chunk || data.block(x, y, z)? != old {
        return None;
    }
    let frame = Frame::local(&live, owner, data)?;
    Some((live, frame))
}

fn payload(pos: [i32; 3], proposal: u32) -> Vec<u8> {
    let mut input = Vec::with_capacity(16);
    for coord in pos {
        input.extend(coord.to_be_bytes());
    }
    input.extend(proposal.to_be_bytes());
    input
}
