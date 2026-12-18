//! Visibility caching, sensor cadence, and vanilla sensor implementations.
mod registry_sensors;
use registry_sensors::RegistrySensor;

use super::memory::{MemoryKey, MemoryModuleType, NearestVisibleLivingEntities, keys::*};
use super::world::{
    Agent, AiRandom, BlockPos, Context, Entity, EntityId, GlobalPos, Item, World, offset,
};
use std::collections::HashMap;

#[derive(Default)]
pub struct Sensing {
    visibility: HashMap<EntityId, bool>,
}
impl Sensing {
    pub fn tick(&mut self) {
        self.visibility.clear();
    }
    pub fn has_line_of_sight(&mut self, target: EntityId, query: impl FnOnce() -> bool) -> bool {
        *self.visibility.entry(target).or_insert_with(query)
    }
}

pub trait SensorLogic {
    fn config_key(&self) -> &'static str;
    fn scan_rate(&self) -> u32 {
        20
    }
    fn requires(&self) -> &[MemoryModuleType];
    fn scan(&mut self, cx: &mut Context<'_>);
}

pub struct Sensor {
    logic: Box<dyn SensorLogic>,
    scan_rate: u32,
    time_to_tick: i64,
}

impl Sensor {
    pub fn new(logic: impl SensorLogic + 'static) -> Self {
        Self::boxed(Box::new(logic))
    }
    pub fn boxed(logic: Box<dyn SensorLogic>) -> Self {
        let scan_rate = logic.scan_rate().clamp(1, i32::MAX as u32);
        Self {
            logic,
            scan_rate,
            time_to_tick: 0,
        }
    }
    pub fn randomly_delay_start(&mut self, rng: &mut dyn AiRandom) {
        self.time_to_tick = i64::from(rng.bounded(self.scan_rate));
    }
    pub fn requires(&self) -> &[MemoryModuleType] {
        self.logic.requires()
    }
    pub fn register_memories(&self, agent: &mut Agent) {
        for &memory in self.requires() {
            agent.brain.register(memory);
        }
    }
    pub fn scan_rate(&self) -> u32 {
        self.scan_rate
    }
    pub fn ticks_until_scan(&self) -> i64 {
        self.time_to_tick
    }
    pub fn tick(&mut self, cx: &mut Context<'_>) -> bool {
        self.time_to_tick = self.time_to_tick.saturating_sub(1);
        if self.time_to_tick > 0 {
            return false;
        }
        self.time_to_tick = cx
            .world
            .sensor_rate(&cx.agent.body, self.logic.config_key())
            .unwrap_or(i64::from(self.scan_rate));
        self.logic.scan(cx);
        true
    }
}

pub fn remember_positives<T, U>(
    invocations: i32,
    mut predicate: impl FnMut(T, U) -> bool,
) -> impl FnMut(T, U) -> bool {
    let mut left = 0;
    move |first, second| {
        if predicate(first, second) {
            left = invocations;
            true
        } else {
            left = left.saturating_sub(1);
            left >= 0
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Targeting {
    pub range: f64,
    pub combat: bool,
    pub line_of_sight: bool,
    pub ignore_invisibility: bool,
}
impl Targeting {
    pub(crate) fn matches(self, cx: &mut Context<'_>, target: &Entity) -> bool {
        self.matches_without_sight(cx.world, &cx.agent.body, target)
            && (!self.line_of_sight || !cx.agent.body.mob || cx.sees(target))
    }

    fn matches_without_sight(self, world: &dyn World, body: &Entity, target: &Entity) -> bool {
        if body.id == target.id
            || !target.living
            || !target.alive
            || target.spectating
            || !world.owns_entity(target)
            || (self.combat && (!world.can_attack(body, target) || target.same_team))
        {
            return false;
        }
        let modifier = if self.ignore_invisibility {
            1.0
        } else {
            world.visibility_percent(body, target)
        };
        let range = (self.range * modifier).max(2.0);
        self.range <= 0.0 || body.distance_sq(target) <= range * range
    }
}

fn sensor_targeting(
    agent: &Agent,
    target: &Entity,
    combat: bool,
    line_of_sight: bool,
) -> Targeting {
    Targeting {
        range: agent.follow_range,
        combat,
        line_of_sight,
        ignore_invisibility: agent.brain.get(ATTACK_TARGET) == Some(&target.id),
    }
}

pub fn is_entity_targetable(cx: &mut Context<'_>, entity: &Entity) -> bool {
    sensor_targeting(cx.agent, entity, false, true).matches(cx, entity)
}
pub fn is_entity_attackable(cx: &mut Context<'_>, entity: &Entity) -> bool {
    sensor_targeting(cx.agent, entity, true, true).matches(cx, entity)
}
pub fn was_entity_attackable_last_n_ticks(
    ticks: i32,
) -> impl FnMut(&mut Context<'_>, &Entity) -> bool {
    let mut remember = remember_positives(ticks, |positive, ()| positive);
    move |cx, entity| remember(is_entity_attackable(cx, entity), ())
}

pub fn is_entity_attackable_ignoring_line_of_sight(cx: &mut Context<'_>, entity: &Entity) -> bool {
    sensor_targeting(cx.agent, entity, true, false).matches(cx, entity)
}

macro_rules! requires {
    ($($key:ident),* $(,)?) => {
        fn requires(&self) -> &[MemoryModuleType] {
            const MODULES: &[MemoryModuleType] = &[$($key.module()),*];
            MODULES
        }
    };
}

pub struct DummySensor;
impl SensorLogic for DummySensor {
    fn config_key(&self) -> &'static str {
        "dummysensor"
    }
    requires!();
    fn scan(&mut self, _: &mut Context<'_>) {}
}

pub struct NearestLivingEntitySensor;
impl SensorLogic for NearestLivingEntitySensor {
    fn config_key(&self) -> &'static str {
        "nearestlivingentitysensor"
    }
    requires!(NEAREST_LIVING_ENTITIES, NEAREST_VISIBLE_LIVING_ENTITIES);
    fn scan(&mut self, cx: &mut Context<'_>) {
        let mut entities = cx.nearby([cx.agent.follow_range; 3]);
        entities.retain(|entity| entity.living && entity.alive);
        entities.sort_unstable_by(|a, b| {
            cx.agent
                .body
                .distance_sq(a)
                .total_cmp(&cx.agent.body.distance_sq(b))
        });
        let ids: Vec<_> = entities.into_iter().map(|entity| entity.id).collect();
        cx.agent.brain.set(NEAREST_LIVING_ENTITIES, ids.clone());
        cx.agent.brain.set(
            NEAREST_VISIBLE_LIVING_ENTITIES,
            NearestVisibleLivingEntities::new(ids),
        );
    }
}

fn visible_matches(
    cx: &mut Context<'_>,
    mut filter: impl FnMut(&mut Context<'_>, &Entity) -> bool,
    first_only: bool,
) -> Vec<Entity> {
    let ids = cx.agent.brain.share(NEAREST_VISIBLE_LIVING_ENTITIES);
    let Some(visible) = ids else {
        return Vec::new();
    };
    let mut matches = Vec::new();
    for &id in visible.nearby_entities() {
        if let Some(entity) = cx.world.entity(id)
            && filter(cx, &entity)
            && visible.test_visibility(id, |_| is_entity_targetable(cx, &entity))
        {
            matches.push(entity);
            if first_only {
                break;
            }
        }
    }
    matches
}
fn visible_first(
    cx: &mut Context<'_>,
    filter: impl FnMut(&mut Context<'_>, &Entity) -> bool,
) -> Option<EntityId> {
    visible_matches(cx, filter, true)
        .first()
        .map(|entity| entity.id)
}

pub struct AdultSensor;
impl SensorLogic for AdultSensor {
    fn config_key(&self) -> &'static str {
        "adultsensor"
    }
    requires!(NEAREST_VISIBLE_ADULT, NEAREST_VISIBLE_LIVING_ENTITIES);
    fn scan(&mut self, cx: &mut Context<'_>) {
        if cx
            .agent
            .brain
            .get(NEAREST_VISIBLE_LIVING_ENTITIES)
            .is_some()
        {
            let adult = visible_first(cx, |cx, entity| {
                !entity.baby && entity.kind == cx.agent.body.kind
            });
            cx.agent.brain.set_optional(NEAREST_VISIBLE_ADULT, adult);
        }
    }
}

pub struct AdultSensorAnyType;
impl SensorLogic for AdultSensorAnyType {
    fn config_key(&self) -> &'static str {
        "adultsensoranytype"
    }
    requires!(NEAREST_VISIBLE_ADULT, NEAREST_VISIBLE_LIVING_ENTITIES);
    fn scan(&mut self, cx: &mut Context<'_>) {
        if cx
            .agent
            .brain
            .get(NEAREST_VISIBLE_LIVING_ENTITIES)
            .is_some()
        {
            let adult = visible_first(cx, |_, entity| entity.followable_friendly && !entity.baby);
            cx.agent.brain.set_optional(NEAREST_VISIBLE_ADULT, adult);
        }
    }
}

type EntityPredicate = dyn Fn(&mut Context<'_>, &Entity) -> bool;

/// Configurable nearest-visible sensor with the same lookup semantics as its Java base class.
pub struct NearestVisibleLivingEntitySensor {
    destination: MemoryKey<EntityId>,
    predicate: Box<EntityPredicate>,
    memories: [MemoryModuleType; 2],
}
impl NearestVisibleLivingEntitySensor {
    pub fn new(
        destination: MemoryKey<EntityId>,
        predicate: impl Fn(&mut Context<'_>, &Entity) -> bool + 'static,
    ) -> Self {
        Self {
            destination,
            predicate: Box::new(predicate),
            memories: [
                NEAREST_VISIBLE_LIVING_ENTITIES.module(),
                destination.module(),
            ],
        }
    }
}
impl SensorLogic for NearestVisibleLivingEntitySensor {
    fn config_key(&self) -> &'static str {
        "nearestvisiblelivingentitysensor"
    }
    fn requires(&self) -> &[MemoryModuleType] {
        &self.memories
    }
    fn scan(&mut self, cx: &mut Context<'_>) {
        let entity = visible_first(cx, &self.predicate);
        cx.agent.brain.set_optional(self.destination, entity);
    }
}

pub struct FrogAttackablesSensor;
impl SensorLogic for FrogAttackablesSensor {
    fn config_key(&self) -> &'static str {
        "frogattackablessensor"
    }
    requires!(
        NEAREST_VISIBLE_LIVING_ENTITIES,
        NEAREST_ATTACKABLE,
        UNREACHABLE_TONGUE_TARGETS
    );
    fn scan(&mut self, cx: &mut Context<'_>) {
        let entity = visible_first(cx, |cx, entity| {
            is_entity_attackable(cx, entity)
                && entity.frog_food
                && entity.cube_size.is_none_or(|size| size == 1)
                && !cx
                    .agent
                    .brain
                    .get(UNREACHABLE_TONGUE_TARGETS)
                    .is_some_and(|ids| ids.contains(&entity.uuid))
                && cx.agent.body.distance_sq(entity) < 100.0
        });
        cx.agent.brain.set_optional(NEAREST_ATTACKABLE, entity);
    }
}

pub struct WardenEntitySensor;
impl SensorLogic for WardenEntitySensor {
    fn config_key(&self) -> &'static str {
        "wardenentitysensor"
    }
    requires!(
        NEAREST_LIVING_ENTITIES,
        NEAREST_VISIBLE_LIVING_ENTITIES,
        NEAREST_ATTACKABLE
    );
    fn scan(&mut self, cx: &mut Context<'_>) {
        NearestLivingEntitySensor.scan(cx);
        let target = cx
            .agent
            .brain
            .get(NEAREST_LIVING_ENTITIES)
            .and_then(|list| {
                let find = |player: bool| {
                    list.iter()
                        .filter_map(|&id| cx.world.entity(id))
                        .filter(|target| cx.world.warden_can_target(&cx.agent.body, target))
                        .find(|target| target.player == player)
                        .map(|target| target.id)
                };
                find(true).or_else(|| find(false))
            });
        cx.agent.brain.set_optional(NEAREST_ATTACKABLE, target);
    }
}

pub struct IsInWaterSensor;
impl SensorLogic for IsInWaterSensor {
    fn config_key(&self) -> &'static str {
        "isinwatersensor"
    }
    requires!(IS_IN_WATER);
    fn scan(&mut self, cx: &mut Context<'_>) {
        cx.agent
            .brain
            .set_optional(IS_IN_WATER, cx.agent.in_water.then_some(()));
    }
}

type MobPredicate = dyn Fn(&Agent, &Entity) -> bool;
pub struct MobSensor {
    scan_rate: u32,
    detects: Box<MobPredicate>,
    ready: Box<dyn Fn(&Agent) -> bool>,
    destination: MemoryKey<bool>,
    ttl: i64,
}
impl MobSensor {
    pub fn new(
        scan_rate: u32,
        detects: impl Fn(&Agent, &Entity) -> bool + 'static,
        ready: impl Fn(&Agent) -> bool + 'static,
        destination: MemoryKey<bool>,
        ttl: i64,
    ) -> Self {
        Self {
            scan_rate,
            detects: Box::new(detects),
            ready: Box::new(ready),
            destination,
            ttl,
        }
    }
    pub fn check_for_mobs_nearby(&self, cx: &mut Context<'_>) {
        if cx
            .agent
            .brain
            .get(NEAREST_LIVING_ENTITIES)
            .is_some_and(|entities| {
                entities
                    .iter()
                    .filter_map(|&id| cx.world.entity(id))
                    .any(|entity| (self.detects)(cx.agent, &entity))
            })
        {
            self.mob_detected(cx.agent);
        }
    }
    pub fn mob_detected(&self, agent: &mut Agent) {
        agent
            .brain
            .set_with_expiry(self.destination, true, self.ttl);
    }
    pub fn clear_memory(&self, agent: &mut Agent) {
        agent.brain.erase(self.destination);
    }
}
impl SensorLogic for MobSensor {
    fn config_key(&self) -> &'static str {
        "mobsensor"
    }
    fn scan_rate(&self) -> u32 {
        self.scan_rate
    }
    requires!(NEAREST_LIVING_ENTITIES);
    fn scan(&mut self, cx: &mut Context<'_>) {
        if (self.ready)(cx.agent) {
            self.check_for_mobs_nearby(cx);
        } else {
            self.clear_memory(cx.agent);
        }
    }
}

