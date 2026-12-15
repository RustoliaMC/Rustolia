//! Loaded-snapshot counterpart of the Nether branch of Entity.findOrCreatePortalAsync.
//! Native chunks rebuild portal candidates from block states, as a fresh POI
//! section does. No disk reads, neighbor loads, ticket changes or block writes.
mod create;
pub use create::{Creation, Edit};

use super::{Axis, Frame, Point, Pos, Unavailable, collision_free, rectangle};
use crate::chunk::{BlockState, ChunkData};
use crate::holder::ChunkStatus;
use crate::level::{BorderState, BuiltinDimension};
use crate::region::ChunkPos;
use crate::registry::CollisionBox;

#[derive(Clone, Copy, Debug)]
pub struct Search {
    pub target: Pos,
    /// Effective search radius in destination blocks, after Paper scaling.
    pub radius: i32,
    /// Paper's optional Nether ceiling damage threshold. Default disabled.
    pub ceiling: Option<i32>,
    destination: BuiltinDimension,
    min: [f64; 2],
    max: [f64; 2],
}

impl Search {
    // Bound the combined off-owner snapshot and FULL generation request.
    // Reject larger requests whole, never infer absence from a partial scan.
    pub(crate) const MAX_SEARCH_RADIUS: i32 = 256;
    pub(crate) const MAX_CREATE_RADIUS: i32 = 64;

    /// Scale the entity's feet, then clamp to the destination border before
    /// flooring the rough exit. Use the default Paper search settings.
    pub fn new(
        source: BuiltinDimension,
        destination: BuiltinDimension,
        [x, y, z]: Point,
        border: BorderState,
        absolute_max_size: i32,
    ) -> Self {
        let scale = source.coordinate_scale() / destination.coordinate_scale();
        let limit = f64::from(absolute_max_size.max(1));
        let center = [border.center_x, border.center_z];
        let min = center.map(|c| (c - border.size / 2.).clamp(-limit, limit));
        let max = center.map(|c| (c + border.size / 2.).clamp(-limit, limit));
        Self {
            target: [
                clamp(x * scale, min[0], max[0]),
                y.floor() as i32,
                clamp(z * scale, min[1], max[1]),
            ],
            radius: if destination == BuiltinDimension::Nether {
                16
            } else {
                128
            },
            ceiling: None,
            destination,
            min,
            max,
        }
    }

    /// Find a portal in the horizontal search square. A missing chunk
    /// that could contain a closer or tied candidate defers the result.
    /// The callback must return a consistent full destination snapshot.
    pub fn find<'a>(
        &self,
        loaded: impl FnMut(ChunkPos) -> Option<&'a ChunkData>,
    ) -> Result<Option<Frame>, Unavailable> {
        self.find_in(loaded, |_| false)
    }

    pub fn destination(&self) -> BuiltinDimension {
        self.destination
    }

    /// Only chunks proven unallocated by the destination's EMPTY tickets
    /// may skip POI discovery. Rectangle reads still require full blocks.
    pub(crate) fn find_in<'a>(
        &self,
        mut loaded: impl FnMut(ChunkPos) -> Option<&'a ChunkData>,
        mut empty: impl FnMut(ChunkPos) -> bool,
    ) -> Result<Option<Frame>, Unavailable> {
        let [x, y, z] = self.target;
        let sections = self.destination.section_range();
        let bounds = sections.start * 16..sections.end * 16;
        let mut top = bounds.end;
        if self.destination == BuiltinDimension::Nether
            && let Some(limit) = self.ceiling
        {
            top = top.min(limit);
        }
        if top <= bounds.start {
            return Ok(None);
        }
        if !(0..=Self::MAX_SEARCH_RADIUS).contains(&self.radius) {
            return Err(Unavailable(self.target));
        }
        // WorldBorder.isWithinBounds checks the integer block corner.
        let low = self.min.map(|v| v.ceil() as i32);
        let high = self.max.map(|v| v.ceil() as i32 - 1);
        let lo = [
            low[0].max(x.saturating_sub(self.radius)),
            low[1].max(z.saturating_sub(self.radius)),
        ];
        let hi = [
            high[0].min(x.saturating_add(self.radius)),
            high[1].min(z.saturating_add(self.radius)),
        ];
        if lo[0] > hi[0] || lo[1] > hi[1] {
            return Ok(None);
        }

        // Visit columns by their minimum possible distance to the target.
        // This lets an adjacent portal resolve with a sparse loaded view.
        let mut columns = Vec::new();
        for cz in lo[1] >> 4..=hi[1] >> 4 {
            for cx in lo[0] >> 4..=hi[0] >> 4 {
                let nearest = [
                    x.clamp((cx << 4).max(lo[0]), ((cx << 4) + 15).min(hi[0])),
                    y.clamp(bounds.start, top - 1),
                    z.clamp((cz << 4).max(lo[1]), ((cz << 4) + 15).min(hi[1])),
                ];
                columns.push((distance(self.target, nearest), nearest));
            }
        }
        columns.sort_unstable();
        let mut best: Option<Candidate> = None;
        let mut portals = Vec::new();
        for (minimum, nearest) in columns {
            if best.is_some_and(|b| minimum > b.distance) {
                break;
            }
            let coord = ChunkPos::new(nearest[0] >> 4, nearest[2] >> 4);
            let Some(chunk) = full(&mut loaded, coord) else {
                if empty(coord) {
                    continue;
                }
                return Err(Unavailable(nearest));
            };
            for sy in sections.clone() {
                let bottom = sy * 16;
                if bottom >= top {
                    break;
                }
                let p = [nearest[0], y.clamp(bottom, bottom + 15), nearest[2]];
                if best.is_some_and(|b| distance(self.target, p) > b.distance) {
                    continue;
                }
                let section = chunk.section(sy).ok_or(Unavailable(p))?;
                let palette = section.block_palette().ok_or(Unavailable(p))?;
                if !palette.iter().any(portal) {
                    continue;
                }

                // Include out-of-radius entries when determining the section
                // hash table size. Only the final selection is clipped.
                portals.clear();
                for index in 0..4096 {
                    if section.block_at(index).is_some_and(portal) {
                        let index = index as i32;
                        portals.push([
                            (coord.x << 4) + (index & 15),
                            bottom + (index >> 8),
                            (coord.z << 4) + ((index >> 4) & 15),
                        ]);
                    }
                }
                let capacity = (portals.len() * 4).div_ceil(3).next_power_of_two().max(16);
                for &pos in &portals {
                    let [bx, by, bz] = pos;
                    if by >= top || bx < lo[0] || bx > hi[0] || bz < lo[1] || bz > hi[1] {
                        continue;
                    }
                    let candidate = Candidate::new(self.target, pos, capacity);
                    if best.is_none_or(|b| candidate < b) {
                        best = Some(candidate);
                    }
                }
            }
        }
        let Some(best) = best else { return Ok(None) };
        rectangle(best.pos, bounds, |[x, y, z]| {
            full(&mut loaded, ChunkPos::new(x >> 4, z >> 4))?
                .block(x, y, z)
                .cloned()
        })
    }
}

