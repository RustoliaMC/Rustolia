//! Adult feeds, projectile impacts and cloud doses on the entity owner.
use super::{Frame, LiveAccess, live_access};
use crate::commands::Dispatch;
use rustolia::play::{
    BottleImpact, CloudApplyEvent, CloudApplyEvents, CloudApplyReply, CloudTuning, EggHatchEvent, EggHatchEvents, HitMob,
    LoveEvent, LoveEvents, LoveReply, PotionHit, PotionSplashEvent, PotionSplashEvents,
    PotionSplashReply, ProjectileHitEvents, TargetHitEvents, XpBottleEvents,
};
use rustolia::properties::GameMode;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn anger(callback: Dispatch) -> rustolia::play::PigZombieAngerEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if event.chunk.pos() != event.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = Vec::with_capacity(92);
        for value in [event.target, event.anger, event.id] {
            data.extend(value.to_be_bytes());
        }
        write_mob(
            &live,
            &mut data,
            event.uuid,
            "minecraft:zombified_piglin",
            event.pose,
            event.health,
        )?;
        frame
            .event_reply(&live.players, callback, -1, 119, data)?
            .strip_prefix("anger ")?
            .parse()
            .ok()
    })
}

pub(super) fn phantom(callback: Dispatch) -> rustolia::play::PhantomEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos)
            || !live.players.owns_entity(event.player)
            || i32::from(super::dimensions::code(
                live.players.dimension(event.player)?,
            )) != frame.dimension()
        {
            return None;
        }
        let mut data = Vec::with_capacity(12);
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        match frame
            .event_reply(&live.players, callback, event.player, 208, data)?
            .as_str()
        {
            "allow" => Some(true),
            "cancel" => Some(false),
            _ => None,
        }
    })
}

pub(super) fn strider_temperature_events(server: &rustolia::play::LocalServer, callback: Dispatch) {
    for &dimension in server.dimensions() {
        let Some(world) = server.dimension_access(dimension) else {
            continue;
        };
        world.set_strider_temperature_events(move |entity, mob, cold, chunk, owner| {
            let dispatch = || {
                let live = live_access()?;
                let frame = Frame::local(&live, owner, chunk)?;
                let mut data = vec![u8::from(cold)];
                data.extend(entity.to_be_bytes());
                write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
                frame.event_reply(&live.players, callback, -1, 269, data)
            };
            dispatch().as_deref() == Some("allow")
        });
    }
}

pub(super) fn bat(callback: Dispatch) -> rustolia::play::BatEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let mob = event.mob;
            if event.chunk.pos() != mob.pose.chunk() || mob.kind != "minecraft:bat" {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut data = vec![u8::from(event.awake)];
            data.extend(event.entity.to_be_bytes());
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 203, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn turtle(callback: Dispatch) -> rustolia::play::TurtleEvents {
    use rustolia::play::TurtleAction;

    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let action = match event.action {
            TurtleAction::Home => 0,
            TurtleAction::Dig => 1,
            TurtleAction::Lay(eggs @ 1..=4) => 1 + eggs as u8,
            TurtleAction::Lay(_) => return None,
        };
        if !event.owner.owns(mob.pose.chunk()) || (action != 0 && !frame.captures(event.pos)) {
            return None;
        }
        let mut data = vec![action, u8::from(event.has_egg)];
        for value in event.home.into_iter().chain(event.pos) {
            data.extend(value.to_be_bytes());
        }
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        let reply = frame.event_reply(&live.players, callback, -1, 196, data)?;
        if action < 2 {
            return (reply == "allow").then_some(0);
        }
        let eggs = reply.strip_prefix("eggs ")?.parse().ok()?;
        (1..=4).contains(&eggs).then_some(eggs)
    })
}

pub(super) fn hive(callback: Dispatch) -> rustolia::play::EnterHiveEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            let mut data = vec![u8::from(event.nectar) | (u8::from(event.baby) << 1)];
            for axis in event.pos {
                data.extend(axis.to_be_bytes());
            }
            data.extend(event.entity.to_be_bytes());
            let mob = event.mob;
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 148, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn breed(callback: Dispatch) -> rustolia::play::BreedEvents {
    Arc::new(move |event| {
        let parents = rustolia::play::FertilizeEvent {
            parent: event.parent,
            partner: event.partner,
            parent_id: event.parent_id,
            partner_id: event.partner_id,
            breeder: event.breeder,
            food: event.food,
            experience: event.experience,
            chunks: event.chunks,
            owner: event.owner,
        };
        family(callback, parents, Some((event.child_id, event.child)))
    })
}

pub(super) fn fertilize(callback: Dispatch) -> rustolia::play::FertilizeEvents {
    Arc::new(move |event| family(callback, event, None))
}

fn family(
    callback: Dispatch,
    event: rustolia::play::FertilizeEvent,
    child: Option<(i32, HitMob)>,
) -> Option<i32> {
    let live = live_access()?;
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks,
    )?;
    let mut data = vec![u8::from(event.breeder.is_some()) | (u8::from(child.is_none()) << 1)];
    let mut sender = -1;
    if let Some(uuid) = event.breeder {
        data.extend(uuid);
        if let Some(id) = live
            .players
            .get(uuid)
            .and_then(|p| i32::try_from(p.id()).ok())
            && live.players.owns_entity(id)
            && i32::from(super::dimensions::code(live.players.dimension(id)?)) == frame.dimension()
        {
            sender = id;
        }
    }
    data.extend(event.experience.to_be_bytes());
    let parents = [
        (event.parent_id, event.parent),
        (event.partner_id, event.partner),
    ];
    for (id, mob) in parents.into_iter().chain(child) {
        if !event.owner.owns(mob.pose.chunk()) {
            return None;
        }
        data.extend(id.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    rustolia::menu::write_stack(&mut data, &live.registry, event.food.as_ref()).ok()?;
    let reply = frame.event_reply(&live.players, callback, sender, 146, data)?;
    reply.strip_prefix("experience ")?.parse().ok()
}

pub(super) fn cure_effect(callback: Dispatch) -> rustolia::play::CureEffectEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if event.chunk.pos() != mob.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = event.entity.to_be_bytes().to_vec();
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        data.extend(
            live.registry
                .id("minecraft:mob_effect", event.kind.name())?
                .to_be_bytes(),
        );
        data.push(match (&event.old, event.new) {
            (None, Some(_)) => 0,
            (Some(_), Some(_)) => 1 | (u8::from(event.will_override) << 2),
            (Some(_), None) => 2,
            _ => return None,
        });
        let old = event.old.as_ref().map_or(&[][..], |effect| effect.layers());
        for layer in event.new.iter().chain(old.iter().rev()) {
            data.extend(layer.duration.to_be_bytes());
            data.push(layer.amplifier);
            data.push(
                u8::from(layer.ambient)
                    | (u8::from(layer.visible) << 1)
                    | (u8::from(layer.icon) << 2),
            );
        }
        frame
            .event_reply(&live.players, callback, -1, 156, data)?
            .strip_prefix("override ")?
            .parse()
            .ok()
    })
}

