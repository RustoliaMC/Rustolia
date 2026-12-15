//! Bounded exchange for a single pre-commit player death. Negative stack
//! tokens identify unchanged entries in the proposal, including components.
//! Positive tokens use the host's plain-stack replacement format.

use super::{Dispatch, exchange_bytes};
use rustolia::play::{ControlReply, PlayerDeath};
use rustolia::player_data::Item;
use std::str::{FromStr, SplitWhitespace};

pub(super) fn send(dispatch: Dispatch, id: i32, death: Box<PlayerDeath>) -> ControlReply {
    invoke(dispatch, id, death).unwrap_or_else(|| ControlReply {
        cancelled: true,
        ..Default::default()
    })
}

fn field<T: FromStr>(fields: &mut SplitWhitespace<'_>) -> Option<T> {
    fields.next()?.parse().ok()
}

fn items(
    fields: &mut SplitWhitespace<'_>,
    originals: &[Item],
    mut plain: impl FnMut(i64) -> Option<Item>,
) -> Option<Vec<Item>> {
    let count: usize = field(fields)?;
    if count > 128 {
        return None;
    }
    (0..count)
        .map(|_| {
            let token = field::<i64>(fields)?;
            if token < 0 {
                originals.get(usize::try_from(!token).ok()?).cloned()
            } else {
                plain(token)
            }
        })
        .collect()
}

fn write_source(payload: &mut Vec<u8>, death: &mut PlayerDeath) -> Option<()> {
    if let Some(source) = death.command {
        payload.extend((-6_i32).to_be_bytes());
        return super::life::command_damage(payload, source);
    }
    if let Some(shot) = &death.fireball {
        if death.attacker.is_some_and(|id| id != shot.owner)
            || if shot.explosion {
                !matches!(death.cause, "explosion" | "player_explosion")
            } else if shot.wither.is_some() {
                death.cause
                    != if shot.owner > 0 {
                        "wither_skull"
                    } else {
                        "magic"
                    }
            } else {
                !matches!(death.cause, "fireball" | "unattributed_fireball")
            }
        {
            return None;
        }
        payload.extend((-7_i32).to_be_bytes());
        payload.extend(crate::live::fireballs::actor(shot)?);
        return Some(());
    }
    if let Some(source) = death.tnt {
        if death.creeper.is_some() || death.crystal.is_some() {
            return None;
        }
        payload.extend((-5_i32).to_be_bytes());
        crate::live::tnt::damage(payload, source, death.attacker, death.cause)?;
    } else if let Some(mob) = death.creeper {
        if death.cause != "player_explosion" || death.crystal.is_some() || death.attacker.is_some()
        {
            return None;
        }
        payload.extend((-2_i32).to_be_bytes());
        crate::live::creepers::actor(
            payload,
            mob.id,
            mob.uuid,
            mob.pose,
            mob.health,
            mob.powered,
            false,
        );
    } else if let Some(fangs) = death.fangs.or(death.spit) {
        if death
            .attacker
            .is_some_and(|id| death.bee.as_ref().map(|(actor, _)| *actor) != Some(id))
        {
            return None;
        }
        payload.extend((-4_i32).to_be_bytes());
        super::life::fang_damage(payload, death.cause, fangs, death.bee.as_ref())?;
    } else if death.bee.is_some() {
        // Distinguish a captured mob from a source-less attack of the same type.
        payload.extend((-3_i32).to_be_bytes());
    } else {
        payload.extend(death.attacker.unwrap_or(-1).to_be_bytes());
    }
    if (death.bee.is_none() && death.cause == "sting")
        || death.arrow.is_some() != matches!(death.cause, "arrow" | "trident")
    {
        return None;
    }
    if death.fangs.is_none()
        && death.spit.is_none()
        && let Some((id, mob)) = death.bee.take()
    {
        if death.attacker.is_some() {
            return None;
        }
        super::life::mob_damage(payload, death.cause, id, mob)?;
    }
    if let Some(shot) = &death.arrow {
        if death
            .attacker
            .is_some_and(|id| !shot.player || shot.owner != id)
        {
            return None;
        }
        payload.extend(crate::live::arrows::actor(shot)?);
    }
    if death.lightning.is_some() != (death.cause == "lightning_bolt") {
        return None;
    }
    if let Some(bolt) = death.lightning {
        if death.attacker.is_some() {
            return None;
        }
        crate::live::entity_pose(payload, bolt);
    }
    if death.anchor.is_some() != (death.cause == "bad_respawn_point") {
        return None;
    }
    if let Some((pos, prior)) = death.anchor {
        for v in pos {
            payload.extend(v.to_be_bytes());
        }
        payload.extend(prior.to_be_bytes());
    }
    if death.falling.is_some() != (death.cause == "falling_stalactite") {
        return None;
    }
    if let Some((id, uuid, pose, state, ticks)) = death.falling {
        crate::live::falling(payload, id, uuid, pose, state, ticks);
    }
    if let Some((id, uuid, center, base)) = death.crystal {
        if !matches!(death.cause, "player_explosion" | "explosion") {
            return None;
        }
        crate::live::crystals::actor(payload, id, uuid, center, base);
    }
    if death.firework.is_some() != (death.cause == "fireworks") {
        return None;
    }
    if let Some(source) = &death.firework {
        super::life::rocket_source(payload, source)?;
    }
    if death.wind.is_some() != (death.cause == "wind_charge") {
        return None;
    }
    if let Some(shot) = &death.wind {
        if death.attacker.is_some_and(|id| shot.owner != id) {
            return None;
        }
        payload.extend(crate::live::fireballs::wind(shot)?);
    }
    if matches!(death.cause, "fireball" | "unattributed_fireball") {
        return None;
    }
    Some(())
}

