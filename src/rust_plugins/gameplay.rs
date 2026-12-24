// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{
    auxiliary::EntityPose,
    play::{
        ArrowSource, BlockClick, BlockFromToEvent, BlockUse, BucketReply, ChunkLifecycleEvent,
        ControlReply, FireballHit, LifeChange, MobDamageEvent, MobDeathDecision, PlayerControl,
        PlayerDeath, PlayerHands, PlayerLocation, PotionHit, RespawnSource, ServerListPingEvent,
        WindContact,
    },
    player_data::Item,
};
use abi::{
    events::*,
    types::{BlockPos, Location, NamespacedKey, Uuid, Vector3},
};

type Session<G> = Arc<dyn Fn() -> Option<Arc<G>> + Send + Sync>;

pub(super) fn install(
    settings: &mut PlaySettings,
    manager: &Arc<OnceLock<Arc<WasmPluginManager>>>,
) {
    let manager = manager.clone();
    let session: Session<WasmPluginManager> = Arc::new(move || manager.get().cloned());
    install_common(settings, &session);
}

fn install_common<G: Gameplay>(settings: &mut PlaySettings, manager: &Session<G>) {
    let plugins = manager.clone();
    let prior = settings.chat_events.take();
    settings.chat_events = Some(Arc::new(move |id, message| {
        let Some(plugins) = plugins() else {
            return prior
                .as_ref()
                .map_or_else(Vec::new, |prior| prior(id, message));
        };
        plugins.chat(id, message, prior.as_deref())
    }));

    let plugins = manager.clone();
    let prior = settings.controls.take();
    settings.controls = Some(Arc::new(move |id, action| {
        let Some(plugins) = plugins() else {
            return prior
                .as_ref()
                .map_or_else(ControlReply::default, |prior| prior(id, action));
        };
        if !matches!(
            action,
            PlayerControl::Command(_)
                | PlayerControl::Damage { .. }
                | PlayerControl::Move { .. }
                | PlayerControl::Death(_)
                | PlayerControl::Respawn { .. }
                | PlayerControl::RightClickAir { .. }
                | PlayerControl::EmptyRightClickAir { .. }
                | PlayerControl::LeftClickBlock { .. }
                | PlayerControl::LeftClickAir { .. }
                | PlayerControl::Launch { .. }
                | PlayerControl::Bow { .. }
                | PlayerControl::TridentLaunch { .. }
                | PlayerControl::RocketLaunch { .. }
                | PlayerControl::RocketBoost { .. }
                | PlayerControl::DropItem(_)
                | PlayerControl::PickupItem { .. }
                | PlayerControl::SwapHands(_)
                | PlayerControl::HeldSlot { .. }
                | PlayerControl::ToggleSneak(_)
                | PlayerControl::Food { .. }
                | PlayerControl::InventoryOpen { .. }
                | PlayerControl::InventoryClose { .. }
                | PlayerControl::InventoryClick { .. }
                | PlayerControl::InteractEntity { .. }
        ) {
            return prior
                .as_ref()
                .map_or_else(ControlReply::default, |prior| prior(id, action));
        }
        let mut reply = prior
            .as_ref()
            .map_or_else(ControlReply::default, |prior| prior(id, action.clone()));
        plugins.control(id, action, &mut reply);
        reply
    }));

    let plugins = manager.clone();
    let prior = settings.block_events.take();
    settings.block_events = Some(Arc::new(move |event| {
        let allowed = plugins().is_none_or(|plugins| plugins.block_event(&event));
        allowed && prior.as_ref().is_none_or(|prior| prior(event))
    }));

    // The specialized break handler replaces the general block hook at
    // its call site. Keep its rewards and veto semantics.
    if let Some(prior) = settings.break_events.take() {
        let plugins = manager.clone();
        settings.break_events = Some(Arc::new(move |event, rewards| {
            if plugins().is_none_or(|plugins| plugins.block_event(&event)) {
                prior(event, rewards)
            } else {
                None
            }
        }));
    }

    let plugins = manager.clone();
    let prior = settings.block_multi_place_events.take();
    settings.block_multi_place_events = Some(Arc::new(move |event| {
        let allowed = plugins().is_none_or(|plugins| {
            event.blocks.first().is_none_or(|(pos, _, state)| {
                plugins.block_change(&event.owner, event.uuid, *pos, state, true)
            })
        });
        allowed && prior.as_ref().is_none_or(|prior| prior(event))
    }));

    let plugins = manager.clone();
    let prior = settings.block_interact_events.take();
    settings.block_interact_events = Some(Arc::new(move |event| {
        if plugins().is_some_and(|plugins| plugins.interaction_cancelled(&event)) {
            BlockUse::DENY
        } else {
            prior.as_ref().map(|prior| prior(event)).unwrap_or_default()
        }
    }));

    install_projectiles(settings, manager);
    install_world_protection(settings, manager);
    install_live_events(settings, manager);
    install_extra(settings, manager);
}

fn install_live_events<G: Gameplay>(settings: &mut PlaySettings, manager: &Session<G>) {
    let plugins = manager.clone();
    let prior = settings.block_from_to_events.take();
    settings.block_from_to_events = Some(Arc::new(move |event| {
        let allowed = plugins().is_none_or(|plugins| {
            plugins.dimension_world_id(event.world).is_none_or(|world| {
                block_from_to(world, &event, |kind, payload| {
                    plugins.gameplay(kind, payload)
                })
            })
        });
        allowed && prior.as_ref().is_none_or(|prior| prior(event))
    }));

    let plugins = manager.clone();
    let prior = settings.mob_damage_events.take();
    settings.mob_damage_events = Some(Arc::new(move |mut event| {
        if let Some(prior) = &prior {
            event.amount = prior(event.clone())?;
        }
        if !event.amount.is_finite() || event.amount < 0. {
            return None;
        }
        match plugins() {
            Some(plugins) => mob_damage(event, |kind, payload| plugins.gameplay(kind, payload)),
            None => Some(event.amount),
        }
    }));

    let plugins = manager.clone();
    let prior = settings.mob_death_events.take();
    settings.mob_death_events = Some(Arc::new(move |event| {
        let (entity, attacker, drops, experience) = (
            uuid(event.uuid),
            event.attacker,
            event.drops,
            event.experience,
        );
        let decision = prior.as_ref().and_then(|prior| prior(event));
        let Some(plugins) = plugins() else {
            return decision;
        };
        let killer = attacker
            .and_then(|id| plugins.players().plugin_player_uuid(id))
            .map(uuid);
        mob_death(
            entity,
            killer,
            drops,
            experience,
            decision,
            |kind, payload| plugins.gameplay(kind, payload),
        )
    }));

    let plugins = manager.clone();
    let prior = settings.server_list_ping_events.take();
    settings.server_list_ping_events = Some(Arc::new(move |event| {
        let decision = prior.as_ref().and_then(|prior| prior(event.clone()));
        let Some(plugins) = plugins() else {
            return decision;
        };
        let (motd, max_players) = decision
            .clone()
            .unwrap_or_else(|| (event.motd.clone(), event.max_players));
        let ping =
            Extra::PaperServerListPing(rustolia_plugin_api::events::PaperServerListPingEvent {
                motd: plugins
                    .override_motd()
                    .unwrap_or_else(|| rustolia_plugin_api::text::Component::text(&motd)),
                max_players,
                online_players: event.online_players,
                cancelled: false,
            });
        let decision = match plugins.extended(ping, false) {
            Extra::PaperServerListPing(ping) if !ping.cancelled => {
                let edited = text(rustolia_wasm_host::convert::spans(ping.motd));
                if edited != motd || ping.max_players != max_players {
                    Some((edited, ping.max_players))
                } else {
                    decision
                }
            }
            _ => decision,
        };
        server_list_ping(event, decision, |kind, payload| {
            plugins.gameplay(kind, payload)
        })
    }));

    let plugins = manager.clone();
    let prior = settings.chunk_lifecycle_events.take();
    settings.chunk_lifecycle_events = Some(Arc::new(move |event| {
        if let Some(prior) = &prior {
            prior(event);
        }
        if let Some(plugins) = plugins()
            && let Some(world) = plugins.dimension_world_id(event.world)
        {
            chunk_lifecycle(world, event, |kind, payload| {
                plugins.gameplay(kind, payload)
            });
        }
    }));
}

fn install_projectiles<G: Gameplay>(settings: &mut PlaySettings, manager: &Session<G>) {
    let plugins = manager.clone();
    let prior = settings.projectile_hit_events.take();
    settings.projectile_hit_events = Some(Arc::new(move |impact, mob| {
        let allow = plugins()
            .is_none_or(|plugins| !plugins.projectile_hit_cancelled(&impact, mob.as_ref()));
        allow && prior.as_ref().is_none_or(|prior| prior(impact, mob))
    }));

    let plugins = manager.clone();
    let prior = settings.arrow_events.take();
    settings.arrow_events = Some(Arc::new(move |event| {
        let world = plugins().and_then(|plugins| plugins.event_world(&event.owner));
        let shot = &event.arrow;
        let mut pose = shot.pose;
        let (projectile, kind, shooter) = (shot.uuid, arrow_kind(shot), present_uuid(shot.shooter));
        let edit = match &prior {
            Some(prior) => prior(event)?,
            None => crate::play::LaunchEdit::velocity(pose.motion),
        };
        pose.motion = edit.motion;
        let cancelled = plugins().zip(world).is_some_and(|(plugins, world)| {
            plugins.projectile_launch(world, projectile, kind, shooter, pose)
        });
        (!cancelled).then_some(edit)
    }));

    let plugins = manager.clone();
    let prior = settings.small_fireball_events.take();
    settings.small_fireball_events = Some(Arc::new(move |event| {
        let allowed = plugins().is_none_or(|plugins| {
            plugins.event_world(&event.owner).is_none_or(|world| {
                let shot = &event.projectile;
                !plugins.projectile_launch(
                    world,
                    shot.uuid,
                    fireball_kind(shot),
                    present_uuid(shot.shooter),
                    shot.pose,
                )
            })
        });
        if !allowed {
            return None;
        }
        match &prior {
            Some(prior) => prior(event),
            None => Some(crate::play::LaunchEdit::velocity(
                event.projectile.pose.motion,
            )),
        }
    }));

    let plugins = manager.clone();
    let prior = settings.wind_launch_events.take();
    settings.wind_launch_events = Some(Arc::new(move |event| {
        let allowed = plugins().is_none_or(|plugins| {
            plugins.event_world(&event.owner).is_none_or(|world| {
                let kind = match event.shooter.as_ref().map(|(_, mob)| mob.kind) {
                    Some("minecraft:breeze") => "breeze_wind_charge",
                    Some("minecraft:llama" | "minecraft:trader_llama") => "llama_spit",
                    _ => thrown_kind(&event.item).unwrap_or(match event.item.id.as_str() {
                        "minecraft:fire_charge" => "small_fireball",
                        "minecraft:tipped_arrow" => "arrow",
                        kind => kind,
                    }),
                };
                !plugins.projectile_launch(
                    world,
                    event.uuid,
                    kind,
                    event.shooter.as_ref().map(|(_, mob)| uuid(mob.uuid)),
                    event.pose,
                )
            })
        });
        if !allowed {
            return None;
        }
        match &prior {
            Some(prior) => prior(event),
            None => Some(crate::play::LaunchEdit::velocity(event.pose.motion)),
        }
    }));

    let plugins = manager.clone();
    let prior = settings.firework_events.take();
    settings.firework_events = Some(Arc::new(move |event| {
        let allowed = !event.launch
            || plugins().is_none_or(|plugins| {
                plugins.event_world(&event.owner).is_none_or(|world| {
                    let shot = &event.rocket;
                    !plugins.projectile_launch(
                        world,
                        shot.uuid,
                        "firework_rocket",
                        present_uuid(shot.shooter_uuid),
                        shot.pose,
                    )
                })
            });
        if !allowed {
            return None;
        }
        match &prior {
            Some(prior) => prior(event),
            None => Some(crate::play::LaunchEdit::velocity(event.rocket.pose.motion)),
        }
    }));
}

fn install_world_protection<G: Gameplay>(settings: &mut PlaySettings, manager: &Session<G>) {
    let plugins = manager.clone();
    let prior = settings.entity_explode_events.take();
    settings.entity_explode_events = Some(Arc::new(move |event| {
        let world = plugins().and_then(|plugins| plugins.event_world(&event.owner));
        let source = Some(uuid(event.uuid));
        let pos = event.center;
        let default_yield = if event.dragon.is_some() {
            0.
        } else {
            explosion_yield(event.decay, event.radius)
        };
        let (blocks, yield_) = if let Some(prior) = &prior {
            prior(event)?
        } else {
            (event.blocks, default_yield)
        };
        match plugins().zip(world) {
            Some((plugins, world)) => plugins.explosion(world, pos, source, blocks, yield_),
            None => Some((blocks, yield_)),
        }
    }));

    let plugins = manager.clone();
    let prior = settings.block_explode_events.take();
    settings.block_explode_events = Some(Arc::new(move |event| {
        let world = plugins().and_then(|plugins| plugins.event_world(&event.owner));
        let pos = event.pos.map(|coord| f64::from(coord) + 0.5);
        let default_yield = explosion_yield(event.decay, 5.);
        let (blocks, yield_) = if let Some(prior) = &prior {
            prior(event)?
        } else {
            (event.blocks, default_yield)
        };
        match plugins().zip(world) {
            Some((plugins, world)) => plugins.explosion(world, pos, None, blocks, yield_),
            None => Some((blocks, yield_)),
        }
    }));

    let plugins = manager.clone();
    let prior = settings.piston_events.take();
    settings.piston_events = Some(Arc::new(move |event| {
        let cancelled = plugins().is_some_and(|plugins| plugins.piston_cancelled(&event));
        !cancelled && prior.as_ref().is_none_or(|prior| prior(event))
    }));

    let plugins = manager.clone();
    let prior = settings.bucket_events.take();
    settings.bucket_events = Some(Arc::new(move |event| {
        let cancelled = plugins().is_some_and(|plugins| {
            plugins.bucket_cancelled(
                &event.owner,
                uuid(event.uuid),
                event.pos,
                event.face as usize,
                &event.item,
                event.item.id == "minecraft:bucket",
            )
        });
        if cancelled {
            BucketReply::Cancel
        } else if let Some(prior) = &prior {
            prior(event)
        } else if event.initially_cancelled {
            BucketReply::Cancel
        } else {
            BucketReply::Allow
        }
    }));

    let plugins = manager.clone();
    let prior = settings.fish_bucket_events.take();
    settings.fish_bucket_events = Some(Arc::new(move |event| {
        let cancelled = plugins().is_some_and(|plugins| {
            plugins
                .players()
                .plugin_player_uuid(event.player)
                .is_some_and(|player| {
                    plugins.bucket_cancelled(
                        &event.owner,
                        uuid(player),
                        event.mob.pose.pos.map(|coord| coord.floor() as i32),
                        crate::play::BucketEvent::SELF_FACE as usize,
                        &event.item,
                        true,
                    )
                })
        });
        if cancelled {
            BucketReply::Cancel
        } else {
            prior
                .as_ref()
                .map_or(BucketReply::Allow, |prior| prior(event))
        }
    }));
}

fn explosion_yield(decay: bool, radius: f32) -> f32 {
    if decay && radius > 1. {
        1. / radius
    } else {
        1.
    }
}

fn filter_explosion(
    world: Uuid,
    source: Option<Uuid>,
    mut blocks: Vec<[i32; 3]>,
    yield_: f32,
    event: Event,
) -> Option<(Vec<[i32; 3]>, f32)> {
    if event.cancelled {
        return None;
    }
    let edited = match (source, event.data) {
        (Some(_), Payload::EntityExplode(data)) | (None, Payload::BlockExplode(data))
            if data.world == world && data.source == source =>
        {
            data
        }
        _ => return Some((blocks, yield_)),
    };
    let allowed: std::collections::HashSet<_> = edited
        .blocks
        .into_iter()
        .map(|BlockPos { x, y, z }| [x, y, z])
        .collect();
    blocks.retain(|pos| allowed.contains(pos));
    let yield_ = if edited.yield_.is_finite() && edited.yield_ != yield_ {
        edited.yield_.clamp(0., 1.)
    } else {
        yield_
    };
    Some((blocks, yield_))
}