#[derive(Default)]
pub struct NearestBedSensor {
    cached_until: HashMap<BlockPos, i64>,
}
impl SensorLogic for NearestBedSensor {
    fn config_key(&self) -> &'static str {
        "nearestbedsensor"
    }
    requires!(NEAREST_BED);
    fn scan(&mut self, cx: &mut Context<'_>) {
        if !cx.agent.body.baby {
            return;
        }
        let jitter = cx
            .world
            .world_random_int(20)
            .unwrap_or_else(|| cx.random.bounded(20));
        let update = cx.world.game_time().saturating_add(i64::from(jitter));
        let mut tried: u32 = 0;
        let mut batch = Vec::new();
        for pos in cx.world.home_pois(cx.pos(), 48) {
            if self.cached_until.contains_key(&pos) {
                continue;
            }
            tried = tried.saturating_add(1);
            if tried < 5 {
                self.cached_until.insert(pos, update.saturating_add(40));
                batch.push(pos);
            }
        }
        let path = (!batch.is_empty())
            .then(|| cx.world.create_path_to_pois(cx.agent, &batch))
            .flatten();
        if let Some(path) = path.filter(|path| path.reachable) {
            if cx.world.poi_exists(path.target) {
                cx.agent.brain.set(NEAREST_BED, path.target);
            }
        } else if tried < 5 {
            self.cached_until.retain(|_, expiry| *expiry >= update);
        }
    }
}

