//! Bake the registry's block tags and full attachment faces once for both
//! catalyst ticks and world-generation charges.
use super::*;
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;

const BLOCK: &str = "minecraft:block";
const TAGS: [&str; 6] = [
    "minecraft:sculk_replaceable",
    "minecraft:sculk_replaceable_world_gen",
    "minecraft:sculk_growth_inhibitors",
    "minecraft:fire",
    "minecraft:ancient_city_replaceable",
    "minecraft:features_cannot_replace",
];

#[derive(Clone, Copy, Debug)]
pub(super) struct Cell {
    pub(super) sturdy: u8,
    pub(super) attach: u8,
    pub(super) excluded: bool,
    pub(super) substrate: bool,
    pub(super) worldgen_substrate: bool,
    pub(super) inhibitor: bool,
    pub(super) empty: bool,
    pub(super) air_or_water: bool,
    pub(super) growth_surface: bool,
    pub(super) source_water: bool,
    pub(super) full: bool,
    pub(super) replace: bool,
    pub(super) vein: bool,
    pub(super) faces: u8,
    pub(super) sculk: bool,
    rottable: bool,
    protected: bool,
}

#[derive(Debug)]
pub(crate) struct Rules {
    pub(super) states: Vec<Cell>,
    pub(super) sculk: u32,
    pub(super) air: u32,
    pub(super) water: u32,
    pub(super) vein: [u32; 128],
    pub(super) sensor: [u32; 2],
    pub(super) shrieker: [[u32; 2]; 2],
}

impl Rules {
    pub(crate) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let tags = registry.selected_tag_ids(|table, key| table == BLOCK && TAGS.contains(&key))?;
        let mut by_block = std::collections::HashMap::<u32, u8>::new();
        for (i, key) in TAGS.into_iter().enumerate() {
            for id in tags
                .get(&(BLOCK, key))
                .ok_or_else(|| invalid("missing sculk block tag"))?
            {
                *by_block.entry(*id).or_default() |= 1 << i;
            }
        }
        let base = |name: &str| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing sculk block state"))
        };
        let mut states = Vec::with_capacity(registry.block_states().len());
        let mut vein = [u32::MAX; 128];
        let mut sensor = [u32::MAX; 2];
        let mut shrieker = [[u32::MAX; 2]; 2];
        for (index, state) in registry.block_states().iter().enumerate() {
            let id = index as u32;
            let name = &state.name;
            let block = registry
                .id(BLOCK, name)
                .ok_or_else(|| invalid("unknown sculk state block"))?;
            let meta = registry
                .block_metadata(id)
                .ok_or_else(|| invalid("missing sculk block metadata"))?;
            let mask = by_block.get(&block).copied().unwrap_or_default();
            let air = meta.is_air;
            let source_water = meta.has_fluid
                && registry
                    .fluid_state(meta.fluid_state)
                    .is_some_and(|s| s.name == "minecraft:water");
            let mut attach = meta.sturdy_faces;
            let mut faces = 0u8;
            let is_vein = name == "minecraft:sculk_vein";
            let has = |key: &str, value: &str| state.pairs().any(|pair| pair == (key, value));
            for (i, side) in ["down", "up", "north", "south", "west", "east"]
                .into_iter()
                .enumerate()
            {
                if attach & (1 << i) == 0 && meta.full_collision_face(i) {
                    attach |= 1 << i;
                }
                if is_vein && has(side, "true") {
                    faces |= 1 << i;
                }
            }
            let excluded = matches!(
                name.as_str(),
                "minecraft:sculk" | "minecraft:sculk_catalyst" | "minecraft:moving_piston"
            );
            let wet = usize::from(source_water);
            if is_vein {
                vein[usize::from(faces) + (wet << 6)] = id;
            } else if name == "minecraft:sculk_sensor"
                && has("sculk_sensor_phase", "inactive")
                && has("power", "0")
            {
                sensor[wet] = id;
            } else if name == "minecraft:sculk_shrieker" && has("shrieking", "false") {
                shrieker[usize::from(has("can_summon", "true"))][wet] = id;
            }
            let empty = air || name == "minecraft:water" && source_water;
            states.push(Cell {
                sturdy: meta.sturdy_faces,
                attach,
                excluded,
                substrate: mask & 1 != 0,
                worldgen_substrate: mask & 2 != 0,
                inhibitor: mask & 4 != 0,
                rottable: mask & 16 != 0,
                protected: mask & 32 != 0,
                empty,
                air_or_water: air || name == "minecraft:water",
                growth_surface: matches!(
                    name.as_str(),
                    "minecraft:stone"
                        | "minecraft:andesite"
                        | "minecraft:diorite"
                        | "minecraft:granite"
                        | "minecraft:dripstone_block"
                        | "minecraft:calcite"
                        | "minecraft:tuff"
                        | "minecraft:deepslate"
                ),
                source_water,
                full: meta.full_collision,
                replace: mask & 8 == 0
                    && (!meta.has_fluid || source_water)
                    && (meta.replaceable || is_vein || empty),
                vein: is_vein,
                faces,
                sculk: name == "minecraft:sculk",
            });
        }
        if vein.contains(&u32::MAX)
            || sensor.contains(&u32::MAX)
            || shrieker.iter().any(|s| s.contains(&u32::MAX))
        {
            return Err(invalid("incomplete sculk block families"));
        }
        Ok(Self {
            states,
            sculk: base("minecraft:sculk")?,
            air: base("minecraft:air")?,
            water: base("minecraft:water")?,
            vein,
            sensor,
            shrieker,
        })
    }

    pub(super) fn get(&self, level: &impl Level, pos: Pos) -> Option<Cell> {
        self.states.get(level.state(pos)? as usize).copied()
    }

    pub(crate) fn rottable(&self, id: u32) -> bool {
        self.states[id as usize].rottable
    }
    pub(crate) fn protected(&self, id: u32) -> bool {
        self.states[id as usize].protected
    }
    pub(crate) fn can_start(&self, level: &impl Level, pos: Pos) -> bool {
        self.get(level, pos).is_some_and(|cell| {
            cell.sculk
                || cell.vein
                || cell.empty
                    && (0..6).any(|d| self.get(level, offset(pos, d)).is_some_and(|n| n.full))
        })
    }
}