pub(super) fn fangs(callback: Dispatch) -> rustolia::play::FangSpawnEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let mob = event.mob;
            if event.chunk.pos() != event.pose.chunk()
                || !event.owner.owns(mob.pose.chunk())
                || event.delay < 0
                || mob.kind != "minecraft:evoker"
            {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut data = Vec::with_capacity(164);
            data.extend(event.delay.to_be_bytes());
            super::entity_pose(&mut data, (event.id, event.uuid, event.pose));
            data.extend(event.caster.to_be_bytes());
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 168, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn spells(callback: Dispatch) -> rustolia::play::SpellEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let mob = event.mob;
            if event.chunk.pos() != mob.pose.chunk() || mob.kind != "minecraft:evoker" {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut data = vec![match event.spell {
                "SUMMON_VEX" => 1,
                "FANGS" => 2,
                "WOLOLO" => 3,
                _ => return None,
            }];
            data.extend(event.entity.to_be_bytes());
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 166, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn defense(callback: Dispatch) -> rustolia::play::VillageDefenseEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if !frame.captures(event.pos) {
            return None;
        }
        let mut input: Vec<_> = event.pos.into_iter().flat_map(i32::to_be_bytes).collect();
        if event.creaking {
            input.push(2);
        } else if event.warden {
            input.push(1);
        }
        match frame
            .event_reply(&live.players, callback, -1, 160, input)?
            .as_str()
        {
            "allow" => Some(true),
            "cancel" => Some(false),
            _ => None,
        }
    })
}

pub(super) fn shear(callback: Dispatch) -> rustolia::play::ShearEntityEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if event.hand > 1 || event.wool_color > 15 || !event.owner.owns(mob.pose.chunk()) {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut input = vec![event.hand as u8, event.wool_color];
        input.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut input, mob.uuid, mob.kind, mob.pose, mob.health)?;
        rustolia::menu::write_stack(&mut input, &live.registry, Some(&event.tool)).ok()?;
        input.push(u8::try_from(event.drops.len()).ok()?);
        for drop in &event.drops {
            rustolia::menu::write_stack(&mut input, &live.registry, Some(drop)).ok()?;
        }
        let reply = frame.event_reply(&live.players, callback, event.player, 229, input)?;
        super::trial::item_edits(&live, event.drops, &reply, 256)
    })
}

pub(super) fn construct(callback: Dispatch) -> rustolia::play::GolemEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            let mob = event.mob;
            let count = match mob.kind {
                "minecraft:iron_golem" | "minecraft:wither" => 9,
                "minecraft:snow_golem" => 3,
                "minecraft:copper_golem" => 2,
                _ => return None,
            };
            if event.blocks.len() != count || frame.chunk(mob.pose.chunk()).is_none() {
                return None;
            }
            let mut data = event.entity.to_be_bytes().to_vec();
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            for pos in event.blocks {
                if !frame.captures(pos) {
                    return None;
                }
                for axis in pos {
                    data.extend(axis.to_be_bytes());
                }
            }
            frame.event_reply(&live.players, callback, -1, 155, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn resurrect(callback: Dispatch) -> rustolia::play::MobResurrectEvents {
    Arc::new(move |event| {
        let equipped = event.hand.is_some();
        let attempt = || {
            let live = live_access()?;
            let mob = event.mob;
            if event.chunk.pos() != mob.pose.chunk() || equipped != event.item.is_some() {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut data = vec![match event.hand {
                Some(0) => 0,
                Some(1) => 1,
                None => 2,
                _ => return None,
            }];
            rustolia::menu::write_stack(&mut data, &live.registry, event.item.as_ref()).ok()?;
            data.extend(event.entity.to_be_bytes());
            write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
            frame.event_reply(&live.players, callback, -1, 218, data)
        };
        match attempt().as_deref() {
            Some("allow") => true,
            Some("cancel") => false,
            _ => equipped,
        }
    })
}

pub(super) fn regain(callback: Dispatch) -> rustolia::play::MobRegainEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if event.chunk.pos() != mob.pose.chunk() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut data = vec![match event.reason {
            "EATING" => 0,
            "REGEN" => 1,
            "CUSTOM" if mob.kind == "minecraft:iron_golem" => 2 + u8::from(event.player_created),
            "CUSTOM" if mob.kind == "minecraft:happy_ghast" => 4,
            "WITHER_SPAWN" if mob.kind == "minecraft:wither" => 5,
            "WITHER" if mob.kind == "minecraft:wither" => 6,
            _ => return None,
        }];
        data.extend(event.amount.to_be_bytes());
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        let reply = frame.event_reply(&live.players, callback, -1, 141, data)?;
        let amount = reply.strip_prefix("heal ")?.parse::<f64>().ok()?;
        amount.is_finite().then_some(amount)
    })
}

