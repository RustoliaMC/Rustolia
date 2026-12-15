//! MiscOverworldPlacements. The forest rock uses BlockBlobFeature while a
//! well overlays three independently rotated templates at one sampled site.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::read::{list, text};
use serde_json::Value;
use template_feature::Template;

pub(super) enum Surface {
    Rock { base: Vec<u32>, mossy: u32 },
    Well { body: Template, sand: Template },
}

impl Surface {
    pub(super) fn read(
        row: &Value,
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Count, Placement, Feature)> {
        let [count, square, height, extra @ .., biome] = list(&row["placement"])? else {
            return Err(invalid("missing surface feature placement"));
        };
        if square["type"] != "minecraft:in_square"
            || height["type"] != "minecraft:heightmap"
            || height["heightmap"] != "MOTION_BLOCKING"
            || biome["type"] != "minecraft:biome"
        {
            return Err(invalid("unexpected surface feature placement"));
        }
        let count = Count::read(count)?;
        let def = &row["definition"];
        let (placement, feature) = match (text(&row["name"])?, &count, extra) {
            ("minecraft:forest_rock", Count::Fixed(2), [])
                if def["type"] == "minecraft:block_blob"
                    && def["can_place_on"]["type"] == "minecraft:matching_block_tag"
                    && def["can_place_on"]["tag"] == "minecraft:forest_rock_can_place_on" =>
            {
                let base = list(&root["tags"]["minecraft:forest_rock_can_place_on"])?
                    .iter()
                    .map(|v| compile::block_id(registry, text(v)?))
                    .collect::<io::Result<Vec<_>>>()?;
                let mossy = common::state(&def["state"], registry)?;
                if base.is_empty()
                    || registry.default_block_state("minecraft:mossy_cobblestone") != Some(mossy)
                {
                    return Err(invalid("invalid forest rock blocks"));
                }
                (
                    Placement::Patch {
                        map: PlantMap::Motion,
                        rare: None,
                    },
                    Self::Rock { base, mossy },
                )
            }
            ("minecraft:desert_well", Count::Rare(1000), [offset, filter])
                if def["type"] == "minecraft:overlay"
                    && offset["type"] == "minecraft:offset"
                    && offset["x"] == 0
                    && offset["y"] == -1
                    && offset["z"] == 0
                    && filter["type"] == "minecraft:block_predicate_filter" =>
            {
                let filter = Predicate::well(&filter["predicate"], registry)?;
                let templates = &root["feature_templates"];
                let body =
                    Template::read(&templates["minecraft:desert_well/well"], root, registry)?;
                let sand = Template::read(
                    &templates["minecraft:desert_well/suspicious_sand"],
                    root,
                    registry,
                )?;
                (
                    Placement::Heightmap {
                        motion: true,
                        dy: -1,
                        filter,
                    },
                    Self::Well { body, sand },
                )
            }
            _ => return Err(invalid("unexpected surface feature definition")),
        };
        Ok((count, placement, Feature::Surface(Box::new(feature))))
    }

    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [mut x, mut y, mut z]: [i32; 3],
    ) -> io::Result<bool> {
        match self {
            Self::Rock { base, mossy } => {
                let bottom = grid.decorator.min_y + 3;
                while y > bottom && !base.contains(&grid.state([x, y - 1, z]).block) {
                    y -= 1;
                }
                if y <= bottom {
                    return Ok(false);
                }
                for _ in 0..3 {
                    let [xr, yr, zr] = std::array::from_fn(|_| random.next_bounded(2));
                    let radius = (xr + yr + zr) as f32 * 0.333 + 0.5;
                    for dz in -zr..=zr {
                        for dy in -yr..=yr {
                            for dx in -xr..=xr {
                                if (dx * dx + dy * dy + dz * dz) as f32 <= radius * radius {
                                    grid.set([x + dx, y + dy, z + dz], *mossy);
                                }
                            }
                        }
                    }
                    x += random.next_bounded(2) - 1;
                    y -= random.next_bounded(2);
                    z += random.next_bounded(2) - 1;
                }
            }
            Self::Well { body, sand } => {
                // WeightedList consumes a draw even for a lone template.
                random.next_bounded(1);
                body.place(grid, random, [x, y - 2, z])?;
                for depth in [1, 2] {
                    let [dx, dz] =
                        [[0, 0], [-1, 0], [0, 1], [1, 0], [0, -1]][random.next_bounded(5) as usize];
                    random.next_bounded(1);
                    sand.place(grid, random, [x + dx, y - depth, z + dz])?;
                }
            }
        }
        Ok(true)
    }
}
