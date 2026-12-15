//! RootSystemFeature searches from a cave up to a viable floor. The
//! planted feature must succeed before the generator backfills the shaft.
use super::*;
use crate::registry::RegistrySnapshot;
use crate::terrain::ore::compile::block_id;
use crate::terrain::read::{list, text};
use serde_json::Value;
use tree::Azalea;

mod spring;
use spring::Spring;

type Pos = [i32; 3];

pub(super) struct RootSystem {
    feature: FeatureKind,
    replaceable: Vec<u32>,
    root: u32,
    hanging: u32,
    height: i32,
    clearance: i32,
}

enum FeatureKind {
    Azalea(Azalea),
    Spring(Spring),
}

impl RootSystem {
    pub(super) fn read(
        tree: Arc<Tree>,
        root: &Value,
        row: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let def = &row["definition"];
        let sulfur = row["name"] == "minecraft:rooted_sulfur_spring";
        let (height, clearance) = if sulfur { (184, 5) } else { (100, 3) };
        for (field, value) in [
            ("required_vertical_space_for_tree", clearance),
            ("level_test_distance", if sulfur { 8 } else { 0 }),
            ("max_level_deviation", if sulfur { 2 } else { 0 }),
            ("root_radius", 3),
            ("root_placement_attempts", 20),
            ("root_column_max_height", height),
            ("hanging_root_radius", if sulfur { 1 } else { 3 }),
            ("hanging_roots_vertical_span", if sulfur { 1 } else { 2 }),
            (
                "hanging_root_placement_attempts",
                if sulfur { 1 } else { 20 },
            ),
            (
                "allowed_vertical_water_for_tree",
                if sulfur { 1 } else { 2 },
            ),
        ] {
            if def[field] != value {
                return Err(invalid("unsupported root system dimensions"));
            }
        }
        let state = |name| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing root system state"))
        };
        let replaceable = list(&root["tags"]["minecraft:azalea_root_replaceable"])?
            .iter()
            .map(|id| block_id(registry, text(id)?))
            .collect::<io::Result<_>>()?;
        let (feature, root, hanging) = if sulfur {
            let block = state("minecraft:sulfur")?;
            (
                FeatureKind::Spring(Spring::read(root, registry)?),
                block,
                block,
            )
        } else {
            (
                FeatureKind::Azalea(Azalea::read(tree, root, registry)?),
                state("minecraft:rooted_dirt")?,
                state("minecraft:hanging_roots")?,
            )
        };
        Ok(Self {
            feature,
            replaceable,
            root,
            hanging,
            height,
            clearance,
        })
    }

    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        origin @ [x, y, z]: Pos,
    ) -> io::Result<bool> {
        if !grid.air(origin) {
            return Ok(false);
        }
        // A root feature reports success for an empty origin, even when no
        // planting site is found. Both branches return here without edits.
        let Some([_, limit, _]) = PlantMap::World.top(grid, x, z) else {
            return Ok(true);
        };
        let sulfur = matches!(self.feature, FeatureKind::Spring(_));
        for top in y + 1..=(y + self.height).min(limit) {
            let site = [x, top, z];
            let candidate = match &self.feature {
                FeatureKind::Azalea(tree) => tree.allowed(grid, site),
                FeatureKind::Spring(_) => grid.state(site).plant.air_tag,
            };
            if !candidate
                || !(1..=self.clearance).all(|dy| {
                    let state = grid.state([x, top + dy, z]);
                    state.air || (!sulfur && dy == 1 && state.plant.water)
                })
            {
                continue;
            }
            if sulfur
                && [[0, 8], [-8, 0], [0, -8], [8, 0]]
                    .into_iter()
                    .any(|[dx, dz]| {
                        grid.air([x + dx, top - 2, z + dz]) || !grid.air([x + dx, top + 2, z + dz])
                    })
            {
                continue;
            }
            if !grid.state([x, top - 1, z]).legacy_solid {
                return Ok(true);
            }
            let planted = match &self.feature {
                FeatureKind::Azalea(tree) => tree.grow(grid, random, site),
                FeatureKind::Spring(spring) => spring.place(grid, random, site)?,
            };
            if !planted {
                continue;
            }
            for yy in y..top - 1 {
                for _ in 0..20 {
                    let p = [x + spread(random, 3), yy, z + spread(random, 3)];
                    if self.replaceable.contains(&grid.state(p).block) {
                        grid.set(p, self.root);
                    }
                }
            }
            let (count, radius, span) = if sulfur { (1, 1, 1) } else { (20, 3, 2) };
            for _ in 0..count {
                let p = [
                    x + spread(random, radius),
                    y + spread(random, span),
                    z + spread(random, radius),
                ];
                if grid.air(p) && grid.state([p[0], p[1] + 1, p[2]]).plant.faces & 1 != 0 {
                    grid.set(p, self.hanging);
                }
            }
            break;
        }
        Ok(true)
    }
}

fn spread(random: &mut Random, radius: i32) -> i32 {
    random.next_bounded(radius) - random.next_bounded(radius)
}
