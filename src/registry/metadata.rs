//! Block behaviour compiled against empty world and collision contexts.
//! State IDs, collision shape indices and light face indices are unrelated.

#[cfg(test)]
pub(super) mod tests;

use super::read::Reader;
use super::{RegistrySnapshot, States, invalid};
use std::io;
use std::sync::Arc;

/// Block-local bounds in X, Y, Z order. Shapes can extend beyond the unit cube.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlockSounds {
    pub volume: f32,
    pub pitch: f32,
    pub place: u32,
    pub step: u32,
    pub fall: u32,
}

/// Values derived from the patched server after loading vanilla tags.
/// All face masks use protocol direction order (down, up, north, south,
/// west, east). The two material flags exclude the fluid contribution.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockMetadata {
    pub is_air: bool,
    pub fluid_state: u32,
    pub has_fluid: bool,
    pub blocks_motion: bool,
    pub blocks_motion_no_leaves: bool,
    pub motion_blocking: bool,
    pub motion_blocking_no_leaves: bool,
    pub emission: u8,
    /// BlockState.getLightDampening(), before the light engine's minimum step.
    pub opacity: u8,
    pub propagates_skylight_down: bool,
    pub uses_shape_for_light_occlusion: bool,
    pub can_occlude: bool,
    pub has_block_entity: bool,
    pub replaceable: bool,
    /// The empty-context collision can differ from this state's actual shape
    /// if the block depends on the world position, neighbours or an entity.
    pub dynamic_shape: bool,
    pub collision: Arc<[CollisionBox]>,
    pub full_collision: bool,
    pub large_collision: bool,
    pub randomly_ticking: bool,
    pub requires_correct_tool: bool,
    pub solid_render: bool,
    pub legacy_solid: bool,
    pub suffocating: bool,
    pub redstone_conductor: bool,
    /// BlockState.ignitedByLava(), independent of FireBlock's burn odds.
    pub ignited_by_lava: bool,
    pub signal_source: bool,
    pub sturdy_faces: u8,
    pub center_support_faces: u8,
    pub rigid_support_faces: u8,
    pub friction: f32,
    pub speed_factor: f32,
    pub jump_factor: f32,
    pub destroy_speed: f32,
    pub(crate) sounds: Option<BlockSounds>,
    pub(crate) instrument: u8,
    pub(crate) step_flags: u8,
    /// Attenuation per ray step and Paper's permanent-block guard.
    /// Earlier snapshots lack this table and cannot drive dry explosions.
    pub(crate) blast: Option<(f32, bool)>,
    light_faces: [u16; 6],
}

impl BlockMetadata {
    // EntityCanStandOnFace uses the collision shape. The block support mask
    // (used by e.g. torches) can describe a different shape. Sweep the actual
    // rectangles in the outermost slice to cover compound stairs and slabs.
    pub(crate) fn full_collision_face(&self, face: usize) -> bool {
        if self.full_collision {
            return true;
        }
        const EPS: f64 = 1e-7;
        let axis = [1, 2, 0][face / 2];
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let slice = if face & 1 == 0 { EPS } else { 1. - EPS };
        let boxes = self
            .collision
            .iter()
            .filter(|b| b.min[axis] <= slice && b.max[axis] > slice);
        if boxes.clone().any(|b| {
            [u, v]
                .iter()
                .any(|&i| b.min[i] < -EPS || b.max[i] > 1. + EPS)
        }) {
            return false;
        }
        let mut x = 0.;
        while x < 1. - EPS {
            let edge = boxes
                .clone()
                .flat_map(|b| [b.min[u], b.max[u]])
                .filter(|&n| n > x + EPS)
                .fold(1., f64::min);
            let mut y = 0.;
            while y < 1. - EPS {
                let top = boxes
                    .clone()
                    .filter(|b| {
                        b.min[u] <= x + EPS && b.max[u] >= edge - EPS && b.min[v] <= y + EPS
                    })
                    .map(|b| b.max[v])
                    .fold(y, f64::max);
                if top <= y + EPS {
                    return false;
                }
                y = top;
            }
            x = edge;
        }
        true
    }