pub(super) fn spawning(callback: Dispatch) -> rustolia::play::CreatureSpawnEvents {
    use rustolia::play::CreatureSpawnReason;
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            if event.chunk.pos() != event.pose.chunk() {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let reason = match event.reason {
                CreatureSpawnReason::Raid => 16,
                CreatureSpawnReason::Bucket => 17,
                CreatureSpawnReason::Duplication => 18,
                CreatureSpawnReason::Rehydration => 25,
                CreatureSpawnReason::Egg => 19,
                CreatureSpawnReason::SpawnerEgg => 20,
                CreatureSpawnReason::ShoulderEntity => 21,
                CreatureSpawnReason::DispenseEgg => 22,
                CreatureSpawnReason::Reinforcements => 23,
                CreatureSpawnReason::SilverfishBlock => 0,
                CreatureSpawnReason::Spawner => 1,
                CreatureSpawnReason::Natural => 2,
                CreatureSpawnReason::EnderPearl => 3,
                CreatureSpawnReason::Lightning => 4,
                CreatureSpawnReason::Trap => 26,
                CreatureSpawnReason::Jockey => 27,
                CreatureSpawnReason::BuildWither => 28,
                CreatureSpawnReason::BuildCopperGolem => 29,
                CreatureSpawnReason::Reanimate => 30,
                CreatureSpawnReason::NetherPortal => 5,
                CreatureSpawnReason::Mount => 6,
                CreatureSpawnReason::Breeding => 7,
                CreatureSpawnReason::Beehive => 8,
                CreatureSpawnReason::Default => 9,
                CreatureSpawnReason::BuildIronGolem => 10,
                CreatureSpawnReason::BuildSnowman => 24,
                CreatureSpawnReason::VillageDefense => 11,
                CreatureSpawnReason::TrialSpawner => 12,
                CreatureSpawnReason::Spell => 13,
                CreatureSpawnReason::Patrol => 14,
                CreatureSpawnReason::VillageInvasion => 15,
            };
            let mut data = vec![reason];
            data.extend(event.id.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                event.uuid,
                event.kind,
                event.pose,
                event.health,
            )?;
            frame.event_reply(&live.players, callback, -1, 109, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn duplicate(callback: Dispatch) -> rustolia::play::ShulkerDuplicateEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::in_world(
                &live,
                live.world_index(&event.owner)?,
                &event.owner,
                event.chunks,
            )?;
            let mut input = Vec::with_capacity(172);
            for mob in [event.parent, event.child] {
                if mob.face > 5 || mob.peek > 100 || !event.owner.owns(mob.pose.chunk()) {
                    return None;
                }
                input.extend([mob.face, mob.peek]);
                input.extend(mob.id.to_be_bytes());
                write_mob(
                    &live,
                    &mut input,
                    mob.uuid,
                    "minecraft:shulker",
                    mob.pose,
                    mob.health,
                )?;
            }
            frame.event_reply(&live.players, callback, -1, 108, input)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn teleport(callback: Dispatch) -> rustolia::play::EntityTeleportEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        if !event.owner.owns(event.pose.chunk()) || !event.to.iter().all(|v| v.is_finite()) {
            return None;
        }
        let frame = Frame::in_world(
            &live,
            live.world_index(&event.owner)?,
            &event.owner,
            event.chunks,
        )?;
        let mut input = Vec::with_capacity(108);
        input.extend(event.id.to_be_bytes());
        write_mob(
            &live,
            &mut input,
            event.uuid,
            event.kind,
            event.pose,
            event.health,
        )?;
        for axis in event.to {
            input.extend(axis.to_be_bytes());
        }
        let reply = frame.event_reply(&live.players, callback, -1, 104, input)?;
        let mut fields = reply.strip_prefix("to ")?.split(' ');
        let mut to = [0_f64; 3];
        for axis in &mut to {
            *axis = fields.next()?.parse().ok()?;
            if !axis.is_finite() {
                return None;
            }
        }
        fields.next().is_none().then_some(to)
    })
}

pub(super) fn wolf(callback: Dispatch) -> rustolia::play::WolfEvents {
    Arc::new(move |event, dye| {
        if event.player.is_none() || dye.is_some_and(|color| color > 15) {
            return None;
        }
        let reply = wolf_change(callback, event, dye.unwrap_or(16))?;
        if dye.is_none() {
            return (reply == "allow").then_some(0);
        }
        let color = reply.strip_prefix("dye ")?.parse::<u8>().ok()?;
        (color <= 15).then_some(color)
    })
}

pub(super) fn sit(callback: Dispatch) -> rustolia::play::WolfSitEvents {
    Arc::new(move |event| {
        event.player.is_none() && wolf_change(callback, event, 17).as_deref() == Some("allow")
    })
}

fn wolf_change(callback: Dispatch, event: rustolia::play::WolfEvent, action: u8) -> Option<String> {
    let live = live_access()?;
    let mob = event.mob;
    if !matches!(
        mob.kind,
        "minecraft:wolf"
            | "minecraft:cat"
            | "minecraft:parrot"
            | "minecraft:ocelot"
            | "minecraft:nautilus"
            | "minecraft:zombie_nautilus"
    ) || mob.kind == "minecraft:parrot" && action < 16
        || matches!(
            mob.kind,
            "minecraft:ocelot" | "minecraft:nautilus" | "minecraft:zombie_nautilus"
        ) && action != 16
        || event.chunk.pos() != mob.pose.chunk()
        || event.collar > 15
    {
        return None;
    }
    let (player, frame) = match event.player {
        Some(player) => Frame::player(&live, player, &event.owner, event.chunk)?,
        None => (-1, Frame::local(&live, &event.owner, event.chunk)?),
    };
    let flags = u8::from(event.owner_uuid.is_some())
        | (u8::from(event.baby) << 1)
        | (u8::from(event.seated) << 2);
    let mut data = vec![flags, event.collar, action];
    if let Some(owner) = event.owner_uuid {
        data.extend(owner);
    }
    data.extend(event.entity.to_be_bytes());
    write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    frame.event_reply(&live.players, callback, player, 143, data)
}

pub(super) fn knot(callback: Dispatch) -> rustolia::play::KnotEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            if event.player >= 0
                && (!live.players.owns_entity(event.player)
                    || i32::from(super::dimensions::code(
                        live.players.dimension(event.player)?,
                    )) != frame.dimension())
            {
                return None;
            }
            let mut data = vec![event.cause, event.hand];
            data.extend(event.knot.entity.to_be_bytes());
            data.extend(event.knot.uuid);
            for axis in event.knot.pos {
                data.extend(axis.to_be_bytes());
            }
            frame.event_reply(&live.players, callback, event.player, 147, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn leash(callback: Dispatch) -> rustolia::play::LeashEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let mob = event.mob;
        if mob.pose.chunk() != event.chunk.pos() {
            return None;
        }
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        if event.player >= 0
            && (!live.players.owns_entity(event.player)
                || i32::from(super::dimensions::code(
                    live.players.dimension(event.player)?,
                )) != frame.dimension())
        {
            return None;
        }
        let mut data = vec![event.cause, event.hand, u8::from(event.drop_lead)];
        data.extend(event.holder.to_be_bytes());
        if let Some(knot) = event.knot {
            if !event.owner.owns(rustolia::region::ChunkPos::new(
                knot.pos[0] >> 4,
                knot.pos[2] >> 4,
            )) {
                return None;
            }
            data.extend(knot.entity.to_be_bytes());
            data.extend(knot.uuid);
            for axis in knot.pos {
                data.extend(axis.to_be_bytes());
            }
        }
        if let Some((id, other)) = event.holder_mob {
            if id == event.entity || !event.owner.owns(other.pose.chunk()) {
                return None;
            }
            data.extend(id.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                other.uuid,
                other.kind,
                other.pose,
                other.health,
            )?;
        }
        data.extend(event.entity.to_be_bytes());
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        let reply = frame.event_reply(&live.players, callback, event.player, 142, data)?;
        reply.strip_prefix("drop ")?.parse().ok()
    })
}

