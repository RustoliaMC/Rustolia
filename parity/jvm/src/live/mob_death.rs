use super::{FRAME, Frame, ScopedFrame, live_access};
use crate::commands::{Dispatch, mob_death_exchange};
use rustolia::play::{MobDeathDecision, MobDeathEvents};
use rustolia::registry::RegistrySnapshot;
use std::sync::Arc;

pub(crate) fn provider(dispatch: Dispatch) -> MobDeathEvents {
    Arc::new(move |event| {
        let live = live_access()?;
        let frame = Frame::local(&live, &event.owner, event.chunk)?;
        let mut input = Vec::new();
        input.extend(event.entity.to_be_bytes());
        input.extend(event.uuid);
        input.extend(event.attacker.unwrap_or(0).to_be_bytes());
        input.extend(event.projectile.unwrap_or(0).to_be_bytes());
        input.extend(event.experience.to_be_bytes());
        input.extend(u16::try_from(event.damage_type.len()).ok()?.to_be_bytes());
        input.extend(event.damage_type.as_bytes());
        input.extend(u16::try_from(event.drops.len()).ok()?.to_be_bytes());
        for item in event.drops {
            rustolia::menu::write_stack(&mut input, &live.registry, Some(item)).ok()?;
        }
        FRAME.set(Some(frame));
        let _frame = ScopedFrame;
        let reply = mob_death_exchange(dispatch, input)?;
        decode(&live.registry, &reply)
    })
}

pub(crate) fn decode(registry: &RegistrySnapshot, reply: &[u8]) -> Option<MobDeathDecision> {
    match reply {
        [1, health @ ..] => Some(MobDeathDecision::Revive(f64::from_be_bytes(
            health.try_into().ok()?,
        ))),
        [2, header @ ..] => {
            let (header, stacks) = header.split_at_checked(6)?;
            let (experience, count) = header.split_at(4);
            let experience = i32::from_be_bytes(experience.try_into().ok()?);
            let count = usize::from(u16::from_be_bytes(count.try_into().ok()?));
            if count > stacks.len() / 2 {
                return None;
            }
            let items = rustolia::menu::read_plugin_stacks(stacks, count, registry).ok()?;
            Some(MobDeathDecision::Drop {
                items: items.into_iter().flatten().collect(),
                experience,
            })
        }
        _ => None,
    }
}