    /// Precisely the inputs used by the bounded block and sky light passes.
    /// Even a non-sided state can be opposite a sided neighbor.
    pub(crate) fn same_light(&self, other: &Self) -> bool {
        let sided = |state: &Self| state.can_occlude && state.uses_shape_for_light_occlusion;
        self.opacity == other.opacity
            && self.emission == other.emission
            && sided(self) == sided(other)
            && self.light_faces == other.light_faces
    }
}

/// Item component defaults after vanilla pack loading. Stack-specific
/// patches take precedence over defaults. Equipment uses protocol ordinals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemMetadata {
    pub max_stack_size: u8,
    pub max_damage: u32,
    pub enabled: bool,
    pub equipment_slot: Option<u8>,
    pub crafting_remainder: Option<(u32, u8)>,
}

#[derive(Clone)]
pub(super) struct Metadata {
    items: Vec<ItemMetadata>,
    states: Vec<BlockMetadata>,
    faces: usize,
    blocked: Vec<u8>,
    placement: Vec<Option<u32>>,
}

impl RegistrySnapshot {
    /// FluidState.getHeightForCamera treats a source under a sturdy
    /// underside as full. A falling flow can also have amount 8.
    pub(crate) fn covered_source(
        &self,
        fluid: &BlockMetadata,
        above: Option<&BlockMetadata>,
    ) -> bool {
        above.is_some_and(|m| m.sturdy_faces & 1 != 0)
            && self
                .fluid_state(fluid.fluid_state)
                .is_some_and(|s| matches!(s.name.as_str(), "minecraft:water" | "minecraft:lava"))
    }

    /// Fluid type and own height. A matching fluid above fills the cell.
    pub(crate) fn fluid_properties(
        &self,
        meta: &BlockMetadata,
    ) -> io::Result<Option<(&'static str, f32)>> {
        if !meta.has_fluid {
            return Ok(None);
        }
        let state = self
            .fluid_state(meta.fluid_state)
            .ok_or_else(|| invalid("missing fluid state"))?;
        let name = match state.name.as_str() {
            "minecraft:water" | "minecraft:flowing_water" => "water",
            "minecraft:lava" | "minecraft:flowing_lava" => "lava",
            _ => return Ok(None),
        };
        let amount = state
            .pairs()
            .find(|(key, _)| *key == "level")
            .and_then(|(_, value)| value.parse::<u8>().ok())
            .unwrap_or(8);
        Ok(Some((name, f32::from(amount) / 9.)))
    }

    pub fn item_metadata(&self, id: u32) -> Option<&ItemMetadata> {
        self.metadata.items.get(id as usize)
    }

    pub fn block_metadata(&self, id: u32) -> Option<&BlockMetadata> {
        self.metadata.states.get(id as usize)
    }

    /// Empty-context collision at the origin. Check BlockMetadata.dynamic_shape
    /// when a context-dependent result must be distinguished.
    pub fn collision_boxes(&self, id: u32) -> Option<&[CollisionBox]> {
        Some(&self.block_metadata(id)?.collision)
    }

    /// Test whether the two facing light occlusion shapes cover a whole face.
    /// This tests geometry only. Apply the target's opacity separately.
    pub fn light_blocked(&self, from: u32, to: u32, face: u8) -> Option<bool> {
        let a = *self.block_metadata(from)?.light_faces.get(face as usize)?;
        let b = self.block_metadata(to)?.light_faces[(face ^ 1) as usize];
        let index = a as usize * self.metadata.faces + b as usize;
        Some(self.metadata.blocked[index] != 0)
    }

    /// Default state of a BlockItem's block. Placement direction, replacement,
    /// waterlogging and survival rules still depend on the world and hit.
    pub fn placement_state(&self, item: u32) -> Option<u32> {
        *self.metadata.placement.get(item as usize)?
    }
}

