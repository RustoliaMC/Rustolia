use super::*;
use crate::play::{HitMob, WitchAction, WitchEvent};
use crate::player_data::Item;

impl Simulation {
    /// Only the registered potion contents may change. No item is inserted
    /// into an inventory by this callback.
    pub(super) fn witch_potion(
        &self,
        chunks: &Chunks,
        source: &Mob,
        action: WitchAction,
        target: Option<(i32, Option<HitMob>)>,
        stack: &Item,
    ) -> Option<Item> {
        let Some(callback) = &self.witch_events else {
            return Some(stack.clone());
        };
        let owner = self.owner.upgrade()?;
        let key = source.pose.chunk();
        if source.kind != Kind::Witch
            || !owner.owns(key)
            || target.is_some() != (action == WitchAction::Throw)
            || target.as_ref().is_some_and(|(_, other)| {
                other.as_ref().is_some_and(|m| !owner.owns(m.pose.chunk()))
            })
        {
            return None;
        }
        let chunk = chunks.get(&key)?.chunk.read().unwrap().clone();
        let replacement = callback(WitchEvent {
            entity: source.id,
            mob: HitMob {
                uuid: source.uuid,
                pose: source.pose,
                kind: source.kind.id(),
                health: source.health,
            },
            action,
            target,
            potion: stack.clone(),
            chunk,
            owner,
        })?;
        if replacement == *stack {
            return Some(replacement);
        }
        let mut expected = stack.clone();
        expected
            .set_potion(&replacement.potion()?, &self.registry)
            .ok()?;
        (replacement == expected).then_some(expected)
    }
}
