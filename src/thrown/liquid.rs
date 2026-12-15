//! Fluid interaction is recorded after movement for the following tick.
//! A bubble column also affects the very first move before gravity.
use super::*;
use crate::fluids::{FluidBody, FluidKind};

pub(super) fn bubbles(
    registry: &RegistrySnapshot,
    pos: Point,
    motion: &mut Point,
    read: &mut impl FnMut(Pos) -> Option<u32>,
) -> Option<()> {
    scan(registry, body(pos), motion, read, true).map(|_| ())
}

fn scan(
    registry: &RegistrySnapshot,
    bounds: CollisionBox,
    motion: &mut Point,
    read: &mut impl FnMut(Pos) -> Option<u32>,
    first: bool,
) -> Option<(bool, bool)> {
    let inset = if first { 0. } else { 0.001 };
    let [x0, y0, z0] = bounds.min.map(|p| (p + inset).floor() as i32);
    let [x1, y1, z1] = bounds.max.map(|p| (p - inset).ceil() as i32);
    let mut wet = false;
    let mut any_fluid = false;
    for z in z0..z1 {
        for y in y0..y1 {
            for x in x0..x1 {
                let id = read([x, y, z])?;
                let meta = registry.block_metadata(id)?;
                if !meta.has_fluid {
                    continue;
                }
                any_fluid = true;
                let state = registry.block_state(id)?;
                let bubble = state.name == "minecraft:bubble_column";
                if first && !bubble {
                    continue;
                }
                let above = registry.block_metadata(read([x, y + 1, z])?)?;
                if bubble {
                    let down = state.pairs().any(|(k, v)| k == "drag" && v == "true");
                    let surface = above.collision.is_empty() && !above.has_fluid;
                    motion[1] = match (surface, down) {
                        (true, true) => (motion[1] - 0.03).max(-0.9),
                        (true, false) => (motion[1] + 0.1).min(1.8),
                        (false, true) => (motion[1] - 0.03).max(-0.3),
                        (false, false) => (motion[1] + 0.06).min(0.7),
                    };
                }
                if let Some(("water", height)) = registry.fluid_properties(meta).ok()? {
                    let full = matches!(registry.fluid_properties(above).ok()?, Some(("water", _)));
                    let top = f64::from(y) + if full { 1. } else { f64::from(height) };
                    wet |= top >= bounds.min[1] + 0.001;
                }
            }
        }
    }
    Some((any_fluid, wet))
}

pub(super) fn finish(
    registry: &RegistrySnapshot,
    fluids: Option<&Fluids>,
    pos: Point,
    size: f64,
    motion: &mut Point,
    read: &mut impl FnMut(Pos) -> Option<u32>,
) -> Option<bool> {
    let bounds = bounds(pos, size);
    let (any, wet) = scan(registry, bounds, motion, read, false)?;
    if any && let Some(table) = fluids {
        let contact = table
            .contact(
                registry,
                FluidBody {
                    bounds,
                    eye_y: pos[1] + f64::from(size as f32 * 0.85),
                },
                |x, y, z| read([x, y, z]),
            )
            .ok()?;
        *motion = contact.push(*motion, false, table.fast_lava());
        return Some(contact.depth(FluidKind::Water) > 0.);
    }
    Some(wet)
}