pub struct SecondaryPoiSensor;
impl SensorLogic for SecondaryPoiSensor {
    fn config_key(&self) -> &'static str {
        "secondarypoisensor"
    }
    fn scan_rate(&self) -> u32 {
        40
    }
    requires!(SECONDARY_JOB_SITE);
    fn scan(&mut self, cx: &mut Context<'_>) {
        let mut sites = Vec::new();
        if !cx.agent.secondary_poi_blocks.is_empty() {
            for x in -4..=4 {
                for y in -2..=2 {
                    for z in -4..=4 {
                        let pos = offset(cx.pos(), [x, y, z]);
                        if cx
                            .agent
                            .secondary_poi_blocks
                            .contains(&cx.world.block(pos).id)
                        {
                            sites.push(GlobalPos {
                                dimension: cx.agent.body.dimension.clone(),
                                pos,
                            });
                        }
                    }
                }
            }
        }
        cx.agent.brain.set(SECONDARY_JOB_SITE, sites);
    }
}

pub struct VillagerBabiesSensor;
impl SensorLogic for VillagerBabiesSensor {
    fn config_key(&self) -> &'static str {
        "villagerbabiessensor"
    }
    requires!(VISIBLE_VILLAGER_BABIES);
    fn scan(&mut self, cx: &mut Context<'_>) {
        let babies: Vec<_> =
            visible_matches(cx, |_, entity| entity.baby && entity.is("villager"), false)
                .into_iter()
                .map(|e| e.id)
                .collect();
        cx.agent.brain.set(VISIBLE_VILLAGER_BABIES, babies);
    }
}

