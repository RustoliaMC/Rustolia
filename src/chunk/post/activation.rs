//! Commit a complete host-ordered activation plan to a private chunk snapshot.
//! The owner verifies generation provenance, revision and neighborhood before
//! calling these helpers. A saved column may have the same tags as a new one.

use super::{ChunkData, DATA_VERSION, DONE, Tag, field_int, field_string};
use crate::{fluids::FluidKind, protocol::invalid};
use crabgen_engine::activation_263::{Kind, Plan, Tick};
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
        for (queue, kind) in [("block_ticks", Kind::Gravel), ("fluid_ticks", Kind::Water)] {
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
                if *id == kind.id() {
                    pending.insert((kind, [x, y, z]));
                } else {
                    let name = id.to_string_lossy();
                    match kind {
                        Kind::Gravel => {
                            self.live_blocks
                                .as_ref()?
                                .registry()
                                .id("minecraft:block", &name)?;
                        }
                        Kind::Water => {
                            if FluidKind::from_name(&name)?.name() != name {
                                return None;
                            }
                        }
                    }
                }
            }
        }
        Some(pending)
    }

    /// Preserve original entries, including extra fields and signed delays.
    /// Do not touch the snapshot until the last addition has validated.
    pub(crate) fn apply_terrain_plan(&mut self, plan: &Plan) -> io::Result<()> {
        let marks = self
            .terrain_marks()
            .ok_or_else(|| invalid("invalid terrain marks"))?;
        let mut pending = self
            .terrain_tick_keys()
            .ok_or_else(|| invalid("invalid terrain tick queue"))?;
        // Each marked block can attempt scheduling once per face. Rejected
        // requests leave gaps in the relative order of accepted requests.
        let count = marks.iter().map(Vec::len).sum::<usize>();
        if plan.attempts as usize > 6 * count {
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
            if !sources.any(|source| source == (y >> 4, packed)) {
                return Err(invalid("terrain tick does not follow its source marks"));
            }
            let queue = match tick.kind {
                Kind::Gravel => &mut blocks,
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
