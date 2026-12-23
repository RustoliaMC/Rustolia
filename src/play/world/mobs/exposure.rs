//! Dimension-local sunlight and precipitation for players, mobs and farmland.
use super::{Mob, Simulation};
use crate::chunk::ChunkData;
use crate::climate::BiomeZoom;
use crate::level::BuiltinDimension;
use crate::mobs::sky_darkening;
use crate::nbt::{self, Limits, NbtString, Tag};
use crate::play::world::point_light::{above_threshold, bright_levels, direct_sky};
use crate::play::world::{View, World};
use crate::protocol::{invalid, read_string, varint};
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use crate::terrain::warm_enough_to_rain;
use crate::weather::WeatherLevels;
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

pub(super) struct Biomes {
    zoom: BiomeZoom,
    settings: HashMap<NbtString, (f32, bool, bool)>,
    pub(super) reduced_water_ambient: Vec<NbtString>,
}

impl Biomes {
    /// Biome.NETWORK_CODEC includes ClimateSettings even for flat worlds
    /// where there is no terrain generator or decoration snapshot.
    pub(super) fn load(registry: &RegistrySnapshot, seed: i64) -> io::Result<Self> {
        let mut settings = HashMap::new();
        for packet in registry
            .configuration_packets()
            .iter()
            .filter(|p| p.id == 7)
        {
            let mut bytes = packet.payload.as_slice();
            if read_string(&mut bytes, 32767)? != "minecraft:worldgen/biome" {
                continue;
            }
            for _ in 0..varint(&mut bytes, 5)? {
                let name = read_string(&mut bytes, 32767)?;
                if bytes.first() != Some(&1) {
                    return Err(invalid("missing biome registry value"));
                }
                let (tag, used) = nbt::read_network_prefix(&bytes[1..], Limits::default())
                    .map_err(|_| invalid("invalid biome registry data"))?;
                bytes = &bytes[1 + used..];
                let Tag::Compound(fields) = tag else {
                    return Err(invalid("invalid biome registry value"));
                };
                let wet = fields.get("has_precipitation") == Some(&Tag::Byte(1));
                let Some(&Tag::Float(bits)) = fields.get("temperature") else {
                    return Err(invalid("missing biome temperature"));
                };
                let frozen = matches!(fields.get("temperature_modifier"), Some(Tag::String(m)) if *m == "frozen");
                settings.insert(name.into(), (f32::from_bits(bits), frozen, wet));
            }
            break;
        }
        let table = "minecraft:worldgen/biome";
        let reduced_water_ambient = registry
            .tag_ids(table, "minecraft:reduce_water_ambient_spawns")?
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| registry.name(table, id).map(NbtString::from))
            .collect();
        Ok(Self {
            zoom: BiomeZoom::new(seed),
            settings,
            reduced_water_ambient,
        })
    }

    pub(super) fn zoomed_cell(&self, pos: [i32; 3]) -> [i32; 3] {
        // ChunkAccess.getNoiseBiome clamps the chosen quart after zooming.
        let [x, y, z] = self.zoom.quart(pos).map(|q| q << 2);
        [x, y.clamp(-64, 319), z]
    }

    /// NoiseBasedChunkGenerator samples NATURAL_MOB_SPAWNS at the top of
    /// the northwest column. The separate spawn probability uses the local,
    /// unzoomed biome. Never load a neighbor solely for this lookup.
    pub(super) fn population_biome(
        &self,
        chunk: &ChunkData,
        generator: &crate::generation::Generator,
    ) -> io::Result<String> {
        let pos = chunk.pos();
        let [x, y, z] = self.zoomed_cell([pos.x << 4, 319, pos.z << 4]);
        if ChunkPos::new(x >> 4, z >> 4) != pos {
            return generator.generated_biome([x, y, z]).map(str::to_owned);
        }
        chunk
            .biome(x, y, z)
            .map(NbtString::to_string_lossy)
            .ok_or_else(|| invalid("generated chunk has no population biome"))
    }
}

impl World {
    pub(in crate::play) fn rain_on_player(&self, view: &View, pos: [f64; 3], top: f64) -> bool {
        let Some(sim) = self.mobs.get() else {
            return false;
        };
        let climate = sim.climate();
        if !climate.raining() {
            return false;
        }
        let [x, feet, z] = pos.map(|v| v.floor() as i32);
        let top = top.floor() as i32;
        let at = ChunkPos::new(x >> 4, z >> 4);
        let Some(chunk) = view.chunk(at) else {
            return false;
        };
        // Only the two zoomed quart cells could require another snapshot.
        let mut neighbors = HashMap::new();
        for y in [feet, top] {
            let [bx, _, bz] = sim.biomes.zoomed_cell([x, y, z]);
            let key = ChunkPos::new(bx >> 4, bz >> 4);
            if key != at
                && let Some(other) = view.chunk(key)
            {
                neighbors.insert(key, other);
            }
        }
        climate
            .with_neighbors(&neighbors)
            .body_in_rain(&chunk, &sim.registry, [x, feet, z], top)
    }
}

