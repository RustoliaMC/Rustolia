//! AbstractHugeMushroomFeature with TreeFeatures' vanilla constant
//! block providers. Natural placement and bonemeal share clearance,
//! cap geometry, exposed faces and iteration order.
use super::read::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

type Pos = [i32; 3];

pub(crate) struct MushroomShape {
    red: bool,
    cap: Vec<(Pos, u32)>,
}

impl MushroomShape {
    pub(crate) fn new(registry: &RegistrySnapshot, red: bool) -> io::Result<Self> {
        let (block, radius) = if red {
            ("minecraft:red_mushroom_block", 2_i32)
        } else {
            ("minecraft:brown_mushroom_block", 3_i32)
        };
        let face = |set| if set { "true" } else { "false" };
        let mut cap = Vec::new();
        for dy in (if red { -3 } else { 0 })..=0 {
            let r = radius - i32::from(red && dy == 0);
            for x in -r..=r {
                for z in -r..=r {
                    let side = x.abs() == r;
                    let end = z.abs() == r;
                    if (red && dy < 0 && side == end) || (!red && side && end) {
                        continue;
                    }
                    // A brown cap has clipped corners, exposing the additional
                    // inward face on each adjacent block. Red caps use signs.
                    let x_limit = if red { 1 } else { r - i32::from(end) };
                    let z_limit = if red { 1 } else { r - i32::from(side) };
                    let id = registry
                        .block_state_id(
                            block,
                            &[
                                ("down", "false"),
                                ("east", face(x >= x_limit)),
                                ("north", face(z <= -z_limit)),
                                ("south", face(z >= z_limit)),
                                ("up", face(dy >= -1)),
                                ("west", face(x <= -x_limit)),
                            ],
                        )
                        .ok_or_else(|| invalid("missing mushroom cap state"))?;
                    cap.push(([x, dy, z], id));
                }
            }
        }
        Ok(Self { red, cap })
    }

    pub(crate) fn height(random: &mut impl RandomSource) -> i32 {
        let height = 4 + random.next_bounded(3);
        if random.next_bounded(12) == 0 {
            height * 2
        } else {
            height
        }
    }

    pub(crate) fn fits(
        &self,
        [x, y, z]: Pos,
        height: i32,
        mut clear: impl FnMut(Pos) -> bool,
    ) -> bool {
        for dy in 0..=height {
            // The Java caller supplies -1 as treeHeight to
            // getTreeRadiusForHeight during clearance. Red caps therefore
            // only test the central column.
            let r = if !self.red && dy > 3 { 3 } else { 0 };
            for dx in -r..=r {
                for dz in -r..=r {
                    if !clear([x + dx, y + dy, z + dz]) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub(crate) fn blocks(
        &self,
        [x, y, z]: Pos,
        height: i32,
        stem: u32,
    ) -> impl Iterator<Item = (Pos, u32)> {
        let top = y + height;
        self.cap
            .iter()
            .map(move |&([dx, dy, dz], id)| ([x + dx, top + dy, z + dz], id))
            .chain((y..top).map(move |yy| ([x, yy, z], stem)))
    }
}