fn clamp(value: f64, min: f64, max: f64) -> i32 {
    let clamped = if value < min {
        min
    } else {
        value.min(max - f64::from(1e-5f32))
    };
    clamped.floor() as i32
}

fn full<'a>(
    loaded: &mut impl FnMut(ChunkPos) -> Option<&'a ChunkData>,
    coord: ChunkPos,
) -> Option<&'a ChunkData> {
    loaded(coord).filter(|chunk| chunk.pos() == coord && chunk.stage() == Some(ChunkStatus::Full))
}

fn portal(state: &BlockState) -> bool {
    *state.name() == "minecraft:nether_portal"
        && state
            .property("axis")
            .is_none_or(|axis| *axis == "x" || *axis == "z")
}

fn distance(a: Pos, b: Pos) -> i64 {
    (0..3)
        .map(|i| (i64::from(a[i]) - i64::from(b[i])).pow(2))
        .sum()
}

// PortalForcer favors lower Y among the closest records. PoiAccess sorts
// equal-distance records by chunk Z, chunk X and section Y, keeping section
// iteration order. Use the ordinary fresh PoiSection HashSet bucket order,
// then SectionPos.blocksInside order (X varies fastest, then Y, then Z).
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Candidate {
    distance: i64,
    y: i32,
    chunk_z: i32,
    chunk_x: i32,
    bucket: usize,
    z: i32,
    pos: Pos,
}

impl Candidate {
    fn new(target: Pos, pos: Pos, capacity: usize) -> Self {
        let [x, y, z] = pos;
        let hash = z
            .wrapping_mul(31)
            .wrapping_add(y)
            .wrapping_mul(31)
            .wrapping_add(x) as u32;
        Self {
            distance: distance(target, pos),
            y,
            chunk_z: z >> 4,
            chunk_x: x >> 4,
            bucket: ((hash ^ (hash >> 16)) as usize) & (capacity - 1),
            z,
            pos,
        }
    }
}

impl Frame {
    /// Compute the feet position and relative yaw of an existing exit.
    /// A missing source frame means the portal block itself no longer
    /// exists. Unavailable source snapshots must be resolved beforehand.
    pub fn landing<'a>(
        self,
        source: Option<Frame>,
        pos: Point,
        size: [f32; 2],
        shapes: impl FnMut(Pos) -> Option<&'a [CollisionBox]>,
    ) -> Result<(Point, f32), Unavailable> {
        let (axis, offset) = source.map_or((Axis::X, [0.5, 0., 0.]), |f| {
            (f.axis, f.relative(pos, size))
        });
        let (feet, yaw) = self.exit(axis, offset, size);
        Ok((collision_free(feet, size, shapes)?, yaw))
    }
}