fn present_uuid(value: [u8; 16]) -> Option<Uuid> {
    (value != [0; 16]).then(|| uuid(value))
}

fn namespaced(name: &str) -> NamespacedKey {
    let (namespace, key) = name.split_once(':').unwrap_or(("minecraft", name));
    NamespacedKey {
        namespace: namespace.into(),
        key: key.into(),
    }
}

fn block_pos([x, y, z]: [i32; 3]) -> BlockPos {
    BlockPos { x, y, z }
}

fn face_name(face: usize) -> &'static str {
    ["down", "up", "north", "south", "west", "east"]
        .get(face)
        .copied()
        .unwrap_or("")
}

fn interaction(
    player: Uuid,
    world: Uuid,
    pos: [i32; 3],
    face: usize,
    offhand: bool,
    sneaking: bool,
    item: Option<&Item>,
) -> Interaction {
    Interaction {
        player,
        world,
        pos: block_pos(pos),
        action: if face == BlockClick::AIR_FACE {
            "right-click-air"
        } else {
            "right-click-block"
        }
        .into(),
        hand: if offhand { "off_hand" } else { "main_hand" }.into(),
        face: face_name(face).into(),
        sneaking,
        item: item.map(live_imports::item_snapshot),
    }
}

fn entity_interaction(
    player: Uuid,
    entity: [u8; 16],
    kind: &str,
    offhand: bool,
    sneaking: bool,
) -> (EventKind, Payload) {
    (
        EventKind::PlayerInteractEntity,
        Payload::PlayerInteractEntity(EntityInteraction {
            player,
            entity: uuid(entity),
            entity_kind: namespaced(kind),
            hand: if offhand { "off_hand" } else { "main_hand" }.into(),
            sneaking,
        }),
    )
}

fn inventory_view(
    player: Uuid,
    inventory: u64,
    title: String,
    opening: bool,
) -> (EventKind, Payload) {
    let view = InventoryViewData {
        player,
        inventory,
        title: plain(title),
    };
    if opening {
        (EventKind::InventoryOpen, Payload::InventoryOpen(view))
    } else {
        (EventKind::InventoryClose, Payload::InventoryClose(view))
    }
}

fn inventory_click(
    player: Uuid,
    inventory: u64,
    slot: i32,
    mode: u8,
    button: u8,
    clicked: Option<&Item>,
    cursor: Option<&Item>,
) -> (EventKind, Payload) {
    let click = match (mode, button) {
        (0 | 1, 0) => "left".into(),
        (0 | 1, 1) => "right".into(),
        (2, 0..=8) => format!("number-key-{button}"),
        (2, 40) => "swap-offhand".into(),
        (3, 2) => "middle".into(),
        (4, 0) => "drop".into(),
        (4, 1) => "control-drop".into(),
        (5, 0..=2) => "left-drag".into(),
        (5, 4..=6) => "right-drag".into(),
        (5, 8..=10) => "middle-drag".into(),
        (6, _) => "double-click".into(),
        _ => "unknown".into(),
    };
    let data = InventoryClickData {
        player,
        inventory,
        slot,
        click,
        shift: mode == 1,
        clicked: clicked.map(live_imports::item_snapshot),
        cursor: cursor.map(live_imports::item_snapshot),
    };
    (EventKind::InventoryClick, Payload::InventoryClick(data))
}

fn left_interaction(
    player: Uuid,
    world: Uuid,
    pos: [i32; 3],
    face: usize,
    offhand: bool,
    sneaking: bool,
    item: Option<&Item>,
) -> (EventKind, Payload) {
    let mut data = interaction(player, world, pos, face, offhand, sneaking, item);
    if face == BlockClick::AIR_FACE {
        data.action = "left-click-air".into();
    } else {
        data.action = "left-click-block".into();
    }
    (EventKind::PlayerInteract, Payload::PlayerInteract(data))
}

fn block_from_to(
    world: Uuid,
    event: &BlockFromToEvent,
    dispatch: impl FnOnce(EventKind, Payload) -> Event,
) -> bool {
    !dispatch(
        EventKind::BlockFromTo,
        Payload::BlockFromTo(BlockFromToData {
            world,
            from: block_pos(event.from),
            to: block_pos(event.to),
            block: live_imports::block_state(event.to, &event.block),
        }),
    )
    .cancelled
}

fn mob_damage(
    event: MobDamageEvent,
    dispatch: impl FnOnce(EventKind, Payload) -> Event,
) -> Option<f32> {
    let entity = uuid(event.entity);
    let result = dispatch(
        EventKind::EntityDamage,
        Payload::EntityDamage(DamageData {
            entity,
            amount: event.amount,
            cause: event.cause,
            attacker: event.attacker.and_then(present_uuid),
            projectile: event.projectile.and_then(present_uuid),
            projectile_kind: event.projectile_kind.as_deref().map(namespaced),
            is_player: false,
        }),
    );
    if result.cancelled {
        return None;
    }
    match result.data {
        Payload::EntityDamage(data) if data.entity == entity && !data.is_player => {
            (data.amount.is_finite() && data.amount >= 0.).then_some(data.amount)
        }
        _ => Some(event.amount),
    }
}

fn mob_death(
    entity: Uuid,
    killer: Option<Uuid>,
    drops: &[Item],
    experience: i32,
    prior: Option<MobDeathDecision>,
    dispatch: impl FnOnce(EventKind, Payload) -> Event,
) -> Option<MobDeathDecision> {
    let (drops, experience) = match &prior {
        Some(MobDeathDecision::Drop { items, experience }) => (items.as_slice(), *experience),
        _ => (drops, experience),
    };
    let drop_exp = experience.max(0) as u32;
    let result = dispatch(
        EventKind::EntityDeath,
        Payload::EntityDeath(DeathData {
            entity,
            is_player: false,
            killer,
            keep_inventory: false,
            drop_exp,
            message: None,
        }),
    );
    if !matches!(prior, Some(MobDeathDecision::Revive(_)))
        && let Payload::EntityDeath(data) = result.data
        && data.entity == entity
        && !data.is_player
        && data.drop_exp != drop_exp
        && let Ok(experience) = i32::try_from(data.drop_exp)
    {
        return Some(MobDeathDecision::Drop {
            items: drops.to_vec(),
            experience,
        });
    }
    prior
}

fn server_list_ping(
    event: ServerListPingEvent,
    prior: Option<(String, u32)>,
    dispatch: impl FnOnce(EventKind, Payload) -> Event,
) -> Option<(String, u32)> {
    let (motd, max) = prior
        .as_ref()
        .map_or((event.motd.as_str(), event.max_players), |(motd, max)| {
            (motd.as_str(), *max)
        });
    let result = dispatch(
        EventKind::ServerListPing,
        Payload::ServerListPing((plain(motd.into()), max)),
    );
    if !result.cancelled
        && let Payload::ServerListPing((edited_motd, edited_max)) = result.data
    {
        let edited_motd = text(edited_motd);
        if edited_motd != motd || edited_max != max {
            return Some((edited_motd, edited_max));
        }
    }
    prior
}

fn chunk_lifecycle(
    world: Uuid,
    event: ChunkLifecycleEvent,
    dispatch: impl FnOnce(EventKind, Payload) -> Event,
) {
    let chunk = abi::types::ChunkPos {
        x: event.chunk.x,
        z: event.chunk.z,
    };
    let (kind, payload) = if event.loaded {
        (EventKind::ChunkLoad, Payload::ChunkLoad((world, chunk)))
    } else {
        (EventKind::ChunkUnload, Payload::ChunkUnload((world, chunk)))
    };
    dispatch(kind, payload);
}

fn sneak_event(player: Uuid, sneaking: bool) -> (EventKind, Payload) {
    (
        EventKind::PlayerToggleSneak,
        Payload::PlayerToggleSneak(ToggleSneakData { player, sneaking }),
    )
}

fn swap_event(player: Uuid, hands: &PlayerHands) -> (EventKind, Payload) {
    (
        EventKind::PlayerSwapHandItems,
        Payload::PlayerSwapHandItems(SwapHandsData {
            player,
            main_hand: hands.main.as_ref().map(live_imports::item_snapshot),
            off_hand: hands.off.as_ref().map(live_imports::item_snapshot),
        }),
    )
}

fn launch_pose(mut pose: EntityPose, reply: &ControlReply) -> EntityPose {
    if let Some(LifeChange::Launch { edit, .. }) = &reply.life {
        pose.motion = edit.motion;
    }
    pose
}

fn arrow_kind(shot: &ArrowSource) -> &'static str {
    match shot.ammo.id.as_str() {
        "minecraft:trident" => "trident",
        "minecraft:spectral_arrow" => "spectral_arrow",
        _ => "arrow",
    }
}

fn fireball_kind(shot: &FireballHit) -> &'static str {
    if shot.wither.is_some() {
        "wither_skull"
    } else if shot.power.is_some() {
        "fireball"
    } else {
        "small_fireball"
    }
}

fn wind_kind(shot: &WindContact) -> &'static str {
    if shot.breeze {
        "breeze_wind_charge"
    } else {
        "wind_charge"
    }
}

fn thrown_kind(item: &Item) -> Option<&'static str> {
    crate::thrown::Kind::for_item(&item.id).map(crate::thrown::Kind::id)
}

fn entity_location(world: Uuid, pose: EntityPose) -> Location {
    live_imports::location(
        world,
        PlayerLocation {
            pos: pose.pos,
            rotation: pose.rotation,
        },
    )
}

#[derive(Clone, Copy)]
struct DamageProposal {
    amount: f32,
    last_hit: f32,
    health_cost: f32,
    blocking: f32,
}

fn apply_damage(player: Uuid, original: DamageProposal, event: Event, reply: &mut ControlReply) {
    if event.cancelled {
        reply.cancelled = true;
    } else if let Payload::EntityDamage(data) = event.data
        && data.entity == player
        && data.amount.is_finite()
        && data.amount >= 0.
        && data.amount != original.amount
    {
        // Keep the proportions between the hit, shield wear and health cost.
        let change = if original.amount > 0. {
            let scale = f64::from(data.amount) / f64::from(original.amount);
            let limit = f64::from(f32::MAX);
            let scaled = |value: f32| (f64::from(value) * scale).clamp(-limit, limit) as f32;
            if let Some(LifeChange::FinalDamage(hit)) = reply.life.as_ref() {
                reply.life = Some(LifeChange::FinalDamage(crate::armor::DamageOutcome {
                    last: scaled(hit.last),
                    damage: scaled(hit.damage),
                    blocking: scaled(hit.blocking),
                    absorbed: scaled(hit.absorbed),
                    helmet_wear: scaled(hit.helmet_wear),
                    armor_wear: scaled(hit.armor_wear),
                }));
                return;
            }
            LifeChange::Damage {
                base: scaled(original.last_hit).max(0.),
                damage: scaled(original.health_cost).max(0.),
                blocking: scaled(original.blocking),
            }
        } else {
            LifeChange::Damage {
                base: data.amount,
                damage: data.amount,
                blocking: 0.,
            }
        };
        reply.life = Some(change);
    }
}

fn death_data(player: Uuid, killer: Option<Uuid>, death: &PlayerDeath) -> DeathData {
    DeathData {
        entity: player,
        is_player: true,
        killer,
        keep_inventory: death.keep_inventory,
        drop_exp: if death.drop_experience {
            death.dropped_exp.max(0) as u32
        } else {
            0
        },
        message: death
            .show_death_messages
            .then(|| plain(death.message.clone())),
    }
}

fn apply_death(
    original: DeathData,
    event: Event,
    mut death: Box<PlayerDeath>,
    reply: &mut ControlReply,
) {
    if event.cancelled {
        reply.cancelled = true;
    } else if let Payload::EntityDeath(data) = event.data
        && data.entity == original.entity
    {
        death.keep_inventory = data.keep_inventory;
        if data.drop_exp != original.drop_exp
            && let Ok(exp) = i32::try_from(data.drop_exp)
        {
            death.drop_experience = exp > 0;
            death.dropped_exp = exp;
        }
        if data.message.as_ref().map(|message| text::to_json(message))
            != original
                .message
                .as_ref()
                .map(|message| text::to_json(message))
        {
            match data.message {
                Some(message) => {
                    let fallback = text::to_plain(&message);
                    let component = text::to_nbt(&message);
                    if fallback.len() <= 8192
                        && !fallback.contains('\0')
                        && live_imports::encode_component(&component).is_ok()
                    {
                        death.message = fallback;
                        death.show_death_messages = true;
                        reply.death_component = Some(component);
                    }
                }
                None => {
                    death.show_death_messages = false;
                    reply.death_component = None;
                }
            }
        }
        reply.death = Some(death);
    }
}

fn apply_respawn(
    player: Uuid,
    world: Uuid,
    original: PlayerLocation,
    event: Event,
    reply: &mut ControlReply,
    resolve_dimension: impl FnOnce(Uuid) -> Option<BuiltinDimension>,
) {
    if let Payload::PlayerRespawn(data) = event.data
        && data.player == player
    {
        let Location {
            position: Vector3 { x, y, z },
            yaw,
            pitch,
            ..
        } = data.destination;
        if x.abs() < 29_999_984.
            && z.abs() < 29_999_984.
            && (-2048. ..=512.).contains(&y)
            && yaw.is_finite()
            && pitch.is_finite()
        {
            let edited = PlayerLocation {
                pos: [x, y, z],
                rotation: [yaw, pitch],
            };
            if data.destination.world != world {
                if let Some(target) = resolve_dimension(data.destination.world) {
                    reply.respawn_dimension = Some(target);
                    reply.destination = Some(edited);
                }
            } else if edited != original {
                reply.destination = Some(edited);
            }
        }
    }
}

pub(super) fn valid_command(body: &str) -> bool {
    !body.trim().is_empty()
        && body.encode_utf16().count() <= 256
        && !body.contains(['\r', '\n', '\0'])
}

fn apply_veto(event: Event, reply: &mut ControlReply) {
    reply.cancelled |= event.cancelled;
}

fn dispatch_control_event(
    (kind, payload): (EventKind, Payload),
    reply: &mut ControlReply,
    dispatch: impl FnOnce(EventKind, Payload) -> Event,
) {
    let event = dispatch(kind, payload);
    if kind != EventKind::InventoryClose {
        apply_veto(event, reply);
    }
}

fn apply_move(player: Uuid, original: &Location, event: Event, reply: &mut ControlReply) {
    if event.cancelled {
        reply.cancelled = true;
        return;
    }
    if let Payload::PlayerMove((actor, _, to)) = event.data
        && actor == player
        && to.world == original.world
    {
        let edited = PlayerLocation {
            pos: [to.position.x, to.position.y, to.position.z],
            rotation: [to.yaw, to.pitch],
        };
        let previous = PlayerLocation {
            pos: [
                original.position.x,
                original.position.y,
                original.position.z,
            ],
            rotation: [original.yaw, original.pitch],
        };
        if edited != previous && edited.valid() {
            reply.destination = Some(edited);
        }
    }
}

fn apply_food(original: &FoodLevelData, event: Event, reply: &mut ControlReply) {
    if event.cancelled {
        reply.cancelled = true;
        return;
    }
    if let Payload::FoodLevelChange(data) = event.data
        && data.player == original.player
    {
        if data.food != original.food {
            reply.life = Some(LifeChange::Food(data.food.min(20) as i32));
        }
        if data.saturation.is_finite() && data.saturation != original.saturation {
            reply.food_saturation = Some(data.saturation.clamp(0., data.food.min(20) as f32));
        }
    }
}

fn apply_command(player: Uuid, result: Event, reply: &mut ControlReply) {
    let Payload::PlayerCommandPreprocess((actor, command)) = result.data else {
        return;
    };
    if result.cancelled {
        reply.cancelled = true;
    } else if actor == player && command.strip_prefix('/').is_some_and(valid_command) {
        reply.command = Some(command);
    }
}

type ChatCallback = dyn Fn(i32, &str) -> Vec<(i32, String)> + Send + Sync;