// Despawn, targeting and sunburn can all sample the same eye cell. Keep
// the bounded cache on the owner and validate precisely the columns within
// the largest search radius (15 - 10), including absent neighbors.
#[derive(Default)]
pub(in crate::play::world) struct EyeLight(std::cell::RefCell<HashMap<[i32; 3], EyeSample>>);

struct EyeSample {
    inputs: Vec<Option<std::sync::Weak<ChunkData>>>,
    levels: (u8, u8, u8),
}

pub(super) struct Climate<'a> {
    dimension: BuiltinDimension,
    day: i32,
    levels: WeatherLevels,
    biomes: &'a Biomes,
    pub(super) eye_light: EyeLight,
    neighbors: Option<&'a HashMap<ChunkPos, Arc<ChunkData>>>,
}

impl Simulation {
    pub(in crate::play::world) fn biome_cell(&self, pos: [i32; 3]) -> [i32; 3] {
        let [x, y, z] = self.biomes.zoomed_cell(pos);
        let build = self.dimension.build_range();
        [x, y.clamp(build.start, build.end - 1), z]
    }

    pub(super) fn bees_stay_inside(&self) -> bool {
        // Overworld Timelines.DAY and WeatherAttributes combine by OR.
        if self.dimension != BuiltinDimension::Overworld {
            return false;
        }
        let (day, weather) = self.clock.climate();
        weather.is_raining() || (12542..23460).contains(&day.rem_euclid(24000))
    }

    pub(super) fn climate(&self) -> Climate<'_> {
        let (day, levels) = self.clock.climate();
        Climate {
            dimension: self.dimension,
            day,
            levels,
            biomes: &self.biomes,
            eye_light: EyeLight::default(),
            neighbors: None,
        }
    }

    pub(in crate::play::world) fn is_raining(&self) -> bool {
        self.climate().raining()
    }

    /// Level.isRainingAt samples the given block. FarmlandBlock passes the
    /// position above the farmland so the soil itself cannot block the rain.
    pub(in crate::play::world) fn raining_at(
        &self,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        pos @ [x, y, z]: [i32; 3],
    ) -> bool {
        let climate = self.climate().with_neighbors(terrain);
        if !climate.raining() {
            return false;
        }
        let Some(chunk) = terrain.get(&ChunkPos::new(x >> 4, z >> 4)) else {
            return false;
        };
        let height = chunk.heightmap("MOTION_BLOCKING", x, z, 384).ok().flatten();
        let exposed = match (height, chunk.sky_light(x, y, z)) {
            (Some(top), Some(sky)) => y >= top && sky == 15,
            _ => {
                let column = direct_sky(chunk, &self.registry, x, y, z);
                y >= column.rain && y >= column.sky
            }
        };
        exposed && climate.rain_at(chunk, pos)
    }

    // Biome.shouldFreeze only checks temperature. This lookup deliberately
    // includes dry biomes and works during clear weather.
    pub(in crate::play::world) fn precipitation_temperature(
        &self,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        top @ [x, _, z]: [i32; 3],
        target: [i32; 3],
    ) -> Option<(bool, bool)> {
        let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
        self.climate()
            .with_neighbors(terrain)
            .temperature(chunk, top, target)
    }

    /// ServerLevel.tickPrecipitation selects the biome at the first free
    /// position, then tests the temperature at the block receiving the fall.
    /// None means dry, true means rain and false means snow.
    pub(in crate::play::world) fn precipitation_at(
        &self,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        top @ [x, y, z]: [i32; 3],
    ) -> Option<bool> {
        let chunk = terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
        let climate = self.climate().with_neighbors(terrain);
        if !climate.raining() {
            return None;
        }
        climate.precipitation(chunk, top, [x, y - 1, z])
    }
}

impl<'a> Climate<'a> {
    pub(super) fn with_neighbors(mut self, terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>) -> Self {
        self.neighbors = Some(terrain);
        self
    }

    fn raining(&self) -> bool {
        // Level.canHaveWeather excludes the End even though it has sky light.
        self.dimension == BuiltinDimension::Overworld && self.levels.is_raining()
    }

