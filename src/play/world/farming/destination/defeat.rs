//! EnderDragonFight.setDragonKilled publishes the arena and the outer
//! gateway before advancing the saved fight. Keep both windows pinned
//! until their grouped Anvil write has been installed on the same owner.
use super::*;
use crate::play::DragonEggFormEvent;
use crate::portal::podium;
use crate::terrain::GeneratedGateway;
use std::f64::consts::PI;

fn gateway(index: i32) -> GeneratedGateway {
    // Preserve the Java expression and floor, including at the cardinal axes.
    let angle = 2. * (-PI + (PI / 20.) * f64::from(index));
    GeneratedGateway {
        pos: [
            (96. * angle.cos()).floor() as i32,
            75,
            (96. * angle.sin()).floor() as i32,
        ],
    }
}

impl World {
    pub(in crate::play::world) fn activate_podium(
        &self,
        anchor: Pos,
        index: Option<i32>,
        egg: bool,
    ) -> io::Result<bool> {
        if TickWorld::is_worker()
            || self.dimension() != BuiltinDimension::End
            || (self.copied() && !self.in_place_java())
            || !(1..=252).contains(&anchor[1])
            || index.is_some_and(|i| !(0..20).contains(&i))
        {
            return Ok(false);
        }
        let center = cell(anchor);
        let gate = index.map(gateway);
        let _arena = self.window(center, None)?;
        let _outer = gate.map(|g| self.window(cell(g.pos), None)).transpose()?;
        let mut columns = podium_columns(anchor);
        if let Some(gate) = gate {
            for (p, _) in gate.blocks((), (), ()) {
                let key = cell(p);
                if !columns.contains(&key) {
                    columns.push(key);
                }
            }
        }
        let owner = self.live.clone();
        let handler = self.dragon_egg_form_events.clone();
        self.apply_player_patch(center, columns.clone(), false, move |patch, _| {
            let defer = || Ok(Decision::Return(false));
            if columns.iter().any(|key| {
                !owner.owns(*key) || !patch.terrain.contains_key(key) || patch.writing.contains(key)
            }) {
                return defer();
            }
            // A durable terrain commit may have preceded a failed fight
            // save. Do not repeat the drops, animation or egg in that case.
            let active = active_ring(patch, anchor)?;
            if !active && !place_podium(patch, anchor)? {
                return defer();
            }
            if let Some(gate) = gate
                && !patch.terrain[&cell(gate.pos)].has_end_exit(gate.pos, true)?
            {
                patch.batch.events.push((gate.pos, 3000, 0));
                for (pos, name) in gate.blocks(
                    "minecraft:end_gateway",
                    "minecraft:bedrock",
                    "minecraft:air",
                ) {
                    if !place(patch, pos, BlockState::new(name), false)? {
                        return defer();
                    }
                }
            }
            // MOTION_BLOCKING after the pillar, including player builds.
            if !active
                && (egg || handler.is_some())
                && let Some((pos, old)) = egg_cell(patch, anchor)?
            {
                let new = BlockState::new("minecraft:dragon_egg");
                let approved = match handler {
                    Some(event) => event(DragonEggFormEvent {
                        pos,
                        old,
                        new,
                        cancelled: !egg,
                        chunk: patch.terrain[&center].clone(),
                        owner,
                    }),
                    None => Some(new),
                };
                if let Some(state) = approved
                    && !place(patch, pos, state, false)?
                {
                    return defer();
                }
            }
            if patch.batch.edits.is_empty() {
                return Ok(Decision::Return(true));
            }
            Ok(Decision::Publish(true))
        })
    }
}

fn podium_columns([x, _, z]: Pos) -> Vec<ChunkPos> {
    let x_chunks = ((x - 3) >> 4)..=((x + 3) >> 4);
    let z_chunks = ((z - 3) >> 4)..=((z + 3) >> 4);
    x_chunks
        .flat_map(|cx| z_chunks.clone().map(move |cz| ChunkPos::new(cx, cz)))
        .collect()
}