impl Gameplay for WasmPluginManager {
    fn override_motd(&self) -> Option<rustolia_plugin_api::text::Component> {
        self.hud.component.motd.lock().unwrap().clone()
    }
    fn observe_map(&self, id: i32, world: Uuid) {
        self.hud.component.maps.lock().unwrap().insert(id, world);
    }
    fn hud(&self) -> &hud::HudState {
        &self.hud
    }
    fn extended(&self, mut event: Extra, terrain: bool) -> Extra {
        let mut listeners = Vec::new();
        let interested = self
            .hud
            .listeners
            .lock()
            .unwrap()
            .get(&event.kind())
            .cloned();
        let Some(interested) = interested else {
            return event;
        };
        for plugin in &self.plugins {
            if interested.contains(&plugin.name)
                && plugin.enabled.load(Ordering::Acquire)
                && let Some(store) = plugin.store.lock_timeout(GAMEPLAY_LOCK_WAIT)
            {
                listeners.extend(
                    store
                        .extended_listeners(&event)
                        .into_iter()
                        .map(|listener| (plugin, listener)),
                );
            }
        }
        listeners.sort_by_key(|(_, l)| l.priority);
        for (plugin, listener) in listeners {
            if let Some(mut store) = plugin.store.lock_timeout(GAMEPLAY_LOCK_WAIT)
                && plugin.enabled.load(Ordering::Acquire)
            {
                store.backend_mut().terrain_event = terrain;
                let result = store.extended_event(listener, &mut event);
                store.backend_mut().terrain_event = false;
                if let Err(e) = result {
                    eprintln!("[{}] extended event failed: {e:#}", plugin.name);
                }
            }
        }
        event
    }
    fn players(&self) -> &PlayerEntities {
        &self.live.players
    }
    fn recipients(&self) -> Vec<(i32, String)> {
        (self.live.snapshots)()
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect()
    }
    fn dimension_for(&self, id: Uuid) -> Option<BuiltinDimension> {
        self.live.world(id).ok().map(|w| w.access.dimension())
    }

    fn gameplay(&self, kind: EventKind, payload: Payload) -> Event {
        self.dispatch_event(kind, payload, None, true)
    }

    fn dimension_world_id(&self, dimension: BuiltinDimension) -> Option<Uuid> {
        self.live.worlds.iter().find_map(|world| {
            (world.access.dimension() == dimension).then(|| LiveServer::world_id(&world.access))
        })
    }

    fn event_world(&self, owner: &Arc<crate::scheduler::TickWorld>) -> Option<Uuid> {
        self.live
            .worlds
            .iter()
            .find(|world| Arc::ptr_eq(owner, &world.access.scheduler()))
            .map(|world| LiveServer::world_id(&world.access))
    }
}
impl Gameplay for live_imports::NativeRuntime {
    fn has_login_hook(&self) -> bool {
        self.login_hook.load(Ordering::Acquire)
    }
    fn hud(&self) -> &hud::HudState {
        &self.hud
    }
    fn observe_map(&self, id: i32, world: Uuid) {
        self.record_map(id, world);
    }
    fn extended(&self, event: Extra, terrain: bool) -> Extra {
        if terrain {
            native_terrain_event(self, event)
        } else {
            self.event(event)
        }
    }
    fn override_motd(&self) -> Option<rustolia_plugin_api::text::Component> {
        self.motd_override()
    }
    fn actor(&self, id: i32) -> Option<Uuid> {
        self.player_id(id)
    }
    fn players(&self) -> &PlayerEntities {
        &self.players
    }
    fn recipients(&self) -> Vec<(i32, String)> {
        self.logins
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, (_, name))| (id, name.clone()))
            .collect()
    }
    fn dimension_for(&self, id: Uuid) -> Option<BuiltinDimension> {
        self.dimension(id)
    }
    fn dimension_world_id(&self, dimension: BuiltinDimension) -> Option<Uuid> {
        self.world_id(dimension)
    }
    fn event_world(&self, owner: &Arc<crate::scheduler::TickWorld>) -> Option<Uuid> {
        self.world_for_owner(owner)
    }
    fn gameplay(&self, kind: EventKind, data: Payload) -> Event {
        let input = Event {
            data,
            cancelled: false,
        };
        let event = input.clone().into();
        let edited = if matches!(
            kind,
            EventKind::BlockBreak
                | EventKind::BlockPlace
                | EventKind::PlayerInteract
                | EventKind::ProjectileHit
                | EventKind::EntityExplode
                | EventKind::BlockExplode
                | EventKind::BlockFromTo
                | EventKind::PlayerBucketEmpty
                | EventKind::PlayerBucketFill
                | EventKind::BlockPistonExtend
                | EventKind::BlockPistonRetract
                | EventKind::ChunkLoad
                | EventKind::ChunkUnload
        ) || matches!(&input.data,Payload::EntityDamage(d) if !d.is_player)
            || matches!(&input.data,Payload::EntityDeath(d) if !d.is_player)
        {
            native_terrain_event(self, event)
        } else {
            self.event(event)
        };
        edited.try_into().unwrap_or(input)
    }
}

