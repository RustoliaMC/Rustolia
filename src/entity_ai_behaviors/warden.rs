//! Warden-specific behavior controls.

use super::*;

struct ForceUnmount;
impl BehaviorHooks for ForceUnmount {
    fn check_start(&mut self, c: &mut Context<'_>) -> bool {
        c.entity().vehicle.is_some()
    }
    fn start(&mut self, c: &mut Context<'_>) {
        c.emit(Command::UnRide);
    }
}
pub fn force_unmount() -> impl BehaviorControl {
    Behavior::new("ForceUnmount", [], DEFAULT_DURATION, ForceUnmount)
}
pub fn set_warden_look_target() -> OneShot {
    BehaviorBuilder::checked(
        "SetWardenLookTarget",
        [
            LOOK.registered(),
            DISTURBANCE.registered(),
            ROAR_TARGET.registered(),
            ATTACK.absent(),
        ],
        |c| {
            let target = c
                .memory
                .get(ROAR_TARGET)
                .and_then(|&id| c.world.entity(id))
                .map(|e| e.block())
                .or_else(|| c.memory.get(DISTURBANCE).copied());
            let Some(target) = target else { return false };
            c.memory.set(LOOK, target.into());
            true
        },
    )
}
