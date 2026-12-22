//! Bounded exchange for a single pre-commit player death.

use super::{Dispatch, decode_hex, exchange_bytes};
use rustolia::play::{ControlReply, PlayerDeath};
use rustolia::player_data::Item;
use rustolia::{
    chat::ComponentSerialization,
    nbt::{self, Tag},
};
use std::str::{FromStr, SplitWhitespace};

pub(super) fn send(dispatch: Dispatch, id: i32, death: Box<PlayerDeath>) -> ControlReply {
    invoke(dispatch, id, death).unwrap_or_default()
}

fn field<T: FromStr>(fields: &mut SplitWhitespace<'_>) -> Option<T> {
    fields.next()?.parse().ok()
}

fn items(
    lines: &[String],
    prefix: &str,
    count: i32,
    decode: impl FnOnce(&[u8], usize) -> Option<Vec<Item>>,
) -> Option<Vec<Item>> {
    let count = usize::try_from(count).ok()?;
    let mut bytes = Vec::new();
    for line in lines.iter().filter_map(|line| line.strip_prefix(prefix)) {
        bytes.extend(decode_hex(line)?);
    }
    if bytes.len() > 12 * 1024 || count > bytes.len() / 2 {
        return None;
    }
    decode(&bytes, count)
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
    let component = death
        .message_component
        .clone()
        .unwrap_or_else(|| Tag::String(death.message.as_str().into()));
    payload.extend(u16::MAX.to_be_bytes());
    payload.extend(nbt::write_network(&component).ok()?);
    payload.extend(u16::try_from(death.drops.len()).ok()?.to_be_bytes());
    for stack in &death.drops {
        rustolia::menu::write_stack(&mut payload, &live.registry, Some(stack)).ok()?;
    }
    if let Some(player) = death.credited_player {
        payload.extend(player);
    }
    let messages = exchange_bytes(dispatch, id, 28, payload)?;
    decision(death, messages, |stack, count| {
        rustolia::menu::read_plugin_stacks(stack, count, &live.registry)
            .ok()?
            .into_iter()
            .collect()
    })
}

fn decision(
    mut death: Box<PlayerDeath>,
    mut messages: Vec<String>,
    decode: impl Fn(&[u8], usize) -> Option<Vec<Item>>,
) -> Option<ControlReply> {
    let decision = messages.pop()?;
    let mut death_component = None;
    let mut death_screen_component = None;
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
            let keep = field(&mut fields)?;
            let drop = field(&mut fields)?;
            let mut lines = messages.drain(..);
            death_component = response_component(&lines.next()?)?;
            death_screen_component = response_component(&lines.next()?)?;
            if let Some(tag) = &death_component {
                death.message = ComponentSerialization::from_nbt(tag).ok()?.get_string();
            }
            if let Some(tag) = &death_screen_component {
                death.screen_override =
                    Some(ComponentSerialization::from_nbt(tag).ok()?.get_string());
            }
            let lines = lines.collect::<Vec<_>>();
            if let Some(kept) = items(&lines, "keep ", keep, &decode) {
                death.items_to_keep = kept;
            }
            if let Some(drops) = items(&lines, "drop ", drop, &decode) {
                death.drops = drops;
            }
            false
        }
        _ => return None,
    };
    fields.next().is_none().then_some(ControlReply {
        cancelled,
        death_component: death_component.filter(|_| death.show_death_messages),
        death_screen_component,
        death: Some(death),
        messages,
        ..Default::default()
    })
}

