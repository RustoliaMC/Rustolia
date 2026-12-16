//! Read-only geometry for vanilla Nether portals and End podiums. The caller supplies the
//! dimension's build range and a stable, owner-authorized block snapshot.
//! An unavailable read defers a decision, and never stands in for air.
//! This module neither starts a transfer nor publishes any block changes.
use crate::chunk::BlockState;
use std::ops::Range;

mod collision;
mod movement;
pub(crate) use movement::{visit_movement, visit_resolved, visit_segment};
#[cfg(test)]
mod comparison;
pub mod podium;
mod rectangle;
mod search;
pub use collision::collision_free;
pub use rectangle::rectangle;
pub use search::{Creation, Edit, Search};

type Pos = [i32; 3];
type Point = [f64; 3];
const LIMIT: i32 = 21;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub enum Axis {
    X,
    Z,
}

impl Axis {
    fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Z => 2,
        }
    }
    fn other(self) -> Self {
        match self {
            Self::X => Self::Z,
            Self::Z => Self::X,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Z => "z",
        }
    }
    fn offset(self, mut pos: Pos, across: i32, up: i32) -> Pos {
        let i = self.index();
        pos[i] = pos[i].saturating_add(across);
        pos[1] = pos[1].saturating_add(up);
        pos
    }
}

/// Interior rectangle, using the minimum corner on both axes as in
/// BlockUtil.FoundRectangle. The obsidian rim is outside these bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct Frame {
    pub min: Pos,
    pub axis: Axis,
    pub width: i32,
    pub height: i32,
}

impl Frame {
    /// BlockPos.betweenClosed advances X first, then Y, then Z.
    pub fn interior(self) -> impl Iterator<Item = Pos> {
        let (outer, inner) = match self.axis {
            Axis::X => (self.height, self.width),
            Axis::Z => (self.width, self.height),
        };
        (0..outer).flat_map(move |i| {
            (0..inner).map(move |j| match self.axis {
                Axis::X => self.axis.offset(self.min, j, i),
                Axis::Z => self.axis.offset(self.min, i, j),
            })
        })
    }

    pub fn state(self) -> BlockState {
        BlockState::new("minecraft:nether_portal").with_property("axis", self.axis.name())
    }

    /// LivingEntity, AbstractBoat and AbstractMinecart reset the forward
    /// offset on exit. The search still uses the entity's actual location.
    pub(crate) fn centered_source(self, mut pos: Point) -> Point {
        let normal = self.axis.other().index();
        pos[normal] = f64::from(self.min[normal]) + 0.5;
        pos
    }

    /// PortalShape.getRelativePosition. Preserve the perpendicular offset
    /// in blocks, including a position outside the portal's center plane.
    pub fn relative(self, pos: Point, size: [f32; 2]) -> Point {
        let [w, h] = size.map(f64::from);
        let width = f64::from(self.width) - w;
        let height = f64::from(self.height) - h;
        let right = self.axis.index();
        let forward = self.axis.other().index();
        let start = f64::from(self.min[right]) + w / 2.;
        [
            if width > 0. {
                ((pos[right] - start) / width).clamp(0., 1.)
            } else {
                0.5
            },
            if height > 0. {
                ((pos[1] - f64::from(self.min[1])) / height).clamp(0., 1.)
            } else {
                0.
            },
            pos[forward] - (f64::from(self.min[forward]) + 0.5),
        ]
    }

