use super::*;
use rustolia::play::{EffectCause, LifeChange};
use rustolia::player_data::Item;

pub(super) fn command_damage(
    data: &mut Vec<u8>,
    source: rustolia::play::CommandDamageSource,
) -> Option<()> {
    let tag = match (source.direct, source.cause, source.at) {
        (None, None, None) => 0,
        (None, None, Some(_)) => 1,
        (Some(_), None, None) => 4,
        (Some(_), Some(_), None) => 3,
        _ => return None,
    };
    data.push(tag);
    if let Some(at) = source.at {
        for axis in at {
            data.extend(axis.is_finite().then_some(axis)?.to_be_bytes());
        }
    }
    let live = crate::plugins::live_access()?;
    for (id, uuid, kind, pos) in source.direct.into_iter().chain(source.cause) {
        if id <= 0 {
            return None;
        }
        data.extend(id.to_be_bytes());
        data.extend(uuid);
        data.extend(
            live.registry
                .id("minecraft:entity_type", kind)?
                .to_be_bytes(),
        );
        for axis in pos {
            data.extend(axis.is_finite().then_some(axis)?.to_be_bytes());
        }
    }
    Some(())
}

pub(super) fn mob_damage(
    data: &mut Vec<u8>,
    cause: &str,
    id: i32,
    mob: rustolia::play::HitMob,
) -> Option<()> {
    let valid = match mob.kind {
        "minecraft:bee" => cause == "sting",
        "minecraft:pufferfish" => cause == "mob_attack",
        "minecraft:goat" => cause == "mob_attack_no_aggro",
        "minecraft:nautilus" | "minecraft:zombie_nautilus" => cause == "mob_attack",
        "minecraft:warden" => matches!(cause, "sonic_boom" | "mob_attack"),
        "minecraft:guardian" | "minecraft:elder_guardian" => {
            matches!(cause, "mob_attack" | "thorns" | "indirect_magic")
        }
        _ => false,
    };
    if id <= 0 || !valid || mob.health <= 0. {
        return None;
    }
    let live = crate::plugins::live_access()?;
    data.extend(id.to_be_bytes());
    crate::live::write_mob(&live, data, mob.uuid, mob.kind, mob.pose, mob.health)
}

pub(super) fn fang_damage(
    data: &mut Vec<u8>,
    cause: &str,
    fangs: (i32, [u8; 16], rustolia::auxiliary::EntityPose),
    caster: Option<&(i32, rustolia::play::HitMob)>,
) -> Option<()> {
    data.push(u8::from(caster.is_some()) | (u8::from(cause == "spit") << 1));
    crate::live::entity_pose(data, fangs);
    if let Some((id, mob)) = caster {
        if *id <= 0
            || mob.health <= 0.
            || !matches!(
                (cause, mob.kind),
                ("indirect_magic", "minecraft:evoker")
                    | ("spit", "minecraft:llama" | "minecraft:trader_llama")
            )
        {
            return None;
        }
        let live = crate::plugins::live_access()?;
        data.extend(id.to_be_bytes());
        crate::live::write_mob(&live, data, mob.uuid, mob.kind, mob.pose, mob.health)?;
    } else if !matches!(cause, "magic" | "spit") {
        return None;
    }
    Some(())
}

pub(super) fn send(dispatch: Dispatch, id: i32, event: PlayerControl) -> ControlReply {
    checked(dispatch, id, event).unwrap_or_else(|| ControlReply {
        cancelled: true,
        ..Default::default()
    })
}

// Break listeners must still see the count-one stack at maximum damage.
fn worn(payload: &mut Vec<u8>, id: i32, slot: usize, item: &Item) -> Option<()> {
    let live = crate::plugins::live_access()?;
    if live.players.details(id)?.inventory.get(slot)?.as_ref()? != item {
        return None;
    }
    rustolia::menu::write_stack(payload, &live.registry, Some(item)).ok()
}

