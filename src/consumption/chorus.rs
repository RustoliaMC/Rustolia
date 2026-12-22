//! TeleportRandomlyConsumeEffect for the default chorus fruit. Place the
//! player's feet at the first tagged support found by the downward scan,
//! retaining the candidate's fractional Y, then validate the whole body.
use crate::level::{BorderState, BuiltinDimension, WorldBorder};
use crate::protocol::{invalid, put_string, put_varint};
use crate::random::RandomSource;
use crate::registry::{CollisionBox, RegistrySnapshot};
use std::collections::HashSet;
use std::io;

pub const CHORUS_FRUIT: &str = "minecraft:chorus_fruit";
pub const COOLDOWN_TICKS: u8 = 20;
pub const COOLDOWN: u32 = 22;
pub const LEVEL_EVENT: u32 = 47;
pub use crate::protocol::sound::SOUND;
pub const TELEPORT: u8 = 46;
const SUPPORT: u8 = 1;
const FORBIDDEN: u8 = 2;

#[derive(Debug)]
pub struct Chorus {
    tags: Vec<u8>,
    sound: u32,
}

/// TeleportRandomlyConsumeEffect clamps the trial Y to the logical
/// height. LivingEntity.randomTeleport then clamps X/Z to the moving
/// border and reads blocks across the full build height.
pub(crate) struct Search<'a> {
    pub registry: &'a RegistrySnapshot,
    pub dimension: BuiltinDimension,
    pub border: BorderState,
    pub border_limit: i32,
    pub diameter: f32,
}

fn horizontal(value: f64, [min, max]: [f64; 2]) -> f64 {
    // The saved diameter may be smaller than the edge inset.
    value.clamp(min, (max - f64::from(1e-5f32)).max(min))
}