type Temptation = dyn Fn(&dyn World, &Agent, &Item) -> bool;
pub struct TemptingSensor(Box<Temptation>);
impl TemptingSensor {
    pub fn new(temptation: impl Fn(&Item) -> bool + 'static) -> Self {
        Self::with_mob(move |_, _, item| temptation(item))
    }
    pub fn with_mob(temptation: impl Fn(&dyn World, &Agent, &Item) -> bool + 'static) -> Self {
        Self(Box::new(temptation))
    }
    pub fn for_animal() -> Self {
        Self::with_mob(|world, agent, item| world.is_food(agent, item))
    }
    pub(crate) fn nearest(&self, cx: &mut Context<'_>) -> Option<Entity> {
        let conditions = Targeting {
            range: f64::from(cx.agent.tempt_range as f32),
            combat: false,
            line_of_sight: false,
            ignore_invisibility: false,
        };
        let mut candidates = cx.world.local_players(&cx.agent.body);
        candidates.retain(|player| {
            !player.spectating
                && conditions.matches(cx, player)
                && ((self.0)(cx.world, cx.agent, &player.main_hand)
                    || (self.0)(cx.world, cx.agent, &player.off_hand))
                && !cx.world.is_passenger_of(player, cx.agent.body.id)
        });
        candidates.sort_unstable_by(|a, b| {
            cx.agent
                .body
                .distance_sq(a)
                .total_cmp(&cx.agent.body.distance_sq(b))
        });
        candidates.into_iter().next()
    }
}
impl SensorLogic for TemptingSensor {
    fn config_key(&self) -> &'static str {
        "temptingsensor"
    }
    requires!(TEMPTING_PLAYER);
    fn scan(&mut self, cx: &mut Context<'_>) {
        if let Some(player) = self.nearest(cx) {
            use super::world::{TargetDecision, TargetReason};
            if let TargetDecision::Set(target) =
                cx.world
                    .target_event(cx.agent.body.id, Some(player.id), TargetReason::Tempt)
            {
                let target = cx
                    .entity(target)
                    .filter(|target| target.player)
                    .map(|target| target.id);
                cx.agent.brain.set_optional(TEMPTING_PLAYER, target);
            }
        } else {
            cx.agent.brain.erase(TEMPTING_PLAYER);
        }
    }
}