fn effect_source(
    live: &crate::live::LiveAccess,
    data: &mut Vec<u8>,
    flags: u8,
    cause: EffectCause,
) -> Option<()> {
    match cause {
        EffectCause::Command => data.push(flags),
        EffectCause::PotionDrink => data.push(flags | (1 << 3)),
        EffectCause::Milk => data.push(flags | (2 << 3)),
        EffectCause::Food => data.push(flags | (3 << 3)),
        EffectCause::Unknown => data.push(flags | (4 << 3)),
        EffectCause::Warden => data.push(flags | (10 << 3)),
        EffectCause::Conduit => data.push(flags | (11 << 3)),
        EffectCause::Totem => data.push(flags | (15 << 3)),
        EffectCause::Nautilus => data.push(flags | (16 << 3)),
        EffectCause::TurtleHelmet => data.push(flags | (17 << 3)),
        EffectCause::Beacon => data.push(flags | (12 << 3)),
        EffectCause::Expiration => data.push(flags | (7 << 3)),
        EffectCause::Arrow {
            id,
            uuid,
            pose,
            ticks,
            owner,
            shooter,
            shooter_mob,
            stray,
            bogged,
            parched,
            player,
            ammo,
            potion,
            pickup,
        } => {
            data.push(flags | (9 << 3));
            crate::live::entity_pose(data, (id, uuid, pose));
            data.extend(owner.to_be_bytes());
            data.extend(shooter);
            data.extend(ticks.to_be_bytes());
            data.push(
                u8::from(stray || parched)
                    | (u8::from(shooter_mob.is_some()) << 1)
                    | (u8::from(player) << 2)
                    | (u8::from(bogged || parched) << 7),
            );
            data.extend(2.0_f64.to_be_bytes());
            crate::live::arrows::ammo(data, ammo, potion, pickup)?;
            if let Some((at, health)) = shooter_mob {
                let kind = if parched {
                    "minecraft:parched"
                } else if bogged {
                    "minecraft:bogged"
                } else if stray {
                    "minecraft:stray"
                } else {
                    "minecraft:skeleton"
                };
                crate::live::write_mob(live, data, shooter, kind, at, health)?;
            }
        }
        EffectCause::Dolphin { uuid, pose, health } => {
            data.push(flags | (14 << 3));
            crate::live::write_mob(live, data, uuid, "minecraft:dolphin", pose, health)?;
        }
        EffectCause::Axolotl { uuid, pose, health } => {
            data.push(flags | (13 << 3));
            // Removing mining fatigue uses the source-less overload.
            if flags != 2 {
                crate::live::write_mob(live, data, uuid, "minecraft:axolotl", pose, health)?;
            }
        }
        EffectCause::Attack {
            uuid,
            kind,
            pose,
            health,
        } => {
            data.push(flags | (8 << 3));
            crate::live::write_mob(live, data, uuid, kind, pose, health)?;
        }
        EffectCause::PotionSplash {
            id,
            uuid,
            pose,
            ticks,
        } => {
            data.push(flags | (5 << 3));
            data.extend(id.to_be_bytes());
            data.extend(uuid);
            for value in pose.pos.into_iter().chain(pose.motion) {
                data.extend(value.to_be_bytes());
            }
            for angle in pose.rotation {
                data.extend(angle.to_be_bytes());
            }
            data.extend(ticks.to_be_bytes());
        }
        EffectCause::AreaEffectCloud {
            id,
            uuid,
            pos,
            age,
            radius,
            potion,
            custom_effects,
            custom_color,
            owner,
        } => {
            data.push(flags | (6 << 3));
            data.extend(id.to_be_bytes());
            data.extend(uuid);
            for value in pos {
                data.extend(value.to_be_bytes());
            }
            data.extend(age.to_be_bytes());
            data.extend(radius.to_be_bytes());
            data.extend(potion.to_be_bytes());
            data.push(
                u8::from(owner.is_some())
                    | (u8::from(custom_color.is_some()) << 4)
                    | (u8::from(custom_effects) << 5),
            );
            if let Some(owner) = owner {
                data.extend(owner);
            }
            if let Some(color) = custom_color {
                data.extend(color.to_be_bytes());
            }
        }
    }
    Some(())
}

pub(crate) fn rocket_source(
    payload: &mut Vec<u8>,
    source: &rustolia::play::FireworkSource,
) -> Option<()> {
    payload.extend(source.shooter_uuid);
    if let Some((id, mob)) = &source.villager {
        if source.attached
            || mob.kind != "minecraft:villager"
            || mob.uuid != source.shooter_uuid
            || *id <= 0
        {
            return None;
        }
        payload.push(2);
        payload.extend(id.to_be_bytes());
        let live = crate::plugins::live_access()?;
        crate::live::write_mob(&live, payload, mob.uuid, mob.kind, mob.pose, mob.health)?;
    } else {
        payload.push(u8::from(source.attached));
    }
    rocket(
        payload,
        source.id,
        source.uuid,
        source.pose,
        &source.item,
        source.lifetime,
        source.age,
    )
}

fn rocket(
    payload: &mut Vec<u8>,
    id: i32,
    uuid: [u8; 16],
    pose: rustolia::auxiliary::EntityPose,
    item: &Item,
    lifetime: i32,
    age: i32,
) -> Option<()> {
    let live = crate::plugins::live_access()?;
    if id <= 0 || lifetime < 1 || age < 0 || item.id != "minecraft:firework_rocket" {
        return None;
    }
    payload.extend(id.to_be_bytes());
    payload.extend(uuid);
    for value in pose.pos.into_iter().chain(pose.motion) {
        payload.extend(value.to_be_bytes());
    }
    for angle in pose.rotation {
        payload.extend(angle.to_be_bytes());
    }
    payload.extend(lifetime.to_be_bytes());
    payload.extend(age.to_be_bytes());
    rustolia::menu::write_stack(payload, &live.registry, Some(item)).ok()
}

fn damage_modifiers(
    payload: &mut Vec<u8>,
    m: rustolia::armor::Mitigation,
    cost: f32,
    blocking: f32,
    block_reductions: &[[f32; 2]],
) {
    let [hat, _, armor, resistance, magic, absorption] =
        m.modifiers_with_blocking(cost, |_| blocking);
    for value in [
        hat,
        armor,
        resistance,
        magic,
        absorption,
        m.armor as f32,
        m.toughness,
        f32::from(m.breach),
        m.resistance as f32,
        1. - f32::from(m.protection) / 25.,
        m.absorption,
    ] {
        payload.extend(value.to_be_bytes());
    }
    payload.push(u8::from(m.helmet));
    payload.extend((block_reductions.len() as u32).to_be_bytes());
    for [base, factor] in block_reductions {
        payload.extend(base.to_be_bytes());
        payload.extend(factor.to_be_bytes());
    }
}

