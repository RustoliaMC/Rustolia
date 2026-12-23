use super::{Frame, live_access};
use crate::commands::{CRITERION_REVOKE_SUBTYPE, Dispatch, exchange_bytes, menu_exchange};
use rustolia::play::{
    AgeLock, DragonFireballHit, DragonFlame, DragonPhaseChange, FailMove, FailMoveDecision,
    GameplayActor, LootGenerate, PaperEvents, SheepWool, SlimeGoal, SlimeGoalDecision, SlimeGoalEvent,
};
use rustolia::player_data::Item;
use std::sync::Arc;

const SUPPLEMENTAL: i32 = 265;
const PAPER_DATA: i32 = 274;

pub(super) fn provider(callback: Dispatch) -> PaperEvents {
    PaperEvents {
        fail_move: Some(Arc::new(move |event| fail_move(callback, event))),
        conduct: Some(Arc::new(move |id, original| conduct(callback, id, original))),
        dragon_flame: Some(Arc::new(move |event| flame(callback, event) != Some(false))),
        loot_generate: Some(Arc::new(move |event, items| {
            match loot(callback, event, &items) {
                Some(LootReply::Cancel) => None,
                Some(LootReply::Edit(edited)) => Some(edited),
                None => Some(items),
            }
        })),
        recipe_predicate: Some(Arc::new(move |id, item| {
            let accepts = || {
                let live = live_access()?;
                let mut input = id.to_be_bytes().to_vec();
                rustolia::menu::write_stack(&mut input, &live.registry, Some(item)).ok()?;
                crate::commands::binary_exchange(callback, -1, 279, input)
            };
            accepts().is_some()
        })),
        lunge: Some(Arc::new(move |actor, power| {
            scalar_edit(callback, actor, 9, power)
        })),
        natural_spawn: Some(Arc::new(move |actor, radius| {
            scalar_edit(callback, actor, 10, radius)
        })),
        criterion_revoke: Some(Arc::new(move |id, key, criterion| {
            let Some(world) = live_access().and_then(|live| live.players.dimension(id)) else {
                return false;
            };
            let Ok(size) = u16::try_from(key.len()) else {
                return false;
            };
            let mut fields = size.to_be_bytes().to_vec();
            fields.extend(key.as_bytes());
            fields.extend(criterion.as_bytes());
            player_reply(callback, GameplayActor { world, id }, CRITERION_REVOKE_SUBTYPE, &fields).as_deref()
                == Some("allow")
        })),
        loom_select: Some(Arc::new(move |actor, pattern| {
            match player_reply(callback, actor, 12, pattern.as_bytes()).as_deref() {
                Some("allow") => Some(pattern.to_owned()),
                Some(reply) => reply.strip_prefix("pattern ").map(str::to_owned),
                None => None,
            }
        })),
        stonecutter_select: Some(Arc::new(move |actor, recipe| {
            match player_reply(callback, actor, 13, recipe.as_bytes()).as_deref() {
                Some("allow") => Some(recipe.to_owned()),
                Some(reply) => reply.strip_prefix("recipe ").map(str::to_owned),
                None => None,
            }
        })),
        orb_merge: Some(Arc::new(move |event| {
            let dispatch = || {
                let live = live_access()?;
                let world = super::dimensions::code(event.world);
                let owner = live.dimension(i32::from(world))?.scheduler();
                let chunks = event.chunks.into_iter().map(|chunk| (chunk.pos(), chunk)).collect();
                let frame = Frame::in_world(&live, i32::from(world), &owner, chunks)?;
                let mut input = vec![14, world];
                for orb in [event.target, event.source] {
                    input.extend(crate::commands::experience::encode(orb, 0)?);
                }
                frame.event_reply(&live.players, callback, -1, SUPPLEMENTAL, input)
            };
            dispatch().as_deref() != Some("cancel")
        })),
        age_lock: Some(Arc::new(move |event| {
            age_lock(callback, event).as_deref() != Some("cancel")
        })),
        dragon_phase: Some(Arc::new(move |event| {
            let proposed = event.proposed;
            match dragon_phase(callback, event).as_deref() {
                Some("cancel") => None,
                Some(reply) if reply.starts_with("phase ") => reply[6..].parse().ok(),
                _ => Some(proposed),
            }
        })),
        dragon_fireball_hit: Some(Arc::new(move |event| {
            dragon_fireball_hit(callback, event).as_deref() != Some("cancel")
        })),
        sheep_dye: Some(Arc::new(move |sheep, player, color| {
            let reply = sheep_wool(callback, sheep, Some((player, color)))?;
            if reply == "allow" {
                Some(color)
            } else {
                reply.strip_prefix("color ")?.parse().ok()
            }
        })),
        sheep_regrow: Some(Arc::new(move |sheep| {
            sheep_wool(callback, sheep, None).as_deref() == Some("allow")
        })),
        slime_goal: Some(Arc::new(move |event| {
            slime_goal(callback, event).unwrap_or(SlimeGoalDecision::Cancel)
        })),
    }
}

