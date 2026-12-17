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
mod window;

const SECTIONS: usize = 24;
const MAX_MARKS: usize = SECTIONS * 4096;
const MAX_TICKS: usize = 65_536;

impl ChunkData {
    /// A scheduling hint only. Empty rows never initiate work. A callback
    /// requesting this destination still needs full image and queue checks.
    pub(crate) fn terrain_rows_empty(&self) -> bool {
        matches!(self.fields.get("PostProcessing"), Some(Tag::List(rows))
            if rows.len() == SECTIONS
                && rows.iter().all(|row| matches!(row, Tag::List(entries) if entries.is_empty())))
    }

    /// Standalone activation always requires at least one pending mark.
    pub(crate) fn terrain_marks(&self) -> Option<[Vec<u16>; SECTIONS]> {
        self.terrain_window_marks()
            .filter(|rows| rows.iter().any(|row| !row.is_empty()))
    }

    /// Read sections -4 through 19, retaining insertion order and duplicates.
    /// Only a linked fresh receiver may supply 24 valid empty sections.
    pub(crate) fn terrain_window_marks(&self) -> Option<[Vec<u16>; SECTIONS]> {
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
        Some(marks)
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
            ("fluid_ticks", &[Kind::Water, Kind::FlowingWater][..]),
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

    /// Prepare fresh replacements in the same order as the planner's columns.
    /// A cross-border callback belongs to its destination, even if its source
    /// was visited first. The provider must verify attachment support on the
    /// original read neighborhood. A missing input is never evidence of a
    /// lost face. The owner must recheck all read dependencies, including
    /// light and the read border, before publishing the results together.
    pub(crate) fn stage_terrain_window(
        inputs: &[&Self],
        transition: &Transition,
        map: impl Fn(StateId) -> Option<u32> + Copy,
    ) -> io::Result<Vec<Self>> {
        window::stage(inputs, &transition.changes, &transition.queues, map)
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
        *self = Self::stage_terrain_window(&[self], transition, &map)?
            .pop()
            .ok_or_else(|| invalid("missing staged terrain"))?;
        Ok(())
    }

    /// Preserve original entries, including extra fields and signed delays.
    pub(crate) fn apply_terrain_plan(&mut self, plan: &Plan) -> io::Result<()> {
        *self = window::stage(&[self], &[], plan, |_| None)?
            .pop()
            .ok_or_else(|| invalid("missing staged terrain"))?;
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