fn invoke(dispatch: Dispatch, id: i32, mut death: Box<PlayerDeath>) -> Option<ControlReply> {
    let live = crate::plugins::live_access()?;
    let mut payload = vec![u8::try_from(death.cause.len()).ok()?];
    payload.extend(death.cause.as_bytes());
    write_source(&mut payload, &mut death)?;
    payload.extend(death.dropped_exp.to_be_bytes());
    payload.extend([
        u8::from(death.keep_inventory),
        u8::from(death.keep_level),
        u8::from(death.show_death_messages),
    ]);
    payload.extend(u16::try_from(death.message.len()).ok()?.to_be_bytes());
    payload.extend(death.message.as_bytes());
    payload.extend(u16::try_from(death.drops.len()).ok()?.to_be_bytes());
    for stack in &death.drops {
        rustolia::menu::write_stack(&mut payload, &live.registry, Some(stack)).ok()?;
    }
    let mut messages = exchange_bytes(dispatch, id, 28, payload)?;
    let decision = messages.pop()?;
    let mut fields = decision.split_whitespace();
    let cancelled = match fields.next()? {
        "cancel" => {
            let health = field::<f32>(&mut fields)?;
            if !(health > 0. && health <= death.revive_health) {
                return None;
            }
            death.revive_health = health;
            true
        }
        "death" => {
            death.keep_inventory = field(&mut fields)?;
            death.keep_level = field(&mut fields)?;
            death.show_death_messages = field(&mut fields)?;
            death.drop_experience = field(&mut fields)?;
            death.dropped_exp = field(&mut fields)?;
            death.new_level = field(&mut fields)?;
            death.new_total_exp = field(&mut fields)?;
            death.new_exp = field(&mut fields)?;
            if death.new_level < 0 || death.new_total_exp < 0 || death.dropped_exp > 1_000_000 {
                return None;
            }
            let plain = |change| {
                let mut item = None;
                live.apply_item(&mut item, change)?;
                item
            };
            death.items_to_keep = items(&mut fields, &death.drops, plain)?;
            death.drops = items(&mut fields, &death.drops, plain)?;
            death.screen_override = Some(messages.pop()?);
            death.message = messages.pop()?;
            false
        }
        _ => return None,
    };
    fields.next().is_none().then_some(ControlReply {
        cancelled,
        death: Some(death),
        messages,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn death_stack_references_require_a_complete_valid_list() {
        let mut axe = Item::new("iron_axe", 1).unwrap();
        axe.set_damage(7).unwrap();
        let original = [Item::new("stick", 3).unwrap(), axe.clone()];
        let decode = |input: &str| items(&mut input.split_whitespace(), &original, |_| None);
        assert_eq!(decode("2 -2 -1"), Some(vec![axe, original[0].clone()]));
        for invalid in ["1 -3", "1 0", "2 -1", "1 -9223372036854775808", "129"] {
            assert_eq!(decode(invalid), None);
        }
    }
}
