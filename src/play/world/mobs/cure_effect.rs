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
        let new = duration.map(|duration| crate::effects::Details {
            duration,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        });
        let old = mob.effects.get(kind);
        if old.is_none() && new.is_none() {
            return false;
        }
        let will_override = match (old, new) {
            (Some(current), Some(next)) => current.would_update(next),
            _ => new.is_none(),
        };
        self.mob_effect_override(mob, kind, new, || {
            let loaded = chunks.get(&mob.pose.chunk())?;
            Some(loaded.chunk.read().unwrap().clone())
        })
        // A non-overriding dose may still extend a weaker hidden layer.
        .is_some_and(|replace| replace || !will_override || new.is_none())
    }

    pub(in crate::play::world) fn mob_effect_override(
        &self,
        mob: &Mob,
        kind: crate::effects::Kind,
        new: Option<crate::effects::Details>,
        chunk: impl FnOnce() -> Option<Arc<ChunkData>>,
    ) -> Option<bool> {
        let old = mob.effects.get(kind);
        let will_override = match (old, new) {
            (Some(current), Some(next)) => current.would_update(next),
            _ => new.is_none(),
        };
        let Some(hook) = &self.cure_effect_events else {
            return Some(will_override);
        };
        let key = mob.pose.chunk();
        let owner = self.owner.upgrade().filter(|owner| owner.owns(key))?;
        let chunk = chunk().filter(|chunk| chunk.pos() == key)?;
        hook(events::CureEffectEvent {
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
        })
    }
}
