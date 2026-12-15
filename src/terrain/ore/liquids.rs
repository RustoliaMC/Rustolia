//! StructureTemplate.placeInWorld restores source fluids as each template
//! block is placed. The second pass fills from unlocked source neighbors
//! until an entire pass makes no progress.
use crate::registry::RegistrySnapshot;
use std::collections::HashSet;

type Pos = [i32; 3];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::terrain) enum Source {
    #[default]
    Empty,
    Water,
    Lava,
}

impl Source {
    pub(in crate::terrain) fn at(registry: &RegistrySnapshot, id: u32) -> Self {
        match registry
            .block_metadata(id)
            .filter(|m| m.has_fluid)
            .and_then(|m| registry.fluid_state(m.fluid_state))
            .map(|f| f.name.as_str())
        {
            Some("minecraft:water") => Self::Water,
            Some("minecraft:lava") => Self::Lava,
            _ => Self::Empty,
        }
    }
}

pub(in crate::terrain) fn wet_state(registry: &RegistrySnapshot, id: u32) -> u32 {
    let Some(state) = registry.block_state(id) else {
        return id;
    };
    if !state.pairs().any(|pair| pair == ("waterlogged", "false")) {
        return id;
    }
    let pairs = state
        .pairs()
        .map(|(key, v)| (key, if key == "waterlogged" { "true" } else { v }))
        .collect::<Vec<_>>();
    registry.block_state_id(&state.name, &pairs).unwrap_or(id)
}

#[derive(Default)]
pub(in crate::terrain) struct Waterlogging {
    locked: HashSet<Pos>,
    pending: Vec<(Pos, u32, u32)>,
}

impl Waterlogging {
    pub(in crate::terrain) fn place(
        &mut self,
        pos: Pos,
        id: u32,
        wet: u32,
        new: Source,
        old: impl FnOnce() -> Source,
    ) -> u32 {
        if new != Source::Empty {
            self.locked.insert(pos);
        } else if id != wet {
            match old() {
                Source::Water => return wet,
                Source::Lava => {}
                Source::Empty => self.pending.push((pos, id, wet)),
            }
        }
        id
    }

    pub(in crate::terrain) fn fill_grid(
        self,
        grid: &mut super::Grid<'_, '_>,
        write: impl FnMut(&mut super::Grid<'_, '_>, Pos, u32),
    ) {
        let Ok(()) = self.fill(
            grid,
            |grid, p| {
                let id = grid.template_state(p);
                Ok::<_, std::convert::Infallible>((
                    id,
                    grid.decorator.states[id as usize].plant.source,
                ))
            },
            write,
        );
    }

    pub(in crate::terrain) fn fill<C, E>(
        mut self,
        world: &mut C,
        read: impl Fn(&C, Pos) -> Result<(u32, Source), E>,
        mut write: impl FnMut(&mut C, Pos, u32),
    ) -> Result<(), E> {
        let mut next = Vec::new();
        while !self.pending.is_empty() {
            let count = self.pending.len();
            for (pos @ [x, y, z], dry, wet) in self.pending.drain(..) {
                let (current, mut source) = read(world, pos)?;
                if current != dry {
                    continue;
                }
                for other in [
                    [x, y + 1, z],
                    [x, y, z - 1],
                    [x + 1, y, z],
                    [x, y, z + 1],
                    [x - 1, y, z],
                ] {
                    if source != Source::Empty {
                        break;
                    }
                    if !self.locked.contains(&other) {
                        source = read(world, other)?.1;
                    }
                }
                match source {
                    Source::Water => write(world, pos, wet),
                    // An encountered source terminates the search even
                    // when a water-only container cannot accept its fluid.
                    Source::Lava => {}
                    Source::Empty => next.push((pos, dry, wet)),
                }
            }
            if next.len() == count {
                break;
            }
            std::mem::swap(&mut next, &mut self.pending);
        }
        Ok(())
    }
}

impl super::Grid<'_, '_> {
    // A retry may inspect one column past the decorated template. An absent
    // column cannot contribute a source to this window.
    pub(in crate::terrain) fn template_state(&self, pos: Pos) -> u32 {
        let x = ((pos[0] >> 4) - self.nw_x) as usize;
        let z = ((pos[2] >> 4) - self.nw_z) as usize;
        if x >= self.width || z >= self.chunks.len() / self.width {
            0
        } else {
            self.state_id(pos)
        }
    }
}
