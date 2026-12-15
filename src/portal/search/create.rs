//! PortalForcer.createPortal. Plans only: the owner must recheck the loaded
//! snapshots, block entities and permissions before it commits any edits.
use super::*;
use crate::chunk::ChunkSection;
use crate::chunk_wire::ChunkIds;
use crate::fluids::Fluids;
use crate::registry::RegistrySnapshot;
use std::collections::HashMap;

#[derive(Debug)]
pub struct Creation {
    pub frame: Frame,
    /// Final BlockStateListPopulator order, including no-op writes.
    pub edits: Vec<Edit>,
}

#[derive(Debug)]
pub struct Edit {
    pub pos: Pos,
    pub state: BlockState,
    pub flags: u8,
}

impl Search {
    /// Try after a complete negative lookup and its owner-side recheck.
    /// Radius is the creation radius (normally 16), not the lookup radius.
    pub fn create<'a>(
        &self,
        axis: Axis,
        radius: i32,
        registry: &'a RegistrySnapshot,
        fluids: &'a Fluids,
        loaded: impl FnMut(ChunkPos) -> Option<&'a ChunkData>,
    ) -> Result<Option<Creation>, Unavailable> {
        if !(0..=Self::MAX_CREATE_RADIUS).contains(&radius)
            || [self.target[0], self.target[2]]
                .iter()
                .any(|v| v.unsigned_abs() > 29_999_984)
        {
            return Err(Unavailable(self.target));
        }
        let bounds = self.destination.build_range();
        let mut limit = bounds
            .end
            .min(bounds.start + self.destination.logical_height());
        if self.destination == BuiltinDimension::Nether
            && let Some(ceiling) = self.ceiling
        {
            limit = limit.min(ceiling);
        }
        if limit <= bounds.start {
            return Ok(None);
        }
        let top = limit - 1;
        let mut view = View {
            loaded,
            registry,
            fluids,
            sections: HashMap::new(),
        };
        let inside = |[x, _, z]: Pos| {
            (self.min[0]..self.max[0]).contains(&f64::from(x))
                && (self.min[1]..self.max[1]).contains(&f64::from(z))
        };
        let mut full = None;
        let mut partial = None;
        for column in spiral(self.target, radius) {
            if !inside(column) || !inside(axis.offset(column, 1, 0)) {
                continue;
            }
            // A later tie never replaces the first full candidate.
            if full.is_some_and(|(d, _)| d <= distance(column, self.target)) {
                continue;
            }
            let mut y = view.height(column, bounds.clone())?.min(top);
            while y >= bounds.start {
                let at = |y| [column[0], y, column[2]];
                if view.block(at(y))?.replaceable {
                    let first = y;
                    while y > bounds.start && view.block(at(y - 1))?.replaceable {
                        y -= 1;
                    }
                    let base = at(y);
                    if y > bounds.start
                        && y + 4 <= top
                        && (first == y || first - y >= 3)
                        && view.host(base, axis, 0)?
                    {
                        let d = distance(base, self.target);
                        if full.is_none_or(|(best, _)| best > d)
                            && view.host(base, axis, -1)?
                            && view.host(base, axis, 1)?
                        {
                            full = Some((d, base));
                        } else if full.is_none() && partial.is_none_or(|(best, _)| best > d) {
                            partial = Some((d, base));
                        }
                    }
                }
                y -= 1;
            }
        }
        let preferred = full.or(partial);
        let min = if let Some((_, base)) = preferred {
            base
        } else {
            let low = (bounds.start + 1).max(70);
            let high = top - 9;
            if high < low {
                return Ok(None);
            }
            let [x, y, z] = axis.offset(self.target, -1, 0);
            [
                clamp(f64::from(x), self.min[0], self.max[0]),
                y.clamp(low, high),
                clamp(f64::from(z), self.min[1], self.max[1]),
            ]
        };
        let frame = Frame {
            axis,
            min,
            width: 2,
            height: 3,
        };
        let edits = edits(frame, preferred.is_none());
        // Fallback construction can spill into cells not read by the scan.
        for edit in &edits {
            view.block(edit.pos)?;
        }
        Ok(Some(Creation { frame, edits }))
    }
}

// BlockPos.spiralAround(origin, radius, EAST, SOUTH).
fn spiral(mut pos: Pos, radius: i32) -> impl Iterator<Item = Pos> {
    let mut leg = 0;
    let mut steps = 0;
    (0..(radius * 2 + 1).pow(2)).map(move |_| {
        let here = pos;
        pos[(leg % 2) * 2] += if leg % 4 < 2 { 1 } else { -1 };
        steps += 1;
        if steps > leg / 2 {
            leg += 1;
            steps = 0;
        }
        here
    })
}