fn damage_reply(text: &str) -> Option<LifeChange> {
    let mut fields = text.strip_prefix("damage ")?.split_whitespace();
    let mut number = || fields.next()?.parse::<f32>().ok();
    let outcome = rustolia::armor::DamageOutcome {
        last: number()?,
        damage: number()?,
        blocking: number()?,
        absorbed: number()?,
        helmet_wear: number()?,
        armor_wear: number()?,
    };
    (fields.next().is_none() && outcome.valid()).then_some(LifeChange::FinalDamage(outcome))
}

fn checked(dispatch: Dispatch, id: i32, event: PlayerControl) -> Option<ControlReply> {
    let mut payload = Vec::new();
    let discovery = matches!(event, PlayerControl::DiscoverRecipe { .. });
    let free_flight = matches!(&event, PlayerControl::RocketLaunch { .. });
    let kind = match event {
        PlayerControl::RecipeClick {
            recipe,
            make_all: flag,
        }
        | PlayerControl::DiscoverRecipe {
            recipe,
            notify: flag,
        } => {
            let live = crate::plugins::live_access()?;
            payload.extend(live.registry.id("minecraft:recipe", &recipe)?.to_be_bytes());
            payload.push((u8::from(discovery) << 1) | u8::from(flag));
            76
        }
        PlayerControl::BundleSelect {
            slot, kind, slots, top, inventory, cursor, selected, previous, index,
        } => {
            let live = crate::plugins::live_access()?;
            for value in [slot, i32::try_from(slots).ok()?, i32::try_from(top.len()).ok()?, previous, index] {
                payload.extend(value.to_be_bytes());
            }
            payload.push(u8::try_from(kind.len()).ok()?);
            payload.extend(kind.as_bytes());
            crate::live::repairs::write_menu(
                &mut payload, &live.registry, &top, &inventory, cursor.as_ref(), selected,
            )?;
            93
        }
        PlayerControl::InventorySlotChange {
            slot,
            index,
            old,
            new,
        } => {
            let live = crate::plugins::live_access()?;
            if slot < 0 || index > 40 {
                return None;
            }
            payload.extend(slot.to_be_bytes());
            payload.push(index as u8);
            for item in [old, new] {
                rustolia::menu::write_stack(&mut payload, &live.registry, item.as_ref()).ok()?;
            }
            83
        }
        PlayerControl::RecipeSettings { kind, open, filter } => {
            payload.extend([kind, u8::from(open), u8::from(filter)]);
            77
        }
        PlayerControl::GatewayInside(pos)
        | PlayerControl::GatewayEnter(pos)
        | PlayerControl::EndPortalInside(pos)
        | PlayerControl::EndPortalEnter(pos) => {
            for coord in pos {
                payload.extend(coord.to_be_bytes());
            }
            let entering = matches!(
                event,
                PlayerControl::GatewayEnter(_) | PlayerControl::EndPortalEnter(_)
            );
            let gateway = matches!(
                event,
                PlayerControl::GatewayEnter(_) | PlayerControl::GatewayInside(_)
            );
            payload.push(u8::from(entering) | u8::from(gateway) << 1);
            81
        }
        PlayerControl::ViewEndCredits { show } => {
            payload.push(show.into());
            82
        }
        PlayerControl::PortalInside(pos) | PlayerControl::PortalEnter(pos) => {
            for coord in pos {
                payload.extend(coord.to_be_bytes());
            }
            if matches!(event, PlayerControl::PortalEnter(_)) {
                75
            } else {
                74
            }
        }
        PlayerControl::WindAttack {
            shot,
            fireball,
            cooled,
            magic,
        } => {
            payload = if let Some(hit) = fireball {
                crate::live::fireballs::actor(&hit)?
            } else {
                crate::live::fireballs::wind(&shot)?
            };
            payload.extend(cooled.to_be_bytes());
            payload.extend(magic.to_be_bytes());
            167
        }
        PlayerControl::ElderGuardian { id, mob } => {
            let live = crate::plugins::live_access()?;
            payload.extend(id.to_be_bytes());
            crate::live::write_mob(
                &live,
                &mut payload,
                mob.uuid,
                mob.kind,
                mob.pose,
                mob.health,
            )?;
            163
        }
        PlayerControl::EffectTick { kind, amplifier } => {
            let live = crate::plugins::live_access()?;
            payload.extend(
                live.registry
                    .id("minecraft:mob_effect", kind.name())?
                    .to_be_bytes(),
            );
            payload.push(amplifier);
            70
        }
        PlayerControl::EffectChange {
            cause,
            kind,
            old,
            new,
            source,
            clear_all,
            will_override,
        } => {
            let live = crate::plugins::live_access()?;
            payload.extend(
                live.registry
                    .id("minecraft:mob_effect", kind.name())?
                    .to_be_bytes(),
            );
            payload.extend(source.unwrap_or(-1).to_be_bytes());
            let flags = match (old.is_some(), new.is_some(), clear_all) {
                (false, true, false) => 0,
                (true, true, false) => 1 | (u8::from(will_override) << 2),
                (true, false, false) => 2,
                (true, false, true) => 3,
                _ => return None,
            };
            effect_source(&live, &mut payload, flags, cause)?;
            let mut layer = |d: rustolia::effects::Details| {
                payload.extend(d.duration.to_be_bytes());
                payload.push(d.amplifier);
                payload.push(
                    u8::from(d.ambient) | (u8::from(d.visible) << 1) | (u8::from(d.icon) << 2),
                );
            };
            if let Some(details) = new {
                layer(details);
            }
            if let Some(old) = old {
                if old.kind != kind {
                    return None;
                }
                // Build Bukkit's immutable old effect from the deepest layer out.
                old.layers().iter().rev().copied().for_each(layer);
            }
            65
        }
        PlayerControl::SwapEquipment {
            hand,
            armor_slot,
            equipped,
        } => {
            let live = crate::plugins::live_access()?;
            let player = live.players.details(id)?;
            if !(36..=39).contains(&armor_slot)
                || player.inventory.get(armor_slot)? != &equipped
                || ![player.selected, 40]
                    .into_iter()
                    .any(|slot| player.inventory.get(slot).and_then(Option::as_ref) == Some(&hand))
            {
                return None;
            }
            payload.push(armor_slot as u8);
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&hand)).ok()?;
            rustolia::menu::write_stack(&mut payload, &live.registry, equipped.as_ref()).ok()?;
            66
        }
        PlayerControl::ItemCooldown { item, group, ticks } => {
            let live = crate::plugins::live_access()?;
            payload.extend(live.registry.id("minecraft:item", &item)?.to_be_bytes());
            payload.extend(ticks.to_be_bytes());
            if let Some(group) = group {
                if group.is_empty() || group.len() > 32767 || !group.is_ascii() {
                    return None;
                }
                payload.extend(group.as_bytes());
            }
            58
        }
        PlayerControl::ReadyArrow { bow, projectile } => {
            let live = crate::plugins::live_access()?;
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&bow)).ok()?;
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&projectile)).ok()?;
            270
        }
        PlayerControl::LoadCrossbow { crossbow, off_hand } => {
            let live = crate::plugins::live_access()?;
            payload.push(u8::from(off_hand));
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&crossbow)).ok()?;
            271
        }
        PlayerControl::Bow {
            id,
            uuid,
            pose,
            hand,
            bow,
            projectile,
            force,
            consume,
            creative_only,
        } => {
            let live = crate::plugins::live_access()?;
            crate::live::entity_pose(&mut payload, (id, uuid, pose));
            payload.push(hand);
            payload.extend(force.to_be_bytes());
            // A charged crossbow already spent the ammo and may still fire
            // a collectible arrow. Keep that distinct from an intangible copy.
            payload.push(if consume {
                1
            } else if creative_only {
                0
            } else {
                2
            });
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&bow)).ok()?;
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&projectile)).ok()?;
            136
        }
        PlayerControl::EditBook { slot, books } => {
            let live = crate::plugins::live_access()?;
            if !matches!(slot, 0..=8 | 40)
                || live
                    .players
                    .details(id)?
                    .inventory
                    .get(slot as usize)?
                    .as_ref()?
                    != &books[0]
            {
                return None;
            }
            payload.push(slot);
            for book in books.iter() {
                rustolia::menu::write_stack(&mut payload, &live.registry, Some(book)).ok()?;
            }
            212
        }
        PlayerControl::Resurrect { hand } => {
            payload.push(match hand {
                Some(0) => 0,
                Some(1) => 1,
                None => 2,
                _ => return None,
            });
            217
        }
        PlayerControl::StopUsingItem { item, elapsed } => {
            let live = crate::plugins::live_access()?;
            payload.extend(elapsed.to_be_bytes());
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&item)).ok()?;
            210
        }
        PlayerControl::RightClickAir { item, offhand } => {
            let live = crate::plugins::live_access()?;
            payload.push(u8::from(offhand));
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&item)).ok()?;
            207
        }
        PlayerControl::Spectate {
            previous,
            next,
            previous_mob,
            next_mob,
        } => {
            for (target, mob) in [(Some(previous), previous_mob), (next, next_mob)] {
                let Some(target) = target else {
                    payload.push(0);
                    continue;
                };
                payload.push(if mob.is_some() { 2 } else { 1 });
                payload.extend(target.to_be_bytes());
                if let Some(mob) = mob {
                    let live = crate::plugins::live_access()?;
                    crate::live::write_mob(
                        &live,
                        &mut payload,
                        mob.uuid,
                        mob.kind,
                        mob.pose,
                        mob.health,
                    )?;
                }
            }
            222
        }
        PlayerControl::SmashAttack {
            id: target,
            mob,
            weapon,
            original,
        } => {
            if target <= 0 || target == id || weapon.id != "minecraft:mace" {
                return None;
            }
            let live = crate::plugins::live_access()?;
            payload.push(u8::from(original));
            payload.push(u8::from(mob.is_some()));
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&weapon)).ok()?;
            payload.extend(target.to_be_bytes());
            if let Some(mob) = mob {
                crate::live::write_mob(
                    &live,
                    &mut payload,
                    mob.uuid,
                    mob.kind,
                    mob.pose,
                    mob.health,
                )?;
            }
            277
        }
        PlayerControl::SpinAttack { id: target, mob } => {
            if target == id || target <= 0 {
                return None;
            }
            payload.extend(target.to_be_bytes());
            if let Some(mob) = mob {
                let live = crate::plugins::live_access()?;
                crate::live::write_mob(
                    &live,
                    &mut payload,
                    mob.uuid,
                    mob.kind,
                    mob.pose,
                    mob.health,
                )?;
            }
            181
        }
        PlayerControl::TridentLaunch { shot } => {
            if !shot.player
                || shot.ammo.id != "minecraft:trident"
                || shot.owner != id
                || shot.ticks != 0
                || shot.pickup != 1
            {
                return None;
            }
            payload = crate::live::arrows::actor(&shot)?;
            177
        }
        PlayerControl::Riptide { item, velocity } => {
            let live = crate::plugins::live_access()?;
            if item.id != "minecraft:trident" || item.count != 1 {
                return None;
            }
            for component in velocity {
                payload.extend(component.to_be_bytes());
            }
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&item)).ok()?;
            178
        }
        PlayerControl::ArrowCount { old, new, reset } => {
            payload.extend(old.to_be_bytes());
            payload.extend(new.to_be_bytes());
            payload.push(u8::from(reset));
            135
        }
        PlayerControl::FireAspectCombust { attacker, seconds } => {
            payload.extend(attacker.to_be_bytes());
            payload.extend(seconds.to_be_bytes());
            268
        }
        PlayerControl::ArrowCombust(shot) => {
            payload = crate::live::arrows::actor(&shot)?;
            133
        }
        PlayerControl::LightningCombust(bolt) => {
            crate::live::entity_pose(&mut payload, bolt);
            129
        }
        PlayerControl::FireballCombust(shot) => {
            payload = crate::live::fireballs::actor(&shot)?;
            116
        }
        PlayerControl::RocketLaunch {
            id: entity,
            uuid,
            pose,
            item,
            off_hand,
            lifetime,
        }
        | PlayerControl::RocketBoost {
            id: entity,
            uuid,
            pose,
            item,
            off_hand,
            lifetime,
        } => {
            let live = crate::plugins::live_access()?;
            let player = live.players.details(id)?;
            let slot = if off_hand { 40 } else { player.selected };
            let held = player.inventory.get(slot)?.as_ref()?;
            payload.push(u8::from(off_hand));
            // A crossbow fires an already drawn rocket. The hand now holds
            // the cleared weapon, including wear from any earlier shots.
            let action = if free_flight && held.id == "minecraft:crossbow" {
                rustolia::menu::write_stack(&mut payload, &live.registry, Some(held)).ok()?;
                272
            } else if held != &item {
                return None;
            } else if free_flight {
                106
            } else {
                102
            };
            rocket(&mut payload, entity, uuid, pose, &item, lifetime, 0)?;
            action
        }
        PlayerControl::RocketExplode {
            id,
            uuid,
            pose,
            item,
            lifetime,
            age,
        } => {
            rocket(&mut payload, id, uuid, pose, &item, lifetime, age)?;
            103
        }
        PlayerControl::Launch {
            projectile,
            uuid,
            pose,
            item,
        } => {
            let live = crate::plugins::live_access()?;
            let player = live.players.details(id)?;
            if ![player.selected, 40]
                .into_iter()
                .any(|slot| player.inventory.get(slot).and_then(Option::as_ref) == Some(&item))
            {
                return None;
            }
            payload.extend(projectile.to_be_bytes());
            payload.extend(uuid);
            for value in pose.pos.into_iter().chain(pose.motion) {
                payload.extend(value.to_be_bytes());
            }
            for angle in pose.rotation {
                payload.extend(angle.to_be_bytes());
            }
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&item)).ok()?;
            55
        }
        PlayerControl::Damage {
            cause,
            command: Some(source),
            amount,
            reduction,
            mitigation,
            blocking,
            block_reductions,
            ..
        } => {
            // DamageCommand permits an explicit type independent of the actor
            // class, including projectile damage without a projectile.
            payload.extend(amount.to_be_bytes());
            payload.extend(reduction.to_be_bytes());
            payload.extend((-6_i32).to_be_bytes());
            payload.push(11);
            payload.extend(blocking.to_be_bytes());
            damage_modifiers(
                &mut payload,
                mitigation,
                amount - reduction,
                blocking,
                &block_reductions,
            );
            command_damage(&mut payload, source)?;
            payload.extend(cause.as_bytes());
            16
        }
        PlayerControl::Damage {
            cause,
            command: None,
            attacker,
            anchor,
            falling,
            crystal,
            tnt,
            creeper,
            firework,
            fireball,
            wind,
            lightning,
            bee,
            fangs,
            spit,
            arrow,
            pearl,
            critical,
            sweep,
            amount,
            reduction,
            mitigation,
            blocking,
            block_reductions,
        } => {
            payload.extend(amount.to_be_bytes());
            payload.extend(reduction.to_be_bytes());
            if spit.is_some() != (cause == "spit") || (spit.is_some() && fangs.is_some()) {
                return None;
            }
            let fangs = fangs.or(spit);
            if (bee.is_none() && cause == "sting")
                || arrow.is_some() != matches!(cause, "arrow" | "trident")
                || lightning.is_some() != (cause == "lightning_bolt")
                || anchor.is_some() != (cause == "bad_respawn_point")
                || falling.is_some() != (cause == "falling_stalactite")
                || firework.is_some() != (cause == "fireworks")
                || wind.is_some() != (cause == "wind_charge")
                || fireball
                    .as_ref()
                    .is_some_and(|h| !h.explosion && h.wither.is_none())
                    != matches!(cause, "fireball" | "unattributed_fireball")
                || fireball.as_ref().is_some_and(|h| {
                    !h.explosion
                        && h.wither.is_some()
                        && cause != if h.owner > 0 { "wither_skull" } else { "magic" }
                })
                || fireball.as_ref().is_some_and(|h| {
                    h.explosion && !matches!(cause, "explosion" | "player_explosion")
                })
            {
                return None;
            }
            let kind = if tnt.is_some() {
                if creeper.is_some()
                    || crystal.is_some()
                    || fangs.is_some()
                    || pearl.is_some()
                    || critical
                    || sweep
                {
                    return None;
                }
                32
            } else if fangs.is_some() {
                if attacker.is_some()
                    || pearl.is_some()
                    || crystal.is_some()
                    || creeper.is_some()
                    || critical
                    || sweep
                {
                    return None;
                }
                10
            } else if let Some(shot) = &arrow {
                if pearl.is_some()
                    || crystal.is_some()
                    || creeper.is_some()
                    || sweep
                    || attacker.is_some_and(|id| !shot.player || id != shot.owner)
                {
                    return None;
                }
                6
            } else if lightning.is_some() || bee.is_some() {
                if attacker.is_some()
                    || pearl.is_some()
                    || crystal.is_some()
                    || creeper.is_some()
                    || critical
                    || sweep
                {
                    return None;
                }
                if bee.is_some() { 7 } else { 5 }
            } else if creeper.is_some() {
                if cause != "player_explosion"
                    || attacker.is_some()
                    || crystal.is_some()
                    || pearl.is_some()
                    || critical
                    || sweep
                {
                    return None;
                }
                32
            } else if fireball.is_some() || wind.is_some() {
                if attacker.is_some() || pearl.is_some() || crystal.is_some() || critical || sweep {
                    return None;
                }
                if wind.is_some() { 9 } else { 128 }
            } else if firework.is_some() {
                if pearl.is_some() || crystal.is_some() || critical || sweep {
                    return None;
                }
                64
            } else if anchor.is_some() || falling.is_some() {
                if attacker.is_some() || pearl.is_some() || critical || sweep {
                    return None;
                }
                if falling.is_some() { 16 } else { 8 }
            } else if crystal.is_some() {
                if pearl.is_some()
                    || critical
                    || sweep
                    || !matches!(cause, "explosion" | "player_explosion")
                {
                    return None;
                }
                32
            } else if pearl.is_some() {
                4
            } else {
                u8::from(critical) | (u8::from(sweep) << 1)
            };
            // -1 is an unattributed source. -2 carries a direct creeper
            // snapshot instead of a removed crystal and optional player.
            let source = if tnt.is_some() {
                -5
            } else if creeper.is_some() {
                -2
            } else {
                pearl.map(|p| p.0).or(attacker).unwrap_or(-1)
            };
            payload.extend(source.to_be_bytes());
            payload.push(kind);
            payload.extend(blocking.to_be_bytes());
            damage_modifiers(
                &mut payload,
                mitigation,
                amount - reduction,
                blocking,
                &block_reductions,
            );
            if let Some((pos, prior)) = anchor {
                for v in pos {
                    payload.extend(v.to_be_bytes());
                }
                payload.extend(prior.to_be_bytes());
            }
            if let Some((id, uuid, pose, state, ticks)) = falling {
                crate::live::falling(&mut payload, id, uuid, pose, state, ticks);
            }
            if let Some(source) = tnt {
                crate::live::tnt::damage(&mut payload, source, attacker, cause)?;
            }
            if let Some(mob) = creeper {
                crate::live::creepers::actor(
                    &mut payload,
                    mob.id,
                    mob.uuid,
                    mob.pose,
                    mob.health,
                    mob.powered,
                    false,
                );
            }
            if let Some((id, uuid, center, base)) = crystal {
                crate::live::crystals::actor(&mut payload, id, uuid, center, base);
            }
            if let Some(shot) = arrow {
                payload.extend(crate::live::arrows::actor(&shot)?);
            }
            if let Some(fangs) = fangs {
                fang_damage(&mut payload, cause, fangs, bee.as_ref())?;
            } else if let Some((id, mob)) = bee {
                mob_damage(&mut payload, cause, id, mob)?;
            }
            if let Some(bolt) = lightning {
                crate::live::entity_pose(&mut payload, bolt);
            }
            if let Some(shot) = wind {
                payload.extend(crate::live::fireballs::wind(&shot)?);
            }
            if let Some(shot) = fireball {
                payload.extend(crate::live::fireballs::actor(&shot)?);
            }
            if let Some(source) = firework {
                rocket_source(&mut payload, &source)?;
            }
            if let Some((_, uuid)) = pearl {
                payload.extend(uuid);
            }
            payload.extend(cause.as_bytes());
            16
        }
        PlayerControl::ShieldDisable {
            attacker,
            item,
            group,
            cooldown,
            warden,
        } => {
            payload.extend(attacker.to_be_bytes());
            payload.extend(cooldown.to_be_bytes());
            for key in [item.as_str(), group.as_deref().unwrap_or(&item)] {
                if key.is_empty() || key.len() > 32767 || !key.is_ascii() {
                    return None;
                }
                payload.extend((key.len() as u16).to_be_bytes());
                payload.extend(key.as_bytes());
            }
            if let Some(mob) = warden {
                if mob.kind != "minecraft:warden" {
                    return None;
                }
                let live = crate::plugins::live_access()?;
                crate::live::write_mob(
                    &live,
                    &mut payload,
                    mob.uuid,
                    mob.kind,
                    mob.pose,
                    mob.health,
                )?;
            }
            227
        }
        PlayerControl::ItemDamage {
            slot,
            item,
            damage,
            original,
        } => {
            payload.extend(damage.to_be_bytes());
            payload.extend(original.to_be_bytes());
            worn(&mut payload, id, slot, &item)?;
            51
        }
        PlayerControl::ItemBreak { slot, item } => {
            worn(&mut payload, id, slot, &item)?;
            52
        }
        PlayerControl::Heal {
            amount,
            fast,
            reason,
        } => {
            payload.extend(amount.to_be_bytes());
            payload.push(u8::from(fast));
            payload.extend(reason.as_bytes());
            17
        }
        PlayerControl::Land { pos, distance } => {
            for axis in pos {
                payload.extend(axis.to_be_bytes());
            }
            payload.extend(distance.to_be_bytes());
            278
        }
        PlayerControl::Exhaust { amount, reason } => {
            payload.extend(amount.to_be_bytes());
            payload.extend(reason.as_bytes());
            20
        }
        PlayerControl::Food { level, item } => {
            payload.extend(level.to_be_bytes());
            let live = crate::plugins::live_access()?;
            rustolia::menu::write_stack(&mut payload, &live.registry, item.as_ref()).ok()?;
            18
        }
        PlayerControl::Consume { offhand, item } => {
            payload.push(u8::from(offhand));
            let live = crate::plugins::live_access()?;
            rustolia::menu::write_stack(&mut payload, &live.registry, Some(&item)).ok()?;
            19
        }
        _ => return None,
    };
    let mut messages = exchange_bytes(dispatch, id, kind, payload)?;
    let decision = messages.pop()?;
    let mut reply = ControlReply {
        messages,
        ..Default::default()
    };
    if kind == 277 {
        reply.smash_attack = match decision.as_str() {
            "allow" => Some(true),
            "deny" => Some(false),
            "default" => None,
            _ => return None,
        };
        return Some(reply);
    }
    reply.life = match decision.as_str() {
        "allow" if kind == 217 => Some(LifeChange::Resurrect),
        "show" | "hide" if kind == 82 => {
            reply.show_credits = Some(decision == "show");
            None
        }
        "cancel" => {
            reply.cancelled = true;
            None
        }
        "allow"
            if !matches!(
                kind,
                55 | 58 | 65 | 76 | 102 | 106 | 116 | 129 | 133 | 135 | 136 | 167 | 177 | 268
                    | 271 | 272
            ) =>
        {
            None
        }
        "keep" | "consume" if kind == 102 => Some(LifeChange::RocketBoost(decision == "consume")),
        "keep" | "consume" if kind == 271 => Some(LifeChange::LoadCrossbow {
            consume: decision == "consume",
        }),
        text => Some(match kind {
            93 => {
                let live = crate::plugins::live_access()?;
                reply.menu_edits = crate::live::repairs::menu_edits(
                    &live.registry,
                    text.strip_prefix("allow ")?,
                )?;
                return Some(reply);
            }
            76 if discovery => {
                LifeChange::RecipeNotification(text.strip_prefix("notify ")?.parse().ok()?)
            }
            76 => {
                let (recipe, make_all) = text.strip_prefix("recipe ")?.split_once(' ')?;
                crate::plugins::live_access()?
                    .registry
                    .id("minecraft:recipe", recipe)?;
                LifeChange::RecipeClick {
                    recipe: recipe.into(),
                    make_all: make_all.parse().ok()?,
                }
            }
            65 => LifeChange::EffectOverride(text.strip_prefix("override ")?.parse().ok()?),
            58 => {
                let ticks = text.strip_prefix("cooldown ")?.parse::<i32>().ok()?;
                if ticks < 0 {
                    return None;
                }
                LifeChange::ItemCooldown(ticks)
            }
            167 => {
                let flags = text.strip_prefix("wind ")?.parse::<u8>().ok()?;
                if flags > 3 {
                    return None;
                }
                LifeChange::WindAttack {
                    reset: flags & 1 != 0,
                    deflect: flags & 2 != 0,
                }
            }
            135 => LifeChange::ArrowCount(text.strip_prefix("count ")?.parse().ok()?),
            116 | 129 | 133 | 268 => {
                let seconds = text.strip_prefix("combust ")?.parse::<f32>().ok()?;
                if !seconds.is_finite() {
                    return None;
                }
                LifeChange::FireballCombust(seconds)
            }
            55 | 102 | 106 | 136 | 177 | 272 => {
                let (decision, values) = text.split_once(' ')?;
                let consume = match decision {
                    "consume" => true,
                    "keep" => false,
                    _ => return None,
                };
                let edit = crate::live::arrows::launch_values(values)?;
                LifeChange::Launch { edit, consume }
            }
            16 => damage_reply(text)?,
            53 | 227 => {
                let ticks: i32 = text.strip_prefix("shield ")?.parse().ok()?;
                if ticks < 0 {
                    return None;
                }
                LifeChange::ShieldCooldown(ticks)
            }
            51 => LifeChange::ItemDamage(text.strip_prefix("wear ")?.parse().ok()?),
            17 => {
                let amount: f64 = text.strip_prefix("heal ")?.parse().ok()?;
                if !amount.is_finite() || amount < 0. {
                    return None;
                }
                LifeChange::Heal(amount)
            }
            278 => {
                let distance = text.strip_prefix("land ")?.parse::<f64>().ok()?;
                if !distance.is_finite() || distance < 0. {
                    return None;
                }
                LifeChange::Landing(distance)
            }
            18 => LifeChange::Food(text.strip_prefix("food ")?.parse().ok()?),
            20 => {
                let amount: f32 = text.strip_prefix("exhaust ")?.parse().ok()?;
                if !amount.is_finite() {
                    return None;
                }
                LifeChange::Exhaust(amount)
            }
            19 | 212 => {
                let (input, output) = if kind == 212 {
                    ("0", text.strip_prefix("book ")?)
                } else {
                    text.strip_prefix("consume ")?.split_once(' ')?
                };
                let live = crate::plugins::live_access()?;
                let decode = |value: &str| live.item_change(value);
                let replacement = decode(output)?;
                match decode(input)? {
                    Some(item) => LifeChange::Consume { item, replacement },
                    None => LifeChange::Replace(replacement?),
                }
            }
            _ => return None,
        }),
    };
    Some(reply)
}

