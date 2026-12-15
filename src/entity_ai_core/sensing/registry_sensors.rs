//! Sensor implementations needed by the vanilla registry's factories.
use super::super::memory::MemoryStatus;
use super::*;

pub(super) enum RegistrySensor {
    NearestItems,
    NearestPlayers,
    HurtBy,
    VillagerHostiles,
    GolemDetected,
    AxolotlAttackables,
    BreezeAttackEntity,
}

impl SensorLogic for RegistrySensor {
    fn config_key(&self) -> &'static str {
        match self {
            Self::NearestItems => "nearestitemsensor",
            Self::NearestPlayers => "playersensor",
            Self::HurtBy => "hurtbysensor",
            Self::VillagerHostiles => "villagerhostilessensor",
            Self::GolemDetected => "golemsensor",
            Self::AxolotlAttackables => "axolotlattackablessensor",
            Self::BreezeAttackEntity => "breezeattackentitysensor",
        }
    }

    fn scan_rate(&self) -> u32 {
        match self {
            Self::GolemDetected => 200,
            _ => 20,
        }
    }

    fn requires(&self) -> &[MemoryModuleType] {
        use MemoryModuleType::*;
        match self {
            Self::NearestItems => &[NearestVisibleWantedItem],
            Self::NearestPlayers => &[
                NearestPlayers,
                NearestVisiblePlayer,
                NearestVisibleAttackablePlayer,
                NearestVisibleAttackablePlayers,
            ],
            Self::HurtBy => &[HurtBy, HurtByEntity],
            Self::VillagerHostiles => &[NearestHostile, NearestVisibleLivingEntities],
            Self::GolemDetected => &[NearestLivingEntities, GolemDetectedRecently],
            Self::AxolotlAttackables => &[
                NearestAttackable,
                NearestVisibleLivingEntities,
                HasHuntingCooldown,
            ],
            Self::BreezeAttackEntity => &[
                NearestLivingEntities,
                NearestVisibleLivingEntities,
                NearestAttackable,
            ],
        }
    }

    fn scan(&mut self, cx: &mut Context<'_>) {
        match self {
            Self::NearestItems => nearest_items(cx),
            Self::NearestPlayers => nearest_players(cx),
            Self::HurtBy => hurt_by(cx),
            Self::VillagerHostiles => villager_hostiles(cx),
            Self::GolemDetected => {
                if nearby(cx).any(|e| e.is("iron_golem")) {
                    cx.agent
                        .brain
                        .set_with_expiry(GOLEM_DETECTED_RECENTLY, true, 599);
                }
            }
            Self::AxolotlAttackables => {
                let target = visible_first(cx, |cx, e| {
                    cx.agent.body.distance_sq(e) <= 64.0
                        && e.in_water
                        && (cx
                            .world
                            .entity_in_tag(e, "minecraft:axolotl_always_hostiles")
                            || (!cx
                                .agent
                                .brain
                                .check(HAS_HUNTING_COOLDOWN.module(), MemoryStatus::ValuePresent)
                                && cx.world.entity_in_tag(e, "minecraft:axolotl_hunt_targets")))
                        && is_entity_attackable(cx, e)
                });
                cx.agent.brain.set_optional(NEAREST_ATTACKABLE, target);
            }
            Self::BreezeAttackEntity => breeze_attack_entity(cx),
        }
    }
}

fn nearby<'a>(cx: &'a Context<'_>) -> impl Iterator<Item = Entity> + 'a {
    cx.agent
        .brain
        .get(NEAREST_LIVING_ENTITIES)
        .into_iter()
        .flatten()
        .filter_map(|&id| cx.world.entity(id))
}

fn nearest_items(cx: &mut Context<'_>) {
    let mut items: Vec<_> = cx
        .nearby([32.0, 16.0, 32.0])
        .into_iter()
        .filter(|entity| {
            entity.is("item")
                && cx.agent.body.distance_sq(entity) < 1024.0
                && cx.world.wants_to_pick_up(cx.agent, entity)
        })
        .collect();
    items.sort_unstable_by(|a, b| {
        cx.agent
            .body
            .distance_sq(a)
            .total_cmp(&cx.agent.body.distance_sq(b))
    });
    let nearest = items
        .iter()
        .find(|e| cx.world.line_of_sight(&cx.agent.body, e))
        .map(|e| e.id);
    cx.agent
        .brain
        .set_optional(NEAREST_VISIBLE_WANTED_ITEM, nearest);
}

fn nearest_players(cx: &mut Context<'_>) {
    let range = cx.agent.follow_range.powi(2);
    let mut players = cx.world.local_players(&cx.agent.body);
    players.retain(|e| !e.spectating && cx.agent.body.distance_sq(e) < range);
    players.sort_unstable_by(|a, b| {
        cx.agent
            .body
            .distance_sq(a)
            .total_cmp(&cx.agent.body.distance_sq(b))
    });
    let ids: Vec<_> = players.iter().map(|e| e.id).collect();
    cx.agent.brain.set(NEAREST_PLAYERS, ids);
    let visible: Vec<_> = players
        .iter()
        .filter(|e| is_entity_targetable(cx, e))
        .collect();
    cx.agent
        .brain
        .set_optional(NEAREST_VISIBLE_PLAYER, visible.first().map(|e| e.id));
    let attackable: Vec<_> = visible
        .into_iter()
        .filter(|e| is_entity_attackable(cx, e))
        .map(|e| e.id)
        .collect();
    cx.agent.brain.set_optional(
        NEAREST_VISIBLE_ATTACKABLE_PLAYER,
        attackable.first().copied(),
    );
    cx.agent
        .brain
        .set(NEAREST_VISIBLE_ATTACKABLE_PLAYERS, attackable);
}

fn hurt_by(cx: &mut Context<'_>) {
    let source = cx.agent.last_damage_source.clone();
    let attacker = source
        .as_ref()
        .and_then(|source| cx.entity(source.attacker))
        .filter(|attacker| attacker.living);
    cx.agent.brain.set_optional(HURT_BY, source);
    if let Some(attacker) = attacker {
        cx.agent.brain.set(HURT_BY_ENTITY, attacker.id);
    }
    if let Some(&id) = cx.agent.brain.get(HURT_BY_ENTITY)
        && cx
            .world
            .entity(id)
            .is_none_or(|e| !e.alive || e.dimension != cx.agent.body.dimension)
    {
        cx.agent.brain.erase(HURT_BY_ENTITY);
    }
}

fn villager_hostiles(cx: &mut Context<'_>) {
    let target = visible_first(cx, |cx, e| {
        let range = match e.kind.strip_prefix("minecraft:").unwrap_or(&e.kind) {
            "drowned" | "husk" | "vex" | "zombie" | "zombie_villager" => 64.0,
            "evoker" | "illusioner" | "ravager" => 144.0,
            "pillager" => 225.0,
            "vindicator" | "zoglin" => 100.0,
            _ => return false,
        };
        cx.agent.body.distance_sq(e) <= range
    });
    cx.agent.brain.set_optional(NEAREST_HOSTILE, target);
}

fn breeze_attack_entity(cx: &mut Context<'_>) {
    NearestLivingEntitySensor.scan(cx);
    let candidates: Vec<_> = nearby(cx).collect();
    let target = candidates
        .iter()
        .find(|e| !e.creative && !e.spectating && is_entity_attackable(cx, e))
        .map(|e| e.id);
    cx.agent.brain.set_optional(NEAREST_ATTACKABLE, target);
}