impl Reader<'_> {
    fn collision_shapes(&mut self, states: usize) -> io::Result<Vec<Arc<[CollisionBox]>>> {
        let mut shapes = Vec::new();
        for _ in 0..self.length(states)? {
            let mut boxes = Vec::new();
            for _ in 0..self.length(1024)? {
                let mut coords = [0.0; 6];
                for value in &mut coords {
                    *value = f64::from_be_bytes(self.take(8)?.try_into().unwrap());
                    if !(-1.0..=2.0).contains(value) {
                        return Err(invalid("invalid collision coordinate"));
                    }
                }
                let [x, y, z, right, top, back] = coords;
                if x >= right || y >= top || z >= back {
                    return Err(invalid("empty or reversed collision box"));
                }
                boxes.push(CollisionBox {
                    min: [x, y, z],
                    max: [right, top, back],
                });
            }
            shapes.push(Arc::from(boxes));
        }
        Ok(shapes)
    }

    pub(super) fn blast_properties(&mut self, metadata: &mut Metadata) -> io::Result<()> {
        if self.number()? as usize != metadata.states.len() {
            return Err(invalid("incorrect explosion property count"));
        }
        for state in &mut metadata.states {
            let resistance = self.factor(-1.)?;
            let destroyable = match self.take(1)? {
                [0] => false,
                [1] => true,
                _ => return Err(invalid("invalid destroyable flag")),
            };
            let loss = if resistance == -1. && state.is_air {
                0.
            } else if resistance >= 0. {
                (resistance + 0.3) * 0.3
            } else {
                return Err(invalid("invalid explosion resistance"));
            };
            state.blast = Some((loss, destroyable));
        }
        Ok(())
    }

    pub(super) fn sound_properties(
        &mut self,
        metadata: &mut Metadata,
        sounds: usize,
    ) -> io::Result<()> {
        if self.number()? as usize != metadata.states.len() {
            return Err(invalid("incorrect block sound count"));
        }
        for state in &mut metadata.states {
            let profile = BlockSounds {
                volume: self.factor(0.)?,
                pitch: self.factor(0.)?,
                place: self.number()?,
                step: self.number()?,
                fall: self.number()?,
            };
            if [profile.place, profile.step, profile.fall]
                .iter()
                .any(|id| *id as usize >= sounds)
            {
                return Err(invalid("unknown block sound"));
            }
            state.sounds = Some(profile);
            state.instrument = self.take(1)?[0];
            if state.instrument > 26 {
                return Err(invalid("unknown note instrument"));
            }
            state.step_flags = self.take(1)?[0];
            if state.step_flags & !31 != 0 {
                return Err(invalid("unknown step flags"));
            }
        }
        Ok(())
    }

    fn factor(&mut self, min: f32) -> io::Result<f32> {
        let n = f32::from_bits(self.number()?);
        if !n.is_finite() || n < min {
            return Err(invalid("invalid block physics value"));
        }
        Ok(n)
    }

    pub(super) fn metadata(
        &mut self,
        blocks: &States,
        fluids: &States,
        items: usize,
        has_solid: bool,
    ) -> io::Result<Metadata> {
        let count = blocks.entries.len();
        let shapes = self.collision_shapes(count)?;
        let faces = self.length(1024)?;
        let blocked = self.take(faces * faces)?;
        for i in 0..faces {
            for j in 0..=i {
                let value = blocked[i * faces + j];
                if value > 1 || value != blocked[j * faces + i] {
                    return Err(invalid("invalid light occlusion table"));
                }
            }
        }
        if self.number()? as usize != count {
            return Err(invalid("missing block metadata"));
        }
        let mut states = Vec::with_capacity(count);
        for _ in 0..count {
            let flags = self.number()?;
            if flags > if has_solid { 0xfffff } else { 0x7ffff } {
                return Err(invalid("unknown block flags"));
            }
            let flag = |bit: u32| flags & (1u32 << bit) != 0;
            let fluid_state = self.number()?;
            let fluid = fluids
                .entries
                .get(fluid_state as usize)
                .ok_or_else(|| invalid("unknown block fluid state"))?;
            let has_fluid = flag(1);
            if has_fluid == (fluid.name == "minecraft:empty") {
                return Err(invalid("inconsistent block fluid flag"));
            }
            let emission = self.byte()?;
            let opacity = self.byte()?;
            if emission > 15 || opacity > 15 {
                return Err(invalid("invalid block light value"));
            }
            let collision = shapes
                .get(self.number()? as usize)
                .ok_or_else(|| invalid("unknown collision shape"))?
                .clone();
            let mut light_faces = [0; 6];
            for face in &mut light_faces {
                *face = u16::from_be_bytes(self.take(2)?.try_into().unwrap());
                if *face as usize >= faces {
                    return Err(invalid("unknown light occlusion shape"));
                }
            }
            let support = self.take(3)?;
            if support.iter().any(|&v| v > 63) {
                return Err(invalid("unknown support direction"));
            }
            states.push(BlockMetadata {
                is_air: flag(0),
                fluid_state,
                has_fluid,
                blocks_motion: flag(2),
                blocks_motion_no_leaves: flag(3),
                motion_blocking: flag(2) || has_fluid,
                motion_blocking_no_leaves: flag(3) || has_fluid,
                emission,
                opacity,
                propagates_skylight_down: flag(4),
                uses_shape_for_light_occlusion: flag(5),
                can_occlude: flag(6),
                has_block_entity: flag(7),
                replaceable: flag(8),
                dynamic_shape: flag(9),
                full_collision: flag(10),
                large_collision: flag(11),
                randomly_ticking: flag(12),
                requires_correct_tool: flag(13),
                solid_render: flag(14),
                legacy_solid: if has_solid { flag(19) } else { flag(10) },
                suffocating: flag(16),
                redstone_conductor: flag(17),
                ignited_by_lava: flag(18),
                signal_source: flag(15),
                collision,
                light_faces,
                sturdy_faces: support[0],
                center_support_faces: support[1],
                rigid_support_faces: support[2],
                friction: self.factor(0.)?,
                speed_factor: self.factor(0.)?,
                jump_factor: self.factor(0.)?,
                destroy_speed: self.factor(-1.)?,
                sounds: None,
                instrument: u8::MAX,
                step_flags: 0,
                blast: None,
            });
        }
        if self.number()? as usize != items {
            return Err(invalid("incorrect block item table size"));
        }
        let mut placement = Vec::with_capacity(items);
        for _ in 0..items {
            let id = self.number()?;
            if id == u32::MAX {
                placement.push(None);
                continue;
            }
            let state = blocks
                .entries
                .get(id as usize)
                .ok_or_else(|| invalid("unknown block item state"))?;
            if blocks.families[&state.name].base != Some(id) {
                return Err(invalid("block item references non-default state"));
            }
            placement.push(Some(id));
        }
        let mut item_data = Vec::with_capacity(items);
        for _ in 0..items {
            let max_stack_size = self.byte()?;
            let max_damage = self.number()?;
            if !(1..=99).contains(&max_stack_size) || max_damage > i32::MAX as u32 {
                return Err(invalid("invalid item stack or damage limit"));
            }
            let enabled = match self.byte()? {
                0 => false,
                1 => true,
                _ => return Err(invalid("invalid item flag")),
            };
            let equipment_slot = match self.byte()? {
                slot @ 0..=7 => Some(slot),
                255 => None,
                _ => return Err(invalid("invalid equipment slot")),
            };
            let crafting_remainder = match (self.number()?, self.byte()?) {
                (u32::MAX, 0) => None,
                (id, count @ 1..=99) if (id as usize) < items => Some((id, count)),
                _ => return Err(invalid("invalid crafting remainder")),
            };
            item_data.push(ItemMetadata {
                max_stack_size,
                max_damage,
                enabled,
                equipment_slot,
                crafting_remainder,
            });
        }
        Ok(Metadata {
            items: item_data,
            states,
            faces,
            blocked: blocked.to_vec(),
            placement,
        })
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn only_still_water_reaches_a_sturdy_ceiling_for_breathing() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let ceiling = registry.block_metadata(registry.default_block_state("minecraft:stone").unwrap());
    for level in ["0", "1", "7", "8"] {
        let id = registry
            .block_state_id("minecraft:water", &[("level", level)])
            .unwrap();
        let fluid = registry.block_metadata(id).unwrap();
        assert_eq!(registry.covered_source(fluid, ceiling), level == "0");
        assert!(!registry.covered_source(fluid, None));
    }
    Ok(())
}