fn repellent(cx: &Context<'_>, hoglin: bool) -> Option<BlockPos> {
    for distance in 0_i32..=20 {
        let x_limit = distance.min(8);
        for x in -x_limit..=x_limit {
            let y_limit = (distance - x.abs()).min(4);
            for y in -y_limit..=y_limit {
                let z = distance - x.abs() - y.abs();
                if z > 8 {
                    continue;
                }
                for sign in if z == 0 { &[1][..] } else { &[1, -1][..] } {
                    let pos = offset(cx.pos(), [x, y, z * sign]);
                    let block = cx.world.block(pos);
                    if if hoglin {
                        block.hoglin_repellent
                    } else {
                        block.piglin_repellent
                            && (block.id != "minecraft:soul_campfire" || block.lit_campfire)
                    } {
                        return Some(pos);
                    }
                }
            }
        }
    }
    None
}

fn nearby_adult_piglins(cx: &Context<'_>) -> Vec<EntityId> {
    cx.agent
        .brain
        .get(NEAREST_LIVING_ENTITIES)
        .into_iter()
        .flatten()
        .filter_map(|&id| cx.world.entity(id))
        .filter(|e| (e.is("piglin") || e.is("piglin_brute")) && !e.baby)
        .map(|e| e.id)
        .collect()
}
fn nemesis(entity: &Entity) -> bool {
    entity.is("wither_skeleton") || entity.is("wither")
}
fn count(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

pub struct PiglinBruteSpecificSensor;
impl SensorLogic for PiglinBruteSpecificSensor {
    fn config_key(&self) -> &'static str {
        "piglinbrutespecificsensor"
    }
    requires!(
        NEAREST_VISIBLE_LIVING_ENTITIES,
        NEAREST_VISIBLE_NEMESIS,
        NEARBY_ADULT_PIGLINS
    );
    fn scan(&mut self, cx: &mut Context<'_>) {
        let enemy = visible_first(cx, |_, entity| nemesis(entity));
        let adults = nearby_adult_piglins(cx);
        cx.agent.brain.set_optional(NEAREST_VISIBLE_NEMESIS, enemy);
        cx.agent.brain.set(NEARBY_ADULT_PIGLINS, adults);
    }
}