    /// NetherPortalBlock.createDimensionTransition before collision adjustment.
    /// Returns the target feet position and the relative yaw in degrees.
    pub fn exit(self, source_axis: Axis, offset: Point, size: [f32; 2]) -> (Point, f32) {
        let [w, h] = size.map(f64::from);
        let mut pos = self.min.map(f64::from);
        pos[self.axis.index()] += w / 2. + (f64::from(self.width) - w) * offset[0];
        pos[1] += (f64::from(self.height) - h) * offset[1];
        pos[self.axis.other().index()] += 0.5 + offset[2];
        (pos, if self.axis == source_axis { 0. } else { 90. })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unavailable(pub Pos);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Cell {
    Frame,
    Empty,
    Portal(Axis),
    Other,
}

impl Cell {
    fn empty(self) -> bool {
        matches!(self, Self::Empty | Self::Portal(_))
    }
}

fn in_horizontal_bounds([x, _, z]: Pos) -> bool {
    (-30_000_000..30_000_000).contains(&x) && (-30_000_000..30_000_000).contains(&z)
}

struct Scan<F> {
    bounds: Range<i32>,
    read: F,
}

impl<F: FnMut(Pos) -> Option<BlockState>> Scan<F> {
    fn cell(&mut self, p: Pos) -> Result<Cell, Unavailable> {
        if !self.bounds.contains(&p[1]) || !in_horizontal_bounds(p) {
            return Ok(Cell::Other);
        }
        let state = (self.read)(p).ok_or(Unavailable(p))?;
        let name = state.name();
        // VanillaBlockTagsProvider.NETHER_PORTAL_FRAME and FIRE.
        Ok(if *name == "minecraft:obsidian" {
            Cell::Frame
        } else if *name == "minecraft:nether_portal" {
            match state.property("axis") {
                None => Cell::Portal(Axis::X),
                Some(v) if *v == "x" => Cell::Portal(Axis::X),
                Some(v) if *v == "z" => Cell::Portal(Axis::Z),
                _ => Cell::Other,
            }
        } else if [
            "minecraft:air",
            "minecraft:cave_air",
            "minecraft:void_air",
            "minecraft:fire",
            "minecraft:soul_fire",
        ]
        .iter()
        .any(|id| name == id)
        {
            Cell::Empty
        } else {
            Cell::Other
        })
    }

    fn edge(&mut self, start: Pos, axis: Axis, direction: i32) -> Result<i32, Unavailable> {
        for i in 0..=LIMIT {
            let p = axis.offset(start, i * direction, 0);
            let cell = self.cell(p)?;
            if !cell.empty() {
                return Ok(if cell == Cell::Frame { i } else { 0 });
            }
            if self.cell(axis.offset(p, 0, -1))? != Cell::Frame {
                break;
            }
        }
        Ok(0)
    }

    fn scan(&mut self, mut at: Pos, axis: Axis) -> Result<Option<(Frame, i32)>, Unavailable> {
        if !self.bounds.contains(&at[1]) || !in_horizontal_bounds(at) {
            return Ok(None);
        }
        let low = at[1].saturating_sub(LIMIT).max(self.bounds.start);
        while at[1] > low && self.cell(axis.offset(at, 0, -1))?.empty() {
            at[1] -= 1;
        }
        // PortalShape's rightDir is WEST on X and SOUTH on Z.
        let right = if axis == Axis::X { -1 } else { 1 };
        let edge = self.edge(at, axis, -right)?;
        if edge == 0 {
            return Ok(None);
        }
        let corner = axis.offset(at, -right * (edge - 1), 0);
        let width = self.edge(corner, axis, right)?;
        if width < 2 {
            return Ok(None);
        }
        let pos = |i, h| axis.offset(corner, right * i, h);
        let mut filled = 0;
        let mut height = 0;
        'rows: while height < LIMIT {
            if self.cell(pos(-1, height))? != Cell::Frame
                || self.cell(pos(width, height))? != Cell::Frame
            {
                break;
            }
            for i in 0..width {
                let cell = self.cell(pos(i, height))?;
                if !cell.empty() {
                    break 'rows;
                }
                if matches!(cell, Cell::Portal(_)) {
                    filled += 1;
                }
            }
            height += 1;
        }
        if height < 3 {
            return Ok(None);
        }
        for i in 0..width {
            if self.cell(pos(i, height))? != Cell::Frame {
                return Ok(None);
            }
        }
        let min = if right < 0 { pos(width - 1, 0) } else { corner };
        Ok(Some((
            Frame {
                min,
                axis,
                width,
                height,
            },
            filled,
        )))
    }
}

/// Try the preferred orientation first. Partially filled frames are ineligible.
pub fn find_empty(
    origin: Pos,
    preferred: Axis,
    bounds: Range<i32>,
    read: impl FnMut(Pos) -> Option<BlockState>,
) -> Result<Option<Frame>, Unavailable> {
    let mut scan = Scan { bounds, read };
    for axis in [preferred, preferred.other()] {
        if let Some((frame, 0)) = scan.scan(origin, axis)? {
            return Ok(Some(frame));
        }
    }
    Ok(None)
}

/// The frame check used by NetherPortalBlock.updateShape. Portal cells count
/// toward completeness independently of their axis.
pub fn complete(
    origin: Pos,
    axis: Axis,
    bounds: Range<i32>,
    read: impl FnMut(Pos) -> Option<BlockState>,
) -> Result<bool, Unavailable> {
    Ok(Scan { bounds, read }
        .scan(origin, axis)?
        .is_some_and(|(f, n)| n == f.width * f.height))
}

/// PositionMoveRotation.calculateAbsolute for a Nether portal's relative
/// rotation and DELTA flags (including ROTATE_DELTA). Use the source's
/// known movement and [yaw, pitch], together with Frame::landing's yaw
/// delta. The returned rotation is absolute and has not been wrapped.
pub fn exit_motion([x, y, z]: Point, [yaw, pitch]: [f32; 2], yaw_delta: f32) -> (Point, [f32; 2]) {
    use crate::terrain::trig;
    let rotation = [yaw + yaw_delta, (pitch + 0.).clamp(-90., 90.)];
    // Java subtracts in float, converts radians in double and narrows
    // again before looking up Mth.sin and cos. Vec3 rotates X before Y.
    let angles = |degrees: f32| {
        let radians = f64::from(degrees).to_radians() as f32;
        (f64::from(trig::sin(radians)), f64::from(trig::cos(radians)))
    };
    let (sin, cos) = angles(pitch - rotation[1]);
    let (y, z) = (y * cos + z * sin, z * cos - y * sin);
    let (sin, cos) = angles(yaw - rotation[0]);
    let rotated = [x * cos + z * sin, y, z * cos - x * sin];
    // The relative delta supplied by the transition is Vec3.ZERO.
    (rotated.map(|v| v + 0.), rotation)
}
