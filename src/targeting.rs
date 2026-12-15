//! BlockGetter.clip with OUTLINE and optional fluid shapes, or COLLIDER shapes.
//! The caller supplies loaded state ids. Unknown or unavailable cells
//! terminate the ray, so using an item never creates a chunk ticket.
mod read;

use crate::terrain::trig::{cos, sin};
pub const VANILLA_TARGETS: &str = "target/registry/targets.bin";
const EPS: f64 = 1e-7;
type Vec3 = [f64; 3];
type Pos = [i32; 3];

pub struct Targeting {
    states: Vec<TargetState>,
    shapes: Vec<Vec<[f64; 6]>>,
}

struct TargetState {
    flags: u8,
    horizontal: f32,
    vertical: f32,
    outlines: [u16; 3],
}

impl TargetState {
    fn offset(&self, [x, _, z]: Pos) -> Vec3 {
        if self.horizontal == 0. && self.vertical == 0. {
            return [0.; 3];
        }
        let seed = crate::random::position_seed(x, 0, z);
        let sample = |shift: u32| f64::from(((seed >> shift) & 15) as f32 / 15.);
        let max = f64::from(self.horizontal);
        let horizontal = |i| ((sample(i) - 0.5) * 0.5).clamp(-max, max);
        [
            horizontal(0),
            (sample(4) - 1.) * f64::from(self.vertical),
            horizontal(8),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub pos: Pos,
    pub state: u32,
    pub face: u32,
    pub inside: bool,
    pub location: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BucketProperties {
    pub replace_water: bool,
    pub replace_lava: bool,
    pub container: bool,
    pub accepts_water: bool,
    pub simple_waterlogged: bool,
    pub pickup: bool,
    pub liquid: bool,
}

pub fn view_vector([yaw, pitch]: [f32; 2]) -> Vec3 {
    let rad = std::f32::consts::PI / 180.;
    let x = pitch * rad;
    let y = -yaw * rad;
    [sin(y) * cos(x), -sin(x), cos(y) * cos(x)].map(f64::from)
}

fn distance_sqr(a: Vec3, b: Vec3) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| a[i] - b[i]);
    x * x + y * y + z * z
}

enum FluidClip {
    None,
    Source,
    Any(f64),
}

struct Ray {
    from: Vec3,
    delta: Vec3,
}

/// BlockGetter.isBlockInLine walks cells with the same tie breaking as clip.
pub(crate) fn clear_cells(from: Vec3, to: Vec3, clear: impl FnMut(Pos) -> bool) -> bool {
    let ray = Ray {
        from,
        delta: std::array::from_fn(|i| to[i] - from[i]),
    };
    ray.cells(to).all(clear)
}

impl Ray {
    fn cells(&self, end: Vec3) -> impl Iterator<Item = Pos> {
        let start = self.at(-EPS);
        let step: Vec3 = std::array::from_fn(|i| end[i] + EPS * self.delta[i] - start[i]);
        let mut pos = start.map(|x| x.floor() as i32);
        let sign = step.map(|d| i32::from(d > 0.) - i32::from(d < 0.));
        let stride = step.map(|d| if d == 0. { f64::MAX } else { 1. / d.abs() });
        let mut next: Vec3 = std::array::from_fn(|i| {
            let f = start[i] - start[i].floor();
            stride[i] * if sign[i] > 0 { 1. - f } else { f }
        });
        let mut done = false;
        std::iter::from_fn(move || {
            if done {
                return None;
            }
            let current = pos;
            // A tie advances Z before Y before X, one cell at a time.
            let xy = if next[0] < next[1] { 0 } else { 1 };
            let axis = if next[xy] < next[2] { xy } else { 2 };
            if next[axis] > 1. {
                done = true;
                return Some(current);
            }
            pos[axis] += sign[axis];
            next[axis] += stride[axis];
            Some(current)
        })
    }

    fn at(&self, t: f64) -> Vec3 {
        std::array::from_fn(|i| self.from[i] + t * self.delta[i])
    }