pub(super) fn horse(callback: Dispatch) -> rustolia::play::HorseEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let horse = event.horse;
            if event.chunk.pos() != horse.pose.chunk() {
                return None;
            }
            let (id, frame) = if event.sit.is_some() {
                if event.jump.is_some()
                    || !matches!(horse.kind, "minecraft:camel" | "minecraft:camel_husk")
                {
                    return None;
                }
                (-1, Frame::local(&live, &event.owner, event.chunk)?)
            } else {
                Frame::player(&live, event.player, &event.owner, event.chunk)?
            };
            let mut data = vec![
                u8::from(event.tamed)
                    | (u8::from(event.saddled) << 1)
                    | (u8::from(event.owner_uuid.is_some()) << 2)
                    | (u8::from(event.jump.is_some()) << 3)
                    | (u8::from(event.sit.is_some()) << 4)
                    | (u8::from(event.sit == Some(true)) << 5),
            ];
            data.extend(event.temper.to_be_bytes());
            data.extend(event.max_temper.to_be_bytes());
            if let Some(uuid) = event.owner_uuid {
                data.extend(uuid);
            }
            if let Some(power) = event.jump {
                data.extend(power.to_be_bytes());
            }
            data.extend(event.entity.to_be_bytes());
            write_mob(
                &live,
                &mut data,
                horse.uuid,
                horse.kind,
                horse.pose,
                horse.health,
            )?;
            frame.event_reply(&live.players, callback, id, 140, data)
        };
        attempt().as_deref() == Some("allow")
    })
}

pub(super) fn riding(callback: Dispatch) -> rustolia::play::RideEvents {
    Arc::new(move |event| ride(event, callback).as_deref() == Some("allow"))
}

fn ride(event: rustolia::play::RideEvent, callback: Dispatch) -> Option<String> {
    use rustolia::play::RideAction;
    let live = live_access()?;
    if event.chunk.pos() != event.pose.chunk() {
        return None;
    }
    let (id, frame) = if let Some(rider) = &event.rider {
        if rider.uuid != event.uuid
            || event.entity_id <= 0
            || event.entity_id == event.animal_id
            || !event.owner.owns(rider.pose.chunk())
        {
            return None;
        }
        (-1, Frame::local(&live, &event.owner, event.chunk)?)
    } else {
        let (id, frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
        if id != event.entity_id {
            return None;
        }
        (id, frame)
    };
    let action = match event.action {
        RideAction::Enter => 0,
        RideAction::Mount => 1,
        RideAction::Exit => 2,
        RideAction::Dismount => 3,
        RideAction::Create => 4,
    };
    let mut data = vec![
        action,
        u8::from(event.cancellable) | (u8::from(event.saddled) << 1) | (u8::from(event.baby) << 2),
    ];
    data.extend(event.animal_id.to_be_bytes());
    write_mob(
        &live,
        &mut data,
        event.animal_uuid,
        event.kind,
        event.pose,
        event.health,
    )?;
    let vehicle = event.kind.ends_with("_boat")
        || event.kind.ends_with("_raft")
        || super::boats::cart(event.kind);
    if event.passengers.len()
        > (if event.kind == "minecraft:happy_ghast" {
            4
        } else {
            2
        })
    {
        return None;
    }
    if let Some(rider) = event.rider {
        if vehicle {
            return None;
        }
        data[1] |= 8;
        data.extend(event.entity_id.to_be_bytes());
        write_mob(
            &live,
            &mut data,
            rider.uuid,
            rider.kind,
            rider.pose,
            rider.health,
        )?;
        for passenger in event.passengers {
            data.extend(passenger.to_be_bytes());
        }
    } else {
        super::boats::passengers(&mut data, &live, event.passengers, event.occupant)?;
    }
    let code = if vehicle { 91 } else { 90 };
    frame.event_reply(&live.players, callback, id, code, data)
}

pub(super) fn provider(callback: Dispatch) -> LoveEvents {
    Arc::new(move |event| dispatch(event, callback))
}

fn dispatch(event: LoveEvent, callback: Dispatch) -> Option<LoveReply> {
    let live = live_access()?;
    if event.chunk.pos() != event.pose.chunk() {
        return None;
    }
    let (sender, mut frame) = Frame::player(&live, event.uuid, &event.owner, event.chunk)?;
    if event.entity_id != sender {
        return None;
    }
    let player = live.players.details(sender)?;
    let slot = if event.offhand { 40 } else { player.selected };
    if player.inventory.get(slot)?.as_ref()? != &event.food {
        return None;
    }
    match live.players.state(sender)?.mode {
        GameMode::Survival | GameMode::Adventure => frame.consumed_feed = Some((sender, slot)),
        GameMode::Creative => {}
        GameMode::Spectator => return None,
    }
    let mut data = Vec::with_capacity(80);
    data.extend(event.animal_id.to_be_bytes());
    data.extend(event.animal_uuid);
    data.extend(
        live.registry
            .id("minecraft:entity_type", event.kind)?
            .to_be_bytes(),
    );
    for axis in event.pose.pos {
        data.extend(axis.to_be_bytes());
    }
    for angle in event.pose.rotation {
        data.extend(angle.to_be_bytes());
    }
    data.extend(event.health.to_be_bytes());
    data.extend(event.previous_ticks.to_be_bytes());
    if let Some(cause) = event.previous_cause {
        data.extend(cause);
    }
    let reply = frame.event_reply(&live.players, callback, sender, 50, data)?;
    if reply == "cancel" {
        Some(LoveReply::Cancel)
    } else {
        Some(LoveReply::Ticks(
            reply.strip_prefix("ticks ")?.parse().ok()?,
        ))
    }
}

pub(super) fn hatching(callback: Dispatch) -> EggHatchEvents {
    Arc::new(move |event| hatch(event, callback).unwrap_or(0))
}

fn hatch(event: EggHatchEvent, callback: Dispatch) -> Option<u8> {
    let live = live_access()?;
    if event.chunk.pos() != event.pose.chunk()
        || event.item.count != 1
        || !matches!(event.count, 0 | 1 | 4)
    {
        return None;
    }
    let chunks = HashMap::from([(event.chunk.pos(), event.chunk)]);
    let frame = Frame::in_world(&live, live.world_index(&event.owner)?, &event.owner, chunks)?;
    let sender = shooter(&live, &event.owner, event.shooter_uuid, event.shooter);
    let mut data = impact(
        event.projectile,
        event.uuid,
        event.pose,
        event.ticks,
        event.count,
        event.left_shooter,
        event.shooter_uuid,
    );
    rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.item)).ok()?;
    let reply = frame.event_reply(&live.players, callback, sender, 56, data)?;
    let count = reply.strip_prefix("hatch ")?.parse::<u8>().ok()?;
    (count <= 127).then_some(count)
}