fn response_component(line: &str) -> Option<Option<Tag>> {
    if line == "default" {
        return Some(None);
    }
    let tag = nbt::read_network(
        &decode_hex(line.strip_prefix("component ")?)?,
        Default::default(),
    )
    .ok()?;
    ComponentSerialization::from_nbt(&tag).ok()?;
    Some(Some(tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal() -> Box<PlayerDeath> {
        Box::new(PlayerDeath {
            cause: "fall",
            command: None,
            attacker: None,
            credited_player: None,
            anchor: None,
            falling: None,
            crystal: None,
            creeper: None,
            tnt: None,
            firework: None,
            fireball: None,
            wind: None,
            fangs: None,
            spit: None,
            arrow: None,
            lightning: None,
            bee: None,
            revive_health: 20.,
            keep_inventory: false,
            drops: vec![Item::new("stick", 1).unwrap()],
            items_to_keep: Vec::new(),
            keep_level: false,
            drop_experience: true,
            dropped_exp: 3,
            new_level: 0,
            new_total_exp: 0,
            new_exp: 0,
            show_death_messages: true,
            message: "original".into(),
            message_component: None,
            screen_override: None,
        })
    }

    fn reply(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).into()).collect()
    }

    fn component_reply(json: serde_json::Value) -> String {
        let component = ComponentSerialization::from_json(&json).unwrap();
        let bytes =
            nbt::write_network(&ComponentSerialization::to_nbt(&component).unwrap()).unwrap();
        format!(
            "component {}",
            bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        )
    }

    #[test]
    fn component_death_drops_transfer_without_cancelling_death() {
        let mut reward = Item::new("iron_axe", 1).unwrap();
        reward.set_custom_name(Some("Last wish")).unwrap();
        let result = decision(
            proposal(),
            reply(&[
                &component_reply(serde_json::json!({"text":"broadcast", "bold":true})),
                &component_reply(serde_json::json!({"text":"screen", "color":"gold"})),
                "drop 0401",
                "drop 020000",
                "death false false true true 8 0 0 0 0 1",
            ]),
            |bytes, count| match (bytes, count) {
                ([], 0) => Some(Vec::new()),
                ([4, 1, 2, 0, 0], 1) => Some(vec![reward.clone()]),
                _ => None,
            },
        )
        .unwrap();
        assert!(!result.cancelled);
        assert!(result.death_component.is_some());
        assert!(result.death_screen_component.is_some());
        let death = result.death.unwrap();
        assert_eq!(death.drops, [reward]);
        assert_eq!(death.dropped_exp, 8);
        assert_eq!(death.message, "broadcast");
        assert_eq!(death.screen_override.as_deref(), Some("screen"));
    }

    #[test]
    fn failed_death_stack_transfer_preserves_drops_without_reviving() {
        for (line, count) in [("drop xyz", "1"), ("drop ff", "1"), ("drop ", "-1")] {
            let original = proposal();
            let header = format!("death false false true true 8 0 0 0 1 {count}");
            let gift = Item::new("diamond", 1).unwrap();
            let result = decision(
                original.clone(),
                reply(&["default", "default", "keep 0401020000", line, &header]),
                |bytes, count| (bytes == [4, 1, 2, 0, 0] && count == 1).then(|| vec![gift.clone()]),
            )
            .unwrap();
            assert!(!result.cancelled);
            let death = result.death.unwrap();
            assert_eq!(death.drops, original.drops);
            assert_eq!(death.items_to_keep, [gift]);
            assert_eq!(death.dropped_exp, 8);
        }

        extern "C" fn failed_dispatch(_: i32, _: i32, _: i32) -> i32 {
            0
        }
        let failed = send(failed_dispatch, 1, proposal());
        assert!(!failed.cancelled);
        assert!(failed.death.is_none());

        let cancelled =
            decision(proposal(), reply(&["cancel 7.5"]), |_, _| unreachable!()).unwrap();
        assert!(cancelled.cancelled);
        assert_eq!(cancelled.death.unwrap().revive_health, 7.5);
    }

    #[test]
    fn death_drop_lists_use_the_transport_bound_instead_of_a_stack_count_cap() {
        let line = format!("drop {}", "0401020000".repeat(129));
        let result = decision(
            proposal(),
            reply(&[
                "default",
                "default",
                &line,
                "death false false true true 3 0 0 0 0 129",
            ]),
            |bytes, count| {
                (bytes.len() == count * 5).then(|| vec![Item::new("stick", 1).unwrap(); count])
            },
        )
        .unwrap();
        assert!(!result.cancelled);
        assert_eq!(result.death.unwrap().drops.len(), 129);
    }
}
