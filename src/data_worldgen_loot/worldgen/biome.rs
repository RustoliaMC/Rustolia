//! Default feature and spawn composition shared by vanilla biomes.

use super::super::{BootstrapContext, Error, Identifier, Registry, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const GROUPS: &str = include_str!("../data/biome_default_features.tsv");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorationStep {
    RawGeneration,
    Lakes,
    LocalModifications,
    UndergroundStructures,
    SurfaceStructures,
    Strongholds,
    UndergroundOres,
    UndergroundDecoration,
    FluidSprings,
    VegetalDecoration,
    TopLayerModification,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BiomeGeneration {
    carvers: Vec<String>,
    features: Vec<Vec<String>>,
}

impl BiomeGeneration {
    pub fn carvers(&self) -> &[String] {
        &self.carvers
    }

    pub fn features(&self) -> &[Vec<String>] {
        &self.features
    }

    pub fn add_carver(&mut self, id: &str) -> Result<()> {
        self.carvers.push(Identifier::parse(id)?.to_string());
        Ok(())
    }

    pub fn add_feature(&mut self, step: DecorationStep, id: &str) -> Result<()> {
        let id = Identifier::parse(id)?.to_string();
        let step = step as usize;
        if self.features.len() <= step {
            self.features.resize_with(step + 1, Vec::new);
        }
        self.features[step].push(id);
        Ok(())
    }

    /// Adds a Canvas BiomeDefaultFeatures group by method name, optionally suffixed
    /// with `:true` or `:false` for the two parametrized feature groups.
    pub fn add_default(&mut self, name: &str) -> Result<()> {
        let value = GROUPS
            .lines()
            .filter_map(|row| row.split_once('\t'))
            .find_map(|(method, value)| (method == name).then_some(value))
            .ok_or_else(|| Error::data(name, "unknown biome feature group"))?;
        let group: Self = serde_json::from_str(value).map_err(|error| Error::data(name, error))?;
        if self.features.len() < group.features.len() {
            self.features.resize_with(group.features.len(), Vec::new);
        }
        self.carvers.extend(group.carvers);
        for (step, additions) in self.features.iter_mut().zip(group.features) {
            step.extend(additions);
        }
        Ok(())
    }

    /// Resolves the generation settings' configured carvers and placed features.
    pub fn bind(&self, context: &mut BootstrapContext<'_>) -> Result<()> {
        if self.features.len() > DecorationStep::TopLayerModification as usize + 1 {
            return Err(Error::data("biome generation", "unknown decoration step"));
        }
        context.transaction(|output| {
            for carver in &self.carvers {
                output.reference(Registry::Carver.key(carver)?)?;
            }
            for feature in self.features.iter().flatten() {
                output.reference(Registry::PlacedFeature.key(feature)?)?;
            }
            Ok(())
        })
    }
}

pub fn default_feature_groups() -> impl Iterator<Item = &'static str> {
    GROUPS
        .lines()
        .filter_map(|row| row.split_once('\t').map(|(name, _)| name))
}

/// Overworld sky color in opaque ARGB, using Canvas's temperature-based HSV calculation.
pub fn sky_color(temperature: f32) -> Result<u32> {
    if !temperature.is_finite() {
        return Err(Error::data("sky color", "temperature must be finite"));
    }
    let temperature = (temperature / 3.0).clamp(-1.0, 1.0);
    let hue = 0.62222224 - temperature * 0.05;
    let saturation = 0.5 + temperature * 0.1;
    let hue_six = hue * 6.0;
    // The entire temperature domain has hue * 6 between 3 and 5.
    let fraction = hue_six - hue_six.trunc();
    let dark = 1.0 - saturation;
    let fading = 1.0 - fraction * saturation;
    let rising = 1.0 - (1.0 - fraction) * saturation;
    let [red, green, blue] = if hue_six < 4.0 {
        [dark, fading, 1.0]
    } else {
        [rising, dark, 1.0]
    };
    let channel = |channel: f32| (channel * 255.0) as u32;
    Ok(0xff00_0000 | channel(red) << 16 | channel(green) << 8 | channel(blue))
}

#[derive(Clone, Copy, Debug, PartialOrd, Ord, PartialEq, Eq)]
pub enum SpawnCategory {
    Monster,
    Creature,
    Ambient,
    Axolotls,
    UndergroundWaterCreature,
    WaterCreature,
    WaterAmbient,
    Misc,
}

impl SpawnCategory {
    pub const ALL: [Self; 8] = [
        Self::Monster,
        Self::Creature,
        Self::Ambient,
        Self::Axolotls,
        Self::UndergroundWaterCreature,
        Self::WaterCreature,
        Self::WaterAmbient,
        Self::Misc,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Monster => "monster",
            Self::Creature => "creature",
            Self::Ambient => "ambient",
            Self::Axolotls => "axolotls",
            Self::UndergroundWaterCreature => "underground_water_creature",
            Self::WaterCreature => "water_creature",
            Self::WaterAmbient => "water_ambient",
            Self::Misc => "misc",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MobSpawns {
    categories: BTreeMap<SpawnCategory, Vec<Value>>,
}

use SpawnCategory::{
    Ambient, Creature, Monster, UndergroundWaterCreature, WaterAmbient, WaterCreature,
};

impl MobSpawns {
    pub fn add(
        &mut self,
        category: SpawnCategory,
        entity: &str,
        weight: u32,
        min: u32,
        max: u32,
    ) -> Result<()> {
        let count = if min == max {
            json!(min)
        } else {
            json!({"type": "minecraft:uniform", "min_inclusive": min, "max_inclusive": max})
        };
        if min == 0 || min > max || max > i32::MAX as u32 || weight > i32::MAX as u32 {
            return Err(Error::data(entity, "invalid spawn count or weight"));
        }
        let entity = Identifier::parse(entity)?;
        self.categories.entry(category).or_default().push(json!({
            "type": entity.to_string(), "weight": weight, "count": count,
        }));
        Ok(())
    }

    pub fn build(self) -> Value {
        let categories: Map<_, _> = self
            .categories
            .into_iter()
            .map(|(kind, values)| (kind.name().to_owned(), Value::Array(values)))
            .collect();
        json!({"spawns_by_category": categories, "spawn_costs": {}})
    }

    pub fn no_spawns(&mut self, category: SpawnCategory) {
        self.categories.insert(category, Vec::new());
    }

    pub fn farm_animals(&mut self) -> Result<()> {
        self.add_all(
            Creature,
            &[
                ("sheep", 12, 4, 4),
                ("pig", 10, 4, 4),
                ("chicken", 10, 4, 4),
                ("cow", 8, 4, 4),
            ],
        )
    }

    pub fn cave_spawns(&mut self) -> Result<()> {
        self.add(Ambient, "bat", 10, 8, 8)?;
        self.add(UndergroundWaterCreature, "glow_squid", 10, 4, 6)
    }

    pub fn common_spawns(&mut self, skeleton_weight: u32) -> Result<()> {
        self.cave_spawns()?;
        self.monsters(95, 5, 0, skeleton_weight, false)
    }

    pub fn common_spawns_with_zombie_horse(&mut self) -> Result<()> {
        self.cave_spawns()?;
        self.monsters(90, 5, 5, 100, false)
    }

    pub fn swamp_spawns(&mut self, skeleton_weight: u32) -> Result<()> {
        self.common_spawns(skeleton_weight)?;
        self.add_all(Monster, &[("slime", 1, 1, 1), ("bogged", 30, 4, 4)])?;
        self.add(Creature, "frog", 10, 2, 5)
    }

    pub fn ocean_spawns(
        &mut self,
        squid_weight: u32,
        squid_max: u32,
        cod_weight: u32,
    ) -> Result<()> {
        self.add(WaterCreature, "squid", squid_weight, 1, squid_max)?;
        self.add(WaterAmbient, "cod", cod_weight, 3, 6)?;
        self.common_spawns(100)?;
        self.add(Monster, "drowned", 5, 1, 1)
    }

    pub fn warm_ocean_spawns(&mut self, squid_weight: u32, squid_min: u32) -> Result<()> {
        self.add(WaterCreature, "squid", squid_weight, squid_min, 4)?;
        self.add(WaterAmbient, "tropical_fish", 25, 8, 8)?;
        self.add(WaterCreature, "dolphin", 2, 1, 2)?;
        self.add(Monster, "drowned", 5, 1, 1)?;
        self.common_spawns(100)
    }

    pub fn plains_spawns(&mut self) -> Result<()> {
        self.farm_animals()?;
        self.add_all(Creature, &[("horse", 5, 2, 6), ("donkey", 1, 1, 3)])?;
        self.common_spawns_with_zombie_horse()
    }

    pub fn snowy_spawns(&mut self, zombie_horse: bool) -> Result<()> {
        self.add_all(Creature, &[("rabbit", 10, 2, 3), ("polar_bear", 1, 1, 2)])?;
        self.cave_spawns()?;
        let horse_weight = if zombie_horse { 5 } else { 0 };
        self.monsters(95 - horse_weight, 5, horse_weight, 20, false)?;
        self.add(Monster, "stray", 80, 4, 4)
    }

    pub fn desert_spawns(&mut self) -> Result<()> {
        self.add_all(Creature, &[("rabbit", 12, 2, 3), ("camel", 1, 1, 1)])?;
        self.cave_spawns()?;
        self.monsters(19, 1, 0, 50, false)?;
        self.add_all(Monster, &[("husk", 80, 4, 4), ("parched", 50, 4, 4)])
    }

    pub fn dripstone_caves_spawns(&mut self) -> Result<()> {
        self.common_spawns(100)?;
        self.add(Monster, "drowned", 95, 4, 4)
    }

    pub fn monsters(
        &mut self,
        zombie_weight: u32,
        villager_weight: u32,
        horse_weight: u32,
        skeleton_weight: u32,
        drowned_zombies: bool,
    ) -> Result<()> {
        let zombie = if drowned_zombies { "drowned" } else { "zombie" };
        self.add_all(
            Monster,
            &[
                ("spider", 100, 4, 4),
                (zombie, zombie_weight, 4, 4),
                ("zombie_villager", villager_weight, 1, 1),
            ],
        )?;
        if horse_weight > 0 {
            self.add(Monster, "zombie_horse", horse_weight, 1, 1)?;
        }
        self.add_all(
            Monster,
            &[
                ("skeleton", skeleton_weight, 4, 4),
                ("creeper", 100, 4, 4),
                ("slime", 100, 4, 4),
                ("enderman", 10, 1, 4),
                ("witch", 5, 1, 1),
            ],
        )
    }

    pub fn mooshroom_spawns(&mut self) -> Result<()> {
        self.add(Creature, "mooshroom", 8, 4, 8)?;
        self.cave_spawns()
    }

    pub fn jungle_spawns(&mut self) -> Result<()> {
        self.farm_animals()?;
        self.add(Creature, "chicken", 10, 4, 4)?;
        self.common_spawns(100)
    }

    pub fn end_spawns(&mut self) -> Result<()> {
        self.add(Monster, "enderman", 10, 4, 4)
    }

    fn add_all(
        &mut self,
        category: SpawnCategory,
        entries: &[(&str, u32, u32, u32)],
    ) -> Result<()> {
        for &(entity, weight, min, max) in entries {
            self.add(category, entity, weight, min, max)?;
        }
        Ok(())
    }
}