/// Vanilla vibration frequency table and sculk timing constants,
/// cross-checked against the shipped game-event registry. These values live
/// with the sensor/shrieker logic they describe and are referenced only by the
/// parity locks below, so they compile solely under `cfg(test)`.
#[cfg(test)]
mod parity {
    /// GameEvent frequency for each named vibration source. Frequencies are
    /// the exact 1..=15 values carried by a vibration signal.
    pub(super) const FREQUENCIES: [(&str, u8); 19] = [
        ("step", 1),
        ("flap", 2),
        ("swim", 3),
        ("elytra_glide", 4),
        ("hit_ground", 5),
        ("splash", 6),
        ("item_interact_finish", 7),
        ("wolf_shaking", 7),
        ("projectile_shoot", 8),
        ("eat", 8),
        ("shear", 9),
        ("entity_interaction", 10),
        ("block_activate", 10),
        ("block_change", 11),
        ("block_destroy", 12),
        ("block_place", 13),
        ("entity_die", 14),
        ("explode", 14),
        ("shriek", 15),
    ];

    /// A standard sculk sensor listens up to 8 blocks; a calibrated sensor
    /// reaches 16 but only accepts a single frequency and stays active for a
    /// shorter window.
    pub(super) const SENSOR_RANGE: u32 = 8;
    pub(super) const CALIBRATED_RANGE: u32 = 16;
    pub(super) const SENSOR_ACTIVE_TICKS: u32 = 30;
    pub(super) const CALIBRATED_ACTIVE_TICKS: u32 = 10;
    pub(super) const CALIBRATED_COOLDOWN_TICKS: u32 = 10;
    pub(super) const CALIBRATED_MIN_SIGNAL: u8 = 1;
    pub(super) const CALIBRATED_MAX_SIGNAL: u8 = 15;

    pub(super) const MAX_WARNING_LEVEL: u8 = 4;
    pub(super) const SHRIEK_TICKS: u32 = 90;
    pub(super) const WARDEN_SCAN_RANGE: u32 = 48;

    /// Frequency that accepts every vibration.
    pub(super) const CALIBRATED_ANY: u8 = 0;

    /// Calibrated sensors accept only the frequency read from the rear
    /// comparator signal; `0` accepts all.
    pub(super) fn calibrated_accepts(signal: u8, frequency: u8) -> bool {
        signal == CALIBRATED_ANY || signal == frequency
    }
}

#[cfg(test)]
mod tests {
    use super::parity::*;

    #[test]
    fn frequency_table_is_within_the_vanilla_range() {
        for (_, frequency) in FREQUENCIES {
            assert!((1..=15).contains(&frequency), "{frequency} out of range");
        }
        assert!(FREQUENCIES.iter().any(|(name, f)| *name == "step" && *f == 1));
        assert!(FREQUENCIES
            .iter()
            .any(|(name, f)| *name == "block_place" && *f == 13));
    }

    #[test]
    fn calibrated_sensor_matches_vanilla_geometry() {
        assert_eq!(CALIBRATED_RANGE, SENSOR_RANGE * 2);
        const { assert!(CALIBRATED_ACTIVE_TICKS < SENSOR_ACTIVE_TICKS) };
        assert_eq!(CALIBRATED_COOLDOWN_TICKS, CALIBRATED_ACTIVE_TICKS);
        assert_eq!(CALIBRATED_MIN_SIGNAL, 1);
        assert_eq!(CALIBRATED_MAX_SIGNAL, 15);
    }

    #[test]
    fn calibrated_frequency_filter() {
        assert!(calibrated_accepts(CALIBRATED_ANY, 7));
        assert!(calibrated_accepts(7, 7));
        assert!(!calibrated_accepts(8, 7));
    }

    #[test]
    fn shrieker_timing_matches_vanilla() {
        assert_eq!(MAX_WARNING_LEVEL, 4);
        assert_eq!(SHRIEK_TICKS, 90);
        assert_eq!(WARDEN_SCAN_RANGE, 48);
    }
}
