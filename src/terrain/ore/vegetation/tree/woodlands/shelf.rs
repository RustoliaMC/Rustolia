//! ShelfMushroomDecorator for standing and fallen poplars.
use super::*;

const HORIZONTAL: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

pub(super) struct Shelf {
    chance: f32,
    states: [[u32; 2]; 4],
    water: u32,
    shelf: u32,
}

impl Shelf {
    pub(super) fn read(value: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let chance = float(&value["probability"])?;
        if value["type"] != "minecraft:shelf_mushroom" || !(0.0..=1.0).contains(&chance) {
            return Err(invalid("invalid shelf mushroom decorator"));
        }
        let mut states = [[0; 2]; 4];
        for (row, facing) in states.iter_mut().zip(["north", "east", "south", "west"]) {
            for (id, age) in row.iter_mut().zip(["0", "1"]) {
                *id = registry
                    .block_state_id(
                        "minecraft:shelf_mushroom",
                        &[("age", age), ("facing", facing)],
                    )
                    .ok_or_else(|| invalid("missing shelf mushroom state"))?;
            }
        }
        Ok(Self {
            chance,
            states,
            water: block_id(registry, "minecraft:water")?,
            shelf: block_id(registry, "minecraft:shelf_mushroom")?,
        })
    }

    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        logs: &[Pos],
        mut record: impl FnMut(Pos),
    ) {
        crate::terrain::trees::poplar::shelves(
            logs,
            random,
            self.chance,
            |[x, y, z], pos, i, fallen, random| {
                let at = grid.state(pos);
                let near = |[x, y, z]: Pos, id| {
                    HORIZONTAL
                        .iter()
                        .any(|&[dx, dz]| grid.state([x + dx, y, z + dz]).block == id)
                };
                if !at.plant.replaceable || at.block == self.water || near(pos, self.water) {
                    return false;
                }
                if fallen {
                    if near(pos, self.shelf) || near([x, y, z], self.shelf) {
                        return false;
                    }
                } else if grid.state([pos[0], y - 1, pos[2]]).block == self.shelf {
                    return false;
                }
                grid.set(pos, self.states[i][random.next_bounded(2) as usize]);
                record(pos);
                true
            },
        );
    }
}