fn active_ring(patch: &Patch<'_>, [cx, y, cz]: Pos) -> io::Result<bool> {
    for x in -2..=2 {
        for z in -2..=2 {
            if (1..=6).contains(&(x * x + z * z)) {
                let pos = [cx + x, y, cz + z];
                if !patch.terrain[&cell(pos)].has_end_exit(pos, false)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

pub(super) fn place_podium(patch: &mut Patch<'_>, anchor: Pos) -> io::Result<bool> {
    let Ok(steps) = podium::plan(anchor, true, |pos| patch.block(pos)) else {
        return Ok(false);
    };
    for step in steps {
        // The center portal is immediately overwritten by the bedrock
        // pillar. Keep the destruction but do not install a transient entity.
        if step.pos == anchor && step.destroy {
            let Some(old) = patch.block(anchor) else {
                return Ok(false);
            };
            if !patch.terrain[&cell(anchor)].bed_space(anchor) {
                return Ok(false);
            }
            end::destroy(patch, anchor, &old)?;
        } else if *step.state.name() != "minecraft:end_portal"
            && patch.block(step.pos).is_some_and(|old| *old.name() == "minecraft:end_portal")
        {
            if !remove_portal(patch, step.pos, step.state)? {
                return Ok(false);
            }
        } else if !place(patch, step.pos, step.state, step.destroy)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn place(
    patch: &mut Patch<'_>,
    pos: Pos,
    new: BlockState,
    destroy: bool,
) -> io::Result<bool> {
    let Some(old) = patch.block(pos) else {
        return Ok(false);
    };
    if old == new {
        return Ok(true);
    }
    let key = cell(pos);
    let portal = *new.name() == "minecraft:end_portal";
    let gateway = *new.name() == "minecraft:end_gateway";
    if !patch.terrain[&key].bed_space(pos)
        || patch
            .registry
            .chunk_metadata(&old)
            .is_none_or(|meta| meta.has_block_entity)
        || patch
            .registry
            .chunk_metadata(&new)
            .is_none_or(|meta| meta.has_block_entity != (portal || gateway))
    {
        return Ok(false);
    }
    if destroy {
        end::destroy(patch, pos, &old)?;
    }
    if !patch.set_inner(pos, new, portal || gateway)? {
        return Ok(false);
    }
    if portal || gateway {
        let data = Arc::make_mut(patch.terrain.get_mut(&key).unwrap());
        return if portal {
            data.set_end_portal(pos)
        } else {
            data.set_delayed_end_gateway(pos)
        };
    }
    Ok(true)
}

fn egg_cell(patch: &Patch<'_>, [x, _, z]: Pos) -> io::Result<Option<(Pos, BlockState)>> {
    let range = BuiltinDimension::End.build_range();
    for y in range.clone().rev() {
        let state = patch
            .block([x, y, z])
            .ok_or_else(|| invalid("missing End podium column"))?;
        if patch
            .registry
            .chunk_metadata(&state)
            .ok_or_else(|| invalid("unknown End podium block"))?
            .motion_blocking
        {
            if y + 1 == range.end {
                return Ok(None);
            }
            let pos = [x, y + 1, z];
            return Ok(patch.block(pos).map(|old| (pos, old)));
        }
    }
    Err(invalid("missing End podium pillar"))
}

impl World {
    /// Dragon respawn never awards another gateway or dragon egg. Removing
    /// the original fountain and building its inactive variant is one patch.
    pub(in crate::play::world) fn respawn_podium(
        &self,
        anchor: Pos,
        active: bool,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java())
            || self.dimension() != BuiltinDimension::End
            || !(1..=252).contains(&anchor[1])
        {
            return Ok(false);
        }
        let center = cell(anchor);
        let _arena = self.window(center, None)?;
        let keys = podium_columns(anchor);
        let live = self.live.clone();
        self.apply_player_patch(center, keys.clone(), false, move |patch, _| {
            let defer = || Ok(Decision::Return(false));
            if keys.iter().any(|key| {
                !live.owns(*key) || patch.writing.contains(key) || !patch.terrain.contains_key(key)
            }) {
                return defer();
            }
            if active {
                if !active_ring(patch, anchor)? && !place_podium(patch, anchor)? {
                    return defer();
                }
            } else {
                if !unlight(patch, anchor)? {
                    return defer();
                }
            }
            if patch.batch.edits.is_empty() {
                Ok(Decision::Return(true))
            } else {
                Ok(Decision::Publish(true))
            }
        })
    }
}

fn unlight(patch: &mut Patch<'_>, anchor: Pos) -> io::Result<bool> {
    let Ok(plan) = podium::plan(anchor, false, |p| patch.block(p)) else {
        return Ok(false);
    };
    let matched = plan
        .iter()
        .filter(|step| *step.state.name() == "minecraft:bedrock")
        .all(|step| {
            patch
                .block(step.pos)
                .is_some_and(|b| *b.name() == "minecraft:bedrock")
        });
    if matched {
        let [cx, cy, cz] = anchor;
        // EnderDragonFight.respawnDragon clears only bedrock and portal
        // cells in the 7 by 7 by 5 upright BlockPattern.
        for y in cy - 1..=cy + 3 {
            for z in cz - 3..=cz + 3 {
                for x in cx - 3..=cx + 3 {
                    let pos = [x, y, z];
                    let Some(old) = patch.block(pos) else {
                        return Ok(false);
                    };
                    if *old.name() != "minecraft:bedrock" && *old.name() != "minecraft:end_portal" {
                        continue;
                    }
                    let new = BlockState::new("minecraft:end_stone");
                    if *old.name() == "minecraft:end_portal" {
                        if !remove_portal(patch, pos, new)? {
                            return Ok(false);
                        }
                    } else if !place(patch, pos, new, false)? {
                        return Ok(false);
                    }
                }
            }
        }
    }
    for step in plan {
        if !place(patch, step.pos, step.state, false)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn remove_portal(patch: &mut Patch<'_>, pos @ [x, y, z]: Pos, new: BlockState) -> io::Result<bool> {
    let data = Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap());
    if !data.has_end_exit(pos, false)? {
        return Ok(false);
    }
    data.remove_end_portal(pos)?;
    data.set_block(x, y, z, new.clone()).map_err(io::Error::other)?;
    patch.batch.edits.push(Edit {
        pos,
        old: BlockState::new("minecraft:end_portal"),
        new,
        revision: data.block_revision(),
        fire_delay: None,
        thawed: false,
    });
    Ok(true)
}
