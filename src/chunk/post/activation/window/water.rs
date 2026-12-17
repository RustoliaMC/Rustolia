//! Validate one-cell water writes separately from the marked-cell edits.
//! The flowing target has no mark of its own. Its source determines the
//! position of the change and of the three scheduling attempts.

use super::{
    BTreeMap, BTreeSet, Change, Key, Kind, Plan, Pos, StateId, Window, invalid, io, registry_of,
    state_at,
};

#[derive(Default)]
pub(super) struct Pockets {
    sources: BTreeMap<Pos, Pos>,
    targets: BTreeSet<Pos>,
    visits: Vec<Visit>,
    // Includes suppressed requests, even those from unrelated marks.
    pub(super) attempts: u32,
}

struct Visit {
    source: Pos,
    target: Pos,
    order: u32,
}

struct Palette {
    air: u32,
    water: u32,
    walls: [u32; 2],
}

fn interior([x, y, z]: Pos) -> bool {
    (1..15).contains(&(x & 15)) && (1..15).contains(&(z & 15)) && (-63..319).contains(&y)
}

impl Palette {
    // Work back from the proposed target. Exactly one of its horizontal
    // neighbors must be still water. Both complete halos fit in one owner.
    fn source(&self, target: Pos, mut read: impl FnMut(Pos) -> io::Result<u32>) -> io::Result<Pos> {
        let [x, y, z] = target;
        if !interior(target) || read(target)? != self.air || read([x, y + 1, z])? != self.air {
            return Err(invalid("expected an interior dry water target"));
        }
        let wall = read([x, y - 1, z])?;
        if !self.walls.contains(&wall) {
            return Err(invalid("unsupported water pocket floor"));
        }
        let mut feeder = None;
        for [dx, dz] in [[-1, 0], [1, 0], [0, -1], [0, 1]] {
            let neighbor = [x + dx, y, z + dz];
            let state = read(neighbor)?;
            if state == wall {
                continue;
            }
            if state != self.water || !interior(neighbor) || feeder.is_some() {
                return Err(invalid("open or multiply fed water pocket"));
            }
            feeder = Some(neighbor);
        }
        let source @ [sx, _, sz] = feeder.ok_or_else(|| invalid("missing water source"))?;
        let (dx, dz) = (sx - x, sz - z);
        if read([sx + dx, y, sz + dz])? != self.water
            || read([sx, y + 1, sz])? != self.air
            || read([sx, y - 1, sz])? != wall
            || read([sx + dz, y, sz - dx])? != wall
            || read([sx - dz, y, sz + dx])? != wall
        {
            return Err(invalid("unsupported water source surroundings"));
        }
        Ok(source)
    }
}

impl Pockets {
    pub(super) fn discover(
        window: &Window<'_>,
        changes: &[Change],
        map: &impl Fn(StateId) -> Option<u32>,
    ) -> io::Result<Self> {
        let mut pockets = Self::default();
        let mut protected = BTreeSet::new();
        for change in changes {
            let target @ [x, y, z] = change.position;
            let data = window.inputs[window.destination(target)?];
            if data
                .block(x, y, z)
                .is_none_or(|state| *state.name() != "minecraft:air")
            {
                continue;
            }
            let registry = registry_of(data)?;
            let default = |name| {
                registry
                    .default_block_state(name)
                    .ok_or_else(|| invalid("missing pocket state"))
            };
            let palette = Palette {
                air: default("minecraft:air")?,
                water: default("minecraft:water")?,
                walls: [default("minecraft:stone")?, default("minecraft:deepslate")?],
            };
            let after = registry
                .block_state_id("minecraft:water", &[("level", "1")])
                .ok_or_else(|| invalid("missing shallow water"))?;
            let fluid = registry
                .block_metadata(after)
                .filter(|meta| meta.has_fluid)
                .and_then(|meta| registry.fluid_state(meta.fluid_state));
            if map(change.before) != Some(palette.air)
                || map(change.after) != Some(after)
                || registry.block_state_id("minecraft:water", &[("level", "0")])
                    != Some(palette.water)
                || fluid.is_none_or(|state| state.name != Kind::FlowingWater.id())
                || data
                    .find_block_entity_id(target, "minecraft:air")?
                    .is_some()
            {
                return Err(invalid("invalid air to shallow water replacement"));
            }
            let source = palette.source(target, |pos| {
                if pos != target {
                    protected.insert(pos);
                }
                Ok(state_at(data, pos)?.0)
            })?;
            if !pockets.targets.insert(target) || pockets.sources.insert(source, target).is_some() {
                return Err(invalid("repeated water pocket"));
            }
        }
        if changes
            .iter()
            .any(|change| protected.contains(&change.position))
        {
            return Err(invalid("another change affects the water pocket"));
        }
        Ok(pockets)
    }

