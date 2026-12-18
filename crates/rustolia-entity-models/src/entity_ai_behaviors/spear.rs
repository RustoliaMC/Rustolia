//! The spear approach, charge, and retreat lifecycle.

use super::*;
use utility::look_at_entity;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpearStatus {
    Approach,
    Charging,
    Retreat,
}
pub const SPEAR_STATUS: MemoryKey<SpearStatus> = MemoryKey::new("spear_status");
pub const ENGAGE_TIME: MemoryKey<i32> = MemoryKey::new("spear_engage_time");
pub const CHARGE_POSITION: MemoryKey<Vec3> = MemoryKey::new("spear_charge_position");
pub const FLEEING_TIME: MemoryKey<i32> = MemoryKey::new("spear_fleeing_time");
pub const FLEEING_POSITION: MemoryKey<Vec3> = MemoryKey::new("spear_fleeing_position");

fn target(c: &Context<'_>) -> Option<EntityId> {
    c.entity().kinetic_use_duration?;
    c.memory
        .get(ATTACK)
        .copied()
        .filter(|&id| c.world.entity(id).is_some())
}
fn speed(c: &Context<'_>, configured: f64) -> f64 {
    let root = c.entity().root_vehicle.unwrap_or(c.actor);
    c.world
        .entity(root)
        .map_or(1., |e| f64::from(e.charge_speed))
        * configured
}

struct Approach {
    speed: f64,
    range_sq: f64,
}
impl BehaviorHooks for Approach {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        target(c).is_some() && !c.entity().using_item
    }
    fn start(&mut self, c: &mut Context<'_>) {
        c.emit(Command::Aggressive(true));
        c.memory.set(SPEAR_STATUS, SpearStatus::Approach);
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        target(c).is_some_and(|id| c.distance_squared(id) > self.range_sq)
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(id) = target(c) {
            look_at_entity(c.memory, id);
            c.emit(Command::NavigateEntity(id, speed(c, self.speed)));
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.emit(Command::StopNavigation);
        c.memory.set(SPEAR_STATUS, SpearStatus::Charging);
    }
}
pub fn spear_approach(speed: f64, range: f32) -> impl BehaviorControl {
    Behavior::new(
        "SpearApproach",
        [SPEAR_STATUS.absent()],
        DEFAULT_DURATION,
        Approach {
            speed,
            range_sq: f64::from(range * range),
        },
    )
    .without_timeout()
}

struct Attack {
    charge_speed: f64,
    reposition_speed: f64,
    range_sq: f64,
}
impl BehaviorHooks for Attack {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        c.memory.get(SPEAR_STATUS) == Some(&SpearStatus::Charging)
            && target(c).is_some()
            && !c.entity().using_item
    }
    fn start(&mut self, c: &mut Context<'_>) {
        c.emit(Command::Aggressive(true));
        c.memory
            .set(ENGAGE_TIME, c.entity().kinetic_use_duration.unwrap_or(0));
        c.memory.erase(CHARGE_POSITION);
        c.emit(Command::StartUsingMainHand);
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        c.memory.get(ENGAGE_TIME).is_some_and(|&t| t > 0) && target(c).is_some()
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        let Some(id) = target(c) else { return };
        let Some(entity) = c.world.entity(id) else {
            return;
        };
        let distance_sq = c.distance_squared(id);
        let mount = if c.entity().vehicle.is_some() { 2. } else { 0. };
        let time = c.memory.get(ENGAGE_TIME).copied().unwrap_or(0);
        look_at_entity(c.memory, id);
        c.memory.set(ENGAGE_TIME, time.saturating_sub(1));
        if let Some(&away) = c.memory.get(CHARGE_POSITION) {
            c.emit(Command::NavigatePosition(
                away,
                speed(c, self.reposition_speed),
            ));
            if c.world.navigation_done(c.actor) {
                c.memory.erase(CHARGE_POSITION);
            }
        } else {
            c.emit(Command::NavigateEntity(id, speed(c, self.charge_speed)));
            if distance_sq < self.range_sq || c.world.navigation_done(c.actor) {
                let distance = distance_sq.sqrt();
                let away = c.random_position(RandomPosition::Away {
                    min: 6. + mount - distance,
                    max: 7. + mount - distance,
                    vertical: 7,
                    target: entity.position,
                });
                c.memory.set_or_erase(CHARGE_POSITION, away);
            }
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.emit(Command::StopNavigation);
        c.emit(Command::StopUsingItem);
        c.memory.erase(CHARGE_POSITION);
        c.memory.erase(ENGAGE_TIME);
        c.memory.set(SPEAR_STATUS, SpearStatus::Retreat);
    }
}
pub fn spear_attack(charge_speed: f64, reposition_speed: f64, radius: f32) -> impl BehaviorControl {
    Behavior::new(
        "SpearAttack",
        [SPEAR_STATUS.present()],
        DEFAULT_DURATION,
        Attack {
            charge_speed,
            reposition_speed,
            range_sq: f64::from(radius * radius),
        },
    )
    .without_timeout()
}

struct Retreat(f64);
impl BehaviorHooks for Retreat {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        let Some(id) = target(c) else { return false };
        if c.entity().using_item || c.memory.get(SPEAR_STATUS) != Some(&SpearStatus::Retreat) {
            return false;
        }
        let Some(entity) = c.world.entity(id) else {
            return false;
        };
        let mount = if c.entity().vehicle.is_some() { 2. } else { 0. };
        let distance = c.distance_squared(id).sqrt();
        let Some(away) = c.random_position(RandomPosition::Away {
            min: (9. + mount - distance).max(0.),
            max: (11. + mount - distance).max(1.),
            vertical: 7,
            target: entity.position,
        }) else {
            return false;
        };
        c.memory.set(FLEEING_POSITION, away);
        true
    }
    fn start(&mut self, c: &mut Context<'_>) {
        c.emit(Command::Aggressive(true));
        c.memory.set(FLEEING_TIME, 0);
    }
    fn can_continue(&mut self, c: &mut Context<'_>) -> bool {
        c.memory.get(FLEEING_TIME).is_some_and(|&t| t < 100)
            && c.memory.has(FLEEING_POSITION)
            && !c.world.navigation_done(c.actor)
            && target(c).is_some()
    }
    fn tick(&mut self, c: &mut Context<'_>) {
        if let Some(id) = target(c) {
            look_at_entity(c.memory, id);
            c.memory.set(
                FLEEING_TIME,
                c.memory
                    .get(FLEEING_TIME)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1),
            );
            if let Some(&away) = c.memory.get(FLEEING_POSITION) {
                c.emit(Command::NavigatePosition(away, speed(c, self.0)));
            }
        }
    }
    fn stop(&mut self, c: &mut Context<'_>) {
        c.emit(Command::StopNavigation);
        c.emit(Command::Aggressive(false));
        c.emit(Command::StopUsingItem);
        c.memory.erase(FLEEING_TIME);
        c.memory.erase(FLEEING_POSITION);
        c.memory.erase(SPEAR_STATUS);
    }
}
pub fn spear_retreat(speed: f64) -> impl BehaviorControl {
    Behavior::new(
        "SpearRetreat",
        [SPEAR_STATUS.present()],
        IntRange::fixed(100),
        Retreat(speed),
    )
}