pub(super) fn splashing(callback: Dispatch) -> PotionSplashEvents {
    Arc::new(move |event| {
        let phase = if matches!(event.impact.hit, PotionHit::Block(..))
            && event.impact.item.is_water_potion()
        {
            Splash::Potion
        } else {
            Splash::Both
        };
        splash(event, callback, phase).unwrap_or_default()
    })
}

pub(super) fn water(callback: Dispatch) -> PotionSplashEvents {
    Arc::new(move |mut event| {
        event.players.clear(); // No water-sensitive players.
        splash(event, callback, Splash::Water).unwrap_or_default()
    })
}

// The impact header's egg count byte is otherwise zero on actions 57 and 60.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Splash {
    Both = 0,
    Water = 1,
    Potion = 2,
}

// Limit both tables so even a full set of edited doubles fits one decision
// line. Replies are positional. A plugin cannot supply an extra login ID.
const MAX_TARGETS: usize = 256;

pub(super) fn projectile_hits(callback: Dispatch) -> ProjectileHitEvents {
    Arc::new(move |event, mob| hit(event, mob, callback).unwrap_or(false))
}

fn hit(mut event: BottleImpact, mob: Option<HitMob>, callback: Dispatch) -> Option<bool> {
    let live = live_access()?;
    let stand = event.stand.take();
    let vehicle = event.vehicle.take();
    if let Some(cart) = &vehicle
        && (stand.is_some()
            || mob.is_some()
            || event.decoration.is_some()
            || !matches!(event.hit, PotionHit::Entity(id) if id == cart.id))
    {
        return None;
    }
    let decoration = event.decoration.take();
    if let Some(attachment) = decoration.as_ref()
        && (stand.is_some()
            || mob.is_some()
            || !matches!(event.hit, PotionHit::Entity(id) if id == attachment.entity))
    {
        return None;
    }
    let action = if event.rocket.is_some() {
        175
    } else if event.arrow.is_some() {
        131
    } else if event.fireball.is_some() {
        113
    } else {
        63
    };
    let (frame, sender, mut data) = bottle(&live, event)?;
    if action == 175 {
        data.insert(0, 63);
    }
    if let Some(vehicle) = vehicle {
        frame.chunk(vehicle.pose.chunk())?;
        // -2 identifies a full vehicle snapshot in place of a bare player ID.
        data.truncate(data.len().checked_sub(4)?);
        data.extend((-2_i32).to_be_bytes());
        super::boats::encode(&mut data, &live, vehicle)?;
    }
    if let Some(attachment) = decoration {
        // bottle already wrote the victim ID in the common hit header.
        data.truncate(data.len().checked_sub(4)?);
        super::decorations::target(&mut data, &live, &attachment)?;
    }
    if let Some(mob) = mob {
        frame.chunk(mob.pose.chunk())?;
        write_mob(&live, &mut data, mob.uuid, mob.kind, mob.pose, mob.health)?;
        if let Some(stand) = stand {
            data.extend(stand.fire_ticks.to_be_bytes());
            super::stands::write_appearance(&mut data, &stand.appearance);
            for stack in stand.equipment.iter() {
                rustolia::menu::write_stack(&mut data, &live.registry, stack.as_ref()).ok()?;
            }
        }
    }
    let line = frame.event_reply(&live.players, callback, sender, action, data)?;
    Some(line == "allow")
}

pub(super) fn target_hits(callback: Dispatch) -> TargetHitEvents {
    Arc::new(move |event, strength| {
        if !matches!(event.hit, PotionHit::Block(..)) || !(1..=15).contains(&strength) {
            return None;
        }
        let live = live_access()?;
        let action = if event.rocket.is_some() {
            175
        } else if event.arrow.is_some() {
            132
        } else if event.fireball.is_some() {
            114
        } else {
            69
        };
        let (frame, sender, mut data) = bottle(&live, event)?;
        if action == 175 {
            data.insert(0, 69);
        }
        data.push(strength);
        let line = frame.event_reply(&live.players, callback, sender, action, data)?;
        let edited = line.strip_prefix("signal ")?.parse::<u8>().ok()?;
        (edited <= 15).then_some(edited)
    })
}

pub(crate) fn write_mob(
    live: &LiveAccess,
    data: &mut Vec<u8>,
    uuid: [u8; 16],
    kind: &str,
    pose: rustolia::auxiliary::EntityPose,
    health: f32,
) -> Option<()> {
    data.extend(uuid);
    data.extend(
        live.registry
            .id("minecraft:entity_type", kind)?
            .to_be_bytes(),
    );
    for value in pose.pos.into_iter().chain(pose.motion) {
        data.extend(value.to_be_bytes());
    }
    for angle in pose.rotation {
        data.extend(angle.to_be_bytes());
    }
    data.extend(health.to_be_bytes());
    Some(())
}

pub(super) fn xp_bottles(callback: Dispatch) -> XpBottleEvents {
    Arc::new(move |event, xp| experience(event, xp, callback).unwrap_or((0, false)))
}

fn experience(event: BottleImpact, xp: i32, callback: Dispatch) -> Option<(i32, bool)> {
    let live = live_access()?;
    let (frame, sender, mut data) = bottle(&live, event)?;
    data.extend(xp.to_be_bytes());
    let line = frame.event_reply(&live.players, callback, sender, 62, data)?;
    let (amount, show) = line.strip_prefix("xp ")?.split_once(' ')?;
    Some((amount.parse().ok()?, show.parse().ok()?))
}

