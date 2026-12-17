//! FossilFeature uses a single rotation and origin for its two palettes.
//! The placement random drives both BlockRotProcessor passes.
use super::{Grid, Pos, Random, RandomSource, RegistrySnapshot, Template, Value, invalid, io};
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{list, text};

pub(in crate::terrain::ore) struct Fossil {
    shapes: Vec<(Template, Template)>,
    protected: Vec<u32>,
    liquids: [u32; 2],
    coal: u32,
    ore: u32,
}

impl Fossil {
    pub(in crate::terrain::ore) fn read(
        key: &str,
        def: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let (processor, ore) = match key {
            "minecraft:fossil_upper" => ("minecraft:fossil_coal", "minecraft:coal_ore"),
            "minecraft:fossil_lower" => (
                "minecraft:fossil_diamonds",
                "minecraft:deepslate_diamond_ore",
            ),
            _ => return Err(invalid("unknown fossil placement")),
        };
        let bodies = list(&def["fossil_structures"])?;
        let overlays = list(&def["overlay_structures"])?;
        if def["max_empty_corners_allowed"] != 4
            || def["fossil_processors"] != "minecraft:fossil_rot"
            || def["overlay_processors"] != processor
            || bodies.len() != 8
            || overlays.len() != bodies.len()
        {
            return Err(invalid("invalid fossil processors"));
        }
        let template = |key: &str| {
            let t = Template::read(&root["feature_templates"][key], root, registry)?;
            if !t.entities.is_empty() || t.size[0] > 32 || t.size[2] > 32 {
                return Err(invalid("invalid fossil template"));
            }
            Ok(t)
        };
        let mut shapes = Vec::with_capacity(bodies.len());
        for (base, overlay) in bodies.iter().zip(overlays) {
            let base = text(base)?;
            let overlay = text(overlay)?;
            if !base.starts_with("minecraft:fossil/") || overlay.strip_suffix("_coal") != Some(base)
            {
                return Err(invalid("mismatched fossil templates"));
            }
            shapes.push((template(base)?, template(overlay)?));
        }
        let protected = list(&root["tags"]["minecraft:features_cannot_replace"])?
            .iter()
            .map(|id| block_id(registry, text(id)?))
            .collect::<io::Result<Vec<_>>>()?;
        if protected.is_empty() {
            return Err(invalid("missing fossil protection rules"));
        }
        Ok(Self {
            shapes,
            protected,
            liquids: [
                block_id(registry, "minecraft:water")?,
                block_id(registry, "minecraft:lava")?,
            ],
            coal: registry
                .default_block_state("minecraft:coal_ore")
                .ok_or_else(|| invalid("missing coal ore"))?,
            ore: registry
                .default_block_state(ore)
                .ok_or_else(|| invalid("missing fossil ore"))?,
        })
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, mut y, z]: Pos,
    ) -> io::Result<bool> {
        let turn = random.next_bounded(4) as usize;
        let (base, overlay) = &self.shapes[random.next_bounded(self.shapes.len() as i32) as usize];
        let [w, height, d] = base.size;
        let (width, depth) = if turn.is_multiple_of(2) {
            (w, d)
        } else {
            (d, w)
        };
        let (x0, z0) = (x - width / 2, z - depth / 2);
        for u in x0..x0 + width {
            for v in z0..z0 + depth {
                y = y.min(grid.ocean_floor_wg(u, v));
            }
        }
        y = (y - 15 - random.next_bounded(10)).max(grid.decorator.min_y + 10);
        let mut empty = 0;
        for u in [x0, x0 + width - 1] {
            for v in [z0, z0 + depth - 1] {
                for h in [y, y + height - 1] {
                    let state = grid.state([u, h, v]);
                    if state.air || self.liquids.contains(&state.block) {
                        empty += 1;
                    }
                }
            }
        }
        if empty > 4 {
            return Ok(false);
        }

        // StructureTemplate.getZeroPositionWithTransform with Mirror.NONE.
        // Template stores cells relative to the unrotated center, so account
        // for that offset separately for each palette (also for even sizes).
        let (ox, oz) = [(0, 0), (d - 1, 0), (w - 1, d - 1), (0, w - 1)][turn];
        for (shape, chance, replace) in [(base, 0.9f32, false), (overlay, 0.1f32, true)] {
            let (u, v) = (shape.size[0] / 2, shape.size[2] / 2);
            let (dx, dz) = [(u, v), (-v, u), (-u, -v), (v, -u)][turn];
            let center = [x0 + ox + dx, y, z0 + oz + dz];
            shape.place_rotated(grid, random, center, turn, |grid, random, p, id| {
                if random.next_float() > chance
                    || (p[0] >> 4).abs_diff(x >> 4) > 1
                    || (p[2] >> 4).abs_diff(z >> 4) > 1
                    || self.protected.contains(&grid.state(p).block)
                {
                    return None;
                }
                Some(if replace && id == self.coal {
                    self.ore
                } else {
                    id
                })
            })?;
        }
        Ok(true)
    }
}
