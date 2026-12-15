use super::*;

impl Simulation {
    /// Weakness removal, conversion Strength and post-conversion Nausea
    /// are independent. Cancelling an effect never cancels the conversion.
    pub(super) fn cure_effect(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        kind: crate::effects::Kind,
        duration: Option<i32>,
    ) -> bool {
        let old = mob.effects.get(kind);
        if old.is_none() && duration.is_none() {
            return false;
        }
        let Some(hook) = &self.cure_effect_events else {
            return true;
        };
        let key = mob.pose.chunk();
        let Some(owner) = self.owner.upgrade().filter(|owner| owner.owns(key)) else {
            return false;
        };
        let Some(loaded) = chunks.get(&key) else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let new = duration.map(|duration| crate::effects::Details {
            duration,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        });
        let will_override = match (old, new) {
            (Some(current), Some(next)) => current.would_update(next),
            _ => new.is_none(),
        };
        let result = hook(events::CureEffectEvent {
            entity: mob.id,
            mob: events::HitMob {
                uuid: mob.uuid,
                kind: mob.kind.id(),
                pose: mob.pose,
                health: mob.health,
            },
            kind,
            old: old.cloned(),
            new,
            will_override,
            chunk,
            owner,
        });
        // A non-overriding dose may still extend a weaker hidden layer.
        result.is_some_and(|replace| replace || !will_override || new.is_none())
    }
}
