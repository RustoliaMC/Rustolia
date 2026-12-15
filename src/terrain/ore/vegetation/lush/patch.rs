//! VegetationPatchFeature and WaterloggedVegetationPatchFeature.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum PatchKind {
    Pale,
    Floor,
    Ceiling,
    Clay,
}

pub(in crate::terrain::ore::vegetation) struct Ground {
    kind: PatchKind,
    replaceable: Vec<u32>,
    block: u32,
}

pub(super) enum Cover {
    Moss([u32; 6]),
    Vines(CaveVines),
    Dripleaf(Dripleaf),
}

impl Cover {
    pub(super) fn moss(registry: &RegistrySnapshot) -> io::Result<Self> {
        Ok(Self::Moss([
            state(registry, "minecraft:flowering_azalea")?,
            state(registry, "minecraft:azalea")?,
            state(registry, "minecraft:moss_carpet")?,
            state(registry, "minecraft:short_grass")?,
            properties(registry, "minecraft:tall_grass", &[("half", "lower")])?,
            properties(registry, "minecraft:tall_grass", &[("half", "upper")])?,
        ]))
    }
}

// Java uses a HashSet for each pass. Re-sort after filtering water cells
// since the second set can have a different table size.
pub(super) fn hash_order(surface: &mut [Pos]) {
    let capacity = (surface.len() * 4).div_ceil(3).next_power_of_two().max(16);
    surface.sort_by_key(|&p| crate::terrain::trees::bucket(p, capacity));
}

impl Ground {
    pub(in crate::terrain::ore::vegetation) fn pale(
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        Self::read(root, registry, PatchKind::Pale)
    }

    pub(super) fn read(
        root: &Value,
        registry: &RegistrySnapshot,
        kind: PatchKind,
    ) -> io::Result<Self> {
        let (tag, block) = match kind {
            PatchKind::Pale => ("minecraft:moss_replaceable", "minecraft:pale_moss_block"),
            PatchKind::Clay => ("minecraft:lush_ground_replaceable", "minecraft:clay"),
            _ => ("minecraft:moss_replaceable", "minecraft:moss_block"),
        };
        Ok(Self {
            kind,
            replaceable: list(&root["tags"][tag])?
                .iter()
                .map(|id| block_id(registry, text(id)?))
                .collect::<io::Result<_>>()?,
            block: state(registry, block)?,
        })
    }

    pub(in crate::terrain::ore::vegetation) fn surface(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
        pool: bool,
    ) -> Vec<Pos> {
        let (min, max, edge) = match self.kind {
            PatchKind::Pale => (2, 4, 0.75),
            PatchKind::Clay => (4, 7, 0.7),
            _ => (4, 7, 0.3),
        };
        let rx = random.next_int_inclusive(min, max) + 1;
        let rz = random.next_int_inclusive(min, max) + 1;
        let range = if matches!(self.kind, PatchKind::Clay) && !pool {
            2
        } else {
            5
        };
        let inward = if matches!(self.kind, PatchKind::Ceiling) {
            1
        } else {
            -1
        };
        let mut surface = Vec::new();
        for dx in -rx..=rx {
            for dz in -rz..=rz {
                let edges = i32::from(dx.abs() == rx) + i32::from(dz.abs() == rz);
                if edges == 2 || (edges == 1 && random.next_float() > edge) {
                    continue;
                }
                let mut pos = [x + dx, y, z + dz];
                for _ in 0..range {
                    if !grid.air(pos) {
                        break;
                    }
                    pos[1] += inward;
                }
                for _ in 0..range {
                    if grid.air(pos) {
                        break;
                    }
                    pos[1] -= inward;
                }
                if !grid.air(pos) {
                    continue;
                }
                pos[1] += inward;
                let face = if inward > 0 { 0 } else { 1 };
                if grid.state(pos).plant.faces & (1 << face) == 0 {
                    continue;
                }
                let depth = match self.kind {
                    PatchKind::Ceiling => 1 + random.next_bounded(2),
                    PatchKind::Clay => 3 + i32::from(random.next_float() < 0.8),
                    _ => 1,
                };
                let mut cell = pos;
                let mut valid = true;
                for i in 0..depth {
                    // An already matching layer counts but does not advance
                    // the mutable position in the pinned placeGround method.
                    if grid.state_id(cell) == self.block {
                        continue;
                    }
                    if !self.replaceable.contains(&grid.state(cell).block) {
                        valid = i != 0;
                        break;
                    }
                    grid.set(cell, self.block);
                    cell[1] += inward;
                }
                if valid {
                    surface.push(pos);
                }
            }
        }
        hash_order(&mut surface);
        surface
    }

    pub(super) fn decorate(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        origin: Pos,
        cover: &Cover,
    ) -> bool {
        let pool = matches!(cover, Cover::Dripleaf(_)) && !random.next_boolean();
        let mut surface = self.surface(grid, random, origin, pool);
        let chance = match cover {
            Cover::Moss(_) => 0.8,
            Cover::Vines(_) => 0.08,
            Cover::Dripleaf(leaves) if pool => {
                leaves.fill(grid, &mut surface);
                0.1
            }
            Cover::Dripleaf(_) => 0.05,
        };
        for &[x, y, z] in &surface {
            if random.next_float() >= chance {
                continue;
            }
            match cover {
                Cover::Moss(blocks) => {
                    let pos = [x, y + 1, z];
                    let i = match random.next_bounded(96) {
                        0..=3 => 0,
                        4..=10 => 1,
                        11..=35 => 2,
                        36..=85 => 3,
                        _ => 4,
                    };
                    if i == 4 {
                        let above = [x, y + 2, z];
                        let old = grid.state(above);
                        if !old.air && (old.plant.fluid || !old.plant.replaceable) {
                            continue;
                        }
                        grid.set(above, blocks[5]);
                    }
                    grid.set(pos, blocks[i]);
                }
                Cover::Vines(vines) => vines.place(grid, random, [x, y - 1, z], true),
                Cover::Dripleaf(leaves) => {
                    leaves.place(grid, random, [x, y + i32::from(!pool), z], pool)
                }
            }
        }
        !surface.is_empty()
    }
}