    fn clip(
        &self,
        pos: Pos,
        state: u32,
        boxes: impl ExactSizeIterator<Item = [f64; 6]> + Clone,
        offset: Vec3,
    ) -> Option<Hit> {
        if boxes.len() == 0 {
            return None;
        }
        let inside = self.at(0.001);
        if boxes.clone().any(|b| {
            (0..3).all(|i| {
                let v = inside[i] - f64::from(pos[i]);
                v >= b[i] + offset[i] && v < b[i + 3] + offset[i]
            })
        }) {
            let [x, y, z] = self.delta.map(|v| v as f32);
            let mut best = f32::MIN_POSITIVE;
            let mut face = 2;
            for (i, dot) in [-y, y, -z, z, -x, x].into_iter().enumerate() {
                if dot > best {
                    best = dot;
                    face = i as u32;
                }
            }
            return Some(Hit {
                pos,
                state,
                face: face ^ 1,
                inside: true,
                location: inside,
            });
        }
        let (face, nearest) = self.entry(pos, boxes, offset)?;
        Some(Hit {
            pos,
            state,
            face,
            inside: false,
            location: self.at(nearest),
        })
    }

    fn entry(
        &self,
        pos: Pos,
        boxes: impl Iterator<Item = [f64; 6]>,
        offset: Vec3,
    ) -> Option<(u32, f64)> {
        let mut nearest = 1.;
        let mut face = None;
        for b in boxes {
            let bound = |i: usize, high: bool| {
                b[i + if high { 3 } else { 0 }] + offset[i] + f64::from(pos[i])
            };
            for (axis, dir) in [4, 0, 2].into_iter().enumerate() {
                let d = self.delta[axis];
                if d.abs() <= EPS {
                    continue;
                }
                let t = (bound(axis, d < 0.) - self.from[axis]) / d;
                if !(0. < t && t < nearest) {
                    continue;
                }
                let in_plane = |i: usize| {
                    let v = self.from[i] + t * self.delta[i];
                    bound(i, false) - EPS < v && v < bound(i, true) + EPS
                };
                if in_plane((axis + 1) % 3) && in_plane((axis + 2) % 3) {
                    face = Some(dir + u32::from(d < 0.));
                    nearest = t;
                }
            }
        }
        Some((face?, nearest))
    }
}

/// AABB.clip only tests entry faces. Unlike VoxelShape.clip it does not
/// produce a hit for a ray starting inside an entity.
pub(crate) fn clip_entity(
    from: Vec3,
    end: Vec3,
    bounds: crate::registry::CollisionBox,
) -> Option<Vec3> {
    let ray = Ray {
        from,
        delta: std::array::from_fn(|i| end[i] - from[i]),
    };
    let [x, y, z] = bounds.min;
    let [xx, yy, zz] = bounds.max;
    let (_, t) = ray.entry([0; 3], std::iter::once([x, y, z, xx, yy, zz]), [0.; 3])?;
    Some(ray.at(t))
}

impl Targeting {
    /// Bounds of BlockState.getShape at a particular block position,
    /// including the deterministic offset of plant outlines.
    pub(crate) fn outline_bounds(
        &self,
        pos: Pos,
        id: u32,
    ) -> Option<crate::registry::CollisionBox> {
        let state = self.states.get(id as usize)?;
        let shape = self.shapes.get(usize::from(state.outlines[0]))?;
        let offset = state.offset(pos);
        let mut bounds = *shape.first()?;
        for b in &shape[1..] {
            for i in 0..3 {
                bounds[i] = bounds[i].min(b[i]);
                bounds[i + 3] = bounds[i + 3].max(b[i + 3]);
            }
        }
        Some(crate::registry::CollisionBox {
            min: std::array::from_fn(|i| f64::from(pos[i]) + offset[i] + bounds[i]),
            max: std::array::from_fn(|i| f64::from(pos[i]) + offset[i] + bounds[i + 3]),
        })
    }

    pub(crate) fn collision_ray(
        from: Vec3,
        to: Vec3,
        pos: Pos,
        id: u32,
        boxes: &[crate::registry::CollisionBox],
    ) -> Option<Hit> {
        let ray = Ray {
            from,
            delta: std::array::from_fn(|i| to[i] - from[i]),
        };
        ray.clip(
            pos,
            id,
            boxes.iter().map(|b| {
                let [x, y, z] = b.min;
                let [xx, yy, zz] = b.max;
                [x, y, z, xx, yy, zz]
            }),
            [0.; 3],
        )
    }

    pub fn bucket_properties(&self, state: u32) -> Option<BucketProperties> {
        let flags = self.states.get(state as usize)?.flags;
        Some(BucketProperties {
            replace_water: flags & 1 != 0,
            replace_lava: flags & 2 != 0,
            container: flags & 4 != 0,
            accepts_water: flags & 8 != 0,
            simple_waterlogged: flags & 16 != 0,
            pickup: flags & 32 != 0,
            liquid: flags & 64 != 0,
        })
    }