impl Chorus {
    pub fn new(registry: &RegistrySnapshot) -> io::Result<Self> {
        let tag = |name: &str| -> io::Result<HashSet<u32>> {
            Ok(registry
                .tag_ids("minecraft:block", name)?
                .unwrap_or_default()
                .into_iter()
                .collect())
        };
        let permitted = tag("minecraft:entities_can_teleport_to")?;
        let invalid_position = tag("minecraft:consumable_does_not_teleport_to")?;
        if permitted.is_empty() {
            return Err(invalid("missing teleport support blocks"));
        }
        let tags = registry
            .block_states()
            .iter()
            .map(|state| {
                let id = registry
                    .id("minecraft:block", &state.name)
                    .ok_or_else(|| invalid("unknown teleport block"))?;
                Ok((u8::from(permitted.contains(&id)) * SUPPORT)
                    | (u8::from(invalid_position.contains(&id)) * FORBIDDEN))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let sound = registry
            .id(
                "minecraft:sound_event",
                "minecraft:item.chorus_fruit.teleport",
            )
            .ok_or_else(|| invalid("missing chorus fruit teleport sound"))?;
        Ok(Self { tags, sound })
    }

    /// The caller supplies loaded owner snapshots. A missing block, dynamic
    /// collision shape or failed owner check rejects only the current try.
    pub fn destination(
        &self,
        registry: &RegistrySnapshot,
        origin: [f64; 3],
        random: &mut impl RandomSource,
        body: impl Fn([f64; 3]) -> CollisionBox,
        owned: impl FnMut(i32, i32) -> bool,
        block: impl FnMut([i32; 3]) -> Option<u32>,
    ) -> Option<[f64; 3]> {
        self.find(
            Search {
                registry,
                dimension: BuiltinDimension::Overworld,
                border: WorldBorder::default().at(0),
                border_limit: WorldBorder::MAX_CENTER_COORDINATE as i32,
                diameter: 16.,
            },
            std::iter::repeat_n(origin, 16),
            random,
            body,
            owned,
            block,
        )
    }

    pub(crate) fn find(
        &self,
        search: Search<'_>,
        origins: impl IntoIterator<Item = [f64; 3]>,
        random: &mut impl RandomSource,
        body: impl Fn([f64; 3]) -> CollisionBox,
        mut owned: impl FnMut(i32, i32) -> bool,
        mut block: impl FnMut([i32; 3]) -> Option<u32>,
    ) -> Option<[f64; 3]> {
        let registry = search.registry;
        let height = search.dimension.build_range();
        let ceiling = height.start + search.dimension.logical_height() - 1;
        let air = registry.default_block_state("minecraft:air")?;
        let mut state = |pos: [i32; 3]| {
            if height.contains(&pos[1]) {
                block(pos)
            } else {
                Some(air)
            }
        };
        let [x_bounds, z_bounds] = search.border.edges(search.border_limit);
        if [x_bounds, z_bounds].iter().any(|[min, max]| min >= max) {
            return None;
        }
        'attempt: for origin in origins {
            if origin.iter().any(|v| !v.is_finite()) {
                return None;
            }
            let [x, y, z] =
                origin.map(|n| n + (random.next_double() - 0.5) * f64::from(search.diameter));
            let mut y = y.clamp(f64::from(height.start), f64::from(ceiling));
            let x = horizontal(x, x_bounds);
            let z = horizontal(z, z_bounds);
            let bx = x.floor() as i32;
            let bz = z.floor() as i32;
            if !owned(bx >> 4, bz >> 4) {
                continue;
            }
            let mut by = y.floor() as i32;
            while by > height.start {
                by -= 1;
                let Some(id) = state([bx, by, bz]) else {
                    continue 'attempt;
                };
                let flags = *self.tags.get(id as usize)?;
                if flags & SUPPORT == 0 {
                    y -= 1.;
                    continue;
                }
                if flags & FORBIDDEN != 0 {
                    continue 'attempt;
                }
                let target = [x, y, z];
                let bounds = body(target);
                if (0..3).any(|axis| {
                    !bounds.min[axis].is_finite()
                        || !bounds.max[axis].is_finite()
                        || bounds.min[axis] > bounds.max[axis]
                        || (bounds.min[axis] - target[axis]).abs() > 4.
                        || (bounds.max[axis] - target[axis]).abs() > 4.
                }) {
                    return None;
                }
                let lo = bounds.min.map(|n| n.floor() as i32);
                let hi = bounds.max.map(|n| n.floor() as i32);
                // Adjacent cells can contain collision boxes extending
                // outside the block. Liquid and avoidance tests inspect only
                // cells intersected by the actual body.
                for iy in lo[1] - 1..=hi[1] + 1 {
                    for iz in lo[2] - 1..=hi[2] + 1 {
                        for ix in lo[0] - 1..=hi[0] + 1 {
                            let pos = [ix, iy, iz];
                            let Some(id) = state(pos) else {
                                continue 'attempt;
                            };
                            let info = registry.block_metadata(id)?;
                            let inside = (0..3).all(|i| (lo[i]..=hi[i]).contains(&pos[i]));
                            if inside && (info.has_fluid || self.tags[id as usize] & FORBIDDEN != 0)
                                || info.dynamic_shape && (inside || info.large_collision)
                                || info.collision.iter().any(|shape| {
                                    shape.translated(pos.map(f64::from)).intersects(&bounds)
                                })
                            {
                                continue 'attempt;
                            }
                        }
                    }
                }
                return Some(target);
            }
        }
        None
    }

    pub fn sound_packet(&self, position: [f64; 3], seed: i64) -> Vec<u8> {
        use crate::protocol::sound;
        sound::packet(self.sound, sound::PLAYERS, position, 1., 1., seed)
    }
}

pub fn cooldown_packet(remaining: u8) -> Vec<u8> {
    let mut body = Vec::new();
    put_string(&mut body, CHORUS_FRUIT);
    put_varint(&mut body, remaining as usize);
    body
}

pub fn particles_packet(from: [i32; 3], to: [i32; 3]) -> Vec<u8> {
    let [x, y, z] = from.map(i64::from);
    let position = ((x & 0x3ffffff) << 38) | ((z & 0x3ffffff) << 12) | (y & 0xfff);
    let mut result = 2017i32.to_be_bytes().to_vec();
    result.extend(position.to_be_bytes());
    result.push(0);
    for i in 0..3 {
        result.push((to[i].saturating_sub(from[i]).clamp(-127, 127) + 127) as u8);
    }
    result.push(0);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chorus_clamps_candidates_to_both_configured_edges() {
        let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
        let mut border = WorldBorder::default().at(0);
        border.center_x = 3.;
        border.center_z = -3.;
        border.size = 20.;
        let rules = Chorus {
            tags: vec![0, SUPPORT],
            sound: 0,
        };
        let mut random = crate::random::LegacyRandomSource::new(0);
        let result = rules.find(
            Search {
                registry: &registry,
                dimension: BuiltinDimension::Overworld,
                border,
                border_limit: 8,
                diameter: 0.,
            },
            [[100., 1., -100.]],
            &mut random,
            |pos| CollisionBox { min: pos, max: pos },
            |x, z| x == 0 && z == -1,
            |[_, y, _]| Some(u32::from(y == 0)),
        );
        assert_eq!(result, Some([8. - f64::from(1e-5f32), 1., -8.]));
    }
}