fn slime_goal(callback: Dispatch, event: SlimeGoalEvent) -> Option<SlimeGoalDecision> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    let subtype = match event.goal {
        SlimeGoal::Target => 20,
        SlimeGoal::Swim => 21,
        SlimeGoal::Wander => 22,
        SlimeGoal::ChangeDirection(_) => 23,
    };
    let mut data = vec![subtype, u8::try_from(frame.dimension()).ok()?, event.size];
    data.extend(event.target.unwrap_or(-1).to_be_bytes());
    if let SlimeGoal::ChangeDirection(yaw) = event.goal {
        data.extend(yaw.to_be_bytes());
    }
    data.extend(event.id.to_be_bytes());
    let mob = event.mob;
    super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    let reply = frame.event_reply(&live.players, callback, -1, SUPPLEMENTAL, data)?;
    match reply.as_str() {
        "allow" => Some(SlimeGoalDecision::Allow),
        "cancel" => Some(SlimeGoalDecision::Cancel),
        _ if matches!(event.goal, SlimeGoal::ChangeDirection(_)) => {
            let yaw: f32 = reply.strip_prefix("yaw ")?.parse().ok()?;
            yaw.is_finite().then_some(SlimeGoalDecision::Yaw(yaw))
        }
        _ => None,
    }
}

fn age_lock(callback: Dispatch, event: AgeLock<'_>) -> Option<String> {
    let live = live_access()?;
    let frame = Frame::local(&live, event.owner, event.chunk)?;
    let mut data = vec![
        17,
        u8::try_from(frame.dimension()).ok()?,
        u8::from(event.offhand),
        u8::from(event.proposed),
    ];
    data.extend(event.age.to_be_bytes());
    data.extend(event.entity.to_be_bytes());
    let mob = event.mob;
    super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    rustolia::menu::write_stack(&mut data, &live.registry, Some(event.item)).ok()?;
    frame.event_reply(&live.players, callback, event.player, SUPPLEMENTAL, data)
}

fn dragon_phase(callback: Dispatch, event: DragonPhaseChange) -> Option<String> {
    let live = live_access()?;
    let chunk = event.chunk.pos();
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    let mut data = vec![
        18,
        u8::try_from(frame.dimension()).ok()?,
        u8::try_from(event.previous).ok()?,
        u8::try_from(event.proposed).ok()?,
    ];
    data.extend(chunk.x.to_be_bytes());
    data.extend(chunk.z.to_be_bytes());
    data.extend(event.id.to_be_bytes());
    let mob = event.dragon;
    super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    frame.event_reply(&live.players, callback, -1, SUPPLEMENTAL, data)
}