#[test]
fn exhaustion_bridge_distinguishes_signed_edits_from_cancellation() {
    extern "C" fn dispatch(id: i32, kind: i32, _: i32) -> i32 {
        if kind != 20 {
            return 0;
        }
        let decision = match id {
            1 => "exhaust -2.75",
            2 => "cancel",
            3 => "exhaust NaN",
            _ => "exhaust -inf",
        };
        FRAME.with_borrow_mut(|frame| {
            if let Some(frame) = frame {
                frame.output.push(decision.into());
            }
        });
        1
    }

    let event = || PlayerControl::Exhaust {
        amount: 0.1,
        reason: "JUMP",
    };
    let edit = send(dispatch, 1, event());
    assert!(!edit.cancelled);
    assert!(matches!(edit.life, Some(LifeChange::Exhaust(-2.75))));
    let veto = checked(dispatch, 2, event()).unwrap();
    assert!(veto.cancelled && veto.life.is_none());
    for id in [3, 4] {
        assert!(checked(dispatch, id, event()).is_none());
    }
}

#[test]
fn landing_bridge_preserves_block_distance_and_veto() {
    extern "C" fn dispatch(id: i32, kind: i32, length: i32) -> i32 {
        if kind != 278 || length != 20 {
            return 0;
        }
        let expected = [
            0xff, 0xff, 0xff, 0xfc, 0, 0, 0, 70, 0, 0, 0, 40, 0x40, 0x20, 0x80, 0, 0, 0,
            0, 0,
        ];
        FRAME.with_borrow_mut(|frame| {
            let Some(frame) = frame else { return 0 };
            if frame.input != expected {
                return 0;
            }
            let decision = match id {
                1 => "land 0.125",
                2 => "cancel",
                3 => "land 0.0",
                4 => "allow",
                _ => "land NaN",
            };
            frame.output.push(decision.into());
            1
        })
    }

    let event = || PlayerControl::Land {
        pos: [-4, 70, 40],
        distance: 8.25,
    };
    assert_eq!(
        checked(dispatch, 1, event()).unwrap().life,
        Some(LifeChange::Landing(0.125))
    );
    assert!(checked(dispatch, 2, event()).unwrap().cancelled);
    assert_eq!(
        checked(dispatch, 3, event()).unwrap().life,
        Some(LifeChange::Landing(0.))
    );
    assert_eq!(checked(dispatch, 4, event()).unwrap(), ControlReply::default());
    assert!(checked(dispatch, 5, event()).is_none());
}

#[test]
fn final_damage_reply_preserves_wear_and_rejects_invalid_values() {
    let Some(LifeChange::FinalDamage(outcome)) = damage_reply("damage 7 2.25 -1 0.5 6 5") else {
        panic!()
    };
    assert_eq!(outcome.damage, 2.25);
    assert_eq!(outcome.absorbed, 0.5);
    assert_eq!(outcome.blocking, -1.);
    assert_eq!((outcome.helmet_wear, outcome.armor_wear), (6., 5.));
    for text in [
        "damage 7 2 -1",
        "damage 7 NaN 0 0 0 0",
        "damage 7 2 0 -1 0 0",
        "damage 7 2 0 0 0 0 3",
    ] {
        assert!(damage_reply(text).is_none());
    }
}
