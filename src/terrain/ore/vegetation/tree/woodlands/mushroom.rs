//! AbstractHugeMushroomFeature and the two vanilla cap layouts.
use super::*;
use crate::terrain::mushroom::MushroomShape;

pub(super) struct Mushroom {
    shape: MushroomShape,
    substrate: Vec<u32>,
    replaceable: Vec<u32>,
    stem: u32,
}

impl Mushroom {
    pub(super) fn read(row: &Value, root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let def = &row["definition"];
        let (red, block, tag, radius) = match text(&def["type"])? {
            "minecraft:huge_red_mushroom" => (
                true,
                "minecraft:red_mushroom_block",
                "minecraft:huge_red_mushroom_can_place_on",
                2,
            ),
            "minecraft:huge_brown_mushroom" => (
                false,
                "minecraft:brown_mushroom_block",
                "minecraft:huge_brown_mushroom_can_place_on",
                3,
            ),
            _ => return Err(invalid("unknown huge mushroom type")),
        };
        if !list(&row["placement"])?.is_empty()
            || def.get("foliage_radius").map(int).transpose()?.unwrap_or(2) != radius
            || def["cap_provider"]["id"] != block
            || def["stem_provider"]["id"] != "minecraft:mushroom_stem"
            || def["can_place_on"]["tag"] != tag
        {
            return Err(invalid("unsupported huge mushroom"));
        }
        let blocks = |name: &str| {
            list(&root["tags"][name])?
                .iter()
                .map(|item| block_id(registry, text(item)?))
                .collect::<io::Result<Vec<_>>>()
        };
        Ok(Self {
            shape: MushroomShape::new(registry, red)?,
            substrate: blocks(tag)?,
            replaceable: blocks("minecraft:replaceable_by_mushrooms")?,
            stem: common::state(&def["stem_provider"], registry)?,
        })
    }

    pub(super) fn place(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> bool {
        let height = MushroomShape::height(random);
        let min = grid.decorator.min_y;
        if y <= min
            || y + height + 1 >= min + grid.decorator.height as i32
            || !self.substrate.contains(&grid.state([x, y - 1, z]).block)
            || !self.shape.fits([x, y, z], height, |pos| {
                grid.air(pos) || tree.info(grid, pos).leaf.is_some()
            })
        {
            return false;
        }
        for (pos, block) in self.shape.blocks([x, y, z], height, self.stem) {
            let current = grid.state(pos);
            if current.air || self.replaceable.contains(&current.block) {
                grid.set(pos, block);
            }
        }
        true
    }
}