    fn rain_at(&self, chunk: &ChunkData, pos: [i32; 3]) -> bool {
        self.precipitation(chunk, pos, pos) == Some(true)
    }

    fn precipitation(&self, chunk: &ChunkData, pos: [i32; 3], target: [i32; 3]) -> Option<bool> {
        let (wet, warm) = self.temperature(chunk, pos, target)?;
        wet.then_some(warm)
    }

    fn temperature(
        &self,
        chunk: &ChunkData,
        pos: [i32; 3],
        target: [i32; 3],
    ) -> Option<(bool, bool)> {
        let [x, y, z] = self.biomes.zoomed_cell(pos);
        // BiomeManager can select a neighboring quart. Use only loaded
        // snapshots, falling back to the local cell at the view boundary.
        let biome = chunk
            .biome(x, y, z)
            .or_else(|| {
                self.neighbors?
                    .get(&ChunkPos::new(x >> 4, z >> 4))?
                    .biome(x, y, z)
            })
            .or_else(|| chunk.biome(pos[0], pos[1].clamp(-64, 319), pos[2]));
        biome
            .and_then(|name| self.biomes.settings.get(name))
            .map(|&(temp, frozen, wet)| (wet, warm_enough_to_rain(target, temp, frozen)))
    }

    pub(super) fn bright_outside(&self) -> bool {
        self.dimension == BuiltinDimension::Overworld
            && sky_darkening(self.day, self.levels.rain, self.levels.thunder) < 4
    }

    pub(super) fn enderman_daylight(
        &self,
        mob: &Mob,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
    ) -> f32 {
        if self.dimension != BuiltinDimension::Overworld
            || mob
                .ticks
                .saturating_sub(mob.brain.enderman.target_change_time)
                < 600
        {
            return 0.;
        }
        let dark = sky_darkening(self.day, self.levels.rain, self.levels.thunder);
        if dark >= 4 {
            return 0.;
        }
        let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
        if chunk.sky_light(x, y, z).map_or_else(
            || y < direct_sky(chunk, registry, x, y, z).sky,
            |sky| sky < 15,
        ) {
            return 0.;
        }
        let eye = mob.eyes()[1].floor() as i32;
        let light = chunk
            .sky_light(x, eye, z)
            .unwrap_or(15)
            .saturating_sub(dark)
            .max(chunk.block_light(x, eye, z).unwrap_or(0));
        let raw = f32::from(light) / 15.;
        raw / (4. - 3. * raw)
    }

    // Return sky, block and daylight darkening at the current eye position.
    // The same climate snapshot is used for despawn, targeting and sunburn.
    pub(super) fn eye_levels(
        &self,
        mob: &Mob,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
    ) -> io::Result<(u8, u8, u8)> {
        let point @ [x, eye, z] = mob.eyes().map(|v| v.floor() as i32);
        // EnvironmentAttributes.SKY_LIGHT_LEVEL is fixed outside the Overworld.
        let dark = match self.dimension {
            BuiltinDimension::Overworld => {
                sky_darkening(self.day, self.levels.rain, self.levels.thunder)
            }
            BuiltinDimension::Nether => 11,
            BuiltinDimension::End => 0,
        };
        let inputs = || {
            (x.saturating_sub(5) >> 4..=x.saturating_add(5) >> 4).flat_map(|cx| {
                (z.saturating_sub(5) >> 4..=z.saturating_add(5) >> 4)
                    .map(move |cz| self.neighbors?.get(&ChunkPos::new(cx, cz)))
            })
        };
        if let Some(sample) = self.eye_light.0.borrow().get(&point)
            && sample.levels.2 == dark
            && inputs().zip(&sample.inputs).all(|(current, saved)| {
                current.map(Arc::as_ptr) == saved.as_ref().map(std::sync::Weak::as_ptr)
            })
        {
            return Ok(sample.levels);
        }
        let sky = if self.dimension.skylight() {
            chunk.sky_light(x, eye, z)
        } else {
            Some(0)
        };
        let block = chunk.block_light(x, eye, z);
        let direct = sky.unwrap_or_else(|| {
            if eye < direct_sky(chunk, registry, x, eye, z).sky {
                0
            } else {
                15
            }
        });
        let mut levels = (direct, block.unwrap_or(0));
        // Preserve any channel explicitly stored on disk. Bright shade can
        // advance the mob RNG, but lateral light can never yield canSeeSky.
        let indirect = sky.is_none() && direct == 0 && dark < 3;
        if (indirect || block.is_none())
            && direct.saturating_sub(dark) < 15
            && let Some(terrain) = self.neighbors
        {
            // LevelReader.getLightLevelDependentMagicValue interpolates
            // toward 1 by ambientLight. SpiderTargetGoal reaches 0.5 at
            // raw 10 in the End (0.25), or 12 in Nether/Overworld (0.1/0).
            let (side, emitted) = if self.dimension == BuiltinDimension::End {
                above_threshold::<10>(terrain, registry, point, indirect)?
            } else {
                bright_levels(terrain, registry, point, indirect)?
            };
            levels = (direct.max(side), block.unwrap_or(emitted));
        }
        let result = (levels.0, levels.1, dark);
        if self.neighbors.is_some() {
            let mut cache = self.eye_light.0.borrow_mut();
            if cache.len() >= 1024 {
                cache.clear();
            }
            cache.insert(
                point,
                EyeSample {
                    inputs: inputs().map(|c| c.map(Arc::downgrade)).collect(),
                    levels: result,
                },
            );
        }
        Ok(result)
    }

