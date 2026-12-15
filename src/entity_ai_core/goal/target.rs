//! Goal-selector target acquisition.
use super::super::sensing::Targeting;
use super::super::world::{Context, Entity, EntityId, TargetReason, World, distance_sq};
use super::{Flag, Flags, Goal, reduced_tick_delay};

type TargetPredicate = dyn Fn(&Entity, &dyn World) -> bool;
struct NearestTarget {
    selector: Box<TargetPredicate>,
    players_only: bool,
    interval: i32,
    must_see: bool,
    unseen_ticks: i32,
    unseen_memory_ticks: i32,
    range: Option<f64>,
    selected: Option<EntityId>,
}

impl NearestTarget {
    fn new(
        interval: i32,
        must_see: bool,
        selector: impl Fn(&Entity, &dyn World) -> bool + 'static,
    ) -> Self {
        Self {
            selector: Box::new(selector),
            players_only: false,
            interval: reduced_tick_delay(interval),
            must_see,
            unseen_ticks: 0,
            unseen_memory_ticks: 60,
            range: None,
            selected: None,
        }
    }
    fn conditions(&self, range: f64) -> Targeting {
        Targeting {
            range,
            combat: true,
            line_of_sight: true,
            ignore_invisibility: false,
        }
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        if self.interval > 0 && cx.random.bounded(self.interval as u32) != 0 {
            return false;
        }
        self.find_target(cx)
    }
    fn find_target(&mut self, cx: &mut Context<'_>) -> bool {
        let range = cx.agent.follow_range;
        self.range = Some(range);
        let eyes = cx.agent.body.eyes();
        let conditions = self.conditions(range);
        let entities = if self.players_only {
            cx.world.local_players(&cx.agent.body)
        } else {
            cx.nearby([range; 3])
        };
        self.selected = entities
            .into_iter()
            .filter(|e| (self.selector)(e, cx.world) && conditions.matches(cx, e))
            .min_by(|a, b| distance_sq(eyes, a.pos).total_cmp(&distance_sq(eyes, b.pos)))
            .map(|e| e.id);
        self.selected.is_some()
    }
    fn can_continue(&mut self, cx: &mut Context<'_>) -> bool {
        let Some(entity) = cx.attack_target() else {
            return false;
        };
        let range = cx.agent.follow_range;
        if !cx.world.can_attack(&cx.agent.body, &entity)
            || entity.same_team
            || cx.agent.body.distance_sq(&entity) > range * range
        {
            return false;
        }
        if self.must_see {
            if cx.sees(&entity) {
                self.unseen_ticks = 0;
            } else {
                self.unseen_ticks = self.unseen_ticks.saturating_add(1);
                if self.unseen_ticks > reduced_tick_delay(self.unseen_memory_ticks) {
                    return false;
                }
            }
        }
        cx.set_target(Some(entity.id), TargetReason::ClosestEntity);
        true
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        let reason = if cx.entity(self.selected).is_some_and(|entity| entity.player) {
            TargetReason::ClosestPlayer
        } else {
            TargetReason::ClosestEntity
        };
        cx.set_target(self.selected, reason);
        self.unseen_ticks = 0;
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        cx.set_target(None, TargetReason::ForgetTarget);
    }
}

pub struct NearestAttackableWitchTargetGoal {
    base: NearestTarget,
    can_attack: bool,
}

impl NearestAttackableWitchTargetGoal {
    /// The Java nearest-target search does not consult the base target goal's reach cache.
    pub fn new(
        random_interval: i32,
        must_see: bool,
        _must_reach: bool,
        selector: impl Fn(&Entity, &dyn World) -> bool + 'static,
    ) -> Self {
        Self {
            base: NearestTarget::new(random_interval, must_see, selector),
            can_attack: true,
        }
    }
    pub fn set_can_attack(&mut self, value: bool) {
        self.can_attack = value;
    }
    pub fn set_players_only(&mut self, players_only: bool) {
        self.base.players_only = players_only;
    }
    pub fn set_target(&mut self, target: Option<EntityId>) {
        self.base.selected = target;
    }
}
impl Goal for NearestAttackableWitchTargetGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Target)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.can_attack && self.base.can_use(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.base.can_continue(cx)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.base.start(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.base.stop(cx);
    }
}

pub struct NearestHealableRaiderTargetGoal {
    base: NearestTarget,
    cooldown: i32,
}
impl NearestHealableRaiderTargetGoal {
    pub fn new(must_see: bool, selector: impl Fn(&Entity, &dyn World) -> bool + 'static) -> Self {
        Self {
            base: NearestTarget::new(500, must_see, selector),
            cooldown: 0,
        }
    }
    pub fn cooldown(&self) -> i32 {
        self.cooldown
    }
    pub fn decrement_cooldown(&mut self) {
        self.cooldown = self.cooldown.saturating_sub(1);
    }
    pub fn set_players_only(&mut self, players_only: bool) {
        self.base.players_only = players_only;
    }
    pub fn set_target(&mut self, target: Option<EntityId>) {
        self.base.selected = target;
    }
}
impl Goal for NearestHealableRaiderTargetGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Target)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.cooldown <= 0
            && cx.random.boolean()
            && cx.agent.active_raid
            && self.base.find_target(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.base.can_continue(cx)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.cooldown = reduced_tick_delay(200);
        self.base.start(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.base.stop(cx);
    }
}

pub struct NonTameRandomTargetGoal(NearestTarget);
impl NonTameRandomTargetGoal {
    pub fn new(must_see: bool, selector: impl Fn(&Entity, &dyn World) -> bool + 'static) -> Self {
        Self(NearestTarget::new(10, must_see, selector))
    }
    pub fn set_players_only(&mut self, players_only: bool) {
        self.0.players_only = players_only;
    }
    pub fn set_target(&mut self, target: Option<EntityId>) {
        self.0.selected = target;
    }
}
impl Goal for NonTameRandomTargetGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Target)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.body.tame && self.0.can_use(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.entity(self.0.selected).is_some_and(|e| {
            (self.0.selector)(&e, cx.world)
                && self
                    .0
                    .conditions(self.0.range.unwrap_or(cx.agent.follow_range))
                    .matches(cx, &e)
        })
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.0.start(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.0.stop(cx);
    }
}

pub struct ResetUniversalAngerTargetGoal {
    alert_others: bool,
    last_hurt_timestamp: i32,
}
impl ResetUniversalAngerTargetGoal {
    pub fn new(alert_others_of_same_type: bool) -> Self {
        Self {
            alert_others: alert_others_of_same_type,
            last_hurt_timestamp: 0,
        }
    }
}
impl Goal for ResetUniversalAngerTargetGoal {
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.world.universal_anger()
            && cx.agent.last_hurt_timestamp > self.last_hurt_timestamp
            && cx.entity(cx.agent.last_hurt_by).is_some_and(|e| e.player)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.last_hurt_timestamp = cx.agent.last_hurt_timestamp;
        cx.reset_anger(cx.agent.body.id);
        if self.alert_others {
            let range = cx.agent.follow_range;
            for entity in cx
                .world
                .anger_alert_entities(&cx.agent.body, [range, 10.0, range])
            {
                if entity.id != cx.agent.body.id
                    && entity.mob
                    && !entity.spectating
                    && cx.world.same_mob_class(&entity, &cx.agent.body)
                {
                    cx.reset_anger(entity.id);
                }
            }
        }
    }
}
