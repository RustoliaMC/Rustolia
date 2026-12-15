//! Live SculkSpreader. The level and generation paths share the cursor
//! transition, while only live cursors merge, emit particles and call plugins.
use super::*;

pub(super) struct Region<'p, 'a> {
    pub(super) patch: &'p mut Patch<'a>,
    pub(super) origin: Pos,
    pub(super) sounds: &'p mut Vec<(Pos, &'static str)>,
}

impl Level for Region<'_, '_> {
    fn state(&self, pos @ [x, y, z]: Pos) -> Option<u32> {
        let key = cell(pos);
        if self.patch.writing.contains(&key) {
            return None;
        }
        let block = self.patch.terrain.get(&key)?.block(x, y, z)?;
        self.patch.registry.block_id(block)
    }

    fn set(&mut self, source: Option<Pos>, pos: Pos, id: u32) -> io::Result<bool> {
        if self.state(pos).is_none() {
            return Ok(false);
        }
        let state = self
            .patch
            .registry
            .block_state(id)
            .ok_or_else(|| invalid("unknown sculk state"))?;
        let mut new = state
            .pairs()
            .fold(BlockState::new(state.name.as_str()), |state, (k, v)| {
                state.with_property(k, v)
            });
        if source.is_some() {
            // SculkCatalystBlockEntity.serverTick overrides the source of
            // every BlockSpreadEvent, including a multiface vein spread.
            let Some(approved) = fire::spread_proposal(self.patch, self.origin, pos, new) else {
                return Ok(false);
            };
            new = approved;
        }
        let sensor = *new.name() == "minecraft:sculk_sensor";
        let shrieker = *new.name() == "minecraft:sculk_shrieker";
        if shrieker && new.property("can_summon").is_some_and(|s| *s == "true") {
            return Ok(false);
        }
        let notify = sensor || shrieker || *new.name() == "minecraft:sculk";
        if !self.patch.set_inner(pos, new, sensor || shrieker)? {
            return Ok(false);
        }
        if sensor || shrieker {
            let data = Arc::make_mut(self.patch.terrain.get_mut(&cell(pos)).unwrap());
            if sensor {
                circuit::new_sensor(data, pos, "minecraft:sculk_sensor")?;
            } else if !data.add_shrieker(pos)? {
                return Err(invalid("duplicate sculk shrieker"));
            }
        }
        if notify {
            self.patch
                .batch
                .notify_neighbors
                .push(self.patch.batch.edits.len() - 1);
        }
        Ok(true)
    }

    fn sound(&mut self, pos: Pos, name: &'static str) {
        self.sounds.push((pos, name));
    }
}

pub(super) fn advance(
    level: &mut Region<'_, '_>,
    cursors: Vec<Cursor>,
    random: &mut impl RandomSource,
) -> io::Result<Vec<Cursor>> {
    const SCULK_CHARGE: i32 = 3006;
    let mut next: Vec<Cursor> = Vec::with_capacity(cursors.len());
    // At most 32 positions. Preserve the first cursor's facings on a
    // merge, and track the smallest cursor when a position overflows.
    let mut totals: Vec<(Pos, usize, i32)> = Vec::with_capacity(cursors.len());
    let sim = level.patch.sim;
    let origin = level.origin;
    for mut cursor in cursors {
        if (0..3).any(|i| cursor.pos[i].abs_diff(origin[i]) > 1024) {
            continue;
        }
        if !sim.dimension.build_range().contains(&cursor.pos[1]) {
            level.patch.batch.events.push((cursor.pos, SCULK_CHARGE, 0));
            continue;
        }
        if level.state(cursor.pos).is_none() {
            // Never generate or cross into an unowned neighbor. Resume the
            // cursor when both the catalyst and its position are loaded.
            next.push(cursor);
            continue;
        }
        cursor.update(&sim.sculk, level, origin, random, false)?;
        let pos = cursor.pos;
        if cursor.charge <= 0 {
            level.patch.batch.events.push((pos, SCULK_CHARGE, 0));
            continue;
        }
        if let Some((_, index, total)) = totals.iter_mut().find(|(at, _, _)| *at == pos) {
            *total += cursor.charge;
            let existing = &mut next[*index];
            if existing.charge + cursor.charge <= 1000 {
                existing.charge += cursor.charge;
                existing.update_delay = existing.update_delay.min(cursor.update_delay);
                continue;
            }
            if existing.charge > cursor.charge {
                *index = next.len();
            }
        } else {
            totals.push((pos, next.len(), cursor.charge));
        }
        next.push(cursor);
    }
    for (pos, i, total) in totals {
        if let Some(faces) = next[i].facings {
            let count = (f64::from(total).ln_1p() / f64::from(2.3_f32)) as u32 + 1;
            level
                .patch
                .batch
                .events
                .push((pos, SCULK_CHARGE, (count << 6) + u32::from(faces)));
        }
    }
    Ok(next)
}