/// Keep native and component proposals on the same validation, cancellation
/// and prior-listener paths, including the terrain reentrancy guard.
pub(super) trait Gameplay: Send + Sync + 'static {
    fn hud(&self) -> &hud::HudState;
    fn has_login_hook(&self) -> bool {
        false
    }
    fn observe_map(&self, _id: i32, _world: Uuid) {}
    fn extended(&self, event: Extra, terrain: bool) -> Extra;
    fn override_motd(&self) -> Option<rustolia_plugin_api::text::Component> {
        None
    }
    fn actor(&self, id: i32) -> Option<Uuid> {
        self.players().plugin_player_uuid(id).map(uuid)
    }
    fn at(&self, id: i32) -> Option<rustolia_plugin_api::world::Location> {
        let state = self.players().state(id)?;
        Some(live_imports::native_location(
            self.dimension_world_id(state.dimension)?,
            state.location,
        ))
    }
    fn players(&self) -> &PlayerEntities;
    fn recipients(&self) -> Vec<(i32, String)>;
    fn dimension_for(&self, id: Uuid) -> Option<BuiltinDimension>;
    fn dimension_world_id(&self, dimension: BuiltinDimension) -> Option<Uuid>;
    fn event_world(&self, owner: &Arc<crate::scheduler::TickWorld>) -> Option<Uuid>;
    fn gameplay(&self, kind: EventKind, data: Payload) -> Event;
    fn chat(&self, id: i32, message: &str, prior: Option<&ChatCallback>) -> Vec<(i32, String)> {
        let Some(player) = self.players().plugin_player_uuid(id).map(uuid) else {
            return Vec::new();
        };
        let Extra::AsyncChat(chat) = self.extended(
            Extra::AsyncChat(rustolia_plugin_api::events::AsyncChatEvent {
                player,
                message: rustolia_plugin_api::text::Component::text(message),
                cancelled: false,
            }),
            false,
        ) else {
            return Vec::new();
        };
        if chat.cancelled {
            return Vec::new();
        }
        let Extra::Chat(chat) = self.extended(
            Extra::Chat(rustolia_plugin_api::events::ChatEvent {
                player,
                message: chat.message,
                cancelled: false,
            }),
            false,
        ) else {
            return vec![];
        };
        if chat.cancelled {
            return vec![];
        }
        let event = self.gameplay(
            EventKind::PlayerChat,
            Payload::PlayerChat((player, rustolia_wasm_host::convert::spans(chat.message))),
        );
        if event.cancelled {
            return Vec::new();
        }
        let (message, component) = match event.data {
            Payload::PlayerChat((actor, content)) if actor == player => {
                let edited = text::to_plain(&content);
                if edited.len() > 8192 || edited.contains(['\r', '\n', '\0']) {
                    return Vec::new();
                }
                let styled = text::to_json(&content) != text::to_json(&plain(edited.clone()));
                (edited, styled.then_some(content))
            }
            _ => (message.into(), None),
        };
        if let Some(prior) = prior {
            return prior(id, &message);
        }
        let players = self.recipients();
        let Some(sender) = players.iter().find(|player| player.0 == id) else {
            return Vec::new();
        };
        let prefix = format!("<{}> ", sender.1);
        let fallback = format!("{prefix}{message}");
        let rendered = if let Some(component) = component {
            let mut spans = plain(prefix);
            spans.extend(component);
            let tag = text::to_nbt(&spans);
            if live_imports::encode_component(&tag).is_ok() {
                crate::play::PlayerEntities::encode_chat_component(&text::to_json(&spans), fallback)
            } else {
                fallback
            }
        } else {
            fallback
        };
        players
            .into_iter()
            .map(|player| (player.0, rendered.clone()))
            .collect()
    }

    fn control(&self, id: i32, input: PlayerControl, reply: &mut ControlReply) {
        if reply.cancelled
            && !matches!(
                input,
                PlayerControl::Respawn { .. } | PlayerControl::InventoryClose { .. }
            )
        {
            return;
        }
        let Some(player) = self.players().plugin_player_uuid(id).map(uuid) else {
            return;
        };
        let world = || self.dimension_world_id(self.players().dimension(id)?);
        let (kind, payload) = match input {
            PlayerControl::Command(original) => {
                let input = reply.command.as_ref().unwrap_or(&original).clone();
                let event = self.gameplay(
                    EventKind::PlayerCommandPreprocess,
                    Payload::PlayerCommandPreprocess((player, input.clone())),
                );
                if event.cancelled
                    || matches!(&event.data, Payload::PlayerCommandPreprocess((_, command)) if *command != input)
                {
                    apply_command(player, event, reply);
                }
                return;
            }
            PlayerControl::Damage {
                amount,
                reduction,
                blocking,
                cause,
                attacker,
                command,
                arrow,
                fireball,
                firework,
                wind,
                pearl,
                spit,
                bee,
                creeper,
                ..
            } => {
                let original = match reply.life.as_ref() {
                    Some(LifeChange::FinalDamage(hit)) => DamageProposal {
                        amount: hit.last,
                        last_hit: hit.last,
                        health_cost: hit.damage,
                        blocking: hit.blocking,
                    },
                    Some(LifeChange::Damage {
                        base,
                        damage,
                        blocking,
                    }) => DamageProposal {
                        amount: *base,
                        last_hit: *base,
                        health_cost: *damage,
                        blocking: *blocking,
                    },
                    _ => DamageProposal {
                        amount,
                        last_hit: amount + blocking,
                        health_cost: amount - reduction + blocking,
                        blocking,
                    },
                };
                let (projectile, projectile_kind, shooter) = if let Some(shot) = &arrow {
                    (Some(shot.uuid), Some(arrow_kind(shot)), Some(shot.shooter))
                } else if let Some(shot) = &fireball {
                    (
                        Some(shot.uuid),
                        Some(fireball_kind(shot)),
                        Some(shot.shooter),
                    )
                } else if let Some(shot) = &firework {
                    (
                        Some(shot.uuid),
                        Some("firework_rocket"),
                        Some(shot.shooter_uuid),
                    )
                } else if let Some(shot) = &wind {
                    (Some(shot.uuid), Some(wind_kind(shot)), Some(shot.shooter))
                } else if let Some((_, projectile)) = pearl {
                    (
                        Some(projectile),
                        Some("ender_pearl"),
                        Some(uuid_bytes(player)),
                    )
                } else if let Some((_, projectile, _)) = spit {
                    (Some(projectile), Some("llama_spit"), None)
                } else {
                    (None, None, None)
                };
                let attacker = command
                    .and_then(|command| command.cause.map(|actor| actor.1))
                    .or_else(|| attacker.and_then(|id| self.players().plugin_player_uuid(id)))
                    .or_else(|| shooter.filter(|uuid| *uuid != [0; 16]))
                    .or_else(|| bee.map(|(_, mob)| mob.uuid))
                    .or_else(|| creeper.map(|mob| mob.uuid));
                let event = self.gameplay(
                    EventKind::EntityDamage,
                    Payload::EntityDamage(DamageData {
                        entity: player,
                        amount: original.amount,
                        cause: cause.into(),
                        attacker: attacker.map(uuid),
                        projectile: projectile.map(uuid),
                        projectile_kind: projectile_kind.map(namespaced),
                        is_player: true,
                    }),
                );
                apply_damage(player, original, event, reply);
                return;
            }
            PlayerControl::Move { from, to } => {
                let Some(world) = world() else {
                    return;
                };
                let destination_world = reply
                    .portal_destination
                    .and_then(|dimension| self.dimension_world_id(dimension))
                    .unwrap_or(world);
                let original =
                    live_imports::location(destination_world, reply.destination.unwrap_or(to));
                let event = self.gameplay(
                    EventKind::PlayerMove,
                    Payload::PlayerMove((player, live_imports::location(world, from), original)),
                );
                if destination_world == world {
                    apply_move(player, &original, event, reply);
                } else {
                    apply_veto(event, reply);
                }
                return;
            }
            PlayerControl::Death(death) => {
                let death = reply.death.clone().unwrap_or(death);
                let killer = death
                    .command
                    .and_then(|command| command.cause.map(|actor| actor.1))
                    .or_else(|| {
                        death
                            .attacker
                            .and_then(|id| self.players().plugin_player_uuid(id))
                    })
                    .or_else(|| death.arrow.as_ref().map(|shot| shot.shooter))
                    .or_else(|| death.fireball.as_ref().map(|shot| shot.shooter))
                    .or_else(|| death.wind.as_ref().map(|shot| shot.shooter))
                    .or_else(|| death.firework.as_ref().map(|shot| shot.shooter_uuid))
                    .or_else(|| death.creeper.map(|mob| mob.uuid))
                    .or_else(|| death.bee.as_ref().map(|(_, mob)| mob.uuid))
                    .filter(|uuid| *uuid != [0; 16])
                    .map(uuid);
                let original = death_data(player, killer, &death);
                let event = self.gameplay(
                    EventKind::EntityDeath,
                    Payload::EntityDeath(original.clone()),
                );
                apply_death(original, event, death, reply);
                return;
            }
            PlayerControl::Respawn {
                dimension,
                spawn,
                source,
                ..
            } => {
                let mounted_world = |dimension| {
                    self.dimension_world_id(dimension)
                        .filter(|world| self.dimension_for(*world).is_some())
                };
                let Some(world) = reply
                    .respawn_dimension
                    .and_then(mounted_world)
                    .or_else(|| mounted_world(dimension))
                else {
                    return;
                };
                let destination = reply.destination.unwrap_or(spawn);
                let event = self.gameplay(
                    EventKind::PlayerRespawn,
                    Payload::PlayerRespawn(RespawnData {
                        player,
                        destination: live_imports::location(world, destination),
                        is_bed: source == RespawnSource::Bed,
                        is_anchor: source == RespawnSource::Anchor,
                    }),
                );
                apply_respawn(player, world, destination, event, reply, |target| {
                    self.dimension_for(target)
                });
                return;
            }
            PlayerControl::LeftClickBlock {
                pos,
                face,
                sneaking,
                item,
            } => {
                let Some(world) = world() else {
                    return;
                };
                left_interaction(player, world, pos, face, false, sneaking, item.as_ref())
            }
            PlayerControl::LeftClickAir {
                offhand,
                sneaking,
                item,
            } => {
                let (Some(state), Some(world)) = (self.players().state(id), world()) else {
                    return;
                };
                left_interaction(
                    player,
                    world,
                    state.location.pos.map(|coord| coord.floor() as i32),
                    BlockClick::AIR_FACE,
                    offhand,
                    sneaking,
                    item.as_ref(),
                )
            }
            input @ (PlayerControl::RightClickAir { .. }
            | PlayerControl::EmptyRightClickAir { .. }) => {
                let (offhand, item) = match &input {
                    PlayerControl::RightClickAir { offhand, item } => (*offhand, Some(item)),
                    PlayerControl::EmptyRightClickAir { offhand } => (*offhand, None),
                    _ => unreachable!(),
                };
                let Some(state) = self.players().state(id) else {
                    return;
                };
                let Some(world) = world() else {
                    return;
                };
                (
                    EventKind::PlayerInteract,
                    Payload::PlayerInteract(interaction(
                        player,
                        world,
                        state.location.pos.map(|coord| coord.floor() as i32),
                        BlockClick::AIR_FACE,
                        offhand,
                        state.flags & 2 != 0,
                        item,
                    )),
                )
            }
            PlayerControl::InteractEntity {
                entity,
                kind,
                offhand,
                sneaking,
            } => entity_interaction(player, entity, &kind, offhand, sneaking),
            PlayerControl::Launch {
                uuid: projectile,
                pose,
                item,
                ..
            } => {
                let (Some(world), Some(kind)) = (world(), thrown_kind(&item)) else {
                    return;
                };
                reply.cancelled = self.projectile_launch(
                    world,
                    projectile,
                    kind,
                    Some(player),
                    launch_pose(pose, reply),
                );
                return;
            }
            PlayerControl::Bow {
                uuid: projectile,
                pose,
                projectile: ammo,
                ..
            } => {
                let Some(world) = world() else {
                    return;
                };
                let kind = if ammo.id == "minecraft:spectral_arrow" {
                    "spectral_arrow"
                } else {
                    "arrow"
                };
                reply.cancelled = self.projectile_launch(
                    world,
                    projectile,
                    kind,
                    Some(player),
                    launch_pose(pose, reply),
                );
                return;
            }
            PlayerControl::TridentLaunch { shot } => {
                let Some(world) = world() else {
                    return;
                };
                reply.cancelled = self.projectile_launch(
                    world,
                    shot.uuid,
                    "trident",
                    Some(player),
                    launch_pose(shot.pose, reply),
                );
                return;
            }
            PlayerControl::RocketLaunch {
                uuid: projectile,
                pose,
                ..
            }
            | PlayerControl::RocketBoost {
                uuid: projectile,
                pose,
                ..
            } => {
                let Some(world) = world() else {
                    return;
                };
                reply.cancelled = self.projectile_launch(
                    world,
                    projectile,
                    "firework_rocket",
                    Some(player),
                    launch_pose(pose, reply),
                );
                return;
            }
            PlayerControl::DropItem(item) => {
                let Some(stack) = reply.ground_item.as_ref().or_else(|| item.item()) else {
                    return;
                };
                (
                    EventKind::PlayerDropItem,
                    Payload::PlayerDropItem(ItemDropData {
                        player,
                        stack: live_imports::item_snapshot(stack),
                    }),
                )
            }
            PlayerControl::PickupItem { item, .. } => {
                let Some(stack) = reply.ground_item.as_ref().or_else(|| item.item()) else {
                    return;
                };
                (
                    EventKind::PlayerPickupItem,
                    Payload::PlayerPickupItem(ItemPickupData {
                        player,
                        item_entity: uuid(item.uuid()),
                        stack: live_imports::item_snapshot(stack),
                    }),
                )
            }
            PlayerControl::SwapHands(hands) => {
                swap_event(player, reply.hands.as_ref().unwrap_or(&hands))
            }
            PlayerControl::HeldSlot { from, to } => (
                EventKind::PlayerItemHeld,
                Payload::PlayerItemHeld(ItemHeldData {
                    player,
                    previous_slot: u32::from(from),
                    new_slot: u32::from(to),
                }),
            ),
            PlayerControl::ToggleSneak(sneaking) => sneak_event(player, sneaking),
            PlayerControl::Food { level, .. } => {
                let food = match reply.life.as_ref() {
                    Some(LifeChange::Food(level)) => *level,
                    _ => level,
                };
                let saturation = reply.food_saturation.unwrap_or_else(|| {
                    self.players()
                        .details(id)
                        .map_or(0., |details| details.vitals.saturation)
                });
                let original = FoodLevelData {
                    player,
                    food: food.max(0) as u32,
                    saturation,
                };
                let event = self.gameplay(
                    EventKind::FoodLevelChange,
                    Payload::FoodLevelChange(original),
                );
                apply_food(&original, event, reply);
                return;
            }
            PlayerControl::InventoryOpen { id, title } => inventory_view(player, id, title, true),
            PlayerControl::InventoryClose { id, title } => inventory_view(player, id, title, false),
            PlayerControl::InventoryClick {
                id,
                slot,
                button,
                mode,
                clicked,
                cursor,
            } => inventory_click(
                player,
                id,
                slot,
                mode,
                button,
                clicked.as_ref(),
                cursor.as_ref(),
            ),
            _ => return,
        };
        dispatch_control_event((kind, payload), reply, |kind, payload| {
            self.gameplay(kind, payload)
        });
    }

    fn projectile_launch(
        &self,
        world: Uuid,
        projectile: [u8; 16],
        kind: &str,
        shooter: Option<Uuid>,
        pose: EntityPose,
    ) -> bool {
        self.gameplay(
            EventKind::ProjectileLaunch,
            Payload::ProjectileLaunch(ProjectileLaunchData {
                projectile: uuid(projectile),
                kind: namespaced(kind),
                shooter,
                at: entity_location(world, pose),
                velocity: live_imports::vector(pose.motion),
            }),
        )
        .cancelled
    }

    fn projectile_hit_cancelled(
        &self,
        impact: &crate::play::BottleImpact,
        mob: Option<&crate::play::HitMob>,
    ) -> bool {
        let Some(world) = self.event_world(&impact.owner) else {
            return false;
        };
        let kind = if let Some(shot) = &impact.arrow {
            arrow_kind(shot)
        } else if let Some(shot) = &impact.fireball {
            fireball_kind(shot)
        } else if impact.rocket.is_some() {
            "firework_rocket"
        } else if let Some((breeze, _)) = &impact.wind {
            if *breeze {
                "breeze_wind_charge"
            } else {
                "wind_charge"
            }
        } else if impact.spit {
            "llama_spit"
        } else if let Some(kind) = thrown_kind(&impact.item) {
            kind
        } else if impact.item.id == "minecraft:fire_charge" {
            "dragon_fireball"
        } else {
            &impact.item.id
        };
        let (hit_entity, hit_block) = match impact.hit {
            PotionHit::Block(pos, _) => (None, Some(block_pos(pos))),
            PotionHit::Entity(id) => (
                mob.map(|mob| mob.uuid)
                    .or_else(|| impact.vehicle.as_ref().map(|vehicle| vehicle.uuid))
                    .or_else(|| impact.decoration.as_ref().map(|target| target.uuid))
                    .or_else(|| self.players().plugin_player_uuid(id))
                    .map(uuid),
                None,
            ),
        };
        self.gameplay(
            EventKind::ProjectileHit,
            Payload::ProjectileHit(ProjectileHitData {
                projectile: uuid(impact.uuid),
                kind: namespaced(kind),
                shooter: impact.shooter_uuid.map(uuid),
                at: entity_location(world, impact.pose),
                hit_entity,
                hit_block,
            }),
        )
        .cancelled
    }

    fn explosion(
        &self,
        world: Uuid,
        center: [f64; 3],
        source: Option<Uuid>,
        blocks: Vec<[i32; 3]>,
        yield_: f32,
    ) -> Option<(Vec<[i32; 3]>, f32)> {
        let data = ExplodeData {
            source,
            world,
            at: live_imports::location(
                world,
                PlayerLocation {
                    pos: center,
                    rotation: [0.; 2],
                },
            ),
            blocks: blocks.iter().copied().map(block_pos).collect(),
            yield_,
        };
        let (kind, payload) = if source.is_some() {
            (EventKind::EntityExplode, Payload::EntityExplode(data))
        } else {
            (EventKind::BlockExplode, Payload::BlockExplode(data))
        };
        filter_explosion(world, source, blocks, yield_, self.gameplay(kind, payload))
    }

    fn piston_cancelled(&self, event: &crate::play::PistonEvent) -> bool {
        let Some(world) = self.event_world(&event.owner) else {
            return false;
        };
        let data = PistonData {
            world,
            pos: block_pos(event.pos),
            direction: face_name(event.direction).into(),
            blocks: event.blocks.iter().copied().map(block_pos).collect(),
        };
        let (kind, payload) = if event.extending {
            (
                EventKind::BlockPistonExtend,
                Payload::BlockPistonExtend(data),
            )
        } else {
            (
                EventKind::BlockPistonRetract,
                Payload::BlockPistonRetract(data),
            )
        };
        self.gameplay(kind, payload).cancelled
    }

    fn bucket_cancelled(
        &self,
        owner: &Arc<crate::scheduler::TickWorld>,
        player: Uuid,
        pos: [i32; 3],
        face: usize,
        item: &Item,
        filling: bool,
    ) -> bool {
        let Some(world) = self.event_world(owner) else {
            return false;
        };
        let data = BucketData {
            player,
            world,
            pos: block_pos(pos),
            face: face_name(face).into(),
            bucket: namespaced(&item.id),
        };
        let (kind, payload) = if filling {
            (EventKind::PlayerBucketFill, Payload::PlayerBucketFill(data))
        } else {
            (
                EventKind::PlayerBucketEmpty,
                Payload::PlayerBucketEmpty(data),
            )
        };
        self.gameplay(kind, payload).cancelled
    }

    fn block_event(&self, event: &crate::play::BlockEvent) -> bool {
        let place = event.place.is_some();
        let state = if place { &event.new } else { &event.old };
        self.block_change(&event.owner, event.uuid, event.pos, state, place)
    }

    fn block_change(
        &self,
        owner: &Arc<crate::scheduler::TickWorld>,
        player: [u8; 16],
        pos: [i32; 3],
        state: &crate::chunk::BlockState,
        place: bool,
    ) -> bool {
        let Some(world) = self.event_world(owner) else {
            return true;
        };
        let state = live_imports::block_state(pos, state);
        let player = uuid(player);
        let (kind, payload) = if place {
            (
                EventKind::BlockPlace,
                Payload::BlockPlace((player, world, state)),
            )
        } else {
            (
                EventKind::BlockBreak,
                Payload::BlockBreak((player, world, state)),
            )
        };
        !self.gameplay(kind, payload).cancelled
    }

    fn interaction_cancelled(&self, event: &crate::play::BlockInteractEvent) -> bool {
        let Some(world) = self.event_world(&event.owner) else {
            return false;
        };
        let sneaking = self
            .players()
            .state(event.entity_id)
            .is_some_and(|state| state.flags & 2 != 0);
        self.gameplay(
            EventKind::PlayerInteract,
            Payload::PlayerInteract(interaction(
                uuid(event.uuid),
                world,
                event.click.pos,
                event.click.face,
                event.click.hand != 0,
                sneaking,
                event.click.item.as_ref(),
            )),
        )
        .cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn native_brew_preserves_empty_positions_and_applies_listener_results() -> io::Result<()> {
        use crate::{
            furnace::MachineChange,
            play::{ContainerAction, ContainerEvent},
        };
        let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut change = MachineChange::new(4, &[]);
        change.results = vec![None, Some(Item::new("glass_bottle", 1)?), None];
        let event = ContainerEvent {
            action: ContainerAction::Brew,
            player: None,
            world: BuiltinDimension::Overworld,
            pos: [0; 3],
            aux1: 4,
            aux2: 0,
            metadata: "minecraft:sugar",
        };
        assert!(machine_event(
            event,
            (1, 2),
            rustolia_plugin_api::world::BlockPos { x: 0, y: 0, z: 0 },
            None,
            &mut change,
            &registry,
            |mut reply| {
                let Extra::Brew(brew) = &mut reply else {
                    panic!()
                };
                assert_eq!(brew.results.len(), 3);
                assert_eq!(brew.results[0].count, 0);
                assert_eq!(brew.results[1].material.key, "glass_bottle");
                brew.results.swap(0, 1);
                brew.results.truncate(1);
                reply
            }
        ));
        assert_eq!(
            change.results,
            [Some(Item::new("glass_bottle", 1)?), None, None]
        );
        Ok(())
    }

    #[test]
    fn command_event_cancels_or_applies_a_valid_rewrite_for_the_same_player() {
        let player = (1, 2);
        let mut reply = ControlReply::default();
        let output = |actor, command: &str, cancelled| Event {
            data: Payload::PlayerCommandPreprocess((actor, command.into())),
            cancelled,
        };
        apply_command(player, output(player, "/help", false), &mut reply);
        assert_eq!(reply.command.as_deref(), Some("/help"));
        for (actor, input) in [((1, 3), "/stop"), (player, "stop"), (player, "/help\nstop")] {
            apply_command(player, output(actor, input, false), &mut reply);
            assert_eq!(reply.command.as_deref(), Some("/help"));
        }
        apply_command(player, output(player, "/help", true), &mut reply);
        assert!(reply.cancelled);
    }

    #[test]
    fn damage_amount_edits_preserve_mitigation_and_reject_invalid_values() {
        let player = (1, 2);
        let output = |amount, cancelled| Event {
            data: Payload::EntityDamage(DamageData {
                entity: player,
                amount,
                cause: "arrow".into(),
                attacker: Some((1, 3)),
                projectile: Some((1, 4)),
                projectile_kind: Some(namespaced("arrow")),
                is_player: true,
            }),
            cancelled,
        };
        let original = DamageProposal {
            amount: 8.,
            last_hit: 6.,
            health_cost: 4.,
            blocking: -2.,
        };
        let mut reply = ControlReply::default();
        for amount in [-1., f32::NAN, f32::INFINITY, 8.] {
            apply_damage(player, original, output(amount, false), &mut reply);
            assert!(reply.life.is_none());
        }
        apply_damage(player, original, output(2., false), &mut reply);
        assert_eq!(
            reply.life,
            Some(LifeChange::Damage {
                base: 1.5,
                damage: 1.,
                blocking: -0.5
            })
        );
        apply_damage(player, original, output(0., true), &mut reply);
        assert!(reply.cancelled);
    }

    #[test]
    fn death_edits_keep_inventory_and_apply_xp_and_message() {
        let player = (1, 2);
        let death = Box::new(PlayerDeath {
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
            drops: Vec::new(),
            items_to_keep: Vec::new(),
            keep_level: false,
            drop_experience: true,
            dropped_exp: 5,
            new_level: 0,
            new_total_exp: 0,
            new_exp: 0,
            show_death_messages: true,
            message: "Fell from a high place".into(),
            message_component: None,
            screen_override: None,
        });
        let original = death_data(player, None, &death);
        let mut edited = original.clone();
        edited.keep_inventory = true;
        edited.drop_exp = 17;
        edited.message = Some(plain("A long fall".into()));
        let mut reply = ControlReply::default();
        apply_death(
            original,
            Event {
                data: Payload::EntityDeath(edited),
                cancelled: false,
            },
            death,
            &mut reply,
        );
        let death = reply.death.unwrap();
        assert!(death.keep_inventory);
        assert!(death.drop_experience);
        assert_eq!(death.dropped_exp, 17);
        assert_eq!(death.message, "A long fall");
    }

    #[test]
    fn interaction_preserves_the_clicked_face_hand_sneak_state_and_item() {
        let item = Item::new("minecraft:stick", 3).unwrap();
        let data = interaction((1, 2), (3, 4), [-2, 64, 7], 4, true, true, Some(&item));
        assert_eq!(data.player, (1, 2));
        assert_eq!(data.world, (3, 4));
        assert_eq!((data.pos.x, data.pos.y, data.pos.z), (-2, 64, 7));
        assert_eq!(data.action, "right-click-block");
        assert_eq!(data.hand, "off_hand");
        assert_eq!(data.face, "west");
        assert!(data.sneaking);
        let stack = data.item.unwrap();
        assert_eq!(stack.material.key, "stick");
        assert_eq!(stack.count, 3);

        let air = interaction(
            (1, 2),
            (3, 4),
            [0; 3],
            BlockClick::AIR_FACE,
            false,
            false,
            None,
        );
        assert_eq!(air.action, "right-click-air");
        assert_eq!(air.hand, "main_hand");
        assert!(air.face.is_empty());
        assert!(air.item.is_none());
    }

    #[test]
    fn respawn_resolves_mounted_worlds_and_validates_locations() {
        let (player, world) = ((1, 2), (3, 4));
        let nether = (5, 6);
        let resolve = |id| (id == nether).then_some(BuiltinDimension::Nether);
        let original = PlayerLocation {
            pos: [0., 64., 0.],
            rotation: [0.; 2],
        };
        let changed = PlayerLocation {
            pos: [-40.5, 72., 15.],
            rotation: [45., -10.],
        };
        let output = |world, pose| Event {
            data: Payload::PlayerRespawn(RespawnData {
                player,
                destination: live_imports::location(world, pose),
                is_bed: true,
                is_anchor: false,
            }),
            cancelled: false,
        };
        let mut reply = ControlReply::default();
        apply_respawn(
            player,
            world,
            original,
            output(world, original),
            &mut reply,
            resolve,
        );
        apply_respawn(
            player,
            world,
            original,
            output((4, 5), changed),
            &mut reply,
            resolve,
        );
        apply_respawn(
            player,
            world,
            original,
            output(
                nether,
                PlayerLocation {
                    pos: [f64::NAN, 64., 0.],
                    ..original
                },
            ),
            &mut reply,
            resolve,
        );
        assert_eq!(reply.destination, None);
        assert_eq!(reply.respawn_dimension, None);
        apply_respawn(
            player,
            world,
            original,
            output(world, changed),
            &mut reply,
            resolve,
        );
        assert_eq!(reply.destination, Some(changed));
        assert_eq!(reply.respawn_dimension, None);

        let mut reply = ControlReply::default();
        apply_respawn(
            player,
            world,
            original,
            output(nether, original),
            &mut reply,
            resolve,
        );
        assert_eq!(reply.destination, Some(original));
        assert_eq!(reply.respawn_dimension, Some(BuiltinDimension::Nether));
    }

    #[test]
    fn inventory_open_can_be_vetoed_and_close_is_observational() {
        let player = (1, 2);
        for opening in [true, false] {
            let mut reply = ControlReply::default();
            dispatch_control_event(
                inventory_view(player, 7, "Chest".into(), opening),
                &mut reply,
                |kind, data| {
                    let view = match (opening, kind, &data) {
                        (true, EventKind::InventoryOpen, Payload::InventoryOpen(view))
                        | (false, EventKind::InventoryClose, Payload::InventoryClose(view)) => view,
                        _ => panic!("unexpected inventory event"),
                    };
                    assert_eq!((view.player, view.inventory), (player, 7));
                    assert_eq!(text(view.title.clone()), "Chest");
                    Event {
                        data,
                        cancelled: true,
                    }
                },
            );
            assert_eq!(reply.cancelled, opening);
        }
    }

    #[test]
    fn inventory_click_snapshots_the_proposal_and_supports_a_pre_commit_veto() {
        let player = (1, 2);
        let clicked = Item::new("minecraft:stick", 2).unwrap();
        let cursor = Item::new("minecraft:torch", 3).unwrap();
        let mut reply = ControlReply::default();
        dispatch_control_event(
            inventory_click(player, 7, 10, 1, 1, Some(&clicked), Some(&cursor)),
            &mut reply,
            |kind, data| {
                assert_eq!(kind, EventKind::InventoryClick);
                let Payload::InventoryClick(click) = &data else {
                    panic!("expected inventory click")
                };
                assert_eq!((click.player, click.inventory, click.slot), (player, 7, 10));
                assert_eq!(click.click, "right");
                assert!(click.shift);
                assert_eq!(click.clicked.as_ref().unwrap().material.key, "stick");
                assert_eq!(click.cursor.as_ref().unwrap().count, 3);
                Event {
                    data,
                    cancelled: true,
                }
            },
        );
        assert!(reply.cancelled);
    }

    #[test]
    fn explosion_edits_can_only_remove_original_blocks() {
        let world = (3, 4);
        let a = [0, 64, 0];
        let b = [1, 64, 0];
        let c = [2, 64, 0];
        for source in [None, Some((5, 6))] {
            let make_event = |yield_, cancelled| {
                let data = ExplodeData {
                    source,
                    world,
                    at: live_imports::location(
                        world,
                        PlayerLocation {
                            pos: [0., 64., 0.],
                            rotation: [0.; 2],
                        },
                    ),
                    blocks: [c, [300, 64, 0], a, c].map(block_pos).into(),
                    yield_,
                };
                let data = if source.is_some() {
                    Payload::EntityExplode(data)
                } else {
                    Payload::BlockExplode(data)
                };
                Event { data, cancelled }
            };
            let filter = |event| filter_explosion(world, source, vec![a, b, c], 0.25, event);
            assert_eq!(filter(make_event(1.5, false)), Some((vec![a, c], 1.)));
            assert_eq!(filter(make_event(-0.5, false)), Some((vec![a, c], 0.)));
            assert_eq!(
                filter(make_event(f32::NAN, false)),
                Some((vec![a, c], 0.25))
            );
            assert_eq!(filter(make_event(0.5, true)), None);
        }
    }

    #[test]
    fn hotbar_click_names_include_the_exact_key() {
        let player = (1, 2);
        for button in (0..=8).chain([40]) {
            let (kind, payload) = inventory_click(player, 7, 10, 2, button, None, None);
            assert_eq!(kind, EventKind::InventoryClick);
            let Payload::InventoryClick(data) = payload else {
                panic!("expected inventory click");
            };
            let expected = if button == 40 {
                "swap-offhand".into()
            } else {
                format!("number-key-{button}")
            };
            assert_eq!(data.click, expected);
        }
    }

    #[test]
    fn entity_interaction_proposes_target_and_accepts_veto() {
        let player = (1, 2);
        let entity = [7; 16];
        let mut reply = ControlReply::default();
        dispatch_control_event(
            entity_interaction(player, entity, "minecraft:cow", true, true),
            &mut reply,
            |kind, data| {
                assert_eq!(kind, EventKind::PlayerInteractEntity);
                let Payload::PlayerInteractEntity(interaction) = &data else {
                    panic!("expected entity interaction");
                };
                assert_eq!(interaction.player, player);
                assert_eq!(interaction.entity, uuid(entity));
                assert_eq!(interaction.entity_kind.namespace, "minecraft");
                assert_eq!(interaction.entity_kind.key, "cow");
                assert_eq!(interaction.hand, "off_hand");
                assert!(interaction.sneaking);
                Event {
                    data,
                    cancelled: true,
                }
            },
        );
        assert!(reply.cancelled);
    }

    #[test]
    fn move_destination_only_accepts_a_changed_valid_location_in_the_same_world() {
        let player = (1, 2);
        let world = (3, 4);
        let from = PlayerLocation {
            pos: [1., 64., 1.],
            rotation: [0.; 2],
        };
        let to = PlayerLocation {
            pos: [2., 64., 2.],
            rotation: [0.; 2],
        };
        let edited = PlayerLocation {
            pos: [3., 65., 3.],
            rotation: [90., 5.],
        };
        let original = live_imports::location(world, to);
        let event = |actor, level, to, cancelled| Event {
            data: Payload::PlayerMove((
                actor,
                live_imports::location(world, from),
                live_imports::location(level, to),
            )),
            cancelled,
        };
        for event in [
            event(player, world, to, false),
            event(player, (3, 5), edited, false),
            event((1, 3), world, edited, false),
            event(
                player,
                world,
                PlayerLocation {
                    pos: [f64::NAN, 65., 3.],
                    ..edited
                },
                false,
            ),
        ] {
            let mut reply = ControlReply::default();
            apply_move(player, &original, event, &mut reply);
            assert_eq!(reply.destination, None);
            assert!(!reply.cancelled);
        }
        let mut reply = ControlReply::default();
        apply_move(
            player,
            &original,
            event(player, world, edited, false),
            &mut reply,
        );
        assert_eq!(reply.destination, Some(edited));
        let mut reply = ControlReply::default();
        apply_move(
            player,
            &original,
            event(player, world, edited, true),
            &mut reply,
        );
        assert!(reply.cancelled);
        assert_eq!(reply.destination, None);
    }

    #[test]
    fn left_click_block_can_be_vetoed_and_left_click_air_is_delivered() {
        let (player, world) = ((1, 2), (3, 4));
        let item = Item::new("minecraft:stick", 1).unwrap();
        for (face, hand, action, name, cancelled) in [
            (4, "main_hand", "left-click-block", "west", true),
            (
                BlockClick::AIR_FACE,
                "off_hand",
                "left-click-air",
                "",
                false,
            ),
        ] {
            let mut reply = ControlReply::default();
            dispatch_control_event(
                left_interaction(
                    player,
                    world,
                    [-2, 64, 7],
                    face,
                    hand == "off_hand",
                    true,
                    Some(&item),
                ),
                &mut reply,
                |kind, data| {
                    assert_eq!(kind, EventKind::PlayerInteract);
                    let Payload::PlayerInteract(click) = &data else {
                        panic!("expected interaction")
                    };
                    assert_eq!((click.player, click.world), (player, world));
                    assert_eq!((click.pos.x, click.pos.y, click.pos.z), (-2, 64, 7));
                    assert_eq!(click.action, action);
                    assert_eq!(click.face, name);
                    assert_eq!(click.hand, hand);
                    assert!(click.sneaking);
                    assert_eq!(click.item.as_ref().unwrap().material.key, "stick");
                    Event { data, cancelled }
                },
            );
            assert_eq!(reply.cancelled, cancelled);
        }
    }

    #[test]
    fn block_from_to_can_be_vetoed() {
        let world = (3, 4);
        let event = BlockFromToEvent {
            world: BuiltinDimension::Overworld,
            from: [1, 64, 3],
            to: [2, 64, 3],
            block: crate::chunk::BlockState::new("minecraft:water"),
        };
        let allowed = block_from_to(world, &event, |kind, data| {
            assert_eq!(kind, EventKind::BlockFromTo);
            let Payload::BlockFromTo(flow) = &data else {
                panic!("expected fluid spread")
            };
            assert_eq!((flow.world, flow.from.x, flow.to.x), (world, 1, 2));
            assert_eq!(flow.block.pos.x, 2);
            assert_eq!(flow.block.material.key, "water");
            Event {
                data,
                cancelled: true,
            }
        });
        assert!(!allowed);
    }

    #[test]
    fn mob_damage_can_be_vetoed_or_set_to_a_finite_nonnegative_amount() {
        let event = MobDamageEvent {
            world: BuiltinDimension::Overworld,
            entity: [1; 16],
            amount: 6.,
            cause: "minecraft:arrow".into(),
            attacker: Some([2; 16]),
            projectile: Some([3; 16]),
            projectile_kind: Some("minecraft:arrow".into()),
        };
        for (amount, cancelled, expected) in [
            (6., true, None),
            (2.5, false, Some(2.5)),
            (0., false, Some(0.)),
            (-1., false, None),
            (f32::NAN, false, None),
            (f32::INFINITY, false, None),
        ] {
            let applied = mob_damage(event.clone(), |kind, data| {
                assert_eq!(kind, EventKind::EntityDamage);
                let Payload::EntityDamage(mut damage) = data else {
                    panic!("expected mob damage")
                };
                assert!(!damage.is_player);
                assert_eq!(damage.entity, uuid(event.entity));
                assert_eq!(damage.amount, 6.);
                assert_eq!(damage.cause, "minecraft:arrow");
                assert_eq!(damage.attacker, event.attacker.map(uuid));
                assert_eq!(damage.projectile, event.projectile.map(uuid));
                assert_eq!(damage.projectile_kind.as_ref().unwrap().key, "arrow");
                damage.amount = amount;
                Event {
                    data: Payload::EntityDamage(damage),
                    cancelled,
                }
            });
            assert_eq!(applied, expected);
        }
    }

    #[test]
    fn mob_death_edits_experience_and_preserves_prior_drops_and_revives() {
        let (entity, killer) = ((1, 2), Some((3, 4)));
        let item = Item::new("minecraft:stick", 3).unwrap();
        let result = mob_death(
            entity,
            killer,
            &[],
            5,
            Some(MobDeathDecision::Drop {
                items: vec![item],
                experience: 7,
            }),
            |kind, data| {
                assert_eq!(kind, EventKind::EntityDeath);
                let Payload::EntityDeath(mut death) = data else {
                    panic!("expected mob death")
                };
                assert_eq!(
                    (death.entity, death.killer, death.drop_exp),
                    (entity, killer, 7)
                );
                assert!(!death.is_player);
                death.drop_exp = 11;
                Event {
                    data: Payload::EntityDeath(death),
                    cancelled: false,
                }
            },
        );
        let Some(MobDeathDecision::Drop { items, experience }) = result else {
            panic!("expected drops")
        };
        assert_eq!(experience, 11);
        assert_eq!(items[0].id, "minecraft:stick");

        let revived = mob_death(
            entity,
            killer,
            &[],
            5,
            Some(MobDeathDecision::Revive(4.)),
            |_, data| {
                let Payload::EntityDeath(mut death) = data else {
                    panic!("expected mob death")
                };
                death.drop_exp = 11;
                Event {
                    data: Payload::EntityDeath(death),
                    cancelled: false,
                }
            },
        );
        assert!(matches!(revived, Some(MobDeathDecision::Revive(health)) if health == 4.));
    }

    #[test]
    fn server_list_ping_can_override_the_prior_motd_and_capacity() {
        let event = ServerListPingEvent {
            motd: "Original".into(),
            max_players: 12,
            online_players: 2,
        };
        let prior = Some(("Prior".into(), 24));
        let result = server_list_ping(event.clone(), prior.clone(), |kind, data| {
            assert_eq!(kind, EventKind::ServerListPing);
            let Payload::ServerListPing((motd, max)) = data else {
                panic!("expected status ping")
            };
            assert_eq!((text(motd).as_str(), max), ("Prior", 24));
            Event {
                data: Payload::ServerListPing((plain("Welcome".into()), 42)),
                cancelled: false,
            }
        });
        assert_eq!(result, Some(("Welcome".into(), 42)));
        assert_eq!(
            server_list_ping(event, prior.clone(), |_, data| Event {
                data,
                cancelled: false
            }),
            prior
        );
    }

    #[test]
    fn chunk_lifecycle_delivers_load_and_unload_with_the_world_and_chunk() {
        let world = (3, 4);
        for loaded in [true, false] {
            let event = ChunkLifecycleEvent {
                world: BuiltinDimension::Overworld,
                chunk: super::super::ChunkPos::new(-3, 8),
                loaded,
                flag: true,
            };
            chunk_lifecycle(world, event, |kind, data| {
                let (id, pos) = match (loaded, kind, &data) {
                    (true, EventKind::ChunkLoad, Payload::ChunkLoad((id, pos)))
                    | (false, EventKind::ChunkUnload, Payload::ChunkUnload((id, pos))) => (id, pos),
                    _ => panic!("unexpected chunk lifecycle event"),
                };
                assert_eq!((*id, pos.x, pos.z), (world, -3, 8));
                Event {
                    data,
                    cancelled: true,
                }
            });
        }
    }

    #[test]
    fn toggle_sneak_reports_the_proposal_and_honors_a_veto() {
        let player = (1, 2);
        for sneaking in [true, false] {
            let (kind, payload) = sneak_event(player, sneaking);
            assert_eq!(kind, EventKind::PlayerToggleSneak);
            assert!(matches!(&payload, Payload::PlayerToggleSneak(data)
                if data.player == player && data.sneaking == sneaking));
            let mut reply = ControlReply::default();
            apply_veto(
                Event {
                    data: payload,
                    cancelled: true,
                },
                &mut reply,
            );
            assert!(reply.cancelled);
        }
    }

    #[test]
    fn swap_hand_items_reports_the_proposed_stacks_and_honors_a_veto() {
        let player = (1, 2);
        let hands = PlayerHands {
            main: Some(Item::new("minecraft:shield", 1).unwrap()),
            off: Some(Item::new("minecraft:torch", 7).unwrap()),
        };
        let (kind, payload) = swap_event(player, &hands);
        assert_eq!(kind, EventKind::PlayerSwapHandItems);
        let Payload::PlayerSwapHandItems(data) = &payload else {
            panic!("expected a swap event");
        };
        assert_eq!(data.player, player);
        assert_eq!(data.main_hand.as_ref().unwrap().material.key, "shield");
        assert_eq!(data.off_hand.as_ref().unwrap().count, 7);
        let mut reply = ControlReply::default();
        apply_veto(
            Event {
                data: payload,
                cancelled: true,
            },
            &mut reply,
        );
        assert!(reply.cancelled);
        assert!(reply.hands.is_none());
    }
}