fn bottle(live: &LiveAccess, event: BottleImpact) -> Option<(Frame, i32, Vec<u8>)> {
    if let Some(rocket) = &event.rocket {
        if rocket.attached
            || rocket.id != event.projectile
            || rocket.uuid != event.uuid
            || rocket.pose != event.pose
            || !event.owner.owns(rocket.pose.chunk())
        {
            return None;
        }
        let frame = Frame::in_world(
            live,
            live.world_index(&event.owner)?,
            &event.owner,
            event.chunks,
        )?;
        let sender = shooter(live, &event.owner, event.shooter_uuid, event.shooter);
        let mut data = Vec::new();
        crate::commands::rocket_source(&mut data, rocket)?;
        append_hit(&frame, &mut data, event.hit)?;
        return Some((frame, sender, data));
    }
    if event.fireball.is_some() || event.arrow.is_some() {
        let (id, uuid, pose, mut data) = match (&event.fireball, &event.arrow) {
            (Some(s), None) => (s.id, s.uuid, s.pose, super::fireballs::actor(s)?),
            (None, Some(s)) => (s.id, s.uuid, s.pose, super::arrows::actor(s)?),
            _ => return None,
        };
        if id != event.projectile
            || uuid != event.uuid
            || pose != event.pose
            || !event.owner.owns(pose.chunk())
        {
            return None;
        }
        let frame = Frame::in_world(
            live,
            live.world_index(&event.owner)?,
            &event.owner,
            event.chunks,
        )?;
        append_hit(&frame, &mut data, event.hit)?;
        return Some((frame, -1, data));
    }
    impact_frame(live, event, 0)
}

fn impact_frame(
    live: &LiveAccess,
    event: BottleImpact,
    phase: u8,
) -> Option<(Frame, i32, Vec<u8>)> {
    let (frame, sender, mut data, hit) = thrown_frame(live, event, phase)?;
    append_hit(&frame, &mut data, hit)?;
    Some((frame, sender, data))
}

pub(super) fn gateways(callback: Dispatch) -> rustolia::play::GatewayEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let (frame, sender, mut data, _) = thrown_frame(&live, event.impact, 0)?;
        if !frame.captures(event.pos) {
            return None;
        }
        for axis in event.pos {
            data.extend(axis.to_be_bytes());
        }
        if let Some(destination) = event.destination {
            data.push(2);
            for coordinate in destination {
                data.extend(coordinate.to_be_bytes());
            }
        } else {
            data.push(u8::from(event.can_enter));
        }
        let reply = frame.event_reply(&live.players, callback, sender, 118, data)?;
        if event.destination.is_none() {
            return (reply == "allow").then_some([0.; 3]);
        }
        let mut fields = reply.strip_prefix("to ")?.split(' ');
        let mut target = [0.; 3];
        for coordinate in &mut target {
            *coordinate = fields.next()?.parse::<f64>().ok()?;
            if !coordinate.is_finite() {
                return None;
            }
        }
        fields.next().is_none().then_some(target)
    })
}

pub(super) fn thrown_frame(
    live: &LiveAccess,
    event: BottleImpact,
    phase: u8,
) -> Option<(Frame, i32, Vec<u8>, PotionHit)> {
    if event.fireball.is_some()
        || event.arrow.is_some()
        || !event.chunks.contains_key(&event.pose.chunk())
        || (!event.spit && event.item.count != 1)
    {
        return None;
    }
    let frame = Frame::in_world(
        live,
        live.world_index(&event.owner)?,
        &event.owner,
        event.chunks,
    )?;
    let sender = shooter(live, &event.owner, event.shooter_uuid, event.shooter);
    let mut data = impact(
        event.projectile,
        event.uuid,
        event.pose,
        event.ticks,
        phase,
        event.left_shooter,
        event.shooter_uuid,
    );
    if event.spit {
        // LlamaSpit has no carried item. Preserve that distinction even
        // after its owner leaves the active region.
        if let Some((id, mob)) = event.llama {
            if !matches!(mob.kind, "minecraft:llama" | "minecraft:trader_llama")
                || id != event.shooter
                || !event.owner.owns(mob.pose.chunk())
            {
                return None;
            }
            super::witch::shooter(live, &mut data, event.shooter_uuid, (id, mob))?;
        } else {
            let flags =
                data.len()
                    .checked_sub(if event.shooter_uuid.is_some() { 17 } else { 1 })?;
            data[flags] |= 8;
        }
        return Some((frame, -1, data, event.hit));
    }
    if let Some((id, mob)) = event.witch.or(event.snow_golem) {
        if !matches!(
            (event.item.id.as_str(), mob.kind),
            ("minecraft:splash_potion", "minecraft:witch")
                | ("minecraft:snowball", "minecraft:snow_golem")
        ) || sender != -1
            || event.shooter != id
            || !event.owner.owns(mob.pose.chunk())
        {
            return None;
        }
        super::witch::shooter(live, &mut data, event.shooter_uuid, (id, mob))?;
    }
    rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.item)).ok()?;
    if let Some((breeze, mob)) = event.wind {
        if event.item.id != "minecraft:wind_charge" || (mob.is_some() && sender != -1) {
            return None;
        }
        wind_shooter(live, &mut data, breeze, mob.map(|m| (event.shooter, m)))?;
    }
    Some((frame, sender, data, event.hit))
}

fn wind_shooter(
    live: &LiveAccess,
    data: &mut Vec<u8>,
    breeze: bool,
    mob: Option<(i32, HitMob)>,
) -> Option<()> {
    data.push(u8::from(breeze) + u8::from(mob.is_some()));
    if let Some((id, mob)) = mob {
        if !breeze || id <= 0 || mob.kind != "minecraft:breeze" {
            return None;
        }
        data.extend(id.to_be_bytes());
        write_mob(live, data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    }
    Some(())
}

pub(super) fn wind_launches(callback: Dispatch) -> rustolia::play::WindLaunchEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            if event.chunk.pos() != event.pose.chunk() {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let uuid = event.shooter.as_ref().map(|(_, actor)| actor.uuid);
            let mut data = impact(event.id, event.uuid, event.pose, 0, 0, false, uuid);
            if let Some((id, mob)) = &event.shooter
                && matches!(mob.kind, "minecraft:llama" | "minecraft:trader_llama")
            {
                if !event.owner.owns(mob.pose.chunk()) {
                    return None;
                }
                super::witch::shooter(&live, &mut data, uuid, (*id, mob.clone()))?;
                return frame.event_reply(&live.players, callback, -1, 164, data);
            }
            if event.item.count != 1 {
                return None;
            }
            if matches!(
                event.item.id.as_str(),
                "minecraft:splash_potion" | "minecraft:snowball"
            ) {
                let actor = event.shooter.clone()?;
                if !event.owner.owns(actor.1.pose.chunk()) {
                    return None;
                }
                super::witch::shooter(&live, &mut data, uuid, actor)?;
            }
            rustolia::menu::write_stack(&mut data, &live.registry, Some(&event.item)).ok()?;
            if event.item.id == "minecraft:wind_charge" {
                wind_shooter(&live, &mut data, uuid.is_some(), event.shooter)?;
            } else if uuid.is_some()
                && !matches!(
                    event.item.id.as_str(),
                    "minecraft:splash_potion" | "minecraft:snowball"
                )
            {
                return None;
            }
            frame.event_reply(&live.players, callback, -1, 164, data)
        };
        super::arrows::launch_reply(&attempt()?, event.pose.motion)
    })
}

