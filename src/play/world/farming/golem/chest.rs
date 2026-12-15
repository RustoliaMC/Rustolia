//! CarvedPumpkinBlock's final, two-cell pattern. Preserve the original
//! metal for the mob even if joining a younger chest changes the block.
use super::super::copper::Copper;
use super::*;
use crate::chunk::{ChestPair, StorageGrid};
use crate::scheduler::TickWorld;

fn metal(state: &BlockState) -> Option<Copper> {
    Copper::from_state(state).filter(|m| m.family == "copper")
}

pub(super) fn find(patch: &Patch<'_>, pos: Pos) -> Option<Vec<Pos>> {
    // A one-column pattern has no lateral offsets, but BlockPattern
    // still orders the nonparallel up vectors by their forward vector.
    for origin in origins(pos).filter(|p| (0..3).all(|axis| p[axis] - pos[axis] < 2)) {
        if !patch.block(origin).as_ref().is_some_and(head) {
            continue;
        }
        for forward in DIRECTIONS {
            for up in DIRECTIONS {
                if up == forward || up.map(|n| -n) == forward {
                    continue;
                }
                let base = at(origin, [0; 3], up, 1);
                if patch.block(base).as_ref().and_then(metal).is_some() {
                    return Some(vec![origin, base]);
                }
            }
        }
    }
    None
}

pub(super) struct Plan {
    pos: Pos,
    state: BlockState,
    partner: Option<(Pos, BlockState)>,
    age: u8,
}

impl Plan {
    pub(super) fn prepare(
        patch: &Patch<'_>,
        top: Pos,
        pos: Pos,
        owner: &TickWorld,
    ) -> Option<Self> {
        for p in [top, pos] {
            if !patch.terrain.get(&cell(p))?.bed_space(p) {
                return None;
            }
        }
        let source = metal(&patch.block(pos)?)?;
        let item = Copper {
            family: "copper_chest",
            ..source
        }
        .name();
        let pumpkin = patch.block(top)?;
        let yaw = match pumpkin
            .property("facing")
            .map(|s| s.to_string_lossy())
            .as_deref()
        {
            None | Some("north") => 0.,
            Some("east") => 90.,
            Some("south") => 180.,
            Some("west") => 270.,
            _ => return None,
        };
        let state = ChestPair::placement_for(&item, pos, yaw, [0, 1, 0], false, false, |at| {
            patch.block(at)
        });
        patch.registry.block_id(&state)?;
        let partner = if let Some(pair) = ChestPair::from_half(pos, &state) {
            let p = pair.partner(pos)?;
            let key = cell(p);
            if !owner.owns(key) || patch.writing.contains(&key) {
                return None;
            }
            let other = patch.block(p)?;
            let mate = pair.update_partner(p, &other, true)?;
            patch.registry.block_id(&mate)?;
            StorageGrid::for_block(&other, 3)?
                .read(patch.terrain.get(&key)?, p, patch.registry)
                .ok()?;
            Some((p, mate))
        } else {
            None
        };
        Some(Self {
            pos,
            state,
            partner,
            age: source.stage as u8,
        })
    }

    pub(super) fn install(
        self,
        patch: &mut Patch<'_>,
        mob: &mut crate::mobs::Mob,
    ) -> io::Result<()> {
        // A newly constructed golem inherits only weathering, never wax.
        mob.copper.as_mut().unwrap().weather = self.age;
        for (pos @ [x, y, z], new) in std::iter::once((self.pos, self.state)).chain(self.partner) {
            let data = Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap());
            let old = data
                .set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?;
            if pos == self.pos {
                let grid = StorageGrid::for_block(&new, 3)
                    .ok_or_else(|| invalid("missing copper chest"))?;
                grid.place_named(data, pos, None, patch.registry)?;
            }
            patch.batch.notify_neighbors.push(patch.batch.edits.len());
            patch.batch.edits.push(Edit {
                pos,
                old,
                new,
                revision: data.block_revision(),
                fire_delay: None,
                thawed: false,
            });
        }
        Ok(())
    }
}
