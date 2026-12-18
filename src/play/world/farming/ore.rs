//! RedStoneOreBlock. Mining or using a dark ore lights it, and a random tick
//! lets it cool again.
use super::*;

pub(in crate::play) fn is_ore(name: &str) -> bool {
    matches!(
        name,
        "minecraft:redstone_ore" | "minecraft:deepslate_redstone_ore"
    )
}

pub(super) fn lit(state: &BlockState) -> bool {
    (*state.name() == "minecraft:redstone_ore"
        || *state.name() == "minecraft:deepslate_redstone_ore")
        && state.property("lit").is_some_and(|value| *value == "true")
}

/// The lit variant of a dark ore, or `None` for any other block.
pub(in crate::play) fn lighten(state: &BlockState) -> Option<BlockState> {
    (is_ore(&state.name().to_string_lossy()) && !lit(state))
        .then(|| state.clone().with_property("lit", "true"))
}

pub(super) fn random_tick(patch: &mut Patch<'_>, pos: Pos, state: &BlockState) -> io::Result<()> {
    if lit(state) {
        patch.set(pos, state.clone().with_property("lit", "false"))?;
    }
    Ok(())
}

// Both callbacks use the live actor and stage edits only after the entity
// change event. Never hold an entity collection lock over a listener.
fn allowed(
    patch: &Patch<'_>,
    pos: Pos,
    (id, mob): (i32, &crate::play::HitMob),
    old: &BlockState,
    new: &BlockState,
) -> bool {
    let Some(owner) = patch.sim.owner.upgrade() else {
        return false;
    };
    owner.owns(cell(pos))
        && owner.owns(mob.pose.chunk())
        && !patch.writing.contains(&cell(pos))
        && patch
            .sim
            .entity_change_block_events
            .as_ref()
            .is_none_or(|handler| {
                handler(crate::play::EntityChangeBlockEvent {
                    source: crate::play::EntityChangeSource::Mob(id, mob.clone()),
                    default_cancelled: false,
                    pos,
                    old: old.clone(),
                    new: new.clone(),
                    chunk: patch.terrain[&cell(pos)].clone(),
                    owner,
                })
            })
}

impl mobs::Simulation {
    pub(in crate::play::world) fn trample_crops(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        actor: (i32, &crate::play::HitMob),
        body: crate::registry::CollisionBox,
    ) -> io::Result<bool> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(false);
        };
        let mut staged = None;
        let [x0, y0, z0] = body.min;
        let [x1, y1, z1] = body.max;
        for z in (z0 - 0.2).floor() as i32..(z1 + 0.2).ceil() as i32 {
            for y in y0.floor() as i32..y1.ceil() as i32 {
                for x in (x0 - 0.2).floor() as i32..(x1 + 0.2).ceil() as i32 {
                    let pos = [x, y, z];
                    let key = cell(pos);
                    if !owner.owns(key)
                        || !chunks.get(&key).is_some_and(|c| {
                            c.editable
                                && c.writing.strong_count() == 0
                                && c.chunk
                                    .read()
                                    .unwrap()
                                    .block(x, y, z)
                                    .is_some_and(Self::ravager_crop)
                        })
                    {
                        continue;
                    }
                    let patch = staged.get_or_insert_with(|| Patch::new(self, chunks, ground));
                    if let Some(old) = patch.block(pos).filter(Self::ravager_crop)
                        && allowed(patch, pos, actor, &old, &BlockState::new("minecraft:air"))
                    {
                        patch.break_block(pos, &old)?;
                    }
                }
            }
        }
        let Some(patch) = staged.filter(|p| !p.batch.edits.is_empty()) else {
            return Ok(false);
        };
        patch
            .finish(chunks)?
            .publish(self, chunks, ground, flow, None)?;
        Ok(true)
    }

    pub(in crate::play::world) fn ore_steps(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        steps: Vec<(i32, crate::play::HitMob)>,
    ) -> io::Result<()> {
        let mut patch = Patch::new(self, chunks, ground);
        let mut lit_positions = Vec::new();
        for (id, mob) in steps {
            let [x, y, z] = mob.pose.pos;
            let pos = [x.floor() as i32, (y - 0.2).floor() as i32, z.floor() as i32];
            if let Some(old) = patch.block(pos)
                && let Some(new) = lighten(&old)
                && allowed(&patch, pos, (id, &mob), &old, &new)
                && patch.set(pos, new)?
            {
                lit_positions.push(pos);
            }
        }
        if !lit_positions.is_empty() {
            // The lit state is in the farm random-tick index until it cools.
            patch
                .finish(chunks)?
                .publish(self, chunks, ground, flow, None)?;
            if let Some(id) = self
                .registry
                .id("minecraft:particle_type", "minecraft:dust")
            {
                let mut payload = Vec::new();
                crate::protocol::put_varint(&mut payload, id as usize);
                payload.extend(0xffff0000u32.to_be_bytes());
                payload.extend(1f32.to_be_bytes());
                for [x, y, z] in lit_positions {
                    let center = [
                        f64::from(x) + 0.5,
                        f64::from(y) + 1.0625,
                        f64::from(z) + 0.5,
                    ];
                    self.players.broadcast(
                        center,
                        32.,
                        crate::protocol::particle::packet(
                            payload.clone(),
                            false,
                            center,
                            [0.25, 0., 0.25, 0., 0., 0.],
                            5,
                        ),
                    );
                }
            }
        }
        Ok(())
    }
}

#[test]
fn step_lights_both_ores_once_and_enables_cooling() {
    for name in ["minecraft:redstone_ore", "minecraft:deepslate_redstone_ore"] {
        let dark = BlockState::new(name).with_property("lit", "false");
        let hot = lighten(&dark).unwrap();
        assert!(!index::eligible(&dark));
        assert!(index::eligible(&hot));
        assert!(lighten(&hot).is_none());
    }
    assert!(lighten(&BlockState::new("minecraft:iron_ore")).is_none());
}