    pub(super) fn is_target(&self, pos: Pos) -> bool {
        self.targets.contains(&pos)
    }

    pub(super) fn visit(&mut self, window: &Window<'_>, source: Pos) -> io::Result<Option<Pos>> {
        if self.targets.is_empty() {
            return Ok(None);
        }
        if self.is_target(source) {
            return Err(invalid("marked water pocket destination"));
        }
        if let Some(&target) = self.sources.get(&source) {
            self.visits.push(Visit {
                source,
                target,
                order: self.attempts,
            });
            self.attempts += 3;
            return Ok(Some(target));
        }
        // Other ordinary marks either schedule on all six faces or on none.
        // The window counts bubble notifications and revisits separately.
        let data = window.inputs[window.destination(source)?];
        let (_, state) = state_at(data, source)?;
        if matches!(state.name.as_str(), "minecraft:sand" | "minecraft:gravel")
            || state.name == "minecraft:glow_lichen"
                && state.pairs().any(|pair| pair == ("waterlogged", "true"))
        {
            self.attempts += 6;
        }
        Ok(None)
    }

    pub(super) fn check_queue(
        &self,
        window: &Window<'_>,
        plan: &Plan,
        pending: &[BTreeSet<Key>],
    ) -> io::Result<()> {
        if self.targets.is_empty() {
            return Ok(());
        }
        if self.visits.len() != self.targets.len() || self.attempts != plan.attempts {
            return Err(invalid("missing water source or incorrect attempt count"));
        }
        let mut ticks = plan.ticks.iter().peekable();
        let reserved = |pos| self.is_target(pos) || self.sources.contains_key(&pos);
        for &Visit {
            source,
            target,
            order,
        } in &self.visits
        {
            while let Some(tick) = ticks.next_if(|tick| tick.order < order) {
                if reserved(tick.position) {
                    return Err(invalid("misplaced water callback"));
                }
            }
            let prior = &pending[window.destination(source)?];
            let flow = (Kind::FlowingWater, target);
            let still = (Kind::Water, source);
            // onPlace, neighborChanged, updateShape. The last request repeats
            // the source key. It always consumes an order and never appends.
            let expected = [
                (!prior.contains(&flow)).then_some(flow),
                (!prior.contains(&still)).then_some(still),
                None,
            ];
            for (offset, key) in (0..3).zip(expected) {
                let actual = ticks
                    .next_if(|tick| tick.order == order + offset)
                    .map(|tick| (tick.kind, tick.position));
                if actual != key {
                    return Err(invalid("unexpected water callback sequence"));
                }
            }
        }
        if ticks.any(|tick| reserved(tick.position)) {
            return Err(invalid("extra water callback"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Tick;
    use super::*;
    use crate::{chunk::ChunkData, region::ChunkPos};

    const PALETTE: Palette = Palette {
        air: 0,
        water: 89,
        walls: [1, 33774],
    };

    fn shape(source: Pos, [dx, dz]: [i32; 2], wall: u32) -> (Pos, BTreeMap<Pos, u32>) {
        let [x, y, z] = source;
        let target = [x + dx, y, z + dz];
        let mut cells = BTreeMap::new();
        for [x, y, z] in [source, target] {
            for [a, b] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                cells.insert([x + a, y, z + b], wall);
            }
            cells.insert([x, y - 1, z], wall);
            cells.insert([x, y + 1, z], PALETTE.air);
        }
        cells.insert(source, PALETTE.water);
        cells.insert([x - dx, y, z - dz], PALETTE.water);
        cells.insert(target, PALETTE.air);
        (target, cells)
    }

    #[test]
    fn all_twelve_cells_must_match_the_one_outlet_shape() {
        for (source, wall) in [([-8, -63, -8], 1), ([16444, -24, 16502], 33774)] {
            for dir in [[-1, 0], [1, 0], [0, -1], [0, 1]] {
                let (target, cells) = shape(source, dir, wall);
                assert_eq!(cells.len(), 12);
                let mut reads = BTreeSet::new();
                let actual = PALETTE.source(target, |pos| {
                    reads.insert(pos);
                    Ok(cells[&pos])
                });
                assert_eq!(actual.unwrap(), source);
                assert_eq!(reads.len(), 12);
                for (&at, &original) in &cells {
                    for value in [0, 1, 89, 90, 33774] {
                        if original != value {
                            assert!(
                                PALETTE
                                    .source(target, |p| {
                                        Ok(if at == p { value } else { cells[&p] })
                                    })
                                    .is_err()
                            );
                        }
                    }
                }
            }
        }
        for pos in [[-16, 0, -9], [-2, 0, -9], [-8, -64, -8], [-8, 319, -8]] {
            let (target, cells) = shape(pos, [1, 0], 1);
            assert!(PALETTE.source(target, |p| Ok(cells[&p])).is_err());
        }
    }

    #[test]
    fn callbacks_require_both_keys_in_their_original_slots_and_one_rejected_slot() {
        let source = [-8, -24, -8];
        let target = [-9, -24, -8];
        let image =
            ChunkData::new_flat(ChunkPos::new(-1, -1), -4, 24, &[], "minecraft:plains").unwrap();
        let inputs = [&image];
        let window = Window {
            inputs: &inputs,
            marks: vec![source],
            passive: [false; 9],
        };
        let pockets = Pockets {
            sources: [(source, target)].into(),
            targets: [target].into(),
            visits: vec![Visit {
                source,
                target,
                order: 6,
            }],
            attempts: 9,
        };
        let flow = Tick {
            kind: Kind::FlowingWater,
            position: target,
            order: 6,
        };
        let still = Tick {
            kind: Kind::Water,
            position: source,
            order: 7,
        };
        let first = Tick {
            kind: Kind::Sand,
            position: [-2, -24, -8],
            order: 0,
        };
        for mask in 0..4 {
            let mut pending = [BTreeSet::new()];
            let mut plan = Plan {
                ticks: vec![first],
                attempts: 9,
            };
            for (flag, tick) in [(1, flow), (2, still)] {
                if mask & flag != 0 {
                    pending[0].insert((tick.kind, tick.position));
                } else {
                    plan.ticks.push(tick);
                }
            }
            pockets.check_queue(&window, &plan, &pending).unwrap();
            plan.ticks.push(Tick { order: 8, ..still });
            assert!(pockets.check_queue(&window, &plan, &pending).is_err());
        }
        for ticks in [
            vec![first, flow],
            vec![first, still],
            vec![first, Tick { order: 5, ..flow }, still],
            vec![first, flow, Tick { order: 8, ..still }],
            vec![
                first,
                Tick {
                    kind: Kind::Water,
                    ..flow
                },
                still,
            ],
            vec![first, Tick { order: 6, ..still }, Tick { order: 7, ..flow }],
        ] {
            let plan = Plan { ticks, attempts: 9 };
            assert!(
                pockets
                    .check_queue(&window, &plan, &[BTreeSet::new()])
                    .is_err()
            );
        }
    }
}
