use super::super::world::{Context, Effect, EntityId, Item, TargetReason};
use super::{Flag, Flags, Goal, reduced_tick_delay};

pub struct LeapAtTargetGoal {
    yd: f64,
    target: Option<EntityId>,
}

impl LeapAtTargetGoal {
    pub fn new(yd: f32) -> Self {
        Self {
            yd: yd.into(),
            target: None,
        }
    }
}

impl Goal for LeapAtTargetGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Move).with(Flag::Jump)
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        self.target = None;
        if !cx.agent.on_ground || cx.agent.body.controlling_passenger.is_some() {
            return false;
        }
        let Some(target) = cx.attack_target() else {
            return false;
        };
        if !(4.0..=16.0).contains(&cx.agent.body.distance_sq(&target))
            || cx.random.bounded(reduced_tick_delay(5) as u32) != 0
        {
            return false;
        }
        self.target = Some(target.id);
        true
    }
    fn can_continue_to_use(&mut self, cx: &mut Context<'_>) -> bool {
        !cx.agent.on_ground
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        let Some(target) = cx.entity(self.target) else {
            return;
        };
        let mut dx = target.pos[0] - cx.agent.body.pos[0];
        let mut dz = target.pos[2] - cx.agent.body.pos[2];
        let squared = dx * dx + dz * dz;
        if squared > 1e-7 {
            let [vx, _, vz] = cx.world.velocity(&cx.agent.body);
            let distance = squared.sqrt();
            dx = dx / distance * 0.4 + vx * 0.2;
            dz = dz / distance * 0.4 + vz * 0.2;
        }
        cx.effect(Effect::SetVelocity([dx, self.yd, dz]));
    }
    fn stop(&mut self, _: &mut Context<'_>) {
        self.target = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CrossbowState {
    Uncharged,
    Charging(u32),
    Charged(u32),
    Ready,
}

pub struct RangedCrossbowAttackGoal {
    speed: f64,
    range_sq: f64,
    state: CrossbowState,
    off_hand: bool,
    visible_ticks: u8,
    path_delay: u32,
}

impl RangedCrossbowAttackGoal {
    pub fn new(speed: f64, range: f32) -> Self {
        Self {
            speed,
            range_sq: f64::from(range * range),
            state: CrossbowState::Uncharged,
            off_hand: false,
            visible_ticks: 0,
            path_delay: 0,
        }
    }
    fn equipped(cx: &Context<'_>) -> Option<bool> {
        let crossbow = |item: &Item| matches!(item.id.as_str(), "crossbow" | "minecraft:crossbow");
        if crossbow(&cx.agent.body.main_hand) {
            Some(false)
        } else {
            crossbow(&cx.agent.body.off_hand).then_some(true)
        }
    }
    fn reset(&mut self, cx: &mut Context<'_>) {
        if matches!(self.state, CrossbowState::Charging(_)) {
            cx.effect(Effect::ChargeCrossbow {
                off_hand: self.off_hand,
                active: false,
            });
        }
        self.state = CrossbowState::Uncharged;
        self.visible_ticks = 0;
        self.path_delay = 0;
    }
}

impl Goal for RangedCrossbowAttackGoal {
    fn flags(&self) -> Flags {
        Flags::of(Flag::Move).with(Flag::Look)
    }
    fn requires_update_every_tick(&self) -> bool {
        true
    }
    fn can_use(&mut self, cx: &mut Context<'_>) -> bool {
        cx.attack_target().is_some() && Self::equipped(cx).is_some()
    }
    fn start(&mut self, cx: &mut Context<'_>) {
        self.reset(cx);
    }
    fn stop(&mut self, cx: &mut Context<'_>) {
        self.reset(cx);
        cx.effect(Effect::Aggressive(false));
        cx.set_target(None, TargetReason::ForgetTarget);
        cx.effect(Effect::StopNavigation);
    }
    fn tick(&mut self, cx: &mut Context<'_>) {
        let (Some(target), Some(off_hand)) = (cx.attack_target(), Self::equipped(cx)) else {
            return;
        };
        if self.off_hand != off_hand {
            self.reset(cx);
            self.off_hand = off_hand;
        }
        let visible = cx.world.line_of_sight(&cx.agent.body, &target);
        self.visible_ticks = if visible {
            self.visible_ticks.saturating_add(1)
        } else {
            0
        };
        let chase = (cx.agent.body.distance_sq(&target) > self.range_sq || self.visible_ticks < 5)
            && !matches!(self.state, CrossbowState::Charged(_));
        if chase {
            self.path_delay = self.path_delay.saturating_sub(1);
            if self.path_delay == 0 {
                let speed = if self.state == CrossbowState::Uncharged {
                    self.speed
                } else {
                    self.speed * 0.5
                };
                cx.follow(target.id, speed);
                self.path_delay = 20 + cx.random.bounded(21);
            }
        } else {
            self.path_delay = 0;
            cx.effect(Effect::StopNavigation);
        }
        cx.look(target.id, 30., 30.);
        self.state = match self.state {
            CrossbowState::Uncharged if !chase => {
                let item = if off_hand {
                    &cx.agent.body.off_hand
                } else {
                    &cx.agent.body.main_hand
                };
                let duration = cx.world.crossbow_charge_ticks(item).max(1);
                cx.effect(Effect::ChargeCrossbow {
                    off_hand,
                    active: true,
                });
                CrossbowState::Charging(duration)
            }
            CrossbowState::Charging(_) if !cx.agent.using_item => {
                cx.effect(Effect::ChargeCrossbow {
                    off_hand,
                    active: false,
                });
                CrossbowState::Uncharged
            }
            CrossbowState::Charging(1) => {
                cx.effect(Effect::LoadCrossbow { off_hand });
                CrossbowState::Charged(20 + cx.random.bounded(20))
            }
            CrossbowState::Charging(left) => CrossbowState::Charging(left - 1),
            CrossbowState::Charged(1) => CrossbowState::Ready,
            CrossbowState::Charged(left) => CrossbowState::Charged(left - 1),
            CrossbowState::Ready if visible => {
                cx.effect(Effect::FireCrossbow {
                    target: target.id,
                    off_hand,
                    speed: 1.6,
                });
                CrossbowState::Uncharged
            }
            state => state,
        };
    }
}