pub struct HoglinSpecificSensor;
impl SensorLogic for HoglinSpecificSensor {
    fn config_key(&self) -> &'static str {
        "hoglinspecificsensor"
    }
    requires!(
        NEAREST_VISIBLE_LIVING_ENTITIES,
        NEAREST_REPELLENT,
        NEAREST_VISIBLE_ADULT_PIGLIN,
        NEAREST_VISIBLE_ADULT_HOGLINS,
        VISIBLE_ADULT_PIGLIN_COUNT,
        VISIBLE_ADULT_HOGLIN_COUNT
    );
    fn scan(&mut self, cx: &mut Context<'_>) {
        let repellent = repellent(cx, true);
        cx.agent.brain.set_optional(NEAREST_REPELLENT, repellent);
        let entities = visible_matches(
            cx,
            |_, e| !e.baby && (e.is("piglin") || e.is("hoglin")),
            false,
        );
        let piglins: Vec<_> = entities
            .iter()
            .filter(|e| e.is("piglin"))
            .map(|e| e.id)
            .collect();
        let hoglins: Vec<_> = entities
            .iter()
            .filter(|e| e.is("hoglin"))
            .map(|e| e.id)
            .collect();
        cx.agent
            .brain
            .set_optional(NEAREST_VISIBLE_ADULT_PIGLIN, piglins.first().copied());
        let hoglin_count = count(hoglins.len());
        cx.agent.brain.set(NEAREST_VISIBLE_ADULT_HOGLINS, hoglins);
        cx.agent
            .brain
            .set(VISIBLE_ADULT_PIGLIN_COUNT, count(piglins.len()));
        cx.agent.brain.set(VISIBLE_ADULT_HOGLIN_COUNT, hoglin_count);
    }
}

