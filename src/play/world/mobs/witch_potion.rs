use super::*;
use crate::play::{HitMob, WitchAction, WitchEvent};
use crate::player_data::Item;

impl Simulation {
    /// Keep the listener's entire component patch, including a custom-only
    /// potion or the empty potion prototype. None is a veto.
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
        let mut replacement = callback(WitchEvent {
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
        // ThrowableItemProjectile.setItem takes one copy of the approved stack.
        if action == WitchAction::Throw && replacement.count > 1 {
            replacement.count = 1;
        }
        crate::menu::metadata(&self.registry, &replacement).ok()?;
        Some(replacement)
    }
}

#[test]
fn owner_callback_accepts_edited_stacks_and_distinguishes_empty_contents_from_veto() -> io::Result<()> {
    let settings = PlaySettings {
        witch_events: Some(Arc::new(|event| {
            if event.potion.custom_name().as_deref() == Some("Veto") {
                return None;
            }
            let mut replacement = Item::new(&event.potion.id, 1).ok()?;
            replacement.set_custom_name(Some("Edited")).ok()?;
            if event.action == WitchAction::Throw {
                replacement.count = 2;
            }
            if event.action != WitchAction::Consume {
                let contents = crate::consumption::drink::Bottle {
                    effects: vec![crate::effects::Instance::visible(crate::effects::Kind::Speed, 90, 1)],
                    color: Some(0x334455),
                    ..Default::default()
                };
                replacement.set_use_component(crate::brewing::CONTENTS, contents.fields());
            }
            Some(replacement)
        })),
        ..Default::default()
    };
    thrown::projectile_region_with(
        settings,
        |_| Ok(()),
        |sim, chunks, _, _| {
            let witch = sim.spawn(Kind::Witch, [40.5, 70., 40.5], false)?;
            for action in [WitchAction::Ready, WitchAction::Consume, WitchAction::Throw] {
                let throwing = action == WitchAction::Throw;
                let target = throwing.then_some((42, None));
                let mut input = Item::new(if throwing { "splash_potion" } else { "potion" }, 1)?;
                input.set_potion("healing", &sim.registry)?;
                let result = sim
                    .witch_potion(chunks, &witch, action, target.clone(), &input)
                    .unwrap();
                assert_eq!(result.custom_name().as_deref(), Some("Edited"));
                assert_eq!(result.count, 1);
                let potion = crate::consumption::drink::Bottle::from_item(&result).unwrap();
                assert!(potion.base.is_none());
                assert_eq!(potion.effects.is_empty(), action == WitchAction::Consume);
                input.set_custom_name(Some("Veto"))?;
                assert!(sim.witch_potion(chunks, &witch, action, target, &input).is_none());
            }
            Ok(())
        },
    )
}