thread_local! {
    static NATIVE_TERRAIN_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(super) fn in_native_terrain_event() -> bool {
    NATIVE_TERRAIN_DEPTH.get() != 0
}

fn native_terrain_event(
    runtime: &live_imports::NativeRuntime,
    event: rustolia_plugin_api::events::Event,
) -> rustolia_plugin_api::events::Event {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            NATIVE_TERRAIN_DEPTH.set(NATIVE_TERRAIN_DEPTH.get() - 1);
        }
    }

    NATIVE_TERRAIN_DEPTH.set(NATIVE_TERRAIN_DEPTH.get() + 1);
    let _reset = Reset;
    runtime.event(event)
}

pub(super) fn install_native(
    settings: &mut PlaySettings,
    session: &Arc<OnceLock<Weak<live_imports::NativeRuntime>>>,
) {
    use rustolia_plugin_api::{events as native, player::Player, text::Component};

    let weak = session.clone();
    let lookup: Session<live_imports::NativeRuntime> =
        Arc::new(move || weak.get().and_then(Weak::upgrade));
    install_common(settings, &lookup);

    let session_ref = session.clone();
    let prior = settings.player_events.take();
    settings.player_events = Some(Arc::new(move |event| {
        if let Some(prior) = &prior {
            prior(event.clone());
        }
        let Some(runtime) = session_ref.get().and_then(Weak::upgrade) else {
            return;
        };
        let player = uuid(event.uuid);
        match event.kind {
            PlayerEventKind::Join => {
                runtime
                    .logins
                    .lock()
                    .unwrap()
                    .insert(event.id, (player, event.name.clone()));
                if let Some(at) = runtime.player_location(event.id) {
                    runtime.event(native::Event::PlayerJoin(native::PlayerJoinEvent {
                        player: Player {
                            id: player,
                            name: event.name,
                            location: at,
                        },
                        message: Component::default(),
                        cancelled: false,
                    }));
                }
            }
            PlayerEventKind::Saved { quit } => {
                if let Some(world) = runtime.player_world(event.id) {
                    runtime.event(native::Event::PlayerSave(native::PlayerSaveEvent {
                        player,
                        world,
                        quit,
                        cancelled: false,
                    }));
                }
            }
            PlayerEventKind::Quit => {
                runtime.event(native::Event::PlayerQuit(native::PlayerQuitEvent {
                    player,
                    message: Component::default(),
                    cancelled: false,
                }));
                runtime.logins.lock().unwrap().remove(&event.id);
                runtime.end_login(player);
            }
            PlayerEventKind::Loaded { timeout } => {
                runtime.event(native::Event::PlayerLoaded(native::PlayerLoadedEvent {
                    player,
                    timeout,
                    cancelled: false,
                }));
            }
        }
    }));

    let session_ref = session.clone();
    let prior = settings.world_save_events.take();
    settings.world_save_events = Some(Arc::new(move |dimension| {
        if let Some(prior) = &prior {
            prior(dimension);
        }
        if let Some(runtime) = session_ref.get().and_then(Weak::upgrade)
            && let Some(world) = runtime.world_id(dimension)
        {
            runtime.event(native::Event::WorldSave(native::WorldSaveEvent {
                world,
                cancelled: false,
            }));
        }
    }));

    let session_ref = session.clone();
    let prior = settings.plugin_commands.take();
    settings.plugin_commands = Some(Arc::new(move |player, request| {
        let native = session_ref
            .get()
            .and_then(Weak::upgrade)
            .and_then(|runtime| runtime.player_command(player, &request));
        if matches!(request, PluginCommand::Roots | PluginCommand::Help)
            && let Some(mut labels) = native
        {
            if let Some(labels_before) = prior
                .as_ref()
                .and_then(|prior| prior(player, request.clone()))
            {
                labels.extend(labels_before);
                labels.sort_unstable();
                labels.dedup();
            }
            if matches!(request, PluginCommand::Roots)
                && let Some(runtime) = session_ref.get().and_then(Weak::upgrade)
            {
                labels = runtime.command_labels(player, labels);
            }
            return Some(labels);
        }
        native.or_else(|| prior.as_ref().and_then(|prior| prior(player, request)))
    }));
}

