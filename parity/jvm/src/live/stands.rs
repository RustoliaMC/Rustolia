use super::{Frame, entity_pose, live_access};
use crate::commands::Dispatch;
use rustolia::play::{ArmorStandEvent, ArmorStandEvents, StandCause};
use rustolia::player_data::StandAppearance;
use std::sync::Arc;

pub(super) fn provider(callback: Dispatch) -> ArmorStandEvents {
    Arc::new(move |mut event| {
        let Some(reply) = dispatch(callback, &event) else {
            return false;
        };
        if event.action == 0
            && let Some(payload) = reply.strip_prefix("stand ")
        {
            let Some(appearance) = read_appearance(payload) else {
                return false;
            };
            *event.appearance = appearance;
            return true;
        }
        if let Some(duration) = event.duration {
            let Some(value) = reply
                .strip_prefix("ignite ")
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v >= 0.)
            else {
                return false;
            };
            *duration = value;
            return true;
        }
        if let Some(death) = event.death.take() {
            let Some(live) = live_access() else {
                return false;
            };
            let Some(result) = death_reply(&reply, &live.registry) else {
                return false;
            };
            *death = result;
            return true;
        }
        reply == "allow"
    })
}

fn death_reply(reply: &str, registry: &rustolia::registry::RegistrySnapshot) -> Option<rustolia::play::StandDeath> {
    let mut fields = reply.strip_prefix("death ")?.splitn(3, ' ');
    let experience = fields.next()?.parse().ok()?;
    let count = fields.next()?.parse::<usize>().ok().filter(|&count| count <= 256)?;
    let data = crate::commands::decode_hex_bounded(fields.next()?, 256 * 1024)?;
    let drops = rustolia::menu::read_plugin_stacks(&data, count, registry).ok()?
        .into_iter().collect::<Option<Vec<_>>>()?;
    Some(rustolia::play::StandDeath { drops, experience })
}

fn read_appearance(payload: &str) -> Option<StandAppearance> {
    let data = crate::commands::decode_hex(payload)?;
    if data.len() != 78 || data[1] & !7 != 0 {
        return None;
    }
    let mut appearance = StandAppearance {
        flags: data[0],
        invisible: data[1] & 1 != 0,
        no_gravity: data[1] & 2 != 0,
        name_visible: data[1] & 4 != 0,
        disabled: i32::from_be_bytes(data[2..6].try_into().ok()?),
        ..Default::default()
    };
    for (bytes, angle) in data[6..]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(appearance.rotations.iter_mut().flatten())
    {
        *angle = f32::from_be_bytes(*bytes);
    }
    appearance.valid().then_some(appearance)
}

pub(super) fn write_appearance(data: &mut Vec<u8>, appearance: &StandAppearance) {
    data.push(appearance.flags);
    data.push(
        u8::from(appearance.invisible)
            | u8::from(appearance.no_gravity) << 1
            | u8::from(appearance.name_visible) << 2,
    );
    data.extend(appearance.disabled.to_be_bytes());
    for angle in appearance.rotations.iter().flatten() {
        data.extend(angle.to_be_bytes());
    }
}

fn dispatch(callback: Dispatch, event: &ArmorStandEvent<'_>) -> Option<String> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk.clone())?;
    let drops = event.death.as_deref().map_or(&[][..], |death| death.drops.as_slice());
    if !event.owner.owns(event.pose.chunk()) || drops.len() > 7 {
        return None;
    }
    if matches!(event.cause, StandCause::Player) {
        if !live.players.owns_entity(event.player)
            || i32::from(super::dimensions::code(
                live.players.dimension(event.player)?,
            )) != frame.dimension()
            || !frame.captures(event.pos)
        {
            return None;
        }
    } else if event.player != -1 || !(2..=5).contains(&event.action) {
        return None;
    }
    let mut data = vec![event.action, event.hand, event.slot, event.face];
    for axis in event.pos {
        data.extend(axis.to_be_bytes());
    }
    entity_pose(&mut data, (event.entity, event.uuid, event.pose));
    data.extend(
        event
            .duration
            .as_deref()
            .copied()
            .unwrap_or(event.damage)
            .to_be_bytes(),
    );
    data.extend(event.health.to_be_bytes());
    data.extend(event.fire_ticks.to_be_bytes());
    match event.cause {
        StandCause::Player => data.push(0),
        StandCause::Fire(_) | StandCause::Campfire(_) | StandCause::Lava(_) => {
            if !frame.captures(event.pos) {
                return None;
            }
            data.push(match event.cause {
                StandCause::Fire(_) => 1,
                StandCause::Campfire(_) => 2,
                _ => 3,
            });
        }
        StandCause::Burning => data.push(4),
        StandCause::Void => data.push(5),
        StandCause::Explosion => data.push(6),
        StandCause::Arrow(hit) => {
            data.push(if hit.ammo.id == "minecraft:trident" {
                11
            } else {
                10
            });
            data.extend(super::arrows::actor(hit)?);
        }
        StandCause::Fireball(hit) => {
            data.push(12);
            data.extend(super::fireballs::actor(hit)?);
        }
        StandCause::Wind(hit) => {
            data.push(13);
            data.extend(super::fireballs::wind(hit)?);
        }
        StandCause::RespawnBlock(pos, prior) => {
            data.push(7);
            for axis in pos {
                data.extend(axis.to_be_bytes());
            }
            data.extend(prior.to_be_bytes());
        }
        StandCause::Creeper(mob) => {
            data.push(8);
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
        StandCause::Crystal {
            entity,
            uuid,
            center,
            base,
            attacker,
        } => {
            data.push(9);
            data.extend(attacker.to_be_bytes());
            super::crystals::actor(&mut data, entity, uuid, center, base);
        }
    }
    write_appearance(&mut data, event.appearance);
    for item in std::iter::once(&event.held)
        .chain(&event.hands)
        .chain(&event.armor)
    {
        rustolia::menu::write_stack(&mut data, &live.registry, item.as_ref()).ok()?;
    }
    data.push(drops.len() as u8);
    for item in drops {
        rustolia::menu::write_stack(&mut data, &live.registry, Some(item)).ok()?;
    }
    frame.event_reply(&live.players, callback, event.player, 150, data)
}

#[test]
fn stand_death_reply_preserves_empty_drops_replacements_and_xp() -> std::io::Result<()> {
    let registry = rustolia::registry::RegistrySnapshot::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rustolia::registry::VANILLA_SNAPSHOT),
    )?;
    assert!(death_reply("cancel", &registry).is_none());
    let empty = death_reply("death 17 0 ", &registry).unwrap();
    assert!(empty.drops.is_empty());
    assert_eq!(empty.experience, 17);
    assert!(death_reply("death 17 1 ", &registry).is_none());
    assert!(death_reply("death 17 0 00", &registry).is_none());
    Ok(())
}
