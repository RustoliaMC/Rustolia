//! SheepColorSpawnRules uses the biome at each sheep's feet, even within a
//! single herd selected from the biome at the northwest corner of the chunk.
use super::{ChunkData, EntityPose, Kind, Mob, RegistrySnapshot, Simulation, View, reward_random};
use crate::generation::Generator;
use crate::mobs::ChickenVariant;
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
    pub(super) fn finalize_farm_variants(
        &self,
        mob: &mut Mob,
        name: &str,
        random: &mut impl RandomSource,
    ) -> io::Result<()> {
        let biome = self
            .registry
            .id(BIOMES, name)
            .ok_or_else(|| invalid("unknown farm animal spawn biome"))?;
        let warm = self.wool.warm.contains(&biome);
        let cold = self.wool.cold.contains(&biome);
        // VariantUtils draws even when exactly one variant has highest priority.
        let variants: &[ChickenVariant] = match (warm, cold) {
            (true, true) => &[ChickenVariant::Cold, ChickenVariant::Warm],
            (true, false) => &[ChickenVariant::Warm],
            (false, true) => &[ChickenVariant::Cold],
            (false, false) => &[ChickenVariant::Temperate],
        };
        let variant = variants[random.next_bounded(variants.len() as i32) as usize];
        if mob.kind == Kind::Chicken {
            mob.chicken_variant = variant;
        } else {
            mob.land_variant = variant;
        }
        let sounds = mob.kind.farm_sounds();
        mob.sound_variant = sounds[random.next_bounded(sounds.len() as i32) as usize];
        Ok(())
    }

    pub(super) fn wild_variant(
        &self,
        mob: &mut Mob,
        name: &str,
        random: &mut impl RandomSource,
    ) -> io::Result<()> {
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
        let mut region = (!animals.is_empty()).then(|| {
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
                if kind == Kind::Strider {
                    // Each adult starts a fresh AgeableMob group. Finalize the
                    // passenger before the mount, using the same region stream.
                    let mut rider = self.strider_jockey(&mut mob, random)?;
                    if let Some(baby) = rider.as_mut().filter(|m| m.kind == Kind::Strider) {
                        baby.spawn_traits(random);
                    }
                    mob.spawn_traits(random);
                    mobs.push(mob);
                    if let Some(mut rider) = rider {
                        rider.spawn_origin = Some(crate::mobs::SpawnOrigin::Jockey);
                        mobs.push(rider);
                    }
                    continue;
                }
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
                let farm_animal = !kind.farm_sounds().is_empty();
                if farm_animal || matches!(kind, Kind::Sheep | Kind::Frog) {
                    let cell @ [x, y, z] = self
                        .biomes
                        .zoomed_cell(mob.pose.pos.map(|v| v.floor() as i32));
                    let local = chunk.biome(x, y, z).map(|name| name.to_string_lossy());
                    let name = match local.as_deref() {
                        Some(name) => name,
                        None => generator.generated_biome(cell)?,
                    };
                    if farm_animal {
                        self.finalize_farm_variants(&mut mob, name, random)?;
                    } else {
                        self.wild_variant(&mut mob, name, random)?;
                    }
                }
                if !farm_animal
                    && !matches!(kind, Kind::Sheep | Kind::Wolf | Kind::Frog | Kind::Turtle)
                {
                    random.next_bounded(1);
                    random.next_bounded(2);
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

#[cfg(test)]
pub(super) fn with_farm_simulation(
    test: impl FnOnce(&Simulation) -> io::Result<()>,
) -> io::Result<()> {
    use super::{PlaySettings, Roster, TickRate, World, time};
    use std::sync::Arc;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(
        dir.path(),
        registry,
        Roster::default().entities(),
        &PlaySettings::default(),
        false,
    )?;
    let result = test(world.mobs.get().unwrap());
    executor.shutdown().unwrap();
    result
}

#[test]
#[ignore = "requires the vanilla registry and terrain snapshots"]
fn generated_herds_pick_each_farm_animals_local_variant() -> io::Result<()> {
    use crate::climate::BiomePreset;

    with_farm_simulation(|sim| {
        let pos = ChunkPos::new(0, 0);
        let mut chunk =
            ChunkData::new_flat(pos, 0, 8, &[], "minecraft:plains").map_err(io::Error::other)?;
        let biomes = [
            ([3, 64, 8], "minecraft:savanna"),
            ([8, 64, 8], "minecraft:snowy_plains"),
            ([13, 64, 8], "minecraft:plains"),
        ];
        for (point, biome) in biomes {
            let [x, y, z] = sim.biomes.zoomed_cell(point);
            chunk.set_biome(x, y, z, biome).map_err(io::Error::other)?;
        }

        let generator = Generator::load(sim.registry.clone(), BiomePreset::Overworld, 413)?;
        for kind in [Kind::Cow, Kind::Pig, Kind::Chicken] {
            let herd = biomes
                .iter()
                .enumerate()
                .map(|(i, (point, _))| {
                    let pose = EntityPose {
                        pos: point.map(f64::from),
                        ..Default::default()
                    };
                    (kind, pose, i == 0)
                })
                .collect();
            let mobs = sim.generated_animals(&chunk, &generator, herd)?;
            assert_eq!(mobs.len(), 3);
            for (mob, variant) in mobs.iter().zip([
                ChickenVariant::Warm,
                ChickenVariant::Cold,
                ChickenVariant::Temperate,
            ]) {
                let found = if kind == Kind::Chicken {
                    mob.chicken_variant
                } else {
                    mob.land_variant
                };
                assert_eq!(found, variant, "{kind:?} at {:?}", mob.pose.pos);
                assert!(kind.farm_sounds().contains(&mob.sound_variant));
            }
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn farm_spawn_uses_a_variant_draw_then_the_species_sound_draw() -> io::Result<()> {
    use crate::random::LegacyRandomSource;
    use std::collections::HashSet;

    with_farm_simulation(|sim| {
        for kind in [Kind::Cow, Kind::Pig, Kind::Chicken] {
            let mut heard = HashSet::new();
            let sounds = kind.farm_sounds();
            let mut mob = sim.spawn(kind, [8., 64., 8.], false)?;
            let mut random = LegacyRandomSource::new(42);
            let mut reference = LegacyRandomSource::new(42);
            for _ in 0..32 {
                reference.next_bounded(1);
                let index = reference.next_bounded(sounds.len() as i32) as usize;
                sim.finalize_farm_variants(&mut mob, "minecraft:plains", &mut random)?;
                assert_eq!(mob.sound_variant, sounds[index]);
                assert_eq!(random.state().seed, reference.state().seed);
                heard.insert(mob.sound_variant);
            }
            assert_eq!(heard.len(), sounds.len());
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn java_farm_animal_nbt_round_trips_and_defaults_sound() -> io::Result<()> {
    use super::store::JavaTree;
    use crate::level::BuiltinDimension::Overworld;
    use crate::nbt::{Compound, Tag};

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    for (kind, sound) in [
        (Kind::Cow, "minecraft:moody"),
        (Kind::Pig, "minecraft:mini"),
        (Kind::Chicken, "minecraft:picky"),
    ] {
        let mob = Mob::new(1, kind, EntityPose::default(), false)?;
        let mut fields = mob.save();
        fields.insert("variant", Tag::String("minecraft:warm".into()));
        fields.insert("sound_variant", Tag::String(sound.into()));
        let load =
            |fields: &Compound| JavaTree::load(fields, &registry, &[], Overworld)?.canonical();
        assert_eq!(load(&fields)?, fields);

        fields.remove("sound_variant");
        assert_eq!(
            load(&fields)?.get("sound_variant"),
            Some(&Tag::String("minecraft:classic".into()))
        );
    }
    Ok(())
}

#[test]
fn initial_nether_herds_generate_both_jockeys_on_adults() -> io::Result<()> {
    use crate::mobs::SpawnOrigin;
    with_farm_simulation(|sim| {
        let generator = Generator::load(
            sim.registry.clone(),
            crate::climate::BiomePreset::Nether,
            413,
        )?;
        let mut seen = [false; 3];
        for x in 0..512 {
            let chunk =
                ChunkData::new_flat(ChunkPos::new(x, 0), 0, 8, &[], "minecraft:nether_wastes")
                    .map_err(io::Error::other)?;
            let pose = EntityPose {
                pos: [f64::from(x * 16 + 8), 32., 8.],
                ..Default::default()
            };
            let herd = sim.generated_animals(
                &chunk,
                &generator,
                vec![(Kind::Strider, pose, true), (Kind::Strider, pose, false)],
            )?;
            let mut herd = herd.iter();
            for _ in 0..2 {
                let mount = herd.next().unwrap();
                assert_eq!(mount.spawn_origin, Some(SpawnOrigin::ChunkGen));
                assert!(!mount.baby());
                let Some(id) = mount.mob_passenger() else {
                    seen[0] = true;
                    continue;
                };
                let rider = herd.next().unwrap();
                assert_eq!(id, rider.id);
                assert_eq!(rider.brain.mob_mount, Some(mount.id));
                assert_eq!(
                    Mob::load(7, &rider.save())?.spawn_origin,
                    Some(SpawnOrigin::Jockey)
                );
                match rider.kind {
                    Kind::Strider => {
                        seen[1] = true;
                        assert_eq!(rider.age, -24000);
                        assert!(mount.saddle.is_none());
                    }
                    Kind::ZombifiedPiglin => {
                        seen[2] = true;
                        assert_eq!(
                            rider.equipped_item(0).unwrap().id,
                            "minecraft:warped_fungus_on_a_stick"
                        );
                        assert!(mount.saddle_drop && mount.saddle.is_some());
                    }
                    _ => unreachable!(),
                }
            }
            assert!(herd.next().is_none());
            if seen == [true; 3] {
                break;
            }
        }
        assert_eq!(seen, [true; 3]);
        Ok(())
    })
}
