use super::*;

#[derive(Deserialize)]
struct Cell {
    pos: Pos,
    name: String,
}

#[derive(Deserialize)]
struct Change {
    pos: Pos,
    name: String,
    axis: Option<Axis>,
    flags: u8,
}

#[derive(Deserialize)]
pub(super) struct Case {
    nether: bool,
    target: Pos,
    axis: Axis,
    radius: i32,
    floor: i32,
    ceiling: Option<i32>,
    border: f64,
    cells: Vec<Cell>,
    min: Option<Pos>,
    edits: Vec<Change>,
}

impl Case {
    pub(super) fn check(self, i: usize, registry: &RegistrySnapshot, fluids: &Fluids) -> i32 {
        use BuiltinDimension::{Nether, Overworld};
        let dim = if self.nether { Nether } else { Overworld };
        let mut search = Search::new(
            dim,
            dim,
            self.target.map(f64::from),
            BorderState {
                size: self.border,
                ..WorldBorder::default().at(0)
            },
            29_999_984,
        );
        search.ceiling = self.ceiling;
        let mut chunks = HashMap::new();
        let height = (self.floor + 1 - dim.build_range().start) as u16;
        let layers = [(height, BlockState::new("minecraft:stone"))];
        let [x, _, z] = self.target;
        let margin = self.radius + 2;
        for cz in (z - margin) >> 4..=(z + margin) >> 4 {
            for cx in (x - margin) >> 4..=(x + margin) >> 4 {
                let pos = ChunkPos::new(cx, cz);
                chunks.insert(
                    pos,
                    ChunkData::new_flat(
                        pos,
                        dim.min_section(),
                        dim.sections(),
                        &layers,
                        "minecraft:plains",
                    )
                    .unwrap(),
                );
            }
        }
        for Cell {
            pos: [x, y, z],
            name,
        } in self.cells
        {
            chunks
                .get_mut(&ChunkPos::new(x >> 4, z >> 4))
                .unwrap()
                .set_block(x, y, z, BlockState::new(name.as_str()))
                .unwrap();
        }
        let plan = search
            .create(self.axis, self.radius, registry, fluids, |pos| {
                chunks.get(&pos)
            })
            .unwrap();
        let expected = self.min.map(|min| Frame {
            min,
            axis: self.axis,
            width: 2,
            height: 3,
        });
        assert_eq!(plan.as_ref().map(|p| p.frame), expected, "frame row {i}");
        let edits = plan.map(|p| p.edits).unwrap_or_default();
        assert_eq!(edits.len(), self.edits.len(), "edit count row {i}");
        for (edit, change) in edits.iter().zip(self.edits) {
            let mut block = BlockState::new(change.name.as_str());
            if let Some(axis) = change.axis {
                block = block.with_property("axis", axis.name());
            }
            assert_eq!(
                (edit.pos, &edit.state, edit.flags),
                (change.pos, &block, change.flags),
                "edit row {i}"
            );
        }
        edits.len() as i32
    }
}