pub(super) fn player_chunk_event(
    player: Uuid,
    world: Uuid,
    chunk: (i32, i32),
    loaded: bool,
) -> rustolia_plugin_api::events::Event {
    use rustolia_plugin_api::events::*;
    if loaded {
        Event::PlayerChunkLoad(PlayerChunkLoadEvent {
            player,
            world,
            chunk,
            cancelled: false,
        })
    } else {
        Event::PlayerChunkUnload(PlayerChunkUnloadEvent {
            player,
            world,
            chunk,
            cancelled: false,
        })
    }
}

pub(super) fn native_position(position: rustolia_plugin_api::world::Location) -> PlayerLocation {
    PlayerLocation {
        pos: [position.x, position.y, position.z],
        rotation: [position.yaw, position.pitch],
    }
}

fn extended_control<G: Gameplay>(
    runtime: &G,
    id: i32,
    player: Uuid,
    action: PlayerControl,
    reply: &mut ControlReply,
) {
    use live_imports::native_location;
    use rustolia_plugin_api::events::*;
    let world = || runtime.dimension_world_id(runtime.players().dimension(id)?);
    let dispatch = |e| runtime.extended(e, false);
    let cancelled = reply.cancelled;
    let end_portal = matches!(action, PlayerControl::EndPortalTransfer { .. });
    let teleport_dimension = match &action {
        PlayerControl::WorldTeleport { destination, .. } => Some(*destination),
        _ => None,
    };
    let event = match action {
        PlayerControl::InventoryClick {
            id: menu,
            slot,
            mode,
            button,
            clicked,
            cursor,
        } if runtime
            .players()
            .state(id)
            .is_some_and(|s| s.mode == crate::properties::GameMode::Creative)
            && mode == 3 =>
        {
            let (_, Payload::InventoryClick(data)) = inventory_click(
                player,
                menu,
                slot,
                mode,
                button,
                clicked.as_ref(),
                cursor.as_ref(),
            ) else {
                return;
            };
            Event::InventoryCreative(InventoryCreativeEvent {
                data: data.into(),
                cancelled,
            })
        }
        PlayerControl::Kick { reason, cause } => {
            let input = reply.kick_reason.as_deref().unwrap_or(&reason);
            let Ok(tag) = nbt::read_network(input, Default::default()) else {
                return;
            };
            let Some(spans) = text::from_nbt(&tag) else {
                return;
            };
            let reason = rustolia_wasm_host::convert::component(spans);
            if let Event::PlayerKick(e) = dispatch(Event::PlayerKick(PlayerKickEvent {
                player,
                reason,
                cause,
                cancelled,
            })) {
                reply.cancelled |= e.cancelled;
                let spans = rustolia_wasm_host::convert::spans(e.reason);
                if text::from_nbt(&tag)
                    .is_some_and(|old| text::to_json(&old) != text::to_json(&spans))
                    && let Ok(bytes) = live_imports::encode_component(&text::to_nbt(&spans))
                {
                    reply.kick_reason = Some(bytes);
                }
            }
            return;
        }
        PlayerControl::SetSpawn { point, notify, .. } => {
            let mut point = reply.spawn.clone().unwrap_or(point);
            let Some(world) = world().filter(|&id| {
                runtime
                    .dimension_for(id)
                    .is_some_and(|d| d.id() == point.dimension)
            }) else {
                return;
            };
            let location = rustolia_plugin_api::world::Location {
                world,
                x: point.pos[0] as f64,
                y: point.pos[1] as f64,
                z: point.pos[2] as f64,
                yaw: point.rotation[0],
                pitch: point.rotation[1],
            };
            if let Event::PlayerSetSpawn(e) = dispatch(Event::PlayerSetSpawn(PlayerSetSpawnEvent {
                player,
                location: Some(location),
                notify: reply.spawn_notify.unwrap_or(notify),
                cancelled,
            })) {
                reply.cancelled |= e.cancelled;
                if e.notify != notify {
                    reply.spawn_notify = Some(e.notify);
                }
                if let Some(at) = e.location
                    && at != location
                    && native_position(at).valid()
                    && let Some(dimension) = runtime.dimension_for(at.world)
                {
                    point.dimension = dimension.id().into();
                    point.pos = native_position(at).pos.map(|n| n.floor() as i32);
                    point.rotation = [at.yaw, at.pitch];
                    reply.spawn = Some(point);
                }
            }
            return;
        }
        PlayerControl::ToggleSprint(sprinting) => {
            Event::PlayerToggleSprint(PlayerToggleSprintEvent {
                player,
                sprinting,
                cancelled,
            })
        }
        PlayerControl::ToggleGlide(gliding) => Event::EntityToggleGlide(EntityToggleGlideEvent {
            entity: player,
            gliding,
            cancelled,
        }),
        PlayerControl::Input(flags) => Event::PlayerInput(PlayerInputEvent {
            player,
            flags,
            cancelled,
        }),
        PlayerControl::LevelChanged { old, new } => {
            Event::PlayerLevelChange(PlayerLevelChangeEvent {
                player,
                old,
                new,
                cancelled,
            })
        }
        PlayerControl::ResourcePackStatus {
            uuid: pack, status, ..
        } => Event::PlayerResourcePackStatus(PlayerResourcePackStatusEvent {
            player,
            pack: uuid(pack),
            status,
            cancelled,
        }),
        PlayerControl::GameMode { to, .. } => {
            Event::PlayerGameModeChange(PlayerGameModeChangeEvent {
                player,
                mode: live_imports::native_mode(to),
                cancelled,
            })
        }
        PlayerControl::DeepSleep => {
            Event::PlayerDeepSleep(PlayerDeepSleepEvent { player, cancelled })
        }
        PlayerControl::BedEnter { pos, .. } => {
            let Some(world) = world() else {
                return;
            };
            Event::PlayerBedEnter(PlayerBedEnterEvent {
                player,
                world,
                pos: block_pos(pos).into(),
                cancelled,
            })
        }
        PlayerControl::BedLeave { pos } => {
            let Some(world) = world() else {
                return;
            };
            Event::PlayerBedLeave(PlayerBedLeaveEvent {
                player,
                world,
                pos: block_pos(pos).into(),
                cancelled,
            })
        }
        PlayerControl::PostRespawn { spawn, alive, .. } => {
            let Some(world) = world() else {
                return;
            };
            Event::PlayerPostRespawn(PlayerPostRespawnEvent {
                player,
                location: native_location(world, spawn),
                alive,
                cancelled,
            })
        }
        PlayerControl::PostTeleport {
            from,
            to,
            origin,
            cause,
        } => {
            let Some((old, new)) = runtime.dimension_world_id(origin).zip(world()) else {
                return;
            };
            dispatch(Event::PlayerPostTeleport(PlayerPostTeleportEvent {
                player,
                from: native_location(old, from),
                to: native_location(new, to),
                cause: teleport_cause(cause),
                cancelled,
            }));
            if old != new {
                dispatch(Event::PlayerChangedWorld(PlayerChangedWorldEvent {
                    player,
                    from: old,
                    to: new,
                    cancelled: false,
                }));
            }
            return;
        }
        PlayerControl::PostPortalTransfer { from, to, .. }
        | PlayerControl::PostEndPortalTransfer { from, to, .. } => {
            let Some((from, to)) = runtime
                .dimension_world_id(from)
                .zip(runtime.dimension_world_id(to))
            else {
                return;
            };
            Event::PlayerChangedWorld(PlayerChangedWorldEvent {
                player,
                from,
                to,
                cancelled,
            })
        }
        PlayerControl::PortalEnter(pos)
        | PlayerControl::EndPortalEnter(pos)
        | PlayerControl::GatewayEnter(pos) => {
            let Some(world) = world() else {
                return;
            };
            Event::EntityPortalEnter(EntityPortalEnterEvent {
                entity: player,
                world,
                pos: block_pos(pos).into(),
                cancelled,
            })
        }
        PlayerControl::PluginPayload { channel, data } => {
            if matches!(
                channel.as_str(),
                "minecraft:register" | "minecraft:unregister"
            ) {
                if let Ok(names) = std::str::from_utf8(&data) {
                    for name in names
                        .split('\0')
                        .filter(|s| !s.is_empty() && s.len() <= 64)
                        .take(256)
                    {
                        if channel == "minecraft:register" {
                            dispatch(Event::PlayerRegisterChannel(PlayerRegisterChannelEvent {
                                player,
                                channel: name.into(),
                                cancelled,
                            }));
                        } else {
                            dispatch(Event::PlayerUnregisterChannel(
                                PlayerUnregisterChannelEvent {
                                    player,
                                    channel: name.into(),
                                    cancelled,
                                },
                            ));
                        }
                    }
                }
                return;
            }
            Event::PluginMessage(PluginMessageEvent {
                player,
                channel,
                data,
                cancelled,
            })
        }
        PlayerControl::ItemBreak { slot, item } => Event::PlayerItemBreak(PlayerItemBreakEvent {
            player,
            slot: slot as u32,
            item: live_imports::item_snapshot(&item).into(),
            cancelled,
        }),
        PlayerControl::Consume { offhand, item } => {
            Event::PlayerItemConsume(PlayerItemConsumeEvent {
                player,
                item: live_imports::item_snapshot(&item).into(),
                off_hand: offhand,
                cancelled,
            })
        }
        PlayerControl::ItemDamage {
            item,
            damage,
            original,
            ..
        } => {
            let damage = match reply.life {
                Some(LifeChange::ItemDamage(n)) => n,
                _ => damage,
            };
            let item = live_imports::item_snapshot(&item).into();
            if let Event::PlayerItemDamage(e) =
                dispatch(Event::PlayerItemDamage(PlayerItemDamageEvent {
                    player,
                    item,
                    damage,
                    original,
                    cancelled,
                }))
                && let Event::EntityDamageItem(e) =
                    dispatch(Event::EntityDamageItem(EntityDamageItemEvent {
                        entity: player,
                        item: e.item,
                        damage: e.damage,
                        cancelled: e.cancelled,
                    }))
            {
                reply.cancelled |= e.cancelled;
                if e.damage != damage {
                    reply.life = Some(LifeChange::ItemDamage(e.damage));
                }
            }
            return;
        }
        PlayerControl::InventorySlotChange {
            index, old, new, ..
        } if (36..=39).contains(&index) => {
            let slot = index as u32;
            let item = |v: &Item| {
                rustolia_plugin_api::inventory::ItemStack::from(live_imports::item_snapshot(v))
            };
            let old = old.as_ref().map(item);
            let new = new.as_ref().map(item);
            dispatch(Event::PlayerArmorChange(PlayerArmorChangeEvent {
                player,
                slot,
                old: old.clone(),
                new: new.clone(),
                cancelled: false,
            }));
            dispatch(Event::EntityEquipmentChanged(EntityEquipmentChangedEvent {
                entity: player,
                slot,
                old,
                new,
                cancelled: false,
            }));
            return;
        }
        PlayerControl::LeftClickAir { offhand, .. } => {
            Event::PlayerAnimation(PlayerAnimationEvent {
                player,
                animation: if offhand {
                    "off_arm_swing"
                } else {
                    "arm_swing"
                }
                .into(),
                cancelled,
            })
        }
        PlayerControl::LeftClickBlock { pos, item, .. } => {
            let Some(world) = world() else {
                return;
            };
            Event::BlockDamage(BlockDamageEvent {
                player,
                world,
                pos: block_pos(pos).into(),
                item: item.as_ref().map(|i| live_imports::item_snapshot(i).into()),
                instant: false,
                cancelled,
            })
        }
        PlayerControl::ToggleFlight(flying) => Event::PlayerToggleFlight(PlayerToggleFlightEvent {
            player,
            flying,
            cancelled,
        }),
        PlayerControl::ExperienceChange { amount, .. } => {
            let amount = reply.experience.unwrap_or(amount);
            if let Event::PlayerExpChange(event) =
                dispatch(Event::PlayerExpChange(PlayerExpChangeEvent {
                    player,
                    amount,
                    cancelled,
                }))
            {
                reply.experience = Some(event.amount);
                reply.cancelled |= event.cancelled;
            }
            return;
        }
        PlayerControl::Respawn {
            dimension,
            spawn,
            source,
            ..
        } => {
            if let Some(world) = runtime.dimension_world_id(dimension) {
                let destination = native_location(world, reply.destination.unwrap_or(spawn));
                if let Event::PlayerRespawnAsync(event) =
                    dispatch(Event::PlayerRespawnAsync(PlayerRespawnAsyncEvent {
                        data: RespawnData {
                            player,
                            destination,
                            is_bed: source == RespawnSource::Bed,
                            is_anchor: source == RespawnSource::Anchor,
                        },
                        cancelled,
                    }))
                    && native_position(event.destination).valid()
                    && runtime.dimension_for(event.destination.world).is_some()
                    && event.destination != destination
                {
                    reply.destination = Some(native_position(event.destination));
                    reply.respawn_dimension = runtime.dimension_for(event.destination.world);
                }
            }
            return;
        }
        PlayerControl::Teleport { from, to, cause }
        | PlayerControl::WorldTeleport {
            from, to, cause, ..
        } => {
            if let Some(origin) = world() {
                let destination = reply
                    .portal_destination
                    .or(teleport_dimension)
                    .and_then(|dimension| runtime.dimension_world_id(dimension))
                    .unwrap_or(origin);
                let cause = teleport_cause(cause);
                let to = native_location(destination, reply.destination.unwrap_or(to));
                let Event::PlayerTeleport(proposal) =
                    dispatch(Event::PlayerTeleport(PlayerTeleportEvent {
                        player,
                        from: native_location(origin, from),
                        to,
                        cause,
                        cancelled,
                    }))
                else {
                    return;
                };
                if let Event::EntityTeleportAsync(event) =
                    dispatch(Event::EntityTeleportAsync(EntityTeleportAsyncEvent {
                        entity: player,
                        from: native_location(origin, from),
                        to: proposal.to,
                        cause,
                        cancelled: proposal.cancelled,
                    }))
                {
                    reply.cancelled |= event.cancelled;
                    if event.to != to
                        && native_position(event.to).valid()
                        && let Some(dimension) = runtime.dimension_for(event.to.world)
                    {
                        reply.destination = Some(native_position(event.to));
                        reply.portal_destination = Some(dimension);
                    }
                }
            }
            return;
        }
        PlayerControl::PortalTransfer { from, to, .. }
        | PlayerControl::EndPortalTransfer { from, to, .. } => {
            let to = reply.portal_destination.unwrap_or(to);
            if let Some((at, destination_world)) =
                runtime.at(id).zip(runtime.dimension_world_id(to))
                && let Some(origin) = runtime.dimension_world_id(from)
                && let Event::EntityPortalAsync(event) =
                    dispatch(Event::EntityPortalAsync(EntityPortalAsyncEvent {
                        entity: player,
                        from: rustolia_plugin_api::world::Location {
                            world: origin,
                            ..at
                        },
                        destination_world,
                        destination: None,
                        portal_type: if end_portal {
                            PortalType::End
                        } else {
                            PortalType::Nether
                        },
                        cancelled,
                    }))
            {
                let Event::PlayerPortal(portal) =
                    dispatch(Event::PlayerPortal(PlayerPortalEvent {
                        player,
                        from: event.from,
                        destination_world: event.destination_world,
                        portal_type: event.portal_type,
                        cancelled: event.cancelled,
                    }))
                else {
                    return;
                };
                reply.portal_destination = runtime.dimension_for(portal.destination_world);
                reply.cancelled |= portal.cancelled;
            }
            return;
        }
        _ => return,
    };
    reply.cancelled |= dispatch(event).cancelled();
}