    /// Rotation is yaw then pitch, in degrees. Reach is in blocks.
    pub fn cast(
        &self,
        from: Vec3,
        rotation: [f32; 2],
        reach: f64,
        sources: bool,
        mut block: impl FnMut(Pos) -> Option<u32>,
    ) -> Option<Hit> {
        self.cast_with(from, rotation, reach, |pos| {
            Some((
                block(pos)?,
                if sources {
                    FluidClip::Source
                } else {
                    FluidClip::None
                },
            ))
        })
    }

    /// BlockGetter.clip with OUTLINE and no fluid from one cell's
    /// center to another. A miss is reported at the endpoint, so a
    /// flower's small, offset shape need not intersect the ray itself.
    pub(crate) fn outline_reaches(
        &self,
        from: Pos,
        target: Pos,
        mut block: impl FnMut(Pos) -> Option<u32>,
    ) -> bool {
        let center = |p: Pos| p.map(|x| f64::from(x) + 0.5);
        let from = center(from);
        let end = center(target);
        let ray = Ray {
            from,
            delta: std::array::from_fn(|i| end[i] - from[i]),
        };
        for pos in ray.cells(end) {
            if pos == target {
                return true;
            }
            let Some(id) = block(pos) else { return false };
            let Some(state) = self.states.get(id as usize) else {
                return false;
            };
            let shape = &self.shapes[usize::from(state.outlines[0])];
            if ray
                .clip(pos, id, shape.iter().copied(), state.offset(pos))
                .is_some()
            {
                return false;
            }
        }
        false
    }

    /// BoatItem uses ANY, including flowing water, lava and waterlogged cells.
    pub(crate) fn cast_boat(
        &self,
        from: Vec3,
        rotation: [f32; 2],
        reach: f64,
        registry: &crate::registry::RegistrySnapshot,
        mut block: impl FnMut(Pos) -> Option<u32>,
    ) -> Option<Hit> {
        self.cast_with(from, rotation, reach, |pos| {
            let id = block(pos)?;
            let fluid = |state| {
                registry
                    .fluid_properties(registry.block_metadata(state)?)
                    .ok()
            };
            let Some((kind, height)) = fluid(id)? else {
                return Some((id, FluidClip::None));
            };
            let [x, y, z] = pos;
            let full = block([x, y + 1, z])
                .and_then(fluid)
                .flatten()
                .is_some_and(|(above, _)| kind == above);
            Some((
                id,
                FluidClip::Any(if full { 1.0 } else { f64::from(height) }),
            ))
        })
    }

