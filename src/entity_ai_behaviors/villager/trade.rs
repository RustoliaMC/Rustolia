use std::collections::BTreeSet;

use super::*;
use utility::{lock_gaze_and_walk_to_each_other, look_at_entity, target_is_valid, throw_item};

struct FollowTrader(f32);
impl BehaviorHooks for FollowTrader {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        let body = c.entity();
        body.alive
            && !body.in_water
            && !body.hurt_recently
            && body
                .trading_player
                .is_some_and(|id| c.distance_squared(id) <= 16.)
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.check_start(c)
    }
    fn start(&mut self, c: &mut Context<'_>) {
        self.tick(c);
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(id) = c.entity().trading_player {
            c.memory.set(
                WALK,
                WalkTarget::new(EntityTracker::new(id, false), self.0, 2),
            );
            look_at_entity(c.memory, id);
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.erase(WALK);
        c.memory.erase(LOOK);
    }
}
pub fn look_and_follow_trading_player_sink(speed: f32) -> impl BehaviorControl {
    Behavior::new(
        "LookAndFollowTradingPlayerSink",
        [WALK.registered(), LOOK.registered()],
        IntRange::fixed(i32::MAX),
        FollowTrader(speed),
    )
    .without_timeout()
}

#[derive(Default)]
struct ShowTrades {
    player_item: Option<Option<&'static str>>,
    display: Vec<ItemStack>,
    cycle: i32,
    index: usize,
    look_time: i32,
}
impl ShowTrades {
    fn show(c: &mut Context<'_>, item: Option<ItemStack>) {
        let drop_chance = if item.is_some() { 0. } else { 0.085 };
        c.emit(Command::ShowMainHand(item));
        c.emit(Command::MainHandDropChance(drop_chance));
    }
}
impl BehaviorHooks for ShowTrades {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        let body = c.entity();
        body.alive
            && !body.baby
            && c.memory.get(INTERACTION).is_some_and(|&id| {
                c.world
                    .entity(id)
                    .is_some_and(|target| target.kind == "player" && target.alive)
                    && c.distance_squared(id) <= 17.
            })
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.check_start(c) && self.look_time > 0
    }
    fn start(&mut self, c: &mut Context<'_>) {
        if let Some(&target) = c.memory.get(INTERACTION) {
            look_at_entity(c.memory, target);
        }
        self.cycle = 0;
        self.index = 0;
        self.look_time = 40;
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        let Some(&target) = c.memory.get(INTERACTION) else {
            return;
        };
        look_at_entity(c.memory, target);
        let item = c
            .world
            .entity(target)
            .and_then(|e| e.main_hand)
            .filter(|s| s.count > 0)
            .map(|s| s.item);
        if self.player_item != Some(item) {
            self.player_item = Some(item);
            self.display.clear();
            if let Some(item) = item {
                self.display.extend(
                    c.world
                        .offers(c.actor)
                        .into_iter()
                        .filter(|offer| {
                            !offer.out_of_stock
                                && (offer.cost_a == item || offer.cost_b == Some(item))
                        })
                        .map(|offer| offer.result),
                );
                if let Some(first) = self.display.first() {
                    self.look_time = 900;
                    Self::show(c, Some(first.clone()));
                }
            }
        }
        if self.display.is_empty() {
            Self::show(c, None);
            self.look_time = self.look_time.min(40);
        } else if self.display.len() >= 2 {
            self.cycle += 1;
            if self.cycle >= 40 {
                self.cycle = 0;
                self.index = (self.index + 1) % self.display.len();
                Self::show(c, Some(self.display[self.index].clone()));
            }
        }
        self.look_time -= 1;
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.erase(INTERACTION);
        Self::show(c, None);
        self.player_item = None;
    }
}
pub fn show_trades_to_player(duration: IntRange) -> impl BehaviorControl {
    Behavior::new(
        "ShowTradesToPlayer",
        [INTERACTION.present()],
        duration,
        ShowTrades::default(),
    )
}

#[derive(Default)]
struct Trade {
    items: BTreeSet<&'static str>,
}
impl Trade {
    fn throw_half_stack(c: &mut Context<'_>, target: Vec3, predicate: impl Fn(&ItemStack) -> bool) {
        for (index, stack) in c.world.inventory(c.actor).iter().enumerate() {
            if stack.count == 0 || !predicate(stack) {
                continue;
            }
            let n = if stack.count > stack.max_stack / 2 {
                stack.count / 2
            } else {
                stack.count.saturating_sub(24)
            };
            if n > 0 {
                if let Some(gift) = c.world.split_inventory_stack(c.actor, index, n) {
                    throw_item(c, gift, target);
                }
                break;
            }
        }
    }
}
impl BehaviorHooks for Trade {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        target_is_valid(c, INTERACTION, "villager")
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        self.check_start(c)
    }
    fn start(&mut self, c: &mut Context<'_>) {
        let Some(&target) = c.memory.get(INTERACTION) else {
            return;
        };
        lock_gaze_and_walk_to_each_other(c, target, 0.5, 2);
        let self_items = c.world.requested_items(c.actor);
        self.items = c
            .world
            .requested_items(target)
            .into_iter()
            .filter(|item| !self_items.contains(item))
            .collect();
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        let Some(&id) = c.memory.get(INTERACTION) else {
            return;
        };
        if c.distance_squared(id) > 5. {
            return;
        }
        let Some(target) = c.world.entity(id) else {
            return;
        };
        lock_gaze_and_walk_to_each_other(c, id, 0.5, 2);
        c.emit(Command::Gossip(id, c.timestamp));
        let body = c.entity();
        let farmer = body.profession == "farmer";
        if body.excess_food && (farmer || target.wants_food) {
            Self::throw_half_stack(c, target.position, |s| s.villager_food);
        }
        if farmer
            && c.world
                .inventory(c.actor)
                .iter()
                .filter(|s| s.item == "wheat")
                .map(|s| u64::from(s.count))
                .sum::<u64>()
                > 32
        {
            Self::throw_half_stack(c, target.position, |s| s.item == "wheat");
        }
        if !self.items.is_empty() {
            Self::throw_half_stack(c, target.position, |s| self.items.contains(s.item));
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.memory.erase(INTERACTION);
    }
}
pub fn trade_with_villager() -> impl BehaviorControl {
    Behavior::new(
        "TradeWithVillager",
        [INTERACTION.present(), VISIBLE.present()],
        DEFAULT_DURATION,
        Trade::default(),
    )
}