pub struct PiglinSpecificSensor;
impl SensorLogic for PiglinSpecificSensor {
    fn config_key(&self) -> &'static str {
        "piglinspecificsensor"
    }
    requires!(
        NEAREST_VISIBLE_LIVING_ENTITIES,
        NEAREST_LIVING_ENTITIES,
        NEAREST_VISIBLE_NEMESIS,
        NEAREST_TARGETABLE_PLAYER_NOT_WEARING_GOLD,
        NEAREST_PLAYER_HOLDING_WANTED_ITEM,
        NEAREST_VISIBLE_HUNTABLE_HOGLIN,
        NEAREST_VISIBLE_BABY_HOGLIN,
        NEAREST_VISIBLE_ADULT_PIGLINS,
        NEARBY_ADULT_PIGLINS,
        VISIBLE_ADULT_PIGLIN_COUNT,
        VISIBLE_ADULT_HOGLIN_COUNT,
        NEAREST_REPELLENT
    );
    fn scan(&mut self, cx: &mut Context<'_>) {
        let repellent = repellent(cx, false);
        cx.agent.brain.set_optional(NEAREST_REPELLENT, repellent);
        let mut enemy = None;
        let mut huntable_hoglin = None;
        let mut baby_hoglin = None;
        let mut zombified = None;
        let mut no_gold = None;
        let mut loved_item = None;
        let mut hoglin_count = 0_i32;
        let mut visible_piglins = Vec::new();
        for e in visible_matches(cx, |_, _| true, false) {
            if e.is("hoglin") {
                if e.baby {
                    baby_hoglin.get_or_insert(e.id);
                } else {
                    hoglin_count = hoglin_count.saturating_add(1);
                    if e.huntable {
                        huntable_hoglin.get_or_insert(e.id);
                    }
                }
            } else if e.is("piglin_brute") || e.is("piglin") {
                if e.is("piglin_brute") || !e.baby {
                    visible_piglins.push(e.id);
                }
            } else if e.player {
                if !e.wearing_safe_armor && cx.world.can_attack(&cx.agent.body, &e) {
                    no_gold.get_or_insert(e.id);
                }
                if !e.spectating && e.holding_loved_item {
                    loved_item.get_or_insert(e.id);
                }
            } else if enemy.is_none() && nemesis(&e) {
                enemy = Some(e.id);
            } else if e.zombified {
                zombified.get_or_insert(e.id);
            }
        }
        let nearby = nearby_adult_piglins(cx);
        cx.agent.brain.set_optional(NEAREST_VISIBLE_NEMESIS, enemy);
        cx.agent
            .brain
            .set_optional(NEAREST_VISIBLE_HUNTABLE_HOGLIN, huntable_hoglin);
        cx.agent
            .brain
            .set_optional(NEAREST_VISIBLE_BABY_HOGLIN, baby_hoglin);
        cx.agent
            .brain
            .set_optional(NEAREST_VISIBLE_ZOMBIFIED, zombified);
        cx.agent
            .brain
            .set_optional(NEAREST_TARGETABLE_PLAYER_NOT_WEARING_GOLD, no_gold);
        cx.agent
            .brain
            .set_optional(NEAREST_PLAYER_HOLDING_WANTED_ITEM, loved_item);
        cx.agent.brain.set(NEARBY_ADULT_PIGLINS, nearby);
        cx.agent
            .brain
            .set(VISIBLE_ADULT_PIGLIN_COUNT, count(visible_piglins.len()));
        cx.agent
            .brain
            .set(NEAREST_VISIBLE_ADULT_PIGLINS, visible_piglins);
        cx.agent.brain.set(VISIBLE_ADULT_HOGLIN_COUNT, hoglin_count);
    }
}

