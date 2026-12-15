use super::*;
use utility::look_at_entity;

pub fn melee_attack(cooldown: Tick, allowed: impl Fn(&Context<'_>) -> bool + 'static) -> OneShot {
    BehaviorBuilder::checked(
        "MeleeAttack",
        [
            LOOK.registered(),
            ATTACK.present(),
            ATTACK_COOLDOWN.absent(),
            VISIBLE.present(),
        ],
        move |c| {
            let Some(&target) = c.memory.get(ATTACK) else {
                return false;
            };
            if !allowed(c)
                || c.entity().holds_usable_non_melee_weapon
                || !c.world.melee_range(c.actor, target)
                || !c.visible(target)
            {
                return false;
            }
            look_at_entity(c.memory, target);
            c.emit(Command::SwingMainHand);
            c.emit(Command::MeleeHit(target));
            c.memory.set_with_expiry(ATTACK_COOLDOWN, true, cooldown);
            true
        },
    )
}
pub fn start_attacking(
    allowed: impl Fn(&Context<'_>) -> bool + 'static,
    find_target: impl Fn(&mut Context<'_>) -> Option<EntityId> + 'static,
) -> OneShot {
    BehaviorBuilder::checked(
        "StartAttacking",
        [ATTACK.absent(), CANT_REACH.registered()],
        move |c| {
            if !allowed(c) {
                return false;
            }
            let Some(target) = find_target(c).filter(|&id| c.world.can_attack(c.actor, id)) else {
                return false;
            };
            let reason = if c.world.entity(target).is_some_and(|e| e.kind == "player") {
                TargetReason::ClosestPlayer
            } else {
                TargetReason::ClosestEntity
            };
            match c.world.target_event(c.actor, Some(target), reason) {
                TargetDecision::Cancel => false,
                TargetDecision::Accept(target) => {
                    c.memory.set_or_erase(ATTACK, target);
                    if target.is_some() {
                        c.memory.erase(CANT_REACH);
                    }
                    true
                }
            }
        },
    )
}
pub fn stop_attacking_if_target_invalid(
    can_grow_tired: bool,
    stop_when: impl Fn(&Context<'_>, EntityId) -> bool + 'static,
    on_erased: impl Fn(&mut Context<'_>, EntityId) + 'static,
) -> OneShot {
    BehaviorBuilder::checked(
        "StopAttackingIfTargetInvalid",
        [ATTACK.present(), CANT_REACH.registered()],
        move |c| {
            let Some(&target) = c.memory.get(ATTACK) else {
                return false;
            };
            let entity = c.world.entity(target);
            let reason = if !c.world.can_attack(c.actor, target) {
                TargetReason::Invalid
            } else if can_grow_tired
                && c.memory
                    .get(CANT_REACH)
                    .is_some_and(|t| c.world.game_time().wrapping_sub(*t) > 200)
            {
                TargetReason::Forgot
            } else if !entity.as_ref().is_some_and(|e| e.alive) {
                TargetReason::Died
            } else if entity.is_some_and(|e| e.dimension != c.entity().dimension) {
                TargetReason::OtherLevel
            } else if stop_when(c, target) {
                TargetReason::Invalid
            } else {
                return true;
            };
            match c.world.target_event(c.actor, None, reason) {
                TargetDecision::Cancel => false,
                TargetDecision::Accept(Some(replacement)) => {
                    c.memory.set(ATTACK, replacement);
                    true
                }
                TargetDecision::Accept(None) => {
                    on_erased(c, target);
                    c.memory.erase(ATTACK);
                    true
                }
            }
        },
    )
}
pub fn stop_being_angry_if_target_dead() -> OneShot {
    BehaviorBuilder::checked("StopBeingAngryIfTargetDead", [ANGRY_AT.present()], |c| {
        if utility::living_entity_from_uuid_memory(c, ANGRY_AT)
            .and_then(|id| c.world.entity(id))
            .is_some_and(|e| {
                e.dead_or_dying && (e.kind != "player" || c.world.forgive_dead_players())
            })
        {
            c.memory.erase(ANGRY_AT);
        }
        true
    })
}
pub fn start_celebrating_if_target_dead(
    duration: Tick,
    dance: impl Fn(&Context<'_>, EntityId) -> bool + 'static,
) -> OneShot {
    BehaviorBuilder::checked(
        "StartCelebratingIfTargetDead",
        [
            ATTACK.present(),
            ANGRY_AT.registered(),
            CELEBRATE.absent(),
            DANCING.registered(),
        ],
        move |c| {
            let Some(&target) = c.memory.get(ATTACK) else {
                return false;
            };
            let Some(entity) = c.world.entity(target).filter(|e| e.dead_or_dying) else {
                return false;
            };
            if dance(c, target) {
                c.memory.set_with_expiry(DANCING, true, duration);
            }
            c.memory
                .set_with_expiry(CELEBRATE, entity.block(), duration);
            if entity.kind != "player" || c.world.forgive_dead_players() {
                c.memory.erase(ATTACK);
                c.memory.erase(ANGRY_AT);
            }
            true
        },
    )
}
pub fn back_up_if_too_close(distance: i32, speed: f32) -> OneShot {
    BehaviorBuilder::checked(
        "BackUpIfTooClose",
        [
            WALK.absent(),
            LOOK.registered(),
            ATTACK.present(),
            VISIBLE.present(),
        ],
        move |c| {
            let Some(&target) = c.memory.get(ATTACK) else {
                return false;
            };
            if !c.closer_than(target, f64::from(distance)) || !c.visible(target) {
                return false;
            }
            look_at_entity(c.memory, target);
            c.emit(Command::Strafe(-speed, 0.));
            c.emit(Command::SetYaw(c.entity().head_yaw));
            true
        },
    )
}
pub fn become_passive_if_memory_present<T: 'static>(
    pacifying: MemoryKey<T>,
    duration: Tick,
) -> OneShot {
    BehaviorBuilder::checked(
        "BecomePassiveIfMemoryPresent",
        [ATTACK.registered(), PACIFIED.absent(), pacifying.present()],
        move |c| {
            c.memory.set_with_expiry(PACIFIED, true, duration);
            c.memory.erase(ATTACK);
            true
        },
    )
}
