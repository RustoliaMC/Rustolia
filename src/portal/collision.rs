use super::{Point, Pos, Unavailable};
use crate::physics::{EPSILON, free};
use crate::registry::CollisionBox;

/// PortalShape.findCollisionFreePosition. Supply block-local AABBs from the
/// destination snapshot, excluding shapes outside the world border. Use an
/// empty slice beyond the build range and None for missing or dynamic data.
/// If the bounded search cannot be evaluated the owner must defer placement.
pub fn collision_free<'a>(
    pos: Point,
    size: [f32; 2],
    mut shapes: impl FnMut(Pos) -> Option<&'a [CollisionBox]>,
) -> Result<Point, Unavailable> {
    let [width, height] = size.map(f64::from);
    if width > 4. || height > 4. {
        return Ok(pos);
    }
    let at = pos.map(|v| v.floor() as i32);
    if !(pos.into_iter().all(f64::is_finite) && width > 0. && height > 0.) {
        return Err(Unavailable(at));
    }
    let [x, y, z] = pos;
    let half = [width / 2., height / 2., width / 2.];
    let center = [x, y + half[1], z];
    // AABB.ofSize(center, width, 0, width).expandTowards(0, 1, 0)
    // followed by the portal-specific 1e-6 inflation on all six faces.
    let allowed = expand(
        CollisionBox {
            min: [x - half[0], center[1], z - half[2]],
            max: [x + half[0], center[1] + 1., z + half[2]],
        },
        [1.0e-6; 3],
    );
    let search = expand(allowed, half);
    let low = search
        .min
        .map(|n| ((n - EPSILON).floor() as i32).saturating_sub(1));
    let high = search
        .max
        .map(|n| ((n + EPSILON).floor() as i32).saturating_add(1));
    let mut obstacles = Vec::new();
    // Include one neighbor shell for shapes extending beyond their cells.
    // Even at the four-block size limit at most 12 x 9 x 12 cells are read.
    let mut remaining = 8192usize;
    for x in low[0]..=high[0] {
        for z in low[2]..=high[2] {
            for y in low[1]..=high[1] {
                let cell = [x, y, z];
                let boxes = shapes(cell).ok_or(Unavailable(cell))?;
                remaining = remaining
                    .checked_sub(boxes.len())
                    .ok_or(Unavailable(cell))?;
                for shape in boxes {
                    let obstacle = shape.translated(cell.map(f64::from));
                    if obstacle.intersects(&search) {
                        if obstacles.len() == 1024 {
                            return Err(Unavailable(cell));
                        }
                        obstacles.push(expand(obstacle, half));
                    }
                }
            }
        }
    }
    Ok(
        match free::closest(center, allowed, &obstacles).map_err(|_| Unavailable(at))? {
            Some([x, y, z]) => [x, y - half[1], z],
            None => pos,
        },
    )
}

fn expand(bounds: CollisionBox, by: Point) -> CollisionBox {
    CollisionBox {
        min: std::array::from_fn(|i| bounds.min[i] - by[i]),
        max: std::array::from_fn(|i| bounds.max[i] + by[i]),
    }
}