fn dragon_fireball_hit(callback: Dispatch, event: DragonFireballHit<'_>) -> Option<String> {
    let live = live_access()?;
    let dimension = live.world_index(event.owner)?;
    let frame = Frame::in_world(&live, dimension, event.owner, event.chunks)?;
    let mut data = vec![19, u8::try_from(dimension).ok()?];
    data.extend(event.fireball_id.to_be_bytes());
    data.extend(event.fireball_uuid);
    data.extend(event.shooter_id.to_be_bytes());
    data.extend(event.shooter);
    let pose = event.fireball_pose;
    for axis in pose.pos.into_iter().chain(pose.motion) {
        data.extend(axis.to_be_bytes());
    }
    for angle in pose.rotation {
        data.extend(angle.to_be_bytes());
    }
    data.extend(event.cloud.id.to_be_bytes());
    data.extend(event.cloud.uuid);
    for axis in event.cloud.pos {
        data.extend(axis.to_be_bytes());
    }
    data.push(u8::from(event.shooter_snapshot.is_some()));
    if let Some(mob) = event.shooter_snapshot {
        data.extend(event.shooter_id.to_be_bytes());
        super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    data.extend(u16::try_from(event.players.len()).ok()?.to_be_bytes());
    for id in event.players {
        data.extend(id.to_be_bytes());
    }
    data.extend(u16::try_from(event.mobs.len()).ok()?.to_be_bytes());
    for (id, mob) in event.mobs {
        data.extend(id.to_be_bytes());
        super::animals::write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    frame.event_reply(&live.players, callback, -1, SUPPLEMENTAL, data)
}

fn sheep_wool(
    callback: Dispatch,
    sheep: SheepWool<'_>,
    dye: Option<(i32, u8)>,
) -> Option<String> {
    let live = live_access()?;
    let frame = Frame::local(&live, sheep.owner, sheep.chunk)?;
    let mut input = vec![
        if dye.is_some() { 15 } else { 16 },
        u8::try_from(frame.dimension()).ok()?,
        sheep.color,
        u8::from(sheep.sheared) | (u8::from(sheep.baby) << 1),
    ];
    let sender = if let Some((player, color)) = dye {
        input.push(color);
        player
    } else {
        -1
    };
    let mob = sheep.mob;
    input.extend(sheep.id.to_be_bytes());
    super::animals::write_mob(&live, &mut input, mob.uuid, mob.kind, mob.pose, mob.health)?;
    frame.event_reply(&live.players, callback, sender, SUPPLEMENTAL, input)
}

fn player_reply(callback: Dispatch, actor: GameplayActor, sub: u8, data: &[u8]) -> Option<String> {
    let mut input = vec![sub, super::dimensions::code(actor.world)];
    input.extend(data);
    let mut lines = exchange_bytes(callback, actor.id, SUPPLEMENTAL, input)?;
    let decision = lines.pop();
    if !lines.is_empty()
        && let Some(live) = live_access()
    {
        live.players.plugin_messages(actor.id, lines);
    }
    decision
}

fn scalar_edit(callback: Dispatch, actor: GameplayActor, sub: u8, original: i32) -> Option<i32> {
    match player_reply(callback, actor, sub, &original.to_be_bytes()).as_deref() {
        Some("allow") => Some(original),
        Some(reply) => reply.strip_prefix("value ")?.parse().ok(),
        None => None,
    }
}

fn fail_move(callback: Dispatch, event: FailMove) -> Option<FailMoveDecision> {
    let mut input = vec![
        7,
        super::dimensions::code(event.player.world),
        event.reason as u8,
        u8::from(event.log_warning),
    ];
    for location in [event.from, event.to] {
        for axis in location.pos {
            input.extend(axis.to_be_bytes());
        }
        for angle in location.rotation {
            input.extend(angle.to_be_bytes());
        }
    }
    let mut reply = exchange_bytes(callback, event.player.id, SUPPLEMENTAL, input)?;
    let decision = match reply.pop()?.as_str() {
        "allow" => return None, // No listeners.
        "accept" => FailMoveDecision {
            allowed: true,
            log_warning: false,
        },
        "reject" => FailMoveDecision {
            allowed: false,
            log_warning: false,
        },
        "warn" => FailMoveDecision {
            allowed: false,
            log_warning: true,
        },
        _ => return None,
    };
    if !reply.is_empty()
        && let Some(live) = live_access()
    {
        live.players.plugin_messages(event.player.id, reply);
    }
    Some(decision)
}

fn conduct(callback: Dispatch, id: i32, original: Option<String>) -> Option<String> {
    let mut input = vec![0, u8::from(original.is_some())];
    if let Some(text) = &original {
        input.extend(text.as_bytes());
    }
    let reply = menu_exchange(callback, id, PAPER_DATA, input);
    match reply.as_deref() {
        Some([1]) => None,
        Some([2, text @ ..]) => String::from_utf8(text.to_vec()).ok().or(original),
        _ => original,
    }
}

fn flame(callback: Dispatch, event: DragonFlame) -> Option<bool> {
    let live = live_access()?;
    let frame = Frame::local(&live, &event.owner, event.chunk)?;
    let mut input = vec![8, u8::try_from(frame.dimension()).ok()?];
    input.extend(event.dragon_id.to_be_bytes());
    input.extend(event.cloud_id.to_be_bytes());
    input.extend(event.cloud_uuid);
    for axis in event.cloud_pos {
        input.extend(axis.to_be_bytes());
    }
    super::animals::write_mob(
        &live,
        &mut input,
        event.dragon_uuid,
        "minecraft:ender_dragon",
        event.dragon_pose,
        event.dragon_health,
    )?;
    let reply = frame.event_reply(&live.players, callback, -1, SUPPLEMENTAL, input)?;
    Some(reply != "cancel")
}

enum LootReply {
    Cancel,
    Edit(Vec<Item>),
}

fn loot(callback: Dispatch, event: LootGenerate<'_>, items: &[Item]) -> Option<LootReply> {
    let live = live_access()?;
    let chunk = Arc::new((*event.chunk).clone());
    let frame = if event.vehicle.is_some() {
        Frame::local_scoped(&live, event.owner, chunk)?
    } else {
        Frame::local(&live, event.owner, chunk)?
    };
    if !frame.captures(event.pos) {
        return None;
    }
    let mut input = vec![if event.vehicle.is_some() { 2 } else { 1 },
        u8::try_from(frame.dimension()).ok()?];
    if let Some(vehicle) = event.vehicle {
        super::hoppers::encode_inventory(&mut input, &frame, &live, vehicle)?;
    } else {
        for axis in event.pos {
            input.extend(axis.to_be_bytes());
        }
    }
    let (source, luck) = event.source.unwrap_or((-1, 0.));
    input.extend(source.to_be_bytes());
    input.extend(luck.to_be_bytes());
    input.extend(u16::try_from(event.table.len()).ok()?.to_be_bytes());
    input.extend(event.table.as_bytes());
    let definition = event
        .definition
        .map(|value| value.to_string())
        .unwrap_or_default();
    input.extend(u32::try_from(definition.len()).ok()?.to_be_bytes());
    input.extend(definition.as_bytes());
    input.extend(u16::try_from(items.len()).ok()?.to_be_bytes());
    for item in items {
        rustolia::menu::write_stack(&mut input, &live.registry, Some(item)).ok()?;
    }
    let reply = frame.scoped(|| crate::commands::binary_exchange(callback, -1, PAPER_DATA, input))?;
    match reply.as_slice() {
        [1] => Some(LootReply::Cancel),
        [2, hi, lo, slots @ ..] => {
            let count = usize::from(u16::from_be_bytes([*hi, *lo]));
            let items = rustolia::menu::read_plugin_stacks(slots, count, &live.registry).ok()?;
            Some(LootReply::Edit(items.into_iter().flatten().collect()))
        }
        _ => None,
    }
}
