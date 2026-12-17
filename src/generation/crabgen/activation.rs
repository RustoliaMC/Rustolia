//! Join fresh columns only when an edge callback needs another destination.
//! The caller supplies a stable X-fast traversal of its inner 3 × 3 window.

use super::{ChunkData, ChunkIds, ChunkPos, HashMap, Provider, RegistrySnapshot};
use crabgen_engine::{Error, ErrorClass, activation::Column};
use std::io;
use std::{collections::BTreeSet, sync::Arc};

enum Blocked {
    Destination(ChunkPos),
    Unsupported,
    Failure(io::Error),
}

pub(super) fn deferred(error: &Error) -> bool {
    matches!(
        error.class(),
        ErrorClass::Unsupported | ErrorClass::IncompleteNeighborhood
    )
}

impl Blocked {
    fn engine(error: Error) -> Self {
        if let Some(at) = error.required_destination() {
            Self::Destination(ChunkPos::new(at.0, at.1))
        } else if deferred(&error) {
            Self::Unsupported
        } else {
            Self::Failure(super::invalid(error))
        }
    }
}

type Images = HashMap<ChunkPos, Arc<ChunkData>>;

impl Provider {
    pub(in crate::generation) fn fresh_activation(
        &self,
        registry: &RegistrySnapshot,
        targets: &[ChunkPos],
        inputs: &Images,
        mut light: impl FnMut([i32; 3]) -> Option<u8>,
    ) -> io::Result<Vec<Vec<Arc<ChunkData>>>> {
        if targets.len() > 9 {
            return Err(super::invalid("activation exceeds nine targets"));
        }
        linked(
            targets,
            |pos| {
                inputs
                    .get(&pos)
                    .is_some_and(|data| data.terrain_rows_empty())
            },
            |group| self.stage_group(registry, group, inputs, &mut light),
        )
    }

    fn stage_group(
        &self,
        registry: &RegistrySnapshot,
        group: &[ChunkPos],
        inputs: &Images,
        light: impl FnMut([i32; 3]) -> Option<u8>,
    ) -> Result<Vec<Arc<ChunkData>>, Blocked> {
        let mut originals = Vec::with_capacity(group.len());
        let mut marks = Vec::with_capacity(group.len());
        let mut pending = BTreeSet::new();
        for pos in group {
            let data = inputs.get(pos).ok_or(Blocked::Unsupported)?;
            originals.push(data.as_ref());
            marks.push(data.terrain_window_marks().ok_or(Blocked::Unsupported)?);
            pending.extend(data.terrain_tick_keys().ok_or(Blocked::Unsupported)?);
        }
        let columns = group
            .iter()
            .zip(&marks)
            .map(|(pos, marks)| Column {
                chunk: [pos.x, pos.z],
                marks,
            })
            .collect::<Vec<_>>();
        let read = |[x, y, z]: [i32; 3]| {
            let chunk = inputs.get(&ChunkPos::new(x >> 4, z >> 4))?;
            let host = registry.block_id(chunk.block(x, y, z)?)?;
            self.source.get(host as usize).copied().flatten()
        };
        let transition = self
            .activation
            .transition_window(
                &columns,
                read,
                |kind, pos| pending.contains(&(kind, pos)),
                light,
            )
            .map_err(Blocked::engine)?;
        let updated = ChunkData::stage_terrain_window(&originals, &transition, |id| {
            self.states.get(usize::from(id.get())).copied()
        })
        .map_err(Blocked::Failure)?;
        Ok(updated
            .into_iter()
            .zip(originals)
            .filter(|(after, before)| needs_publication(before, after))
            .map(|(after, _)| Arc::new(after))
            .collect())
    }
}

// Both queues are validated and append-only. An unchanged passive neighbor
// remains in the sender's read set without acquiring a new image or dirty bit.
fn needs_publication(before: &ChunkData, after: &ChunkData) -> bool {
    let counts = |data: &ChunkData| {
        Some((
            data.block_ticks().ok()?.len(),
            data.fluid_ticks().ok()?.len(),
        ))
    };
    !before.terrain_rows_empty() || counts(before) != counts(after)
}

