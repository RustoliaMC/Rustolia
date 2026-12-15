//! Entity.checkInsideBlocks and BlockGetter.forEachBlockIntersectedBetween.
//! The caller de-duplicates actual portal contacts across movements.
use super::{Point, Pos};
use crate::registry::CollisionBox;
use crate::targeting::clip_entity;
use std::array::from_fn;

const EPSILON: f64 = 1.0e-5f32 as f64;

fn axes(delta: Point) -> [usize; 3] {
    if delta[0].abs() < delta[2].abs() {
        [1, 2, 0]
    } else {
        [1, 0, 2]
    }
}

fn blocks(body: CollisionBox) -> (Pos, Pos) {
    (
        body.min.map(|n| (n + EPSILON).floor() as i32),
        body.max.map(|n| (n - EPSILON).floor() as i32),
    )
}

fn stationary(body: CollisionBox, visit: &mut impl FnMut(Pos, bool)) {
    let ([x0, y0, z0], [x1, y1, z1]) = blocks(body);
    for z in z0..=z1 {
        for y in y0..=y1 {
            let end = body.min[1] < f64::from(y) + 12. / 16. - 1.0e-7
                && body.max[1] >= f64::from(y) + 6. / 16. + 1.0e-7;
            for x in x0..=x1 {
                visit([x, y, z], end);
            }
        }
    }
}

// BlockPos.betweenCornersInDirection. The third axis changes fastest.
fn between((a, b): (Pos, Pos), delta: Point, mut visit: impl FnMut(Pos)) {
    let [i, j, k] = axes(delta);
    let len: Pos = from_fn(|n| (b[n] - a[n]).abs());
    let at = |n: usize, d| {
        if delta[n] >= 0. {
            a[n].min(b[n]) + d
        } else {
            a[n].max(b[n]) - d
        }
    };
    let mut pos = [0; 3];
    for u in 0..=len[i] {
        pos[i] = at(i, u);
        for v in 0..=len[j] {
            pos[j] = at(j, v);
            for w in 0..=len[k] {
                pos[k] = at(k, w);
                visit(pos);
            }
        }
    }
}

// EndPortalBlock has a partial inside shape. AABB.collidedAlongVector
// inflates this shape and clips the center line of the original body.
fn touches_end(cell: Pos, body: CollisionBox, delta: Point) -> bool {
    let y = f64::from(cell[1]);
    if body.min[1] - delta[1].max(0.) >= y + 12. / 16. - 1.0e-7
        || body.max[1] - delta[1].min(0.) < y + 6. / 16. + 1.0e-7
    {
        return false;
    }
    if delta[1] == 0. || (delta[0] == 0. && delta[2] == 0.) {
        return true;
    }
    let to: Point = from_fn(|i| (body.min[i] + body.max[i]) * 0.5);
    let from: Point = from_fn(|i| to[i] - delta[i]);
    let half: Point = from_fn(|i| (body.max[i] - body.min[i]) * 0.5 - 1.0e-7);
    let shape = CollisionBox {
        min: from_fn(|i| f64::from(cell[i]) + if i == 1 { 6. / 16. } else { 0. } - half[i]),
        max: from_fn(|i| f64::from(cell[i]) + if i == 1 { 12. / 16. } else { 1. } + half[i]),
    };
    let inside = |p: Point| (0..3).all(|i| p[i] >= shape.min[i] && p[i] < shape.max[i]);
    inside(from) || inside(to) || clip_entity(from, to, shape).is_some()
}

// BlockGetter.getFurthestCorner chooses the leading corner projected
// about the least-contributing axis, including its component tie order.
fn corner(delta: Point) -> Point {
    let [x, y, z] = delta.map(f64::abs);
    let [sx, sy, sz] = delta.map(|n| if n >= 0. { 1. } else { -1. });
    if x <= y && x <= z {
        [-sx, -sz, sy]
    } else if y <= z {
        [sz, -sy, -sx]
    } else {
        [-sy, sx, -sz]
    }
}

