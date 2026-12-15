use super::*;
use crate::terrain::fungus::{Part, Site, grow};

pub(super) struct Fungus {
    base: u32,
    replaceable: Vec<u32>,
    air: u32,
    stem: u32,
    hat: u32,
    light: u32,
    vines: Option<vines::Stems>,
}

impl Fungus {
    pub(super) fn read(
        registry: &RegistrySnapshot,
        def: &Value,
        crimson: bool,
    ) -> io::Result<Self> {
        let (base, stem, hat) = if crimson {
            (
                "minecraft:crimson_nylium",
                "minecraft:crimson_stem",
                "minecraft:nether_wart_block",
            )
        } else {
            (
                "minecraft:warped_nylium",
                "minecraft:warped_stem",
                "minecraft:warped_wart_block",
            )
        };
        let targets = &def["replaceable_blocks"]["blocks"];
        if *def
            != json!({"type":"minecraft:huge_fungus","valid_base_block":base,"hat_state":hat,
                "stem_state":stem,"decor_state":"minecraft:shroomlight",
                "replaceable_blocks":{"type":"minecraft:matching_blocks","blocks":targets}})
        {
            return Err(invalid("invalid huge fungus"));
        }
        Ok(Self {
            base: block_id(registry, base)?,
            replaceable: blocks(registry, targets)?,
            air: state(registry, "minecraft:air")?,
            stem: state(registry, stem)?,
            hat: state(registry, hat)?,
            light: state(registry, "minecraft:shroomlight")?,
            vines: crimson
                .then(|| vines::Stems::read(registry, "minecraft:weeping_vines"))
                .transpose()?,
        })
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos) -> bool {
        if grid.state([x, y - 1, z]).block != self.base {
            return false;
        }
        let limit = grid.decorator.noise_height as i32;
        grow(
            &mut Natural { fungus: self, grid },
            random,
            [x, y, z],
            self.vines.is_some(),
            Some(limit),
        )
    }
}

struct Natural<'a, 'b, 'c> {
    fungus: &'a Fungus,
    grid: &'a mut Grid<'b, 'c>,
}

impl Site for Natural<'_, '_, '_> {
    fn replace(&mut self, pos: Pos, stem: bool) -> bool {
        let state = self.grid.state(pos);
        state.plant.replaceable || stem && self.fungus.replaceable.contains(&state.block)
    }

    fn air(&self, pos: Pos) -> bool {
        self.grid.air(pos)
    }

    fn hat(&self, pos: Pos) -> bool {
        self.grid.state_id(pos) == self.fungus.hat
    }

    fn place(&mut self, pos: Pos, part: Part) {
        let fungus = self.fungus;
        let id = match part {
            Part::Air => fungus.air,
            Part::Stem => fungus.stem,
            Part::Hat => fungus.hat,
            Part::Light => fungus.light,
            Part::Vine => fungus.vines.as_ref().unwrap().hanging_state(None),
            Part::Tip(age) => fungus.vines.as_ref().unwrap().hanging_state(Some(age)),
        };
        self.grid.set(pos, id);
    }
}