pub(super) fn wind_primes(callback: Dispatch) -> rustolia::play::WindPrimeEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let shot = event.projectile;
        if shot.chunk.pos() != shot.pose.chunk() || shot.item.id != "minecraft:wind_charge" {
            return None;
        }
        let frame = Frame::local(&live, &shot.owner, shot.chunk)?;
        let sender = if shot.shooter.is_some() {
            -1
        } else {
            shooter(&live, &shot.owner, event.shooter_uuid, event.shooter_id)
        };
        let mut data = impact(
            shot.id,
            shot.uuid,
            shot.pose,
            event.ticks,
            0,
            event.left_shooter,
            event.shooter_uuid,
        );
        rustolia::menu::write_stack(&mut data, &live.registry, Some(&shot.item)).ok()?;
        wind_shooter(&live, &mut data, event.breeze, shot.shooter)?;
        data.extend(event.radius.to_be_bytes());
        let reply = frame.event_reply(&live.players, callback, sender, 165, data)?;
        reply.strip_prefix("radius ")?.parse().ok()
    })
}

fn append_hit(frame: &Frame, data: &mut Vec<u8>, hit: PotionHit) -> Option<()> {
    match hit {
        PotionHit::Block(pos, face) if face < 6 && frame.captures(pos) => {
            data.extend((-1i32).to_be_bytes());
            for coord in pos {
                data.extend(coord.to_be_bytes());
            }
            data.push(face as u8);
        }
        PotionHit::Entity(id) if id >= 0 => data.extend(id.to_be_bytes()),
        _ => return None,
    }
    Some(())
}

fn splash(
    event: PotionSplashEvent,
    callback: Dispatch,
    phase: Splash,
) -> Option<PotionSplashReply> {
    if event.players.len() > MAX_TARGETS || event.extinguish.len() > MAX_TARGETS {
        return None;
    }
    let live = live_access()?;
    let (frame, sender, mut data) = impact_frame(&live, event.impact, phase as u8)?;
    data.extend((event.players.len() as u16).to_be_bytes());
    for (id, scale) in &event.players {
        data.extend(id.to_be_bytes());
        data.extend(scale.to_be_bytes());
    }
    data.extend((event.extinguish.len() as u16).to_be_bytes());
    for id in &event.extinguish {
        data.extend(id.to_be_bytes());
    }
    let action = if let Some(cloud) = event.cloud {
        if !event.players.is_empty() || !cloud.pos.iter().all(|value| value.is_finite()) {
            return None;
        }
        data.extend(cloud.id.to_be_bytes());
        data.extend(cloud.uuid);
        for coord in cloud.pos {
            data.extend(coord.to_be_bytes());
        }
        60
    } else {
        57
    };
    let line = frame.event_reply(&live.players, callback, sender, action, data)?;
    let mut fields = line.strip_prefix("splash ")?.split(' ').peekable();
    let mut reply = PotionSplashReply {
        water: fields.next()?.parse().ok()?,
        potion: fields.next()?.parse().ok()?,
        ..Default::default()
    };
    if event.cloud.is_some() {
        reply.create_cloud = fields.next()?.parse::<bool>().ok()? && reply.potion;
        if reply.create_cloud && fields.peek().is_some_and(|field| field.starts_with("cloud:")) {
            let (tuning, particle) = cloud_edit(fields.next()?)?;
            reply.cloud_tuning = Some(tuning);
            reply.cloud_particle = particle;
        }
    }
    for (id, _) in event.players {
        let scale: f64 = fields.next()?.parse().ok()?;
        if !(0.0..=1.0).contains(&scale) {
            return None;
        }
        if reply.potion && scale > 0.0 {
            reply.players.push((id, scale));
        }
    }
    for id in event.extinguish {
        if fields.next()?.parse::<bool>().ok()? && reply.water {
            reply.extinguish.push(id);
        }
    }
    fields.next().is_none().then_some(reply)
}

pub(super) fn fireworks(callback: Dispatch) -> rustolia::play::FireworkEvents {
    Arc::new(move |event| {
        let attempt = || {
            let live = live_access()?;
            let source = &event.rocket;
            if source.attached || event.chunk.pos() != source.pose.chunk() {
                return None;
            }
            let frame = Frame::local(&live, &event.owner, event.chunk)?;
            let mut sender = shooter(
                &live,
                &event.owner,
                Some(source.shooter_uuid),
                event.shooter,
            );
            if sender >= 0
                && (!live.players.owns_entity(sender)
                    || live
                        .players
                        .dimension(sender)
                        .map(|d| i32::from(super::dimensions::code(d)))
                        != Some(frame.dimension()))
            {
                sender = -1;
            }
            let mut data = Vec::new();
            crate::commands::rocket_source(&mut data, source)?;
            let action = if event.launch { 176 } else { 107 };
            frame.event_reply(&live.players, callback, sender, action, data)
        };
        super::arrows::launch_reply(&attempt()?, event.rocket.pose.motion)
    })
}

pub(super) fn shooter(
    live: &LiveAccess,
    owner: &rustolia::scheduler::TickWorld,
    uuid: Option<[u8; 16]>,
    id: i32,
) -> i32 {
    // Folia's Projectile.getOwner() is null for a remote or retired player.
    uuid.and_then(|uuid| live.players.get(uuid))
        .filter(|player| {
            i32::try_from(player.id()).ok() == Some(id)
                && !player.is_retired()
                && live
                    .players
                    .dimension(id)
                    .and_then(|world| live.dimension(i32::from(super::dimensions::code(world))))
                    .is_some_and(|world| std::ptr::eq(world.scheduler().as_ref(), owner))
                && player.attached_chunk().is_some_and(|pos| owner.owns(pos))
        })
        .map_or(-1, |_| id)
}