fn travel(body: CollisionBox, delta: Point, budget: i32, visit: &mut impl FnMut(Pos, bool)) -> i32 {
    if delta.iter().map(|n| n * n).sum::<f64>() < EPSILON * EPSILON {
        stationary(body, visit);
        return 1;
    }
    let start = blocks(body.translated(delta.map(|v| -v)));
    let end = blocks(body);
    let mut emit = |cell| visit(cell, touches_end(cell, body, delta));
    between(start, delta, &mut emit);
    if start == end {
        return 1;
    }
    // At most 16 corner intersections can be visited. Record whole slices
    // rather than allocating a set for every resident moving in open air.
    let mut seen = [start; 16];
    let mut used = 1;
    let mut last = 0;
    let mut slice = |pair, step| {
        between(pair, delta, |pos| {
            if !seen[..used]
                .iter()
                .any(|&(a, b)| (0..3).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&pos[i])))
            {
                last = step;
                emit(pos);
            }
        });
        if used < seen.len() {
            seen[used] = pair;
            used += 1;
        }
    };
    let dir = corner(delta);
    let size: Point = from_fn(|i| body.max[i] - body.min[i] - 2. * EPSILON);
    let to: Point = from_fn(|i| (body.min[i] + body.max[i] + size[i] * dir[i]) * 0.5);
    let from: Point = from_fn(|i| to[i] - delta[i]);
    let mut cell = from.map(|v| v.floor() as i32);
    let dt = delta.map(|v| 1. / v.abs());
    let mut t: Point = from_fn(|i| {
        let f = from[i] - from[i].floor();
        if delta[i] == 0. {
            f64::INFINITY
        } else if delta[i] > 0. {
            dt[i] * (1. - f)
        } else {
            dt[i] * f
        }
    });
    let mut iteration = 0;
    while t.iter().any(|&v| v <= 1.) {
        let xy = if t[0] < t[1] { 0 } else { 1 };
        let axis = if t[xy] < t[2] { xy } else { 2 };
        cell[axis] += if delta[axis] < 0. { -1 } else { 1 };
        t[axis] += dt[axis];
        let block = CollisionBox {
            min: cell.map(f64::from),
            max: cell.map(|v| f64::from(v) + 1.),
        };
        let Some(hit) = clip_entity(from, to, block) else {
            continue;
        };
        iteration += 1;
        if iteration >= budget {
            return budget;
        }
        let opposite = from_fn(|i| {
            let n = hit[i].clamp(block.min[i] + EPSILON, block.max[i] - EPSILON);
            (n - size[i] * dir[i]).floor() as i32
        });
        slice((cell, opposite), iteration);
    }
    if iteration + 1 >= budget {
        return budget;
    }
    slice(end, iteration + 1);
    last + 1
}

/// Diagonal segments used by ThrowableProjectile, AbstractArrow and
/// ShulkerBullet. Their rays do not follow zero-width, axis-aligned steps.
pub(crate) fn visit_segment(
    from: Point,
    to: Point,
    body: CollisionBox,
    mut visit: impl FnMut(Pos, bool),
) {
    let delta = from_fn(|i| to[i] - from[i]);
    if travel(body, delta, 16, &mut visit) >= 16 {
        stationary(body, &mut visit);
    }
}

/// Axis order is derived from the original requested motion before clipping.
pub(crate) fn visit_resolved(
    from: Point,
    to: Point,
    body_at_to: CollisionBox,
    requested: Point,
    mut visit: impl FnMut(Pos, bool),
) {
    let delta: Point = from_fn(|i| to[i] - from[i]);
    if from == to {
        stationary(body_at_to, &mut visit);
        return;
    }
    let mut body = body_at_to.translated(delta.map(|v| -v));
    // Small movements normally stay in the same set of cells. Y is
    // visited first, so no later axis can change the shape result here.
    if blocks(body) == blocks(body_at_to) {
        let axis = axes(requested)
            .into_iter()
            .find(|&i| delta[i] != 0.)
            .unwrap();
        if delta[axis].abs() >= EPSILON {
            let mut first = [0.; 3];
            first[axis] = delta[axis];
            let target = body.translated(first);
            between(blocks(body), first, |cell| {
                visit(cell, touches_end(cell, target, first))
            });
            return;
        }
    }
    let mut left = 16;
    for axis in axes(requested) {
        if delta[axis] == 0. {
            continue;
        }
        let mut step = [0.; 3];
        step[axis] = delta[axis];
        body = body.translated(step);
        left -= travel(body, step, left, &mut visit);
        if left <= 0 {
            stationary(body_at_to, &mut visit);
            break;
        }
    }
}

pub(crate) fn visit_movement(
    from: Point,
    to: Point,
    body: CollisionBox,
    visit: impl FnMut(Pos, bool),
) {
    visit_resolved(from, to, body, from_fn(|i| to[i] - from[i]), visit)
}