    fn cast_with(
        &self,
        from: Vec3,
        rotation: [f32; 2],
        reach: f64,
        mut block: impl FnMut(Pos) -> Option<(u32, FluidClip)>,
    ) -> Option<Hit> {
        if !(0.0..=64.).contains(&reach)
            || from.iter().any(|v| !(-3.1e7..=3.1e7).contains(v))
            || rotation.iter().any(|v| !v.is_finite())
        {
            return None;
        }
        let direction = view_vector(rotation);
        let end: Vec3 = std::array::from_fn(|i| from[i] + direction[i] * reach);
        if distance_sqr(from, end) < EPS {
            return None;
        }
        let ray = Ray {
            from,
            delta: std::array::from_fn(|i| end[i] - from[i]),
        };
        for pos in ray.cells(end) {
            let (id, fluid) = block(pos)?;
            let state = self.states.get(id as usize)?;
            let shape = |index: usize| {
                self.shapes[usize::from(state.outlines[index])]
                    .iter()
                    .copied()
            };
            let mut hit = ray.clip(pos, id, shape(0), state.offset(pos));
            let dist = |h: &Hit| distance_sqr(h.location, from);
            if let Some(ref mut h) = hit
                && let Some(other) = ray.clip(pos, id, shape(1), [0.; 3])
                && dist(&other) < dist(h)
            {
                h.face = other.face;
            }
            let fluid = match fluid {
                FluidClip::None => None,
                FluidClip::Source => ray.clip(pos, id, shape(2), [0.; 3]),
                FluidClip::Any(height) => ray.clip(
                    pos,
                    id,
                    std::iter::once([0., 0., 0., 1., height, 1.]),
                    [0.; 3],
                ),
            };
            if let Some(fluid) = fluid
                && hit.as_ref().is_none_or(|h| dist(&fluid) < dist(h))
            {
                return Some(fluid);
            }
            if hit.is_some() {
                return hit;
            }
        }
        None
    }
}

/// Empty-context COLLIDER / NONE test between two loaded positions.
/// Missing cells or unknown states cannot authorize merging through a wall.
pub fn clear_path(
    registry: &crate::registry::RegistrySnapshot,
    from: Vec3,
    end: Vec3,
    block: impl FnMut(Pos) -> Option<u32>,
) -> Option<bool> {
    clip_path(registry, from, end, block).map(|result| result.is_none())
}

/// Outer None denotes an unavailable cell. A known clear path is Some(None).
pub(crate) fn clip_path(
    registry: &crate::registry::RegistrySnapshot,
    from: Vec3,
    end: Vec3,
    block: impl FnMut(Pos) -> Option<u32>,
) -> Option<Option<Hit>> {
    clip_colliders(registry, from, end, false, block)
}

/// FallingBlockEntity uses COLLIDER plus SOURCE_ONLY for fast concrete
/// powder. The first intersected source or solid cell wins, including lava.
pub(crate) fn clip_colliders(
    registry: &crate::registry::RegistrySnapshot,
    from: Vec3,
    end: Vec3,
    sources: bool,
    mut block: impl FnMut(Pos) -> Option<u32>,
) -> Option<Option<Hit>> {
    if from
        .into_iter()
        .chain(end)
        .any(|n| !(-3.1e7..=3.1e7).contains(&n))
    {
        return None;
    }
    if distance_sqr(from, end) < EPS {
        return Some(None);
    }
    let ray = Ray {
        from,
        delta: std::array::from_fn(|i| end[i] - from[i]),
    };
    for pos in ray.cells(end) {
        let id = block(pos)?;
        let boxes = registry
            .collision_boxes(id)?
            .iter()
            .map(|b| [b.min[0], b.min[1], b.min[2], b.max[0], b.max[1], b.max[2]]);
        if let Some(hit) = ray.clip(pos, id, boxes, [0.; 3]) {
            return Some(Some(hit));
        }
        if sources {
            let meta = registry.block_metadata(id)?;
            let Some((kind, height)) = registry.fluid_properties(meta).ok()? else {
                continue;
            };
            let name = &registry.fluid_state(meta.fluid_state)?.name;
            if !matches!(name.as_str(), "minecraft:water" | "minecraft:lava") {
                continue;
            }
            let [x, y, z] = pos;
            let full = block([x, y + 1, z])
                .and_then(|id| registry.block_metadata(id))
                .and_then(|meta| registry.fluid_properties(meta).ok().flatten())
                .is_some_and(|(above, _)| above == kind);
            let height = if full { 1. } else { f64::from(height) };
            if let Some(hit) = ray.clip(
                pos,
                id,
                std::iter::once([0., 0., 0., 1., height, 1.]),
                [0.; 3],
            ) {
                return Some(Some(hit));
            }
        }
    }
    Some(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn simple() -> Targeting {
        Targeting {
            states: (0..=1)
                .map(|s| TargetState {
                    flags: 0,
                    horizontal: 0.,
                    vertical: 0.,
                    outlines: [s, 0, 0],
                })
                .collect(),
            shapes: vec![vec![], vec![[0., 0., 0., 1., 1., 1.]]],
        }
    }
    #[test]
    fn stop_at_unknown_cells_and_use_strict_endpoint() {
        let data = simple();
        let eye = [-1.5, 0.5, -2.5];
        let block = |p: Pos| Some(u32::from(p[2] == 1));
        assert!(data.cast(eye, [0.; 2], 3.5, false, block).is_none());
        let hit = data.cast(eye, [0.; 2], 4.5, false, block).unwrap();
        assert_eq!((hit.pos, hit.face, hit.inside), ([-2, 0, 1], 2, false));
        assert!(
            data.cast(eye, [0.; 2], 4.5, false, |p| if p[2] == 0 {
                None
            } else {
                block(p)
            })
            .is_none()
        );
        for reach in [0., -1., f64::NAN, f64::INFINITY, 65.] {
            assert!(
                data.cast(eye, [0.; 2], reach, false, |_| unreachable!())
                    .is_none()
            );
        }
    }
    #[test]
    fn inside_uses_opposite_nearest_direction() {
        let data = simple();
        let hit = data
            .cast([0.5; 3], [90., 0.], 4.5, false, |_| Some(1))
            .unwrap();
        assert!(hit.inside);
        assert_eq!(hit.face, 5);
    }
}