pub(super) fn impact(
    id: i32,
    uuid: [u8; 16],
    pose: rustolia::auxiliary::EntityPose,
    ticks: i32,
    count: u8,
    left_shooter: bool,
    shooter_uuid: Option<[u8; 16]>,
) -> Vec<u8> {
    let mut data = Vec::with_capacity(112);
    data.extend(id.to_be_bytes());
    data.extend(uuid);
    for value in pose.pos.into_iter().chain(pose.motion) {
        data.extend(value.to_be_bytes());
    }
    for angle in pose.rotation {
        data.extend(angle.to_be_bytes());
    }
    data.extend(ticks.to_be_bytes());
    data.push(count);
    data.push(u8::from(left_shooter) | (u8::from(shooter_uuid.is_some()) << 1));
    if let Some(uuid) = shooter_uuid {
        data.extend(uuid);
    }
    data
}

pub(super) fn applying(callback: Dispatch) -> CloudApplyEvents {
    Arc::new(move |event| apply(event, callback))
}

fn cloud_edit(edit: &str) -> Option<(CloudTuning, Option<rustolia::nbt::Compound>)> {
    let mut fields = edit.strip_prefix("cloud:")?.split(':');
    let mut float = || fields.next()?.parse::<f32>().ok().filter(|n| n.is_finite());
    let tuning = CloudTuning {
        radius: float()?.clamp(0., 32.),
        radius_on_use: float()?,
        radius_per_tick: float()?,
        duration: fields.next()?.parse().ok()?,
        duration_on_use: fields.next()?.parse().ok()?,
        wait: fields.next()?.parse().ok()?,
        delay: fields.next()?.parse().ok()?,
    };
    let particle = if let Some(hex) = fields.next() {
        if hex.len() > 4096 || hex.len() % 2 != 0 {
            return None;
        }
        let bytes: Vec<_> = hex.as_bytes().chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
            .collect::<Option<_>>()?;
        Some(rustolia::nbt::snbt::compound(std::str::from_utf8(&bytes).ok()?).ok()?)
    } else {
        None
    };
    fields.next().is_none().then_some((tuning, particle))
}

fn apply(event: CloudApplyEvent, callback: Dispatch) -> Option<CloudApplyReply> {
    let live = live_access()?;
    let [x, _, z] = event.cloud.pos;
    let pos = rustolia::region::ChunkPos::new(x.floor() as i32 >> 4, z.floor() as i32 >> 4);
    if event.targets.len() > MAX_TARGETS || event.chunk.pos() != pos {
        return None;
    }
    let frame = Frame::in_world(
        &live,
        live.world_index(&event.owner)?,
        &event.owner,
        HashMap::from([(pos, event.chunk)]),
    )?;
    let custom = !event.custom_effects.is_empty();
    if event.custom_effects.len() > 256
        || (!custom && event.potion.is_empty())
        || (event.creeper && (!custom || !event.potion.is_empty() || event.shooter.is_none()))
        || (event.dragon_breath && custom)
        || ((event.creeper || event.dragon_breath) && event.custom_color.is_some())
    {
        return None;
    }
    let sender = event
        .shooter
        .filter(|_| !event.creeper && !event.dragon_breath)
        .and_then(|uuid| live.players.get(uuid))
        .filter(|player| {
            !player.is_retired()
                && player
                    .attached_chunk()
                    .is_some_and(|pos| event.owner.owns(pos))
        })
        .and_then(|player| i32::try_from(player.id()).ok())
        .unwrap_or(-1);
    let mut data = Vec::with_capacity(103 + 4 * event.targets.len());
    data.extend(event.cloud.id.to_be_bytes());
    data.extend(event.cloud.uuid);
    for coord in event.cloud.pos {
        data.extend(coord.to_be_bytes());
    }
    data.extend(event.age.to_be_bytes());
    data.extend(event.tuning.radius.to_be_bytes());
    let potion = if event.potion.is_empty() {
        u32::MAX
    } else {
        live.registry.id("minecraft:potion", &event.potion)?
    };
    data.extend(potion.to_be_bytes());
    data.push(
        u8::from(event.shooter.is_some())
            | (u8::from(event.dragon_breath) << 1)
            | (u8::from(event.creeper) << 2)
            | (u8::from(custom && !event.creeper) << 3)
            | (u8::from(event.custom_color.is_some()) << 4) | 64,
    );
    if let Some(uuid) = event.shooter {
        data.extend(uuid);
    }
    if let Some(color) = event.custom_color {
        data.extend(color.to_be_bytes());
    }
    if custom {
        data.extend((event.custom_effects.len() as u16).to_be_bytes());
        for effect in event.custom_effects {
            data.extend(
                live.registry
                    .id("minecraft:mob_effect", &effect.effect)?
                    .to_be_bytes(),
            );
            data.extend(effect.duration.to_be_bytes());
            data.push(effect.amplifier);
            data.push(
                u8::from(effect.ambient)
                    | (u8::from(effect.visible) << 1)
                    | (u8::from(effect.icon) << 2),
            );
        }
    }
    for n in [event.tuning.radius_on_use, event.tuning.radius_per_tick] {
        data.extend(n.to_be_bytes());
    }
    for n in [event.tuning.duration, event.tuning.duration_on_use, event.tuning.wait, event.tuning.delay] {
        data.extend(n.to_be_bytes());
    }
    let particle = event.particle.unwrap_or_default();
    if particle.len() > 1024 {
        return None;
    }
    data.extend((particle.len() as u16).to_be_bytes());
    data.extend(particle);
    data.extend((event.targets.len() as u16).to_be_bytes());
    for id in event.targets {
        data.extend(id.to_be_bytes());
    }
    let line = frame.event_reply(&live.players, callback, sender, 61, data)?;
    let mut fields = line.split(' ');
    let decision = fields.next()?;
    let mut reply = CloudApplyReply {
        targets: Vec::new(),
        cancelled: decision == "cancel",
        removed: decision == "remove",
        tuning: None,
        particle: None,
    };
    if !matches!(decision, "targets" | "cancel" | "remove") {
        return None;
    }
    for field in fields {
        if field.starts_with("cloud:") && reply.tuning.is_none() {
            let (tuning, particle) = cloud_edit(field)?;
            reply.tuning = Some(tuning);
            reply.particle = particle;
        } else if !reply.cancelled && !reply.removed && reply.targets.len() < MAX_TARGETS {
            reply.targets.push(field.parse().ok()?);
        } else {
            return None;
        }
    }
    Some(reply)
}
