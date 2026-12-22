//! Bounded TNT actor snapshots shared by priming, the subsequent block
//! list, and the deferred damage receipt on each affected player's owner.
use super::{Frame, dimensions, live_access};
use crate::commands::Dispatch;
use rustolia::play::{TntAction, TntCause, TntEvents, TntSource};
use std::sync::Arc;

// Contact and portal snapshots carry the stable owner identity. The host
// resolves a live source only on the same world and region as the event.
pub(super) fn primed(
    data: &mut Vec<u8>,
    actor: (i32, [u8; 16], rustolia::auxiliary::EntityPose),
    fuse: i32,
    radius: f32,
    incendiary: bool,
    source: Option<[u8; 16]>,
) -> Option<()> {
    if actor.0 <= 0 || !radius.is_finite() || radius < 0.0 {
        return None;
    }
    super::entity_pose(data, actor);
    data.extend(fuse.to_be_bytes());
    data.extend(radius.to_be_bytes());
    data.push(u8::from(incendiary));
    if let Some(uuid) = source {
        data.extend(uuid);
    }
    Some(())
}

pub(crate) fn actor(data: &mut Vec<u8>, tnt: TntSource) -> Option<()> {
    if tnt.id <= 0 || !tnt.radius.is_finite() || tnt.radius < 0. {
        return None;
    }
    super::entity_pose(data, (tnt.id, tnt.uuid, tnt.pose));
    data.extend(tnt.fuse.to_be_bytes());
    data.extend(tnt.radius.to_be_bytes());
    data.extend(tnt.player.to_be_bytes());
    data.push(u8::from(tnt.minecart));
    Some(())
}

pub(crate) fn damage(
    data: &mut Vec<u8>,
    source: TntSource,
    attacker: Option<i32>,
    cause: &str,
) -> Option<()> {
    if attacker.is_some_and(|id| id != source.player)
        || !matches!(cause, "explosion" | "player_explosion")
    {
        return None;
    }
    data.push(u8::from(cause == "player_explosion"));
    actor(data, source)
}

pub(super) fn provider(callback: Dispatch) -> TntEvents {
    Arc::new(move |event| {
        let legacy_fire = event.legacy_fire_prime();
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut data = vec![0];
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        let mut sender = -1;
        let mut action = 204;
        let fire = matches!(&event.action, TntAction::Fire(_));
        let breaking = matches!(&event.action, TntAction::BlockBreak(_));
        let prime = matches!(&event.action, TntAction::Prime(_));
        let ignite = matches!(&event.action, TntAction::IgniteCart(_));
        match event.action {
            TntAction::Player(id) | TntAction::BlockBreak(id) => {
                if !live.players.owns_entity(id)
                    || i32::from(dimensions::code(live.players.dimension(id)?)) != frame.dimension()
                {
                    return None;
                }
                sender = id;
                data[0] = u8::from(breaking);
            }
            TntAction::Redstone => data[0] = 2,
            TntAction::Dispenser(pos) => {
                data[0] = 10;
                for axis in pos {
                    data.extend(axis.to_be_bytes());
                }
            }
            TntAction::Fire(_) if legacy_fire => data[0] = 13,
            TntAction::Fire(pos) | TntAction::Explosion(TntCause::Block(pos)) => {
                data[0] = if fire { 3 } else { 4 };
                for axis in pos {
                    data.extend(axis.to_be_bytes());
                }
            }
            TntAction::Explosion(TntCause::Tnt(source))
            | TntAction::Prime(source)
            | TntAction::IgniteCart(source) => {
                if !event.owner.owns(source.pose.chunk()) {
                    return None;
                }
                data[0] = match (prime, ignite) {
                    (true, _) => 8,
                    (_, true) if source.minecart => 11,
                    (_, true) => return None,
                    _ => 5,
                };
                actor(&mut data, source)?;
            }
            TntAction::Explosion(TntCause::Creeper(mob)) => {
                if !event.owner.owns(mob.pose.chunk()) {
                    return None;
                }
                data[0] = 6;
                super::creepers::actor(
                    &mut data,
                    mob.id,
                    mob.uuid,
                    mob.pose,
                    mob.health,
                    mob.powered,
                    false,
                );
            }
            TntAction::Explosion(TntCause::Fireball(shot)) => {
                if !shot.explosion || !event.owner.owns(shot.pose.chunk()) {
                    return None;
                }
                data[0] = 12;
                data.extend(super::fireballs::actor(&shot)?);
            }
            TntAction::Explosion(TntCause::Crystal((id, uuid, center, base))) => {
                data[0] = 7;
                super::crystals::actor(&mut data, id, uuid, center, base);
            }
            TntAction::Projectile(shot) => {
                if !Arc::ptr_eq(&shot.owner, &event.owner)
                    || !event.owner.owns(shot.pose.chunk())
                    || !matches!(&shot.hit, rustolia::play::PotionHit::Block(pos, _) if *pos == event.pos)
                {
                    return None;
                }
                let (shooter, mut projectile, tag) = super::environment::projectile(&live, *shot)?;
                projectile.extend(&data[1..]);
                projectile.push(tag);
                data = projectile;
                sender = shooter;
                action = 205;
            }
        }
        let reply = frame.event_reply(&live.players, callback, sender, action, data)?;
        if !prime && !ignite {
            return (reply == "allow").then_some((0., false));
        }
        let (radius, fire) = reply.split_once(' ')?;
        let radius: f32 = radius.parse().ok()?;
        radius.is_finite().then_some((radius, fire.parse().ok()?))
    })
}
