//! Commit a complete host-ordered activation plan to a private chunk snapshot.
//! The owner verifies generation provenance, revision and neighborhood before
//! calling these helpers. A saved column may have the same tags as a new one.

use super::{ChunkData, DATA_VERSION, DONE, Tag, field_int, field_string};
use crate::{chunk::BlockState, chunk_wire::ChunkIds, fluids::FluidKind, protocol::invalid};
use crabgen_engine::{
    StateId,
    activation_263::{Change, Kind, Plan, Tick, Transition},
};
use std::{collections::BTreeSet, io};

#[cfg(test)]
mod tests;

const SECTIONS: usize = 24;
const MAX_MARKS: usize = SECTIONS * 4096;
const MAX_TICKS: usize = 65_536;

impl ChunkData {
    /// Read sections -4 through 19, retaining insertion order and duplicates.
    pub(crate) fn terrain_marks(&self) -> Option<[Vec<u16>; SECTIONS]> {
        if self.data_version() != DATA_VERSION
            || *self.status() != "minecraft:full"
            || self.min_section_y() != -4
            || !self.by_y.keys().copied().eq(-4..20)
            || self.block_revision() != 0
            || self.fields.get(DONE).is_some()
        {
            return None;
        }
        let Tag::List(rows) = self.fields.get("PostProcessing")? else {
            return None;
        };
        if rows.len() != SECTIONS {
            return None;
        }
        let mut left = MAX_MARKS;
        let mut marks = [const { Vec::new() }; SECTIONS];
        for (row, output) in rows.iter().zip(&mut marks) {
            let Tag::List(entries) = row else {
                return None;
            };
            left = left.checked_sub(entries.len())?;
            output.reserve(entries.len());
            for entry in entries {
                let Tag::Short(offset @ 0..=4095) = *entry else {
                    return None;
                };
                output.push(offset as u16);
            }
        }
        (left != MAX_MARKS).then_some(marks)
    }

    /// Validate both complete queues. Only the kinds the planner can request
    /// need to cross the provider boundary. Flowing water has its own key.
    pub(crate) fn terrain_tick_keys(&self) -> Option<BTreeSet<(Kind, [i32; 3])>> {
        let mut pending = BTreeSet::new();
        for (queue, kinds) in [
            (
                "block_ticks",
                &[Kind::Gravel, Kind::Sand, Kind::BubbleColumn][..],
            ),
            ("fluid_ticks", &[Kind::Water][..]),
        ] {
            let Tag::List(rows) = self.fields.get(queue)? else {
                return None;
            };
            if rows.len() > MAX_TICKS {
                return None;
            }
            let mut seen = BTreeSet::new();
            for entry in rows {
                let Tag::Compound(fields) = entry else {
                    return None;
                };
                let id = field_string(fields, "i").ok()?;
                let x = field_int(fields, "x").ok()?;
                let y = field_int(fields, "y").ok()?;
                let z = field_int(fields, "z").ok()?;
                field_int(fields, "t").ok()?; // Negative delays are valid.
                if !(-3..=3).contains(&field_int(fields, "p").ok()?)
                    || self.at(x, y, z).is_none()
                    || !seen.insert((id, [x, y, z]))
                {
                    return None;
                }
                if let Some(&kind) = kinds.iter().find(|kind| *id == kind.id()) {
                    pending.insert((kind, [x, y, z]));
                    continue;
                }
                let name = id.to_string_lossy();
                if queue == "block_ticks" {
                    self.live_blocks
                        .as_ref()?
                        .registry()
                        .id("minecraft:block", &name)?;
                } else if FluidKind::from_name(&name)?.name() != name {
                    return None;
                }
            }
        }
        Some(pending)
    }

    /// Keep saved ticks and terrain edits in one transaction. The provider
    /// translates engine state IDs with the same table used for generation.
    pub(crate) fn apply_terrain_transition(
        &mut self,
        transition: &Transition,
        map: impl Fn(StateId) -> Option<u32>,
    ) -> io::Result<()> {
        if transition.changes.is_empty() {
            return self.apply_terrain_plan(&transition.queues);
        }
        let replacement = BlockState::new("minecraft:bubble_column");
        let callbacks = self.bubble_callbacks(&transition.changes, &replacement, map)?;
        let changed: BTreeSet<_> = transition.changes.iter().map(|c| c.position).collect();
        if transition
            .queues
            .ticks
            .iter()
            .any(|tick| tick.kind == Kind::BubbleColumn && !changed.contains(&tick.position))
        {
            return Err(invalid("unverified bubble column tick"));
        }
        let mut staged = self.clone();
        staged.apply_terrain_queues(&transition.queues, transition.changes.len(), |position| {
            callbacks.contains(&position)
        })?;
        for change in &transition.changes {
            let [x, y, z] = change.position;
            staged
                .set_block(x, y, z, replacement.clone())
                .map_err(io::Error::other)?;
        }
        *self = staged;
        Ok(())
    }