fn machine_event(
    event: crate::play::ContainerEvent<'_>,
    world: Uuid,
    pos: rustolia_plugin_api::world::BlockPos,
    player: Option<Uuid>,
    change: &mut crate::furnace::MachineChange,
    registry: &crate::registry::RegistrySnapshot,
    dispatch: impl FnOnce(Extra) -> Extra,
) -> bool {
    use crate::play::ContainerAction::*;
    use rustolia_plugin_api::{events::*, inventory::ItemStack};
    let stack = |item: &Item| ItemStack::from(live_imports::item_snapshot(item));
    let source = || stack(change.inputs[0].as_ref().expect("machine source"));
    let proposed = match event.action {
        FurnaceBurn => Event::FurnaceBurn(FurnaceBurnEvent {
            world,
            pos,
            fuel: source(),
            ticks: change.value,
            burning: change.burning,
            consuming: change.consuming,
            cancelled: false,
        }),
        FurnaceStart => Event::FurnaceStart(FurnaceStartEvent {
            world,
            pos,
            recipe: event.metadata.into(),
            source: source(),
            ticks: change.value,
            cancelled: false,
        }),
        FurnaceSmelt => Event::FurnaceSmelt(FurnaceSmeltEvent {
            world,
            pos,
            recipe: event.metadata.into(),
            source: source(),
            result: change.results[0].as_ref().map(stack),
            cancelled: false,
        }),
        FurnaceExtract => {
            let Some(player) = player else {
                return true;
            };
            Event::FurnaceExtract(FurnaceExtractEvent {
                player,
                world,
                pos,
                item: source(),
                amount: event.aux1,
                experience: change.value,
                cancelled: false,
            })
        }
        BrewingFuel => Event::BrewingStandFuel(BrewingStandFuelEvent {
            world,
            pos,
            fuel: source(),
            power: change.value,
            consuming: change.consuming,
            cancelled: false,
        }),
        BrewingStart => Event::BrewingStart(BrewingStartEvent {
            world,
            pos,
            ingredient: source(),
            ticks: change.value,
            cancelled: false,
        }),
        Brew => Event::Brew(BrewEvent {
            world,
            pos,
            fuel: change.value,
            cancelled: false,
            results: change
                .results
                .iter()
                .map(|slot| {
                    slot.as_ref().map(stack).unwrap_or_else(|| {
                        ItemStack::new(
                            rustolia_plugin_api::pdc::NamespacedKey::new("minecraft", "air")
                                .unwrap(),
                            0,
                        )
                    })
                })
                .collect(),
        }),
        _ => return true,
    };
    let reply = dispatch(proposed);
    if reply.cancelled() {
        return false;
    }
    let results = match reply {
        Event::FurnaceBurn(e) => {
            change.value = e.ticks;
            change.burning = e.burning;
            change.consuming = e.consuming;
            return true;
        }
        Event::BrewingStandFuel(e) => {
            change.value = e.power;
            change.consuming = e.consuming;
            return true;
        }
        Event::FurnaceStart(e) => {
            change.value = e.ticks;
            return true;
        }
        Event::FurnaceExtract(e) => {
            change.value = e.experience;
            return true;
        }
        Event::BrewingStart(e) => {
            change.value = e.ticks;
            return true;
        }
        Event::FurnaceSmelt(e) => vec![e.result],
        Event::Brew(e) => e.results.into_iter().take(3).map(Some).collect(),
        _ => return false,
    };
    let mut results = results.into_iter();
    for slot in &mut change.results {
        let next = results.next().flatten().filter(|s| {
            s.count != 0 && (s.material.namespace != "minecraft" || s.material.key != "air")
        });
        let Ok(item) =
            live_imports::slot_item_update(registry, slot.as_ref(), next.map(Into::into))
        else {
            return false;
        };
        *slot = item;
    }
    true
}

fn container_event(runtime: &impl Gameplay, event: crate::play::ContainerEvent<'_>) -> bool {
    use crate::play::ContainerAction;
    use rustolia_plugin_api::{events::*, world::BlockPos};
    let Some(world) = runtime.dimension_world_id(event.world) else {
        return true;
    };
    let [x, y, z] = event.pos;
    let pos = BlockPos { x, y, z };
    let player = event.player.and_then(|id| runtime.actor(id));
    if matches!(
        event.action,
        ContainerAction::FurnaceBurn
            | ContainerAction::FurnaceStart
            | ContainerAction::FurnaceSmelt
            | ContainerAction::FurnaceExtract
            | ContainerAction::Brew
            | ContainerAction::BrewingStart
            | ContainerAction::BrewingFuel
    ) {
        return event.edit_changes(|proposal| {
            let Some(registry) = proposal.registry.as_deref() else {
                return false;
            };
            machine_event(
                event,
                world,
                pos,
                player,
                &mut proposal.machine,
                registry,
                |event| runtime.extended(event, true),
            )
        });
    }
    let event = match (event.action, player) {
        (ContainerAction::Craft, Some(player)) => Event::CraftItem(CraftItemEvent {
            player,
            world,
            pos,
            recipe: event.metadata.into(),
            cancelled: false,
        }),
        (ContainerAction::Enchant, Some(player)) => Event::EnchantItem(EnchantItemEvent {
            player,
            world,
            pos,
            cost: event.aux1.max(0) as u32,
            offer: event.aux2.max(0) as u32,
            cancelled: false,
        }),
        _ => return true,
    };
    !runtime.extended(event, true).cancelled()
}

use rustolia_plugin_api::events::Event as Extra;

fn teleport_cause(cause: crate::play::TeleportCause) -> rustolia_plugin_api::events::TeleportCause {
    use crate::play::TeleportCause::*;
    use rustolia_plugin_api::events::TeleportCause as Api;
    match cause {
        Command => Api::Command,
        Plugin => Api::Plugin,
        EnderPearl => Api::EnderPearl,
        EndGateway => Api::EndGateway,
        crate::play::TeleportCause::Api(v) => Api::Api(v),
    }
}

#[derive(PartialEq, Eq, Clone)]
struct ClientOptions {
    locale: String,
    hand: u32,
    colors: bool,
    parts: u8,
    distance: u8,
}
type OptionsMap = Mutex<BTreeMap<i32, ClientOptions>>;
fn observe_options(g: &impl Gameplay, options: &OptionsMap, id: i32, player: Uuid) {
    use rustolia_plugin_api::events::*;
    let Some(client) = g.players().connection_info(id) else {
        return;
    };
    let next = ClientOptions {
        locale: client.locale,
        hand: client.main_hand,
        colors: client.chat_colors,
        parts: client.skin_parts,
        distance: client.view_distance.clamp(0, 255) as u8,
    };
    let old = {
        let mut entries = options.lock().unwrap();
        if entries.get(&id) == Some(&next) {
            return;
        }
        entries.insert(id, next.clone())
    };
    let hand = if next.hand == 0 { "left" } else { "right" }.to_owned();
    if let Some(old) = old {
        if old.hand != next.hand {
            g.extended(
                Event::PlayerChangedMainHand(PlayerChangedMainHandEvent {
                    player,
                    hand: hand.clone(),
                    cancelled: false,
                }),
                false,
            );
        }
        if old.locale != next.locale {
            g.extended(
                Event::PlayerLocaleChange(PlayerLocaleChangeEvent {
                    player,
                    locale: next.locale.clone(),
                    cancelled: false,
                }),
                false,
            );
        }
    }
    g.extended(
        Event::PlayerClientOptionsChange(PlayerClientOptionsChangeEvent {
            player,
            locale: next.locale,
            main_hand: hand,
            chat_colors: next.colors,
            skin_parts: next.parts,
            view_distance: next.distance,
            cancelled: false,
        }),
        false,
    );
}

/// Observe committed pose and oxygen snapshots between control callbacks.
/// Never hold the login table while invoking a plugin.
fn observe_pose(g: &impl Gameplay, id: i32, entity: Uuid) {
    use rustolia_plugin_api::events::*;
    let Some(state) = g.players().state(id) else {
        return;
    };
    let swim = state.flags & 0x10 != 0;
    let previous = g
        .hud()
        .states
        .lock()
        .unwrap()
        .entry(entity)
        .or_default()
        .pose
        .replace((state.stance, swim, state.air));
    let Some((stance, was_swimming, air)) = previous else {
        return;
    };
    if stance != state.stance {
        let pose = match state.stance {
            0 => "standing",
            1 => "fall_flying",
            2 => "sleeping",
            3 => "swimming",
            4 => "spin_attack",
            5 => "crouching",
            _ => "unknown",
        };
        g.extended(
            Event::EntityPoseChange(EntityPoseChangeEvent {
                entity,
                pose: pose.into(),
                cancelled: false,
            }),
            false,
        );
    }
    if swim != was_swimming {
        g.extended(
            Event::EntityToggleSwim(EntityToggleSwimEvent {
                entity,
                swimming: swim,
                cancelled: false,
            }),
            false,
        );
    }
    if air != state.air {
        g.extended(
            Event::EntityAirChange(EntityAirChangeEvent {
                entity,
                amount: state.air,
                cancelled: false,
            }),
            false,
        );
    }
}

