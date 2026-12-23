//! Copied worlds can light a complete frame from its obsidian floor. They
//! cannot run general fire spread, so never turn a failed scan into a flame.
use super::*;
use crate::level::BuiltinDimension;
use crate::play::world::farming::destination::copied::{Plan, apply};
use crate::portal::Axis;

pub(super) fn ignite(
    world: &World,
    view: &View,
    expected: BlockState,
    actor: &roster::Slot,
    face: usize,
    placement: BlockPlacement,
    charge: bool,
) -> io::Result<Ignition> {
    let dimension = world.dimension();
    let clicked = placement.against;
    if face != 1 || *expected.name() != "minecraft:obsidian" || dimension == BuiltinDimension::End {
        return Ok(Ignition::Denied);
    }
    let Some(registry) = world.registry.clone() else {
        return Ok(Ignition::Denied);
    };
    let pos = offset(clicked, face);
    let key = cell(pos);
    let center = view.center;
    let uuid = actor.profile_id;
    let allowed = |p| {
        world
            .spawn_protection
            .as_ref()
            .is_none_or(|s| !s.applies(p, uuid))
    };
    // Include reads down both candidate axes. The owner must still hold
    // precisely these versions before any callbacks can observe the frame.
    let mut terrain = HashMap::new();
    let Ok(Some(frame)) =
        crate::portal::find_empty(pos, Axis::X, dimension.build_range(), |p @ [x, y, z]| {
            let data = match terrain.entry(cell(p)) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(view.chunk(cell(p))?)
                }
                std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            };
            data.block(x, y, z).cloned()
        })
    else {
        return Ok(Ignition::Denied);
    };
    let Some(old) = terrain[&key].block(pos[0], pos[1], pos[2]).cloned() else {
        return Ok(Ignition::Denied);
    };
    if !allowed(clicked)
        || terrain[&key].block(clicked[0], clicked[1], clicked[2]) != Some(&expected)
        || !registry.chunk_metadata(&old).is_some_and(|m| m.is_air)
        || !frame
            .interior()
            .all(|p| allowed(p) && terrain[&cell(p)].bed_space(p))
    {
        return Ok(Ignition::Denied);
    }
    let touched: Vec<_> = terrain.keys().copied().collect();
    let owner = world.live.clone();
    let entity = actor.entity_handle();
    let id = actor.id;
    let player = actor.name.clone();
    let fire = world.copied_fire_events.clone();
    let place = world.events.clone();
    let create = world.portal_create_events.clone();
    let effects = world.effects.clone();
    let environment = world.environment;
    let result = apply(world, center, touched.clone(), touched, move |chunks| {
        if entity.attached_chunk() != Some(center)
            || !terrain.iter().all(|(key, snapshot)| {
                owner.owns(*key)
                    && chunks.get(key).is_some_and(|loaded| {
                        loaded.editable
                            && loaded.copied
                            && loaded.writing.strong_count() == 0
                            && Arc::ptr_eq(&loaded.chunk.read().unwrap(), snapshot)
                    })
            })
        {
            return Ok(None);
        }
        let cancel = |result| {
            Ok(Some(Plan {
                result,
                blocks: Vec::new(),
                fire: None,
            }))
        };
        if let Some(ignite) = fire
            && !matches!(
                ignite(FireEvent {
                    source: clicked,
                    pos,
                    action: FireAction::Player { uuid, charge },
                    chunks: HashMap::from([(key, terrain[&key].clone())]),
                    owner: owner.clone(),
                }),
                FireReply::Allow
            )
        {
            return cancel(Ignition::Cancelled);
        }
        let (sound, pitch) = ignition_sound(&registry, charge)?;
        effects.block_sound(pos, sound, 1., pitch, (!charge).then_some(id));
        let flame = normal_fire(0, |_| false);
        if let Some(place) = place
            && !place(BlockEvent {
                player,
                uuid,
                pos,
                old,
                new: flame.clone(),
                place: Some(placement),
                chunk: terrain[&key].clone(),
                owner: owner.clone(),
            })
        {
            return cancel(Ignition::Reverted);
        }
        let approved = if let Some(handler) = create {
            Arc::make_mut(terrain.get_mut(&key).unwrap())
                .set_block(pos[0], pos[1], pos[2], flame.clone())
                .map_err(io::Error::other)?;
            portal::offer(&terrain, frame, Some(uuid), owner, dimension, handler)?
        } else {
            true
        };
        let blocks = if approved {
            let state = frame.state();
            frame.interior().map(|p| (p, state.clone())).collect()
        } else {
            vec![(pos, flame)]
        };
        let delay = precipitation::with_level_random(|random| {
            Ok(environment.fire_delay(schedule::delay(random)))
        })?;
        Ok(Some(Plan {
            result: Ignition::Lit { pos, pitch },
            blocks,
            fire: Some((pos, delay)),
        }))
    })?;
    Ok(result.unwrap_or(Ignition::Denied))
}
