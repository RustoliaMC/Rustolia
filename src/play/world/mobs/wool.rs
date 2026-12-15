//! SheepColorSpawnRules uses the biome at each sheep's feet, even within a
//! single herd selected from the biome at the northwest corner of the chunk.
use super::{ChunkData, EntityPose, Kind, Mob, RegistrySnapshot, Simulation, View, reward_random};
use crate::generation::Generator;
use crate::protocol::invalid;
use crate::random::{PositionalRandomFactory, RandomSource, XoroshiroRandomSource};
use crate::region::ChunkPos;
use std::io;

const BIOMES: &str = "minecraft:worldgen/biome";
const WHITE: u8 = 0;
const PINK: u8 = 6;
const GRAY: u8 = 7;
const LIGHT_GRAY: u8 = 8;
const BROWN: u8 = 12;
const BLACK: u8 = 15;

pub(super) struct Wool {
    warm: Vec<u32>,
    cold: Vec<u32>,
}

impl Wool {
    pub(super) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        Ok(Self {
            warm: registry
                .tag_ids(BIOMES, "minecraft:spawns_warm_variant_farm_animals")?
                .unwrap_or_default(),
            cold: registry
                .tag_ids(BIOMES, "minecraft:spawns_cold_variant_farm_animals")?
                .unwrap_or_default(),
        })
    }

    fn roll(&self, biome: u32, random: &mut impl RandomSource) -> u8 {
        let colors = if self.warm.contains(&biome) {
            [GRAY, LIGHT_GRAY, WHITE, BLACK, BROWN]
        } else if self.cold.contains(&biome) {
            [LIGHT_GRAY, GRAY, WHITE, BROWN, BLACK]
        } else {
            [BLACK, GRAY, LIGHT_GRAY, BROWN, WHITE]
        };
        match random.next_bounded(100) {
            0..=4 => colors[0],
            5..=9 => colors[1],
            10..=14 => colors[2],
            15..=17 => colors[3],
            // Only the common color provider makes a second weighted draw.
            _ if random.next_bounded(500) == 499 => PINK,
            _ => colors[4],
        }
    }
}

impl Simulation {
    pub(super) fn wild_variant(
        &self,
        mob: &mut Mob,
        name: &str,
        random: &mut impl RandomSource,
    ) -> io::Result<()> {
        use crate::mobs::ChickenVariant;
        let biome = self
            .registry
            .id(BIOMES, name)
            .ok_or_else(|| invalid("unknown animal spawn biome"))?;
        if let Some(frog) = &mut mob.frog {
            frog.initialize(name, random);
        } else if mob.kind == Kind::Sheep {
            mob.wool_color = self.wool.roll(biome, random);
        } else if mob.kind == Kind::Chicken {
            mob.chicken_variant = if self.wool.warm.contains(&biome) {
                ChickenVariant::Warm
            } else if self.wool.cold.contains(&biome) {
                ChickenVariant::Cold
            } else {
                ChickenVariant::Temperate
            };
        }
        Ok(())
    }

    pub(super) fn sheep_color(
        &self,
        cell: [i32; 3],
        chunk: Option<&ChunkData>,
        generator: Option<&Generator>,
        random: &mut impl RandomSource,
    ) -> io::Result<u8> {
        let [x, y, z] = cell;
        let local = chunk
            .and_then(|c| c.biome(x, y, z))
            .map(|b| b.to_string_lossy());
        let name = match (local.as_deref(), generator) {
            (Some(name), _) => name,
            (None, Some(source)) => source.generated_biome(cell)?,
            (None, None) => "minecraft:plains",
        };
        let biome = self
            .registry
            .id(BIOMES, name)
            .ok_or_else(|| invalid("unknown sheep spawn biome"))?;
        Ok(self.wool.roll(biome, random))
    }