macro_rules! sensor_types {
    ($($variant:ident = $id:literal;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum SensorType { $($variant,)* }
        impl SensorType {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            pub const fn id(self) -> &'static str { match self { $(Self::$variant => $id,)* } }
            pub const fn numeric_id(self) -> usize { self as usize }
            pub fn from_numeric_id(id: usize) -> Option<Self> { Self::ALL.get(id).copied() }
            pub fn by_id(id: &str) -> Option<Self> { match id { $($id => Some(Self::$variant),)* _ => None } }
        }
    };
}

include!("sensor_registry.rs");

impl SensorType {
    pub fn create(self) -> Sensor {
        match self {
            Self::Dummy => Sensor::new(DummySensor),
            Self::NearestLivingEntities => Sensor::new(NearestLivingEntitySensor),
            Self::NearestBed => Sensor::new(NearestBedSensor::default()),
            Self::VillagerBabies => Sensor::new(VillagerBabiesSensor),
            Self::SecondaryPois => Sensor::new(SecondaryPoiSensor),
            Self::ArmadilloScareDetected => Sensor::new(MobSensor::new(
                5,
                |agent, entity| {
                    agent.body.intersects_inflated(entity, [7.0, 2.0, 7.0])
                        && (entity.undead
                            || agent.last_hurt_by == Some(entity.id)
                            || (entity.player
                                && !entity.spectating
                                && (entity.sprinting || entity.vehicle.is_some())))
                },
                |agent| agent.armadillo_can_stay_rolled,
                DANGER_DETECTED_RECENTLY,
                80,
            )),
            Self::PiglinSpecificSensor => Sensor::new(PiglinSpecificSensor),
            Self::PiglinBruteSpecificSensor => Sensor::new(PiglinBruteSpecificSensor),
            Self::HoglinSpecificSensor => Sensor::new(HoglinSpecificSensor),
            Self::NearestAdult => Sensor::new(AdultSensor),
            Self::NearestAdultAnyType => Sensor::new(AdultSensorAnyType),
            Self::FoodTemptations => Sensor::new(TemptingSensor::for_animal()),
            Self::FrogTemptations => Sensor::new(TemptingSensor::with_mob(|world, _, item| {
                world.item_in_tag(item, "minecraft:frog_food")
            })),
            Self::NautilusTemptations => Sensor::new(TemptingSensor::with_mob(|world, _, item| {
                world.item_in_tag(item, "minecraft:nautilus_food")
            })),
            Self::FrogAttackables => Sensor::new(FrogAttackablesSensor),
            Self::IsInWater => Sensor::new(IsInWaterSensor),
            Self::WardenEntitySensor => Sensor::new(WardenEntitySensor),
            Self::NearestItems => Sensor::new(RegistrySensor::NearestItems),
            Self::NearestPlayers => Sensor::new(RegistrySensor::NearestPlayers),
            Self::HurtBy => Sensor::new(RegistrySensor::HurtBy),
            Self::VillagerHostiles => Sensor::new(RegistrySensor::VillagerHostiles),
            Self::GolemDetected => Sensor::new(RegistrySensor::GolemDetected),
            Self::AxolotlAttackables => Sensor::new(RegistrySensor::AxolotlAttackables),
            Self::BreezeAttackEntitySensor => Sensor::new(RegistrySensor::BreezeAttackEntity),
        }
    }
}