    /// A downward column starts at a marked source directly above magma.
    /// Its remaining writes must follow immediately, one block upward at a
    /// time. Only water-bearing face neighbors can add unmarked fluid ticks.
    fn bubble_callbacks(
        &self,
        changes: &[Change],
        replacement: &BlockState,
        map: impl Fn(StateId) -> Option<u32>,
    ) -> io::Result<BTreeSet<[i32; 3]>> {
        if changes.len() > MAX_MARKS {
            return Err(invalid("too many bubble column changes"));
        }
        let registry = self
            .live_blocks
            .as_ref()
            .ok_or_else(|| invalid("unbound terrain"))?
            .registry();
        let water = registry
            .block_state_id("minecraft:water", &[("level", "0")])
            .ok_or_else(|| invalid("missing source water"))?;
        let bubble = registry
            .block_state_id("minecraft:bubble_column", &[("drag", "true")])
            .ok_or_else(|| invalid("missing downward bubble column"))?;
        let magma = registry
            .default_block_state("minecraft:magma_block")
            .ok_or_else(|| invalid("missing magma block"))?;
        if registry.block_id(replacement) != Some(bubble) {
            return Err(invalid("unexpected bubble column default"));
        }
        let id = |[x, y, z]: [i32; 3]| registry.block_id(self.block(x, y, z)?);
        let mut marks = self
            .fluid_post_positions()
            .ok_or_else(|| invalid("missing terrain marks"))?
            .into_iter();
        let mut written = BTreeSet::new();
        let mut callbacks = BTreeSet::new();
        let mut continuation = false;
        for (index, change) in changes.iter().enumerate() {
            let [x, y, z] = change.position;
            if !(1..15).contains(&(x & 15))
                || !(1..15).contains(&(z & 15))
                || !(-63..319).contains(&y)
                || !written.insert(change.position)
                || id(change.position) != Some(water)
                || map(change.before) != Some(water)
                || map(change.after) != Some(bubble)
                || self
                    .find_block_entity_id(change.position, "minecraft:water")?
                    .is_some()
            {
                return Err(invalid("invalid bubble column replacement"));
            }
            if !continuation
                && (id([x, y - 1, z]) != Some(magma) || !marks.any(|p| p == change.position))
            {
                return Err(invalid("unmarked or unsupported bubble column base"));
            }
            let above = [x, y + 1, z];
            continuation = id(above) == Some(water);
            if continuation
                != changes
                    .get(index + 1)
                    .is_some_and(|next| next.position == above)
            {
                return Err(invalid("incomplete or disordered bubble column"));
            }
            for at in [
                [x - 1, y, z],
                [x + 1, y, z],
                [x, y, z - 1],
                [x, y, z + 1],
                [x, y - 1, z],
                above,
            ] {
                let neighbor = id(at).ok_or_else(|| invalid("missing bubble column neighbor"))?;
                if neighbor == water || neighbor == bubble {
                    callbacks.insert(at);
                }
            }
        }
        Ok(callbacks)
    }

    /// Preserve original entries, including extra fields and signed delays.
    /// Do not touch the snapshot until the last addition has validated.
    pub(crate) fn apply_terrain_plan(&mut self, plan: &Plan) -> io::Result<()> {
        self.apply_terrain_queues(plan, 0, |_| false)
    }

    fn apply_terrain_queues(
        &mut self,
        plan: &Plan,
        changes: usize,
        callback: impl Fn([i32; 3]) -> bool,
    ) -> io::Result<()> {
        let marks = self
            .terrain_marks()
            .ok_or_else(|| invalid("invalid terrain marks"))?;
        let mut pending = self
            .terrain_tick_keys()
            .ok_or_else(|| invalid("invalid terrain tick queue"))?;
        // Six faces per mark or change, plus one block request when
        // revisiting an already changed bubble column.
        // Rejected attempts leave gaps in the order of accepted requests.
        let count = marks.iter().map(Vec::len).sum::<usize>();
        let repeats = if changes == 0 { 0 } else { count };
        if plan.attempts as usize > 6 * (count + changes) + repeats {
            return Err(invalid("too many terrain tick attempts"));
        }
        let mut sources = marks.iter().enumerate().flat_map(|(index, row)| {
            row.iter()
                .map(move |&offset| (index as i32 - 4, i32::from(offset)))
        });
        let mut blocks = self.block_ticks().map_err(io::Error::other)?.to_vec();
        let mut fluids = self.fluid_ticks().map_err(io::Error::other)?.to_vec();
        let mut previous = None;
        for tick in &plan.ticks {
            let [x, y, z] = tick.position;
            if tick.order >= plan.attempts
                || previous.is_some_and(|prior| tick.order <= prior)
                || self.at(x, y, z).is_none()
            {
                return Err(invalid("invalid terrain tick order or position"));
            }
            previous = Some(tick.order);
            if !pending.insert((tick.kind, tick.position)) {
                continue;
            }
            let packed = (x & 15) | ((y & 15) << 4) | ((z & 15) << 8);
            let notified = tick.kind == Kind::Water && callback(tick.position);
            if !notified && !sources.any(|source| source == (y >> 4, packed)) {
                return Err(invalid("terrain tick does not follow its source marks"));
            }
            let queue = match tick.kind {
                Kind::BubbleColumn if changes == 0 => {
                    return Err(invalid("unexpected bubble column tick"));
                }
                Kind::Gravel | Kind::Sand | Kind::BubbleColumn => &mut blocks,
                Kind::Water => &mut fluids,
            };
            if queue.len() >= MAX_TICKS {
                return Err(invalid("terrain tick queue full"));
            }
            queue.push(saved_tick(tick));
        }
        self.set_block_ticks(blocks);
        self.set_fluid_ticks(fluids);
        self.fields.insert(
            "PostProcessing",
            Tag::List(vec![Tag::List(Vec::new()); SECTIONS]),
        );
        Ok(())
    }
}

fn saved_tick(tick: &Tick) -> Tag {
    let [x, y, z] = tick.position;
    Tag::Compound(
        [
            ("i", Tag::String(tick.kind.id().into())),
            ("x", Tag::Int(x)),
            ("y", Tag::Int(y)),
            ("z", Tag::Int(z)),
            ("t", Tag::Int(tick.kind.delay())),
            ("p", Tag::Int(0)),
        ]
        .into_iter()
        .collect(),
    )
}
