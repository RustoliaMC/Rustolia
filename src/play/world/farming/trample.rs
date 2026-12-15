//! FarmlandBlock.fallOn runs after fall damage. Both kinds of landing use
//! the supporting column, including when only one edge of the body touches it.
use super::Patch;
use crate::random::RandomSource;
use crate::registry::{CollisionBox, RegistrySnapshot};
use std::io;

impl Patch<'_> {
    /// The owner rechecks the current state before turning the soil to dirt.
    pub(super) fn trample(&mut self, pos: [i32; 3]) -> io::Result<bool> {
        if self.settings.disable_farmland_trampling
            || !self
                .block(pos)
                .is_some_and(|b| *b.name() == "minecraft:farmland")
        {
            return Ok(false);
        }
        super::soil::to_dirt(self, pos)
    }
}

pub(in crate::play) fn large_enough(body: CollisionBox) -> bool {
    let width = (body.max[0] - body.min[0]) as f32;
    let height = (body.max[1] - body.min[1]) as f32;
    width * width * height > 0.512f32
}

/// Farmland uses the level's random source independently of mob goals and
/// player combat. Short falls never qualify and 1.5 blocks guarantees dirt.
pub(in crate::play) fn roll(distance: f64) -> bool {
    distance >= 1.5
        || distance > 0.5
            && super::super::reward_random()
                .is_ok_and(|mut random| f64::from(random.next_float()) < distance - 0.5)
}

/// Entity.checkSupportingBlock tests a thin slice just below the feet,
/// retrying at the previous horizontal position when stepping off an edge.
/// Ties favor the greatest block position in Vec3i's Y, Z, X order.
pub(in crate::play) fn support(
    registry: &RegistrySnapshot,
    body: CollisionBox,
    pos: [f64; 3],
    old: [f64; 3],
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
) -> Option<[i32; 3]> {
    let find = |mut feet: CollisionBox| {
        feet.max[1] = feet.min[1];
        feet.min[1] -= 1e-6;
        let [x0, y0, z0] = feet.min.map(|v| v.floor() as i32 - 1);
        let [x1, y1, z1] = feet.max.map(|v| v.floor() as i32 + 1);
        let mut closest = None;
        let mut best = f64::INFINITY;
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let Some(shapes) = block(x, y, z).and_then(|id| registry.collision_boxes(id))
                    else {
                        continue;
                    };
                    let at = [x, y, z].map(f64::from);
                    if !shapes.iter().any(|s| s.translated(at).intersects(&feet)) {
                        continue;
                    }
                    let distance = pos
                        .into_iter()
                        .zip(at)
                        .map(|(value, base)| (value - (base + 0.5)).powi(2))
                        .sum::<f64>();
                    if distance <= best {
                        closest = Some([x, y, z]);
                        best = distance;
                    }
                }
            }
        }
        closest
    };
    find(body).or_else(|| find(body.translated([old[0] - pos[0], 0., old[2] - pos[2]])))
}
