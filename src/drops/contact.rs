//! Entity.checkInsideBlocks follows the actual clipped motion shared by
//! item entities and orbs, with one effect collection step per leading face.
use crate::drops::motion::Blocks;
use crate::fluids::containers::cauldron_contact;
use crate::registry::CollisionBox;
use std::io;

type Cell = [i32; 3];
type Target = Option<(Cell, Cell)>;

fn cells(body: CollisionBox) -> (Cell, Cell) {
    let inset = f64::from(1.0e-5_f32);
    (
        body.min.map(|n| (n + inset).floor() as i32),
        body.max.map(|n| (n - inset).floor() as i32),
    )
}

// Entity.checkInsideBlocks follows the already clipped movement one axis
// at a time. Each step adds one slab to the leading face. A cell at a turn
// is already covered by the previous axis. No swept diagonal or second move.
fn visit(
    mut body: CollisionBox,
    delta: [f64; 3],
    z_first: bool,
    mut step: impl FnMut(Cell, Cell, CollisionBox, Target) -> io::Result<()>,
) -> io::Result<()> {
    let axes = if z_first { [1, 2, 0] } else { [1, 0, 2] };
    let target = body.translated(delta);
    let mut first = true;
    let mut budget = 16;
    for axis in axes {
        if delta[axis] == 0. {
            continue;
        }
        let mut shift = [0.; 3];
        shift[axis] = delta[axis];
        let sweep = body.swept(shift);
        let (lo, hi) = cells(body);
        body = body.translated(shift);
        let (mut end_lo, mut end_hi) = cells(body);
        // Entity.checkInsideBlocks runs the inside callback on swept cells.
        // Slow moves only apply bubble motion within the final deflated box.
        let precise = (delta[axis].abs() <= 0.9999900000002526).then_some((end_lo, end_hi));
        if first {
            step(lo, hi, sweep, precise)?;
            first = false;
        }
        budget -= 1;
        let (mut edge, end, sign) = if delta[axis] > 0. {
            (hi[axis], end_hi[axis], 1)
        } else {
            (lo[axis], end_lo[axis], -1)
        };
        while edge != end && budget > 0 {
            edge += sign;
            end_lo[axis] = edge;
            end_hi[axis] = edge;
            step(end_lo, end_hi, sweep, precise)?;
            budget -= 1;
        }
        if budget == 0 {
            // The final box is always checked, even after the traversal cap.
            let (lo, hi) = cells(target);
            step(lo, hi, target, None)?;
            return Ok(());
        }
    }
    if first {
        let (lo, hi) = cells(body);
        step(lo, hi, body, None)?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Effect {
    Cactus,
    Fire(u8),
    Lava,
    LavaCauldron,
    LayeredCauldron {
        block: &'static str,
        sweep: CollisionBox,
    },
    Wet,
}

#[derive(Clone, Copy)]
pub(crate) struct Contact {
    pub pos: Cell,
    pub step: u8,
    pub effect: Effect,
}

/// BubbleColumnBlock checks the collision shape and fluid immediately above
/// each touched cell. Entity uses different vertical limits at the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub pos: Cell,
    pub open: bool,
    pub down: bool,
    pub precise: bool,
}

impl Column {
    pub fn at(
        blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
        pos @ [x, y, z]: Cell,
        state: &crate::registry::BlockState,
    ) -> io::Result<Self> {
        Ok(Self {
            pos,
            precise: true,
            down: state.pairs().any(|pair| pair == ("drag", "true")),
            open: blocks
                .at([x, y + 1, z])?
                .is_none_or(|(_, meta)| meta.collision.is_empty() && !meta.has_fluid),
        })
    }

    fn record(
        blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
        state: &crate::registry::BlockState,
        pos: Cell,
        target: Target,
        columns: &mut Vec<Self>,
    ) -> io::Result<()> {
        if !columns.iter().any(|column| column.pos == pos) {
            let mut column = Self::at(blocks, pos, state)?;
            column.precise =
                target.is_none_or(|(lo, hi)| (0..3).all(|i| (lo[i]..=hi[i]).contains(&pos[i])));
            columns.push(column);
        }
        Ok(())
    }

    /// Primed TNT and falling blocks do not run the item damage pass.
    pub(crate) fn crossed(
        blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
        start: CollisionBox,
        delta: [f64; 3],
    ) -> io::Result<Vec<Self>> {
        let mut columns = Vec::new();
        visit(
            start,
            delta,
            delta[0].abs() < delta[2].abs(),
            |lo, hi, _, target| {
                for x in lo[0]..=hi[0] {
                    for y in lo[1]..=hi[1] {
                        for z in lo[2]..=hi[2] {
                            let pos = [x, y, z];
                            if let Some((state, _)) = blocks.at(pos)?
                                && state.name == "minecraft:bubble_column"
                            {
                                Self::record(blocks, state, pos, target, &mut columns)?;
                            }
                        }
                    }
                }
                Ok(())
            },
        )?;
        Ok(columns)
    }

    pub fn apply(self, motion: &mut [f64; 3]) {
        motion[1] = match (self.open, self.down) {
            (false, true) => (motion[1] - 0.03).max(-0.3),
            (false, false) => (motion[1] + 0.06).min(0.7),
            (true, true) => (motion[1] - 0.03).max(-0.9),
            (true, false) => (motion[1] + 0.1).min(1.8),
        };
    }
}

pub(crate) struct Exposure {
    pub in_lava: bool,
    pub cells: Vec<Contact>,
    pub columns: Vec<Column>,
}

pub(crate) fn scan(
    blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
    start: CollisionBox,
    delta: [f64; 3],
    z_first: bool,
    immersed: Option<bool>,
) -> io::Result<Exposure> {
    collect(blocks, start, delta, z_first, immersed, None)
}

// Boats additionally break lily pads. Reuse the same ordered, clipped
// inside-cell walk instead of scanning the enclosing diagonal twice.
pub(crate) fn scan_with_lilies(
    blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
    start: CollisionBox,
    delta: [f64; 3],
    z_first: bool,
    immersed: Option<bool>,
    mut lily: impl FnMut(Cell),
) -> io::Result<Exposure> {
    collect(blocks, start, delta, z_first, immersed, Some(&mut lily))
}

fn collect(
    blocks: &mut Blocks<'_, impl FnMut(i32, i32, i32) -> Option<u32>>,
    start: CollisionBox,
    delta: [f64; 3],
    z_first: bool,
    immersed: Option<bool>,
    mut lily: Option<&mut dyn FnMut(Cell)>,
) -> io::Result<Exposure> {
    let mut in_lava = immersed.unwrap_or(false);
    let mut cells = Vec::<Contact>::new();
    let mut columns = Vec::new();
    let mut step = 0;
    visit(start, delta, z_first, |lo, hi, sweep, target| {
        step += 1;
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    let pos = [x, y, z];
                    let Some((state, meta)) = blocks.at(pos)? else {
                        continue;
                    };
                    if meta.is_air || cells.iter().any(|c| c.pos == pos) {
                        continue;
                    }
                    // Vehicles apply their own column reaction on each move.
                    // Water contact still depends on actual fluid height.
                    if lily.is_none() && state.name == "minecraft:bubble_column" {
                        Column::record(blocks, state, pos, target, &mut columns)?;
                    }
                    let effect = match state.name.as_str() {
                        "minecraft:lily_pad" => {
                            if let Some(lily) = &mut lily {
                                lily(pos);
                            }
                            continue;
                        }
                        "minecraft:cactus" => Effect::Cactus,
                        "minecraft:fire" => Effect::Fire(1),
                        "minecraft:soul_fire" => Effect::Fire(2),
                        "minecraft:powder_snow" => Effect::Wet,
                        "minecraft:lava_cauldron"
                        | "minecraft:water_cauldron"
                        | "minecraft:powder_snow_cauldron" => {
                            let Some(id) = (blocks.block)(x, y, z) else {
                                continue;
                            };
                            match cauldron_contact(blocks.registry, id, pos, sweep) {
                                Some(0) => Effect::LavaCauldron,
                                Some(_) => Effect::LayeredCauldron {
                                    block: if state.name == "minecraft:water_cauldron" {
                                        "minecraft:water_cauldron"
                                    } else {
                                        "minecraft:powder_snow_cauldron"
                                    },
                                    sweep,
                                },
                                None => continue,
                            }
                        }
                        _ => {
                            let Some((kind, height)) = blocks.registry.fluid_properties(meta)?
                            else {
                                continue;
                            };
                            let full = blocks
                                .fluid([x, y + 1, z])?
                                .is_some_and(|(above, _)| above == kind);
                            // Fluid.getAABB adds the block Y to a float.
                            let top = f64::from(y as f32 + if full { 1. } else { height });
                            if sweep.min[1] + 1e-7 >= top {
                                continue;
                            }
                            if kind == "lava" {
                                if immersed.is_none() {
                                    let bounds = CollisionBox {
                                        min: pos.map(f64::from),
                                        max: [f64::from(x + 1), top, f64::from(z + 1)],
                                    };
                                    in_lava |= (0..3).all(|i| {
                                        start.min[i] + 0.001 <= bounds.max[i]
                                            && start.max[i] - 0.001 > bounds.min[i]
                                    });
                                }
                                Effect::Lava
                            } else {
                                Effect::Wet
                            }
                        }
                    };
                    cells.push(Contact { pos, step, effect });
                }
            }
        }
        Ok(())
    })?;
    Ok(Exposure {
        in_lava,
        cells,
        columns,
    })
}