    // SpiderTargetGoal checks light before travel. Mob.burnUndead checks
    // the destination after travel and the removal of fire by rain.
    pub(super) fn eye_light(
        &self,
        mob: &mut Mob,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
        in_rain: bool,
    ) -> io::Result<()> {
        let (sky, block, dark) = self.eye_levels(mob, chunk, registry)?;
        if self.dimension != BuiltinDimension::Overworld {
            if mob.kind.spider() {
                let minimum = if self.dimension == BuiltinDimension::End {
                    10
                } else {
                    12
                };
                mob.brain.spider_dark = sky.saturating_sub(dark).max(block) < minimum;
            }
            return Ok(());
        }
        mob.exposure(
            sky,
            block,
            self.day,
            self.levels.rain,
            self.levels.thunder,
            in_rain,
        );
        Ok(())
    }

    // Entity.isInRain tests the feet and top of the bounding box.
    fn body_in_rain(
        &self,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
        [x, feet, z]: [i32; 3],
        top: i32,
    ) -> bool {
        let column = std::cell::OnceCell::new();
        let bounds = || column.get_or_init(|| direct_sky(chunk, registry, x, feet, z));
        let height = chunk
            .heightmap("MOTION_BLOCKING", x, z, 384)
            .ok()
            .flatten()
            .unwrap_or_else(|| bounds().rain);
        [feet, top].into_iter().any(|y| {
            y >= height
                && chunk
                    .sky_light(x, y, z)
                    .map_or_else(|| y >= bounds().sky, |sky| sky == 15)
                && self.rain_at(chunk, [x, y, z])
        })
    }

    pub(super) fn in_rain(
        &self,
        mob: &Mob,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
    ) -> bool {
        if !self.raining() {
            return false;
        }
        let feet = mob.pose.pos.map(|v| v.floor() as i32);
        let top = mob.body(mob.pose.pos).max[1].floor() as i32;
        self.body_in_rain(chunk, registry, feet, top)
    }

    pub(super) fn ghast_healing(&self, mob: &Mob, chunk: &ChunkData) -> bool {
        if mob.health <= 0. || mob.health >= mob.max_health() || mob.ticks % 20 != 0 {
            return false;
        }
        if mob.ticks % 600 == 0 {
            return true;
        }
        if self.dimension != BuiltinDimension::Overworld {
            return false;
        }
        let bottom = mob.pose.pos[1];
        let clouds = 192.33f32;
        let feet = mob.pose.pos.map(|v| v.floor() as i32);
        (bottom + mob.dimensions()[1] >= f64::from(clouds) && bottom <= f64::from(clouds + 4.))
            || self.raining() && self.precipitation(chunk, feet, feet).is_some()
    }

