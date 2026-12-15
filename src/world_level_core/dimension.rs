//! Built-in dimension defaults and the End dragon respawn sequence.

use super::{BlockPos, Vec3};

pub struct DimensionDefaults;

impl DimensionDefaults {
    pub const CLOUD_THICKNESS: i32 = 4;
    pub const BLOCK_LIGHT_TINT: i32 = -10100;
    pub const NIGHT_VISION_COLOR: i32 = -6710887;
    pub const TURTLE_EGG_HATCH_CHANCE: f32 = 0.002;
    pub const OVERWORLD_MIN_Y: i32 = -64;
    pub const OVERWORLD_LEVEL_HEIGHT: i32 = 384;
    pub const OVERWORLD_GENERATION_HEIGHT: i32 = 384;
    pub const OVERWORLD_LOGICAL_HEIGHT: i32 = 384;
    pub const OVERWORLD_CLOUD_HEIGHT: f32 = 192.33;
    pub const OVERWORLD_CELL_SIZE_XZ: i32 = 4;
    pub const OVERWORLD_CELL_SIZE_Y: i32 = 8;
    pub const NETHER_CELL_SIZE_XZ: i32 = 4;
    pub const NETHER_CELL_SIZE_Y: i32 = 8;
    pub const END_CELL_SIZE_XZ: i32 = 8;
    pub const END_CELL_SIZE_Y: i32 = 4;
    pub const NETHER_MIN_Y: i32 = 0;
    pub const NETHER_LEVEL_HEIGHT: i32 = 256;
    pub const NETHER_GENERATION_HEIGHT: i32 = 128;
    pub const NETHER_LOGICAL_HEIGHT: i32 = 128;
    pub const END_MIN_Y: i32 = 0;
    pub const END_LEVEL_HEIGHT: i32 = 256;
    pub const END_GENERATION_HEIGHT: i32 = 128;
    pub const END_LOGICAL_HEIGHT: i32 = 256;
    pub const END_ISLAND_BASE_Y: i32 = 63;
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct LevelStem<T, G> {
    #[serde(rename = "type")]
    pub dimension_type: T,
    pub generator: G,
}

impl<T, G> LevelStem<T, G> {
    pub const OVERWORLD: &str = "minecraft:overworld";
    pub const NETHER: &str = "minecraft:the_nether";
    pub const END: &str = "minecraft:the_end";
}

pub mod end {
    use super::{BlockPos, Vec3};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum DragonRespawnStage {
        Start,
        PreparingToSummonPillars,
        SummoningPillars,
        SummoningDragon,
        End,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct EndSpike {
        pub center_x: i32,
        pub center_z: i32,
        pub height: i32,
        pub radius: i32,
        pub guarded: bool,
    }

    pub trait DragonRespawnWorld {
        type Crystal: Copy;

        fn set_stage(&mut self, stage: DragonRespawnStage);
        fn set_beam_target(&mut self, crystal: Self::Crystal, pos: Option<BlockPos>);
        fn summon_roar(&mut self, pos: BlockPos);
        fn spikes(&self) -> &[EndSpike];
        fn remove_block(&mut self, pos: BlockPos);
        fn explode_blocks(&mut self, center: Vec3, radius: f32);
        fn place_invulnerable_spike(&mut self, spike: EndSpike, origin: BlockPos, beam: BlockPos);
        fn reset_spike_crystals(&mut self);
        fn explode_and_discard_crystal(&mut self, crystal: Self::Crystal, radius: f32);
    }

    impl DragonRespawnStage {
        pub const ALL: [Self; 5] = [
            Self::Start,
            Self::PreparingToSummonPillars,
            Self::SummoningPillars,
            Self::SummoningDragon,
            Self::End,
        ];
        pub const CENTER_BEAM: BlockPos = [0, 128, 0];

        pub const fn serialized_name(self) -> &'static str {
            match self {
                Self::Start => "start",
                Self::PreparingToSummonPillars => "preparing_to_summon_pillars",
                Self::SummoningPillars => "summoning_pillars",
                Self::SummoningDragon => "summoning_dragon",
                Self::End => "end",
            }
        }

        pub fn by_name(name: &str) -> Option<Self> {
            Self::ALL
                .into_iter()
                .find(|stage| stage.serialized_name() == name)
        }

        pub fn tick<W: DragonRespawnWorld>(
            self,
            level: &mut W,
            crystals: &[W::Crystal],
            time: i32,
        ) {
            let center = Self::CENTER_BEAM;
            match self {
                Self::Start => {
                    for &crystal in crystals {
                        level.set_beam_target(crystal, Some(center));
                    }
                    level.set_stage(Self::PreparingToSummonPillars);
                }
                Self::PreparingToSummonPillars if time >= 100 => {
                    level.set_stage(Self::SummoningPillars)
                }
                Self::PreparingToSummonPillars if matches!(time, 0 | 50..=52 | 95..=99) => {
                    level.summon_roar(center)
                }
                Self::SummoningPillars if time >= 0 && matches!(time % 40, 0 | 39) => {
                    let start = time % 40 == 0;
                    if let Some(&spike) = level.spikes().get((time / 40) as usize) {
                        let EndSpike {
                            center_x: x,
                            center_z: z,
                            height: y,
                            ..
                        } = spike;
                        if start {
                            for &crystal in crystals {
                                level.set_beam_target(crystal, Some([x, y.wrapping_add(1), z]));
                            }
                        } else {
                            for dz in -10..=10 {
                                for dy in -10..=10 {
                                    for dx in -10..=10 {
                                        level.remove_block([
                                            x.wrapping_add(dx),
                                            y.wrapping_add(dy),
                                            z.wrapping_add(dz),
                                        ]);
                                    }
                                }
                            }
                            level.explode_blocks(
                                [
                                    f64::from(x as f32 + 0.5),
                                    f64::from(y),
                                    f64::from(z as f32 + 0.5),
                                ],
                                5.0,
                            );
                            level.place_invulnerable_spike(spike, [x, 45, z], center);
                        }
                    } else if start {
                        level.set_stage(Self::SummoningDragon);
                    }
                }
                Self::SummoningDragon if time >= 100 => {
                    level.set_stage(Self::End);
                    level.reset_spike_crystals();
                    for &crystal in crystals {
                        level.set_beam_target(crystal, None);
                        level.explode_and_discard_crystal(crystal, 6.0);
                    }
                }
                Self::SummoningDragon if time == 0 => {
                    for &crystal in crystals {
                        level.set_beam_target(crystal, Some(center));
                    }
                }
                Self::SummoningDragon if !(5..80).contains(&time) => level.summon_roar(center),
                _ => {}
            }
        }
    }
}