/// At most nine initial attempts and eight unions. An accepted receiver
/// may acquire a new sender later. Recompute the entire union in the
/// original traversal so an earlier plan never survives the merge.
fn linked<T>(
    targets: &[ChunkPos],
    mut passive: impl FnMut(ChunkPos) -> bool,
    mut plan: impl FnMut(&[ChunkPos]) -> Result<Vec<T>, Blocked>,
) -> io::Result<Vec<Vec<T>>> {
    // A passive singleton has no work of its own. Keep its position available
    // for a later union, irrespective of the traversal order.
    let mut groups = targets
        .iter()
        .map(|&p| (vec![p], passive(p).then(Vec::new)))
        .collect::<Vec<_>>();
    while let Some(index) = groups.iter().position(|(_, result)| result.is_none()) {
        let (mut members, _) = groups.remove(index);
        match plan(&members) {
            Ok(value) => groups.push((members, Some(value))),
            Err(Blocked::Destination(pos)) => {
                // Unavailable and failed destinations both defer the source.
                if let Some(other) = groups.iter().position(|(cols, _)| cols.contains(&pos)) {
                    members.extend(groups.remove(other).0);
                    members.sort_unstable_by_key(|p| (p.z, p.x));
                    groups.push((members, None));
                }
            }
            Err(Blocked::Unsupported) => {}
            Err(Blocked::Failure(error)) => return Err(error),
        }
    }
    Ok(groups
        .into_iter()
        .filter_map(|(_, value)| value.filter(|images| !images.is_empty()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_failure_discards_a_successful_group_and_preserves_the_cause() {
        let [a, b] = [0, 1].map(|x| ChunkPos::new(x, -3));
        let mut calls = 0;
        let error = linked(
            &[a, b],
            |_| false,
            |group| {
                calls += 1;
                if group == [a] {
                    return Ok(group.to_vec());
                }
                Err(Blocked::engine(Error::Bounds(crabgen_engine::ChunkPos(
                    b.x, b.z,
                ))))
            },
        )
        .unwrap_err();
        assert_eq!(calls, 2);
        let engine = error
            .get_ref()
            .and_then(|e| e.downcast_ref::<Error>())
            .unwrap();
        assert_eq!(engine.class(), ErrorClass::InvalidInput);
        assert!(matches!(
            engine,
            Error::Bounds(crabgen_engine::ChunkPos(1, -3))
        ));
    }

    #[test]
    fn out_of_range_light_reaches_the_caller_instead_of_waiting_for_input() {
        use crabgen_engine::activation_263::Error as Activation;

        let position = [17, 65, -1];
        assert!(deferred(&Error::Activation(Activation::Missing(position))));
        assert!(deferred(&Error::Activation(Activation::Deferred(position))));
        let invalid = Error::Activation(Activation::Brightness {
            position,
            value: 16,
        });
        let Blocked::Failure(error) = Blocked::engine(invalid) else {
            panic!("bad light was deferred");
        };
        let cause = error.get_ref().unwrap().downcast_ref::<Error>().unwrap();
        assert_eq!(cause.class(), ErrorClass::InvalidInput);
        assert_eq!(cause.class().retry(), crabgen_engine::Retry::CorrectInput);
    }

    #[test]
    fn fresh_callbacks_merge_transitive_destinations_in_traversal_order() {
        let [a, b, c, d] = [-2, -1, 0, 1].map(|x| ChunkPos::new(x, -1));
        let mut attempts = Vec::new();
        let groups = linked(
            &[a, b, c, d],
            |_| false,
            |positions| {
                attempts.push(positions.to_vec());
                if positions.contains(&b) && !positions.contains(&a) {
                    return Err(Blocked::Destination(a));
                }
                if positions.contains(&c) && !positions.contains(&b) {
                    return Err(Blocked::Destination(b));
                }
                Ok(positions.to_vec())
            },
        )
        .unwrap();
        assert_eq!(
            attempts,
            [vec![a], vec![b], vec![c], vec![d], vec![a, b, c]]
        );
        assert_eq!(groups.len(), 2);
        assert!(groups.contains(&vec![a, b, c]));
        assert!(groups.contains(&vec![d]));
    }

    #[test]
    fn empty_receivers_are_planned_only_when_requested_in_either_order() {
        let [receiver, source, idle] = [-1, 0, 1].map(|x| ChunkPos::new(x, -1));
        for targets in [[receiver, source, idle], [source, receiver, idle]] {
            let mut attempts = Vec::new();
            let groups = linked(
                &targets,
                |pos| pos != source,
                |positions| {
                    attempts.push(positions.to_vec());
                    if !positions.contains(&receiver) {
                        return Err(Blocked::Destination(receiver));
                    }
                    Ok(positions.to_vec())
                },
            )
            .unwrap();
            assert_eq!(attempts, [vec![source], vec![receiver, source]]);
            assert_eq!(groups, [vec![receiver, source]]);
        }
        let groups: Vec<Vec<ChunkPos>> =
            linked(&[idle, receiver], |_| true, |_| unreachable!()).unwrap();
        assert!(groups.is_empty());
    }

    #[test]
    fn unchanged_receiver_is_only_a_read_dependency() {
        use crate::nbt::Tag;
        let mut fields = ChunkData::new_flat(ChunkPos::new(0, 0), -4, 24, &[], "minecraft:plains")
            .unwrap()
            .into_nbt();
        fields.insert("PostProcessing", Tag::List(vec![Tag::List(Vec::new()); 24]));
        let data = ChunkData::from_nbt(fields).unwrap();
        assert!(data.terrain_rows_empty());
        assert!(!needs_publication(&data, &data.clone()));
        for (id, delay) in [("minecraft:gravel", 2), ("minecraft:water", 5)] {
            let row = Tag::Compound(
                [
                    ("i", Tag::String(id.into())),
                    ("x", Tag::Int(0)),
                    ("y", Tag::Int(0)),
                    ("z", Tag::Int(0)),
                    ("p", Tag::Int(0)),
                    ("t", Tag::Int(delay)),
                ]
                .into_iter()
                .collect(),
            );
            let mut updated = data.clone();
            if id == "minecraft:water" {
                updated.set_fluid_ticks(vec![row]);
            } else {
                updated.set_block_ticks(vec![row]);
            }
            assert_eq!(updated.terrain_tick_keys().unwrap().len(), 1);
            assert!(needs_publication(&data, &updated));
            assert!(!needs_publication(&updated, &updated.clone()));
        }
    }

    #[test]
    fn failed_or_unavailable_neighbor_retains_source_work() {
        let [a, b, c, d] = [0, 1, 2, 3].map(|x| ChunkPos::new(x, 1));
        let groups = linked(
            &[a, b, c],
            |_| false,
            |positions| match positions[0] {
                p if p == a => Err(Blocked::Unsupported),
                p if p == b => Err(Blocked::Destination(a)),
                p if p == c => Err(Blocked::Destination(d)),
                _ => Ok(positions.to_vec()),
            },
        )
        .unwrap();
        assert!(groups.is_empty());
    }
}