    pub(super) fn apply(
        &self,
        mob: &mut Mob,
        chunk: &ChunkData,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        // Only the Overworld timeline switches MONSTERS_BURN on.
        let checking =
            self.dimension == BuiltinDimension::Overworld && mob.daylight_check(self.day);
        if !checking && mob.fire_ticks == 0 {
            return Ok(());
        }
        let in_rain = self.in_rain(mob, chunk, registry);
        if checking {
            self.eye_light(mob, chunk, registry, in_rain)?;
        } else if in_rain {
            mob.fire_ticks = 0;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mob_daylight_shade_rain_and_loaded_edge() -> io::Result<()> {
    use super::Kind;
    use crate::auxiliary::EntityPose;
    use crate::chunk::BlockState;

    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let biomes = Biomes::load(&registry, 0)?;
    let west = ChunkPos::new(0, 0);
    let east = ChunkPos::new(1, 0);
    let flat = |pos| ChunkData::new_flat(pos, -4, 24, &[], "minecraft:plains").unwrap();
    let mut room = flat(west);
    room.set_block(15, 67, 8, BlockState::new("minecraft:stone"))
        .unwrap();
    room.set_block(14, 67, 8, BlockState::new("minecraft:glass"))
        .unwrap();
    let mut terrain = HashMap::from([(west, Arc::new(room))]);
    let pose = EntityPose {
        pos: [15.5, 64., 8.5],
        ..Default::default()
    };
    let mut zombie = Mob::new(1, Kind::Zombie, pose, false)?;
    let mut climate = Climate {
        dimension: BuiltinDimension::Overworld,
        day: 6000,
        levels: WeatherLevels::default(),
        biomes: &biomes,
        eye_light: EyeLight::default(),
        neighbors: Some(&terrain),
    };
    // Raw Legacy state zero forces the next float to zero. Light from
    // beside the roof permits the draw but canSeeSky still rejects fire.
    zombie.brain.random = 0;
    climate.apply(&mut zombie, &terrain[&west], &registry)?;
    assert_eq!((zombie.brain.random, zombie.fire_ticks), (11, 0));
    // Glass blocks precipitation, not sunlight. Stepping beyond the glass
    // lets the rain put out the fire even on another successful roll.
    climate.levels.rain = 0.5;
    zombie.pose.pos[0] = 14.5;
    zombie.brain.random = 0;
    climate.apply(&mut zombie, &terrain[&west], &registry)?;
    assert_eq!(zombie.fire_ticks, 160);
    zombie.pose.pos[0] = 13.5;
    zombie.brain.random = 0;
    climate.apply(&mut zombie, &terrain[&west], &registry)?;
    assert_eq!((zombie.brain.random, zombie.fire_ticks), (11, 0));
    climate.day = 18000;
    zombie.brain.random = 0;
    climate.apply(&mut zombie, &terrain[&west], &registry)?;
    assert_eq!(zombie.brain.random, 0);

    let mut source = flat(east);
    source
        .set_block(18, 64, 8, BlockState::new("minecraft:glowstone"))
        .unwrap();
    terrain.insert(east, Arc::new(source));
    let mut spider = Mob::new(2, Kind::Spider, pose, false)?;
    let mut climate = Climate {
        dimension: BuiltinDimension::Overworld,
        day: 18000,
        levels: WeatherLevels::default(),
        biomes: &biomes,
        eye_light: EyeLight::default(),
        neighbors: Some(&terrain),
    };
    // Three edges reach raw 12, the last level that keeps SpiderTargetGoal off.
    for (x, dark) in [(14.5, true), (15.5, false)] {
        spider.pose.pos[0] = x;
        climate.eye_light(&mut spider, &terrain[&west], &registry, false)?;
        assert_eq!(spider.brain.spider_dark, dark);
    }
    // Reuse the same owner cache at the same light level. A missing
    // neighbor and an edited neighbor must both invalidate the eye sample.
    let mut without = terrain.clone();
    without.remove(&east);
    let mut edited = terrain.clone();
    Arc::make_mut(edited.get_mut(&east).unwrap())
        .set_block(18, 64, 8, BlockState::new("minecraft:air"))
        .unwrap();
    for (inputs, dark) in [(&without, true), (&terrain, false), (&edited, true)] {
        climate.neighbors = Some(inputs);
        climate.eye_light(&mut spider, &inputs[&west], &registry, false)?;
        assert_eq!(spider.brain.spider_dark, dark);
    }
    climate.neighbors = Some(&terrain);
    // A midday thunderstorm in the shared clock cannot light undead
    // or extinguish them in another dimension, even in a plains biome.
    climate.levels.rain = 1.;
    climate.levels.thunder = 1.;
    climate.day = 6000;
    for dimension in [BuiltinDimension::Nether, BuiltinDimension::End] {
        climate.dimension = dimension;
        zombie.brain.random = 0;
        zombie.fire_ticks = 7;
        climate.apply(&mut zombie, &terrain[&west], &registry)?;
        assert_eq!((zombie.brain.random, zombie.fire_ticks), (0, 7));
        spider.pose.pos[0] = 5.5;
        climate.eye_light(&mut spider, &terrain[&west], &registry, false)?;
        assert_eq!(
            spider.brain.spider_dark,
            dimension == BuiltinDimension::Nether
        );
    }
    Ok(())
}