fn install_extra<G: Gameplay>(settings: &mut PlaySettings, session: &Session<G>) {
    use rustolia_plugin_api::events::*;
    let plugins = session.clone();
    let prior = settings.entity_jump_events.take();
    settings.entity_jump_events = Some(Arc::new(move |actor, entity| {
        prior.as_ref().is_none_or(|f| f(actor, entity))
            && plugins().is_none_or(|runtime| {
                !runtime
                    .extended(
                        Event::EntityJump(EntityJumpEvent {
                            entity: uuid(entity),
                            cancelled: false,
                        }),
                        true,
                    )
                    .cancelled()
            })
    }));

    let plugins = session.clone();
    let prior = settings.entity_damage_item_events.take();
    settings.entity_damage_item_events = Some(Arc::new(move |actor, entity, item, mut damage| {
        if let Some(f) = &prior {
            damage = f(actor, entity, item, damage)?;
        }
        if damage != 0
            && let Some(runtime) = plugins()
            && let Event::EntityDamageItem(event) = runtime.extended(
                Event::EntityDamageItem(EntityDamageItemEvent {
                    entity: uuid(entity),
                    item: live_imports::item_snapshot(item).into(),
                    damage,
                    cancelled: false,
                }),
                true,
            )
        {
            return (!event.cancelled).then_some(event.damage);
        }
        Some(damage)
    }));

    let plugins = session.clone();
    let session_ref = session.clone();
    let prior = settings.player_chunk_events.take();
    settings.player_chunk_events = Some(Arc::new(move |event| {
        if let Some(prior) = &prior {
            prior(event);
        }
        if let Some(runtime) = session_ref()
            && let Some(player) = runtime.actor(event.player)
            && let Some(world) = runtime.dimension_world_id(event.world)
        {
            let chunk = (event.chunk.x, event.chunk.z);
            runtime
                .hud()
                .observe_chunk(player, world, chunk, event.loaded);
            runtime.extended(
                player_chunk_event(player, world, chunk, event.loaded),
                false,
            );
        }
    }));

    let options = Arc::new(OptionsMap::default());
    let snapshot = options.clone();
    let prior = settings.player_events.take();
    settings.player_events = Some(Arc::new(move |event| {
        if let Some(prior) = &prior {
            prior(event.clone());
        }
        let Some(g) = plugins() else {
            return;
        };
        let player = uuid(event.uuid);
        match event.kind {
            crate::play::PlayerEventKind::Join => {
                if let Some(location) = g.at(event.id) {
                    g.extended(
                        Event::PlayerSpawnLocation(PlayerSpawnLocationEvent {
                            player,
                            location,
                            cancelled: false,
                        }),
                        false,
                    );
                }
                g.hud()
                    .states
                    .lock()
                    .unwrap()
                    .entry(player)
                    .or_default()
                    .last_active = Some(std::time::Instant::now());
                observe_pose(&*g, event.id, player);
                observe_options(&*g, &snapshot, event.id, player);
            }
            crate::play::PlayerEventKind::Quit => {
                snapshot.lock().unwrap().remove(&event.id);
                g.hud().states.lock().unwrap().remove(&player);
            }
            _ => {}
        }
    }));
    let plugins = session.clone();
    let prior = settings.controls.take();
    settings.controls = Some(Arc::new(move |id, action| {
        let Some(runtime) = plugins() else {
            return prior
                .as_ref()
                .map_or_else(ControlReply::default, |p| p(id, action));
        };
        let mut reply = prior
            .as_ref()
            .map_or_else(ControlReply::default, |p| p(id, action.clone()));
        if let Some(player) = runtime.actor(id) {
            if matches!(
                action,
                PlayerControl::Input(_) | PlayerControl::HeldSlot { .. }
            ) {
                observe_options(&*runtime, &options, id, player);
            }
            if matches!(
                action,
                PlayerControl::Move { .. }
                    | PlayerControl::Input(_)
                    | PlayerControl::ToggleSneak(_)
                    | PlayerControl::BedLeave { .. }
            ) {
                observe_pose(&*runtime, id, player);
            }
            let observed = match &action {
                PlayerControl::Death(_) | PlayerControl::BedEnter { .. } => runtime.at(id),
                _ => None,
            };
            if !reply.cancelled {
                runtime.hud().observe_player(player, &action, observed);
            }
            extended_control(&*runtime, id, player, action, &mut reply);
        }
        reply
    }));

    let plugins = session.clone();
    use rustolia_plugin_api::events as native;
    let session_ref = session.clone();
    let prior = settings.ride_events.take();
    settings.ride_events = Some(Arc::new(move |event| {
        use crate::play::RideAction;
        let native = session_ref().and_then(|runtime| {
            let entity = event
                .rider
                .as_ref()
                .map(|mob| uuid(mob.uuid))
                .or_else(|| runtime.actor(event.entity_id))?;
            let vehicle = uuid(event.animal_uuid);
            let event = match event.action {
                RideAction::Mount => native::Event::EntityMount(native::EntityMountEvent {
                    entity,
                    vehicle,
                    cancelled: false,
                }),
                RideAction::Dismount => {
                    native::Event::EntityDismount(native::EntityDismountEvent {
                        entity,
                        vehicle,
                        cancelled: false,
                    })
                }
                _ => return None,
            };
            Some(native::Cancellable::cancelled(
                &runtime.extended(event, true),
            ))
        });
        (!event.cancellable || native != Some(true))
            && prior.as_ref().is_none_or(|callback| callback(event))
    }));

    let prior = settings.mob_portal_events.take();
    settings.mob_portal_events = Some(Arc::new(move |event| {
        use crate::play::MobPortalAction;
        let action = event.action;
        let entity = uuid(event.uuid);
        let origin = event.origin;
        let from_world = event.from;
        let pos = event.pos;
        let portal_type = if event.gateway.is_some() {
            PortalType::EndGateway
        } else if event.end {
            PortalType::End
        } else {
            PortalType::Nether
        };
        let mut decision = if let Some(prior) = &prior {
            prior(event)?
        } else {
            crate::play::MobPortalDecision {
                to: event.to,
                destination: event.gateway,
            }
        };
        let Some(g) = plugins() else {
            return Some(decision);
        };
        let Some(world) = g.dimension_world_id(from_world) else {
            return Some(decision);
        };
        let from = live_imports::native_location(world, origin);
        match action {
            MobPortalAction::Enter => {
                let proposal = Event::EntityPortalEnter(EntityPortalEnterEvent {
                    entity,
                    world,
                    pos: block_pos(pos).into(),
                    cancelled: false,
                });
                if g.extended(proposal, true).cancelled() {
                    return None;
                }
            }
            MobPortalAction::Transfer => {
                let Some(mut destination_world) = g.dimension_world_id(decision.to) else {
                    return Some(decision);
                };
                let to = decision
                    .destination
                    .map(|at| live_imports::native_location(destination_world, at));
                let proposal = Event::EntityPortal(EntityPortalEvent {
                    entity,
                    from,
                    to,
                    cancelled: false,
                });
                let Event::EntityPortal(portal) = g.extended(proposal, true) else {
                    return None;
                };
                if portal.cancelled {
                    return None;
                }
                if let Some(at) = portal.to {
                    destination_world = at.world;
                }
                let proposal = Event::EntityPortalAsync(EntityPortalAsyncEvent {
                    entity,
                    from,
                    destination_world,
                    portal_type,
                    destination: portal.to,
                    cancelled: false,
                });
                let Event::EntityPortalAsync(portal) = g.extended(proposal, true) else {
                    return None;
                };
                if portal.cancelled {
                    return None;
                }
                decision.to = g.dimension_for(portal.destination_world)?;
                if decision.destination.is_some() {
                    decision.destination = portal
                        .destination
                        .map(native_position)
                        .filter(|p| p.valid());
                    decision.destination?;
                }
            }
            _ => {}
        }
        Some(decision)
    }));
    let plugins = session.clone();
    let prior = settings.raid_events.take();
    settings.raid_events = Some(Arc::new(move |event| {
        let center = event.center;
        let id = event.id;
        let owner = event.owner.clone();
        let stopped = matches!(event.action, crate::play::RaidAction::Stop(_));
        let allowed = prior.as_ref().is_none_or(|p| p(event));
        if (allowed || stopped)
            && let Some(g) = plugins()
            && let Some(world) = g.event_world(&owner)
        {
            let mut raids = g.hud().raids.lock().unwrap();
            if stopped {
                raids.remove(&(world, id));
            } else {
                let [x, y, z] = center;
                raids.insert(
                    (world, id),
                    rustolia_plugin_api::world::BlockPos { x, y, z },
                );
            }
        }
        allowed
    }));
    let plugins = session.clone();
    let prior = settings.wolf_events.take();
    settings.wolf_events = Some(Arc::new(move |event, color| {
        if color.is_none()
            && let Some(player) = event.player
            && let Some(g) = plugins()
            && g.extended(
                Event::EntityTame(EntityTameEvent {
                    entity: uuid(event.mob.uuid),
                    owner: uuid(player),
                    cancelled: false,
                }),
                true,
            )
            .cancelled()
        {
            return None;
        }
        let default = color.unwrap_or(event.collar);
        prior.as_ref().map_or(Some(default), |p| p(event, color))
    }));
    let plugins = session.clone();
    let prior = settings.horse_events.take();
    settings.horse_events = Some(Arc::new(move |event| {
        if event.jump.is_some()
            && let Some(g) = plugins()
            && g.extended(
                Event::EntityJump(EntityJumpEvent {
                    entity: uuid(event.horse.uuid),
                    cancelled: false,
                }),
                true,
            )
            .cancelled()
        {
            return false;
        }
        if event.jump.is_none()
            && event.sit.is_none()
            && let Some(g) = plugins()
            && g.extended(
                Event::EntityTame(EntityTameEvent {
                    entity: uuid(event.horse.uuid),
                    owner: uuid(event.player),
                    cancelled: false,
                }),
                true,
            )
            .cancelled()
        {
            return false;
        }
        prior.as_ref().is_none_or(|p| p(event))
    }));
    let plugins = session.clone();
    let prior = settings.map_filled_events.take();
    settings.map_filled_events = Some(Arc::new(move |player, source, output| {
        let output = if let Some(p) = &prior {
            p(player, source, output)?
        } else {
            output
        };
        if let Some(g) = plugins()
            && let Some(map) = output.map_id()
            && let Some((id, _)) = g
                .recipients()
                .into_iter()
                .find(|(id, _)| g.actor(*id) == Some(uuid(player)))
            && let Some(at) = g.at(id)
        {
            g.observe_map(map, at.world);
            g.extended(
                Event::MapInitialize(MapInitializeEvent {
                    world: at.world,
                    map,
                    cancelled: false,
                }),
                false,
            );
        }
        Some(output)
    }));
    let plugins = session.clone();
    let prior = settings.growth_events.take();
    settings.growth_events = Some(Arc::new(move |mut event| {
        if let Some(g) = plugins()
            && let Some(species) = event.feature.clone()
            && let Some(world) = g.event_world(&event.owner)
        {
            let [x, y, z] = event.pos;
            let blocks = event
                .changes
                .iter()
                .map(|(pos, state)| live_imports::block_state(*pos, state).into())
                .collect();
            let proposal = Event::StructureGrow(StructureGrowEvent {
                world,
                pos: rustolia_plugin_api::world::BlockPos { x, y, z },
                species,
                blocks,
                cancelled: false,
            });
            if let Event::StructureGrow(result) = g.extended(proposal, true) {
                if result.cancelled {
                    return None;
                }
                let mut allowed = event.changes.into_iter().collect::<BTreeMap<_, _>>();
                event.changes = result
                    .blocks
                    .into_iter()
                    .filter_map(|block| {
                        let pos = [block.pos.x, block.pos.y, block.pos.z];
                        allowed.remove(&pos).map(|state| (pos, state))
                    })
                    .collect();
            }
        }
        if let Some(p) = &prior {
            p(event)
        } else {
            Some(event.changes)
        }
    }));
    let plugins = session.clone();
    let prior = settings.container_events.take();
    settings.container_events = Some(Arc::new(move |event| {
        prior.as_ref().is_none_or(|p| p(event))
            && plugins().is_none_or(|g| container_event(&*g, event))
    }));
    let plugins = session.clone();
    let prior = settings.statistic_events.take();
    settings.statistic_events = Some(Arc::new(move |id, stat, value, previous, current| {
        if prior
            .as_ref()
            .is_some_and(|p| !p(id, stat, value, previous, current))
        {
            return false;
        }
        if let Some(runtime) = plugins()
            && let Some(player) = runtime.actor(id)
        {
            return !runtime
                .extended(
                    Event::PlayerStatisticIncrement(PlayerStatisticIncrementEvent {
                        player,
                        statistic: stat.into(),
                        value: value.into(),
                        previous,
                        current,
                        cancelled: false,
                    }),
                    false,
                )
                .cancelled();
        }
        true
    }));

    let plugins = session.clone();
    let factory = settings.dimension_rule_events.take();
    let fallback = settings.game_rule_events.clone();
    settings.dimension_rule_events = Some(Arc::new(move |dimension| {
        let prior = factory
            .as_ref()
            .map(|f| f(dimension))
            .or_else(|| fallback.clone());
        let plugins = plugins.clone();
        Arc::new(move |id, rule, value| {
            let value = if let Some(p) = &prior {
                p(id, rule, value)?
            } else {
                value
            };
            if let Some(runtime) = plugins()
                && let Some(world) = runtime.dimension_world_id(dimension)
                && let Event::WorldGameRuleChange(event) = runtime.extended(
                    Event::WorldGameRuleChange(WorldGameRuleChangeEvent {
                        world,
                        player: id.and_then(|id| runtime.actor(id)),
                        rule: rule.identifier().into(),
                        value: value.to_string(),
                        cancelled: false,
                    }),
                    false,
                )
            {
                if event.cancelled {
                    return None;
                }
                return rule.parse(&event.value).ok();
            }
            Some(value)
        })
    }));

    let plugins = session.clone();
    let prior = settings.bell_events.take();
    settings.bell_events = Some(Arc::new(move |event| {
        if let Some(runtime) = plugins()
            && let Some(world) = runtime.event_world(&event.owner)
        {
            let entity = event
                .player
                .map(|(_, p)| uuid(p))
                .or_else(|| event.villager.as_ref().map(|(_, mob)| uuid(mob.uuid)));
            if runtime
                .extended(
                    Event::BellRing(BellRingEvent {
                        world,
                        pos: block_pos(event.pos).into(),
                        face: event.face as u32,
                        entity,
                        cancelled: false,
                    }),
                    true,
                )
                .cancelled()
            {
                return false;
            }
        }
        prior.as_ref().is_none_or(|p| p(event))
    }));
    let plugins = session.clone();
    let prior = settings.slime_split_events.take();
    settings.slime_split_events = Some(Arc::new(move |event| {
        let entity = uuid(event.uuid);
        let count = if let Some(p) = &prior {
            p(event)?
        } else {
            event.count
        };
        if let Some(runtime) = plugins()
            && let Event::SlimeSplit(event) = runtime.extended(
                Event::SlimeSplit(SlimeSplitEvent {
                    entity,
                    count,
                    cancelled: false,
                }),
                true,
            )
        {
            return (!event.cancelled && (0..=256).contains(&event.count)).then_some(event.count);
        }
        Some(count)
    }));
    let plugins = session.clone();
    let prior = settings.vehicle_events.take();
    settings.vehicle_events = Some(Arc::new(move |event| {
        if let crate::play::VehicleAction::LilyPad(pos) = &event.action
            && let Some(runtime) = plugins()
            && let Some(world) = runtime.event_world(&event.owner)
            && runtime
                .extended(
                    Event::VehicleBlockCollision(VehicleBlockCollisionEvent {
                        vehicle: uuid(event.vehicle.uuid),
                        world,
                        pos: block_pos(*pos).into(),
                        cancelled: false,
                    }),
                    true,
                )
                .cancelled()
        {
            return false;
        }
        prior.as_ref().is_none_or(|p| p(event))
    }));
    let plugins = session.clone();
    let prior = settings.trial_spawn_events.take();
    settings.trial_spawn_events = Some(Arc::new(move |event| {
        if let Some(runtime) = plugins()
            && let Some(world) = runtime.event_world(&event.owner)
            && runtime
                .extended(
                    Event::SpawnerSpawn(SpawnerSpawnEvent {
                        entity: uuid(event.mob.uuid),
                        world,
                        spawner: block_pos(event.pos).into(),
                        cancelled: false,
                    }),
                    true,
                )
                .cancelled()
        {
            return false;
        }
        prior.as_ref().is_none_or(|p| p(event))
    }));
    let plugins = session.clone();
    let prior = settings.shear_block_events.take();
    settings.shear_block_events = Some(Arc::new(move |event| {
        if let Some(runtime) = plugins()
            && let Some(world) = runtime.event_world(&event.owner)
        {
            let proposal = Event::PlayerShearBlock(PlayerShearBlockEvent {
                player: uuid(event.uuid),
                world,
                pos: block_pos(event.pos).into(),
                tool: live_imports::item_snapshot(&event.tool).into(),
                drops: event
                    .drops
                    .iter()
                    .map(|d| live_imports::item_snapshot(d).into())
                    .collect(),
                cancelled: false,
            });
            if runtime.extended(proposal, true).cancelled() {
                return None;
            }
        }
        if let Some(p) = &prior {
            p(event)
        } else {
            Some(event.drops)
        }
    }));
    let plugins = session.clone();
    let prior = settings.shear_entity_events.take();
    settings.shear_entity_events = Some(Arc::new(move |mut event| {
        if let Some(runtime) = plugins() {
            let drops = || {
                event
                    .drops
                    .iter()
                    .map(|d| live_imports::item_snapshot(d).into())
                    .collect()
            };
            if let Some((pos, registry)) = &event.dispenser {
                if let Some(world) = runtime.event_world(&event.owner)
                    && let Event::BlockShearEntity(result) = runtime.extended(
                        Event::BlockShearEntity(BlockShearEntityEvent {
                            world,
                            pos: block_pos(*pos).into(),
                            entity: uuid(event.mob.uuid),
                            tool: live_imports::item_snapshot(&event.tool).into(),
                            drops: drops(),
                            cancelled: false,
                        }),
                        true,
                    )
                {
                    if result.cancelled {
                        return None;
                    }
                    event.drops = result
                        .drops
                        .into_iter()
                        .enumerate()
                        .map(|(i, item)| {
                            live_imports::slot_item_update(
                                registry,
                                event.drops.get(i),
                                Some(item.into()),
                            )
                            .ok()
                            .flatten()
                        })
                        .collect::<Option<Vec<_>>>()?;
                }
            } else if let Some(player) = runtime.actor(event.player) {
                let proposal = Event::PlayerShearEntity(PlayerShearEntityEvent {
                    player,
                    entity: uuid(event.mob.uuid),
                    tool: live_imports::item_snapshot(&event.tool).into(),
                    drops: drops(),
                    cancelled: false,
                });
                if runtime.extended(proposal, true).cancelled() {
                    return None;
                }
            }
        }
        if let Some(p) = &prior {
            p(event)
        } else {
            Some(event.drops)
        }
    }));
    let plugins = session.clone();
    let prior = settings.configure_events.take();
    let connections = Mutex::new(BTreeMap::new());
    settings.configure_events = Some(Arc::new(move |id, event| {
        if prior.as_ref().is_some_and(|p| !p(id, event.clone())) {
            return false;
        }
        let Some(runtime) = plugins() else {
            return true;
        };
        match event {
            crate::play::ConfigureEvent::Open(profile) => {
                let player = uuid(profile.id);
                let name = profile.name;
                let proposal =
                    Event::PlayerConnectionValidateLogin(PlayerConnectionValidateLoginEvent {
                        player,
                        name: name.clone(),
                        denial: None,
                        cancelled: false,
                    });
                if let Event::PlayerConnectionValidateLogin(e) = runtime.extended(proposal, false)
                    && (e.cancelled || e.denial.is_some())
                {
                    return false;
                }
                let login = Event::PlayerLogin(PlayerLoginEvent {
                    player,
                    name: name.clone(),
                    denial: None,
                    cancelled: false,
                });
                if !runtime.has_login_hook()
                    && let Event::PlayerLogin(e) = runtime.extended(login, false)
                    && (e.cancelled || e.denial.is_some())
                {
                    return false;
                }
                connections.lock().unwrap().insert(id, (player, name));
            }
            crate::play::ConfigureEvent::Close => {
                let connection = connections.lock().unwrap().remove(&id);
                if let Some((player, name)) = connection {
                    runtime.extended(
                        Event::PlayerConnectionClose(PlayerConnectionCloseEvent {
                            player,
                            name,
                            cancelled: false,
                        }),
                        false,
                    );
                }
            }
            _ => {}
        }
        true
    }));
}