    // Resolve an edge quart outside the owner dispatch. Neither this nor
    // planning a generated herd needs to load any additional chunk.
    pub(super) fn summoned_color(
        &self,
        view: &View,
        pos: [f64; 3],
        generator: Option<&Generator>,
    ) -> io::Result<u8> {
        let cell = self.biomes.zoomed_cell(pos.map(|v| v.floor() as i32));
        let chunk = view.chunk(ChunkPos::new(cell[0] >> 4, cell[2] >> 4));
        self.sheep_color(cell, chunk.as_deref(), generator, &mut reward_random()?)
    }

    pub(super) fn generated_animals(
        &self,
        chunk: &ChunkData,
        generator: &Generator,
        animals: Vec<(Kind, EntityPose, bool)>,
    ) -> io::Result<Vec<Mob>> {
        // WorldGenRegion.getRandom() is independent of the decoration
        // stream NaturalSpawner uses for group selection, walks and yaw.
        let mut region = animals.iter().any(|a| a.0 != Kind::Strider).then(|| {
            let pos = chunk.pos();
            XoroshiroRandomSource::new(generator.seed())
                .fork_positional()
                .from_hash_of("minecraft:worldgen_region_random")
                .fork_positional()
                .at(pos.x << 4, 0, pos.z << 4)
        });
        let mut mobs = Vec::with_capacity(animals.len());
        let mut coat = None;
        for (kind, pose, first) in animals {
            let mut mob = self.spawn_at(kind, pose, false)?;
            mob.spawn_origin = Some(crate::mobs::SpawnOrigin::ChunkGen);
            if let Some(random) = &mut region {
                if kind.wild_group() {
                    let cell @ [x, y, z] = self
                        .biomes
                        .zoomed_cell(mob.pose.pos.map(|v| v.floor() as i32));
                    let previous = if first { None } else { coat };
                    coat = Some(if let Some(biome) = chunk.biome(x, y, z) {
                        mob.finalize_wild(&biome.to_string_lossy(), previous, random)
                    } else {
                        mob.finalize_wild(generator.generated_biome(cell)?, previous, random)
                    });
                    mobs.push(mob);
                    continue;
                }
                if kind == Kind::Parrot {
                    mob.finalize_parrot(random);
                    mobs.push(mob);
                    continue;
                }
                if kind.horse_family() {
                    coat = Some(mob.roll_horse(random, if first { None } else { coat }));
                    mobs.push(mob);
                    continue;
                }
                if kind == Kind::Wolf {
                    let cell @ [x, y, z] = self
                        .biomes
                        .zoomed_cell(mob.pose.pos.map(|v| v.floor() as i32));
                    let pack = if first { None } else { coat };
                    coat = Some(if let Some(name) = chunk.biome(x, y, z) {
                        mob.wolf.finalize(random, &name.to_string_lossy(), pack)
                    } else {
                        mob.wolf
                            .finalize(random, generator.generated_biome(cell)?, pack)
                    });
                }
                if matches!(kind, Kind::Sheep | Kind::Chicken | Kind::Frog) {
                    let cell @ [x, y, z] = self
                        .biomes
                        .zoomed_cell(mob.pose.pos.map(|v| v.floor() as i32));
                    if let Some(name) = chunk.biome(x, y, z) {
                        self.wild_variant(&mut mob, &name.to_string_lossy(), random)?;
                    } else {
                        self.wild_variant(&mut mob, generator.generated_biome(cell)?, random)?;
                    }
                }
                if !matches!(kind, Kind::Sheep | Kind::Wolf | Kind::Frog | Kind::Turtle) {
                    // Cows, pigs and chickens pick a biome and sound variant.
                    random.next_bounded(1);
                    random.next_bounded(if kind == Kind::Pig { 3 } else { 2 });
                }
                // AgeableMob and Mob finalizeSpawn consume age, follow range
                // and handedness draws before a later sheep picks its color.
                if !matches!(kind, Kind::Wolf | Kind::Frog) && !first && random.next_float() <= 0.05
                {
                    mob.age = -24_000;
                }
                random.triangle(0., 0.11485000000000001);
                random.next_float();
            }
            mobs.push(mob);
        }
        Ok(mobs)
    }
}
