//! Level.findFreePosition over the allowed center volume and expanded
//! obstacle boxes. Preserve the visitation order for equidistant exits.
use super::{CollisionBox, EPSILON};

const MAX_CELLS: usize = 4096;

pub(crate) struct TooComplex;

pub(crate) fn closest(
    center: [f64; 3],
    allowed: CollisionBox,
    obstacles: &[CollisionBox],
) -> Result<Option<[f64; 3]>, TooComplex> {
    // Split the allowed volume at inflated shape faces. A touching
    // plane alone is empty under Shapes.joinUnoptimized(ONLY_FIRST).
    let cuts: [Vec<f64>; 3] = std::array::from_fn(|axis| {
        let lo = allowed.min[axis];
        let hi = allowed.max[axis];
        let mut cuts = vec![lo, hi];
        for obstacle in obstacles {
            cuts.extend(
                [obstacle.min[axis], obstacle.max[axis]]
                    .into_iter()
                    .filter(|&p| p > lo + EPSILON && p < hi - EPSILON),
            );
        }
        cuts.sort_unstable_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < EPSILON);
        cuts
    });
    let [nx, ny, nz] = cuts.each_ref().map(|v| v.len() - 1);
    let size = nx.saturating_mul(ny).saturating_mul(nz);
    if size > MAX_CELLS {
        return Err(TooComplex);
    }
    let index = |x, y, z| (y * nx + x) * nz + z;
    let point = |x: usize, y: usize, z: usize| [cuts[0][x], cuts[1][y], cuts[2][z]];
    let mut free = vec![false; size];
    for y in 0..ny {
        for x in 0..nx {
            for z in 0..nz {
                let cell = CollisionBox {
                    min: point(x, y, z),
                    max: point(x + 1, y + 1, z + 1),
                };
                free[index(x, y, z)] = !obstacles.iter().any(|b| b.intersects(&cell));
            }
        }
    }

    // BitSetDiscreteVoxelShape.forAllBoxes visits Y, X, Z, merging strips
    // along Z, then X, then Y. closestPointTo keeps the first distance tie.
    let mut best = None;
    let mut distance = f64::INFINITY;
    for y in 0..ny {
        for x in 0..nx {
            for z in 0..nz {
                if !free[index(x, y, z)] {
                    continue;
                }
                let end_z = (z + 1..nz).find(|&k| !free[index(x, y, k)]).unwrap_or(nz);
                let strip = |i, j| (z..end_z).all(|k| free[index(i, j, k)]);
                let end_x = (x + 1..nx).find(|&i| !strip(i, y)).unwrap_or(nx);
                let end_y = (y + 1..ny)
                    .find(|&j| !(x..end_x).all(|i| strip(i, j)))
                    .unwrap_or(ny);
                for j in y..end_y {
                    for i in x..end_x {
                        free[index(i, j, z)..index(i, j, end_z)].fill(false);
                    }
                }
                let low = point(x, y, z);
                let high = point(end_x, end_y, end_z);
                let p = std::array::from_fn(|i| center[i].clamp(low[i], high[i]));
                let d = (0..3).map(|i| (center[i] - p[i]).powi(2)).sum::<f64>();
                if d < distance {
                    distance = d;
                    best = Some(p);
                }
            }
        }
    }
    Ok(best)
}
