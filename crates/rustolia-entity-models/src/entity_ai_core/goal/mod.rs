//! Goal scheduling and concrete mob goals.
use super::world::Context;

mod attack;
mod interaction;
mod movement;
mod spear;
pub mod target;

pub use attack::*;
pub use interaction::*;
pub use movement::*;
pub use spear::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flag {
    Move,
    Look,
    Jump,
    Target,
}
impl Flag {
    const ALL: [Self; 4] = [Self::Move, Self::Look, Self::Jump, Self::Target];
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Flags(u8);

impl Flags {
    pub const NONE: Self = Self(0);
    pub const fn of(flag: Flag) -> Self {
        Self(1 << flag as u8)
    }
    pub const fn with(self, flag: Flag) -> Self {
        Self(self.0 | Self::of(flag).0)
    }
    pub const fn contains(self, flag: Flag) -> bool {
        self.intersects(Self::of(flag))
    }
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
    fn iter(self) -> impl Iterator<Item = Flag> {
        Flag::ALL
            .into_iter()
            .filter(move |flag| self.contains(*flag))
    }
}

pub const fn reduced_tick_delay(ticks: i32) -> i32 {
    ticks.div_euclid(2) + ticks.rem_euclid(2)
}

pub trait Goal {
    fn flags(&self) -> Flags {
        Flags::NONE
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool;
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.can_use(cx)
    }
    fn is_interruptible(&self) -> bool {
        true
    }
    fn requires_update_every_tick(&self) -> bool {
        false
    }
    fn start(&mut self, _cx: &mut Context<'_>) {}
    fn stop(&mut self, _cx: &mut Context<'_>) {}
    fn tick(&mut self, _cx: &mut Context<'_>) {}
    fn adjusted_tick_delay(&self, ticks: i32) -> i32 {
        if self.requires_update_every_tick() {
            ticks
        } else {
            reduced_tick_delay(ticks)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GoalId(u64);

pub struct WrappedGoal {
    goal: Box<dyn Goal>,
    priority: i32,
    running: bool,
    flags_override: Option<Flags>,
}

impl WrappedGoal {
    pub fn new(priority: i32, goal: impl Goal + 'static) -> Self {
        Self {
            goal: Box::new(goal),
            priority,
            running: false,
            flags_override: None,
        }
    }
    pub fn priority(&self) -> i32 {
        self.priority
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn goal(&self) -> &dyn Goal {
        &*self.goal
    }
    pub fn set_flags(&mut self, flags: Flags) {
        self.flags_override = Some(flags);
    }
    pub fn can_be_replaced_by(&self, candidate: &Self) -> bool {
        self.goal.is_interruptible() && candidate.priority < self.priority
    }
    pub fn start(&mut self, cx: &mut Context<'_>) {
        if !self.running {
            self.running = true;
            self.goal.start(cx);
        }
    }
    pub fn stop(&mut self, cx: &mut Context<'_>) {
        if self.running {
            self.running = false;
            self.goal.stop(cx);
        }
    }
}

impl Goal for WrappedGoal {
    fn flags(&self) -> Flags {
        self.flags_override.unwrap_or_else(|| self.goal.flags())
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.goal.can_use(cx)
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.goal.can_continue_to_use(cx)
    }
    fn is_interruptible(&self) -> bool {
        self.goal.is_interruptible()
    }
    fn requires_update_every_tick(&self) -> bool {
        self.goal.requires_update_every_tick()
    }
    fn adjusted_tick_delay(&self, ticks: i32) -> i32 {
        self.goal.adjusted_tick_delay(ticks)
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        WrappedGoal::start(self, cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        WrappedGoal::stop(self, cx);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        self.goal.tick(cx);
    }
}

#[derive(Default)]
pub struct GoalSelector {
    goals: Vec<(GoalId, WrappedGoal)>,
    locked: [Option<GoalId>; 4],
    disabled: Flags,
    next_id: u64,
    inactive_ticks: u8,
}

impl GoalSelector {
    pub const NEW_GOAL_RATE: u8 = 3;

    pub fn add_goal(&mut self, priority: i32, goal: impl Goal + 'static) -> GoalId {
        let id = GoalId(self.next_id);
        self.next_id = self.next_id.checked_add(1).expect("goal IDs exhausted");
        self.goals.push((id, WrappedGoal::new(priority, goal)));
        id
    }

    pub fn remove_goal(&mut self, id: GoalId, cx: &mut Context<'_>) -> bool {
        let mut removed = false;
        self.remove_matching(cx, |candidate, _| {
            removed |= candidate == id;
            candidate == id
        });
        removed
    }

    pub fn remove_matching(
        &mut self,
        cx: &mut Context<'_>,
        mut remove: impl FnMut(GoalId, &dyn Goal) -> bool,
    ) {
        self.goals.retain_mut(|(id, goal)| {
            if remove(*id, goal.goal()) {
                goal.stop(cx);
                false
            } else {
                true
            }
        });
    }

    pub fn available_goals(&self) -> impl Iterator<Item = (GoalId, &WrappedGoal)> {
        self.goals.iter().map(|(id, goal)| (*id, goal))
    }

    pub fn has_tasks(&self) -> bool {
        self.goals.iter().any(|(_, goal)| goal.running)
    }

    pub fn inactive_tick(&mut self) -> bool {
        self.inactive_ticks = (self.inactive_ticks + 1) % Self::NEW_GOAL_RATE;
        self.inactive_ticks == 0
    }

    pub fn set_control_flag(&mut self, flag: Flag, enabled: bool) {
        if enabled {
            self.disabled.0 &= !Flags::of(flag).0;
        } else {
            self.disabled = self.disabled.with(flag);
        }
    }
    pub fn disable_control_flag(&mut self, flag: Flag) {
        self.set_control_flag(flag, false);
    }
    pub fn enable_control_flag(&mut self, flag: Flag) {
        self.set_control_flag(flag, true);
    }
    pub fn disabled_flags(&self) -> Flags {
        self.disabled
    }

    pub fn tick(&mut self, cx: &mut Context<'_>) {
        for (_, goal) in &mut self.goals {
            if goal.running
                && (goal.flags().intersects(self.disabled) || !goal.can_continue_to_use(cx))
            {
                goal.stop(cx);
            }
        }
        for lock in &mut self.locked {
            if lock.is_some_and(|id| {
                !self
                    .goals
                    .iter()
                    .any(|(key, goal)| *key == id && goal.running)
            }) {
                *lock = None;
            }
        }
        for index in 0..self.goals.len() {
            let (id, candidate) = &self.goals[index];
            let id = *id;
            let flags = candidate.flags();
            if candidate.running
                || flags.intersects(self.disabled)
                || !flags.iter().all(|flag| {
                    self.locked[flag as usize]
                        .and_then(|id| self.goals.iter().find(|(key, _)| *key == id))
                        .map_or(candidate.priority < i32::MAX, |(_, current)| {
                            current.can_be_replaced_by(candidate)
                        })
                })
                || !self.goals[index].1.can_use(cx)
            {
                continue;
            }

            for flag in self.goals[index].1.flags().iter() {
                let lock = &mut self.locked[flag as usize];
                if let Some((_, current)) =
                    lock.and_then(|id| self.goals.iter_mut().find(|(key, _)| *key == id))
                {
                    current.stop(cx);
                }
                *lock = Some(id);
            }
            self.goals[index].1.start(cx);
        }
        self.tick_running_goals(cx, true);
    }

    pub fn tick_running_goals(&mut self, cx: &mut Context<'_>, force: bool) {
        for (_, wrapped) in &mut self.goals {
            if wrapped.running && (force || wrapped.requires_update_every_tick()) {
                wrapped.tick(cx);
            }
        }
    }
}
