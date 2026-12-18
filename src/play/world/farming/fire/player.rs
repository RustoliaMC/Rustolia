//! FlintAndSteelItem and FireChargeItem. Ignite is a player event before
//! the sound and placement. A placement veto discards the staged edit.
use super::super::actions::Decision;
use super::*;

mod copied;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::play) enum Ignition {
    Denied,
    Cancelled,
    Reverted,
    Lit { pos: Pos, pitch: f32 },
}

impl World {
    pub(in crate::play) fn ignite(
        &self,
        view: &View,
        expected: BlockState,
        actor: &roster::Slot,
        face: usize,
        placement: BlockPlacement,
    ) -> io::Result<Ignition> {
        let charge = match placement.item.id.as_str() {
            "minecraft:fire_charge" => true,
            "minecraft:flint_and_steel" => false,
            _ => return Ok(Ignition::Denied),
        };
        let clicked = placement.against;
        let center = view.center;
        // A tick callback may reenter gameplay. This path waits on the
        // region while holding save stripes, so admit only off-owner calls.
        if TickWorld::is_worker()
            || face >= 6
            || !visible(center, cell(clicked))
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || actor.dimension() != self.dimension()
        {
            return Ok(Ignition::Denied);
        }
        if self.copied() && !self.in_place_java() {
            return copied::ignite(self, view, expected, actor, face, placement, charge);
        }
        let uuid = actor.profile_id;
        let id = actor.id;
        let player = actor.name.clone();
        let protection = self.spawn_protection.clone();
        let handler = self.events.clone();
        let owner = self.live.clone();
        let effects = self.effects.clone();
        let entity = actor.entity_handle();
        let create = self.portal_create_events.clone();
        // A vertical frame may span up to three chunks but its axis is
        // unknown until the owner reads it. Reserve both candidate strips.
        let at = cell(offset(clicked, face));
        let columns = grid(center)
            .filter(|key| key.x == at.x || key.z == at.z)
            .collect();
        self.apply_player_patch(center, columns, Ignition::Denied, move |patch, chunks| {
            let deny = || Ok(Decision::Return(Ignition::Denied));
            let allowed = |pos| {
                visible(center, cell(pos))
                    && protection.as_ref().is_none_or(|p| !p.applies(pos, uuid))
                    && !patch.writing.contains(&cell(pos))
            };
            if entity.attached_chunk() != Some(center)
                || !allowed(clicked)
                || patch.block(clicked).as_ref() != Some(&expected)
            {
                return deny();
            }
            let Some((pos, new, frame)) = light::candidate(patch, clicked, face) else {
                return deny();
            };
            if !allowed(pos)
                || frame
                    .is_some_and(|frame| !portal::writable(patch, frame, center, &owner, allowed))
            {
                return deny();
            }
            if !matches!(
                events::dispatch(patch, clicked, pos, FireAction::Player { uuid, charge }),
                FireReply::Allow
            ) {
                return Ok(Decision::Return(Ignition::Cancelled));
            }
            let (sound, pitch) = ignition_sound(patch.registry, charge)?;
            effects.block_sound(pos, sound, 1., pitch, (!charge).then_some(id));
            if !patch.set(pos, new)? {
                return deny();
            }
            if let Some(handler) = handler {
                let edit = &patch.batch.edits[0];
                let chunk = chunks[&cell(pos)].chunk.read().unwrap().clone();
                if !handler(BlockEvent {
                    player,
                    uuid,
                    pos,
                    old: edit.old.clone(),
                    new: edit.new.clone(),
                    place: Some(placement),
                    chunk,
                    owner: owner.clone(),
                }) {
                    return Ok(Decision::Return(Ignition::Reverted));
                }
            }
            if let Some(frame) = frame {
                portal::create(patch, chunks, frame, pos, Some(uuid), owner, create)?;
            }
            Ok(Decision::Publish(Ignition::Lit { pos, pitch }))
        })
    }
}

fn ignition_sound(registry: &RegistrySnapshot, charge: bool) -> io::Result<(u32, f32)> {
    let sound = if charge {
        "minecraft:item.firecharge.use"
    } else {
        "minecraft:item.flintandsteel.use"
    };
    let sound = registry
        .id("minecraft:sound_event", sound)
        .ok_or_else(|| invalid("missing ignition sound"))?;
    let pitch = precipitation::with_level_random(|random| {
        Ok(if charge {
            (random.next_float() - random.next_float()) * 0.2 + 1.0
        } else {
            random.next_float() * 0.4 + 0.8
        })
    })?;
    Ok((sound, pitch))
}
