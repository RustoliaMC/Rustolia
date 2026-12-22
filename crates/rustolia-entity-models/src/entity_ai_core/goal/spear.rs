use super::super::util::land_away;
use super::super::world::{Context, Effect, Vec3};
use super::{Flag, Flags, Goal, reduced_tick_delay};

pub struct SpearUseGoal {
    state: Option<SpearUseState>,
    charge_speed: f64,
    reposition_speed: f64,
    approach_distance_sq: f64,
    target_radius_sq: f64,
}

impl SpearUseGoal {
    pub fn new(
        charge_speed: f64,
        reposition_speed: f64,
        approach_distance: f32,
        target_radius: f32,
    ) -> Self {
        Self {
            state: None,
            charge_speed,
            reposition_speed,
            approach_distance_sq: f64::from(approach_distance * approach_distance),
            target_radius_sq: f64::from(target_radius * target_radius),
        }
    }
    pub fn state(&self) -> Option<&SpearUseState> {
        self.state.as_ref()
    }
    fn able_to_attack(cx: &Context<'_>) -> bool {
        cx.attack_target().is_some() && cx.agent.body.main_hand.kinetic_damage_duration.is_some()
    }
}

impl Goal for SpearUseGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Move).with(Flag::Look)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        Self::able_to_attack(cx) && !cx.agent.using_item
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.state.as_ref().is_some_and(|state| !state.done) && Self::able_to_attack(cx)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::Aggressive(true));
        self.state = Some(SpearUseState::default());
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        cx.effect(Effect::StopNavigation);
        cx.effect(Effect::Aggressive(false));
        self.state = None;
        cx.effect(Effect::UseMainHand(false));
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let (Some(state), Some(target)) = (&mut self.state, cx.attack_target()) else {
            return;
        };
        let squared = cx.agent.body.distance_sq(&target);
        let mount = cx.world.root_vehicle(&cx.agent.body);
        let speed = if mount.mob {
            f64::from(mount.charge_speed)
        } else {
            1.0
        };
        let mount_distance = if cx.agent.body.vehicle.is_some() {
            2.0
        } else {
            0.0
        };
        cx.effect(Effect::DirectLook(target.id, 30.0, 30.0));
        cx.look(target.id, 30.0, 30.0);
        if state.not_engaged_yet() {
            if squared > self.approach_distance_sq {
                cx.follow(target.id, speed * self.reposition_speed);
                return;
            }
            let duration = cx.agent.body.main_hand.kinetic_damage_duration.unwrap_or(0);
            state.start_engagement(reduced_tick_delay(duration));
            cx.effect(Effect::UseMainHand(true));
        }
        if state.tick_and_check_engagement() {
            cx.effect(Effect::UseMainHand(false));
            let distance = squared.sqrt();
            state.begin_retreat();
            state.away_pos = land_away(
                cx,
                (9.0 + mount_distance - distance).max(0.0),
                (11.0 + mount_distance - distance).max(1.0),
                7,
                target.pos,
            );
        }
        if state.tick_and_check_fleeing() {
            return;
        }
        if let Some(pos) = state.away_pos {
            cx.navigate(pos, speed * self.reposition_speed);
            if cx.agent.navigation_done {
                if state.fleeing_time > 0 {
                    state.done = true;
                } else {
                    state.away_pos = None;
                }
            }
        } else {
            cx.follow(target.id, speed * self.charge_speed);
            if squared < self.target_radius_sq || cx.agent.navigation_done {
                let distance = squared.sqrt();
                state.away_pos = land_away(
                    cx,
                    6.0 + mount_distance - distance,
                    7.0 + mount_distance - distance,
                    7,
                    target.pos,
                );
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpearUseState {
    engage_time: i32,
    fleeing_time: i32,
    away_pos: Option<Vec3>,
    done: bool,
}

impl Default for SpearUseState {
    fn default() -> Self {
        Self {
            engage_time: -1,
            fleeing_time: -1,
            away_pos: None,
            done: false,
        }
    }
}

impl SpearUseState {
    pub const MAX_FLEEING_TIME: i32 = reduced_tick_delay(100);
    pub fn not_engaged_yet(&self) -> bool {
        self.engage_time < 0
    }
    pub fn engagement_ticks(&self) -> i32 {
        self.engage_time
    }
    pub fn fleeing_ticks(&self) -> i32 {
        self.fleeing_time
    }
    pub fn is_done(&self) -> bool {
        self.done
    }
    pub fn away_position(&self) -> Option<Vec3> {
        self.away_pos
    }
    pub fn start_engagement(&mut self, duration: i32) {
        self.engage_time = duration;
    }
    pub fn tick_and_check_engagement(&mut self) -> bool {
        if self.engage_time <= 0 {
            return false;
        }
        self.engage_time -= 1;
        self.engage_time == 0
    }
    pub fn begin_retreat(&mut self) {
        self.fleeing_time = 1;
        self.away_pos = None;
    }

    pub fn set_away_position(&mut self, pos: Option<Vec3>) {
        self.away_pos = pos;
    }

    pub fn tick_and_check_fleeing(&mut self) -> bool {
        if self.fleeing_time <= 0 {
            return false;
        }
        self.fleeing_time = self.fleeing_time.saturating_add(1);
        if self.fleeing_time > Self::MAX_FLEEING_TIME {
            self.done = true;
            return true;
        }
        false
    }
}