fn offset(axis: Axis, base: Pos, x: i32, y: i32, side: i32) -> Pos {
    let along = axis.offset(base, x, y);
    // The clockwise neighbor of East is South, of South is West.
    axis.other()
        .offset(along, if axis == Axis::X { side } else { -side }, 0)
}

fn edits(frame: Frame, platform: bool) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut push = |x, y, side, state, flags| {
        edits.push(Edit {
            pos: offset(frame.axis, frame.min, x, y, side),
            state,
            flags,
        })
    };
    let obsidian = || BlockState::new("minecraft:obsidian");
    if platform {
        // The collector moves rewritten cells to the end. The entire middle
        // strip is overwritten by the frame floor and the portal interior.
        for side in [-1, 1] {
            for x in 0..2 {
                for y in -1..3 {
                    push(
                        x,
                        y,
                        side,
                        if y < 0 {
                            obsidian()
                        } else {
                            BlockState::new("minecraft:air")
                        },
                        3,
                    );
                }
            }
        }
    }
    for x in -1..3 {
        for y in -1..4 {
            if x == -1 || x == 2 || y == -1 || y == 3 {
                push(x, y, 0, obsidian(), 3);
            }
        }
    }
    for x in 0..2 {
        for y in 0..3 {
            push(x, y, 0, frame.state(), 18);
        }
    }
    edits
}

#[derive(Clone, Copy)]
struct Material {
    motion: bool,
    replaceable: bool,
    solid: bool,
    destroyable: bool,
}

impl Material {
    fn new(state: &BlockState, registry: &RegistrySnapshot, fluids: &Fluids) -> Option<Self> {
        let id = registry.block_id(state)?;
        let metadata = registry.block_metadata(id)?;
        // Paper Block.isDestroyable with permanent block exploits disabled.
        let destroyable = !matches!(
            state.name().to_string_lossy().as_str(),
            "minecraft:barrier"
                | "minecraft:bedrock"
                | "minecraft:end_portal_frame"
                | "minecraft:end_portal"
                | "minecraft:end_gateway"
                | "minecraft:command_block"
                | "minecraft:repeating_command_block"
                | "minecraft:chain_command_block"
                | "minecraft:structure_block"
                | "minecraft:jigsaw"
        );
        Some(Self {
            motion: metadata.motion_blocking,
            replaceable: metadata.replaceable && !metadata.has_fluid,
            solid: fluids.solid(id)?,
            destroyable,
        })
    }
}

type Layer<'a> = (&'a ChunkSection, Vec<Option<Material>>);

struct View<'a, F> {
    loaded: F,
    registry: &'a RegistrySnapshot,
    fluids: &'a Fluids,
    sections: HashMap<Pos, Layer<'a>>,
}

impl<'a, F: FnMut(ChunkPos) -> Option<&'a ChunkData>> View<'a, F> {
    // Resolve each palette once, even when descending through a tall column.
    fn section(&mut self, p: Pos) -> Result<&Layer<'a>, Unavailable> {
        let key = p.map(|v| v >> 4);
        let entry = match self.sections.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let section = full(&mut self.loaded, ChunkPos::new(key[0], key[2]))
                    .and_then(|c| c.section(key[1]))
                    .ok_or(Unavailable(p))?;
                let palette = section.block_palette().ok_or(Unavailable(p))?;
                e.insert((
                    section,
                    palette
                        .iter()
                        .map(|s| Material::new(s, self.registry, self.fluids))
                        .collect(),
                ))
            }
        };
        Ok(entry)
    }

    fn block(&mut self, p @ [x, y, z]: Pos) -> Result<Material, Unavailable> {
        let (section, palette) = self.section(p)?;
        let index = (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
        section
            .block_index(index)
            .and_then(|i| palette[i])
            .ok_or(Unavailable(p))
    }

    fn height(&mut self, [x, _, z]: Pos, range: std::ops::Range<i32>) -> Result<i32, Unavailable> {
        for sy in (range.start >> 4..range.end >> 4).rev() {
            let y = sy << 4;
            let (_, palette) = self.section([x, y, z])?;
            if palette.iter().all(|v| v.is_some_and(|m| !m.motion)) {
                continue;
            }
            for h in (y..y + 16).rev() {
                if self.block([x, h, z])?.motion {
                    return Ok(h + 1);
                }
            }
        }
        Ok(range.start)
    }

    fn host(&mut self, base: Pos, axis: Axis, side: i32) -> Result<bool, Unavailable> {
        for x in -1..3 {
            for y in -1..4 {
                let block = self.block(offset(axis, base, x, y, side))?;
                let fits = if y < 0 {
                    block.solid
                } else {
                    block.replaceable
                };
                if !block.destroyable || !fits {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}
