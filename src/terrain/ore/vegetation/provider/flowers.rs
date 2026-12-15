//! GrassBlock uses the feature itself, without its surrounding worldgen
//! placement modifiers. Keep BlockStateProviders' noise and their seed in
//! one place for both generated and live growth, including flat worlds.
use super::*;

pub(crate) struct Flowers {
    forest: Provider,
    plains: Provider,
    meadow: Provider,
    default: Provider,
    cherry: Provider,
    wild: Provider,
    swamp: Provider,
    pale: Provider,
}

impl Flowers {
    pub(crate) fn load(registry: &RegistrySnapshot) -> io::Result<Self> {
        let plant = |state| Plant {
            state,
            upper: None,
            support: Support::Vegetation,
        };
        let get = |name: &str| {
            registry
                .default_block_state(&format!("minecraft:{name}"))
                .map(plant)
                .ok_or_else(|| invalid("missing grass bonemeal plant"))
        };
        let many = |names: &[&str]| {
            names
                .iter()
                .map(|name| get(name))
                .collect::<io::Result<Vec<_>>>()
        };
        let bed = |name: &str| {
            let mut entries = Vec::new();
            for amount in ["1", "2", "3", "4"] {
                for side in ["north", "east", "south", "west"] {
                    let id = registry
                        .block_state_id(name, &[("facing", side), ("flower_amount", amount)])
                        .ok_or_else(|| invalid("missing flower bed state"))?;
                    entries.push((entries.len() as i32 + 1, plant(id)));
                }
            }
            Ok::<_, io::Error>(Provider::Weighted(entries, 16))
        };
        let sampler = |octave, scale| {
            let params = crate::noise::NormalNoise::create_parity(octave, &[1.])
                .map_err(|_| invalid("invalid flower noise parameters"))?;
            let noise = params.create(&mut WorldgenRandom::new(LegacyRandomSource::new(2345)));
            Ok::<_, io::Error>(Box::new(Sampler { noise, scale }))
        };
        Ok(Self {
            forest: Provider::Noise(
                sampler(0, 0.020833334)?,
                many(&[
                    "dandelion",
                    "poppy",
                    "allium",
                    "azure_bluet",
                    "red_tulip",
                    "orange_tulip",
                    "white_tulip",
                    "pink_tulip",
                    "oxeye_daisy",
                    "cornflower",
                    "lily_of_the_valley",
                ])?,
            ),
            plains: Provider::Threshold {
                noise: sampler(0, 0.005)?,
                threshold: -0.8,
                chance: 1. / 3.,
                default: get("dandelion")?,
                low: many(&["orange_tulip", "red_tulip", "pink_tulip", "white_tulip"])?,
                high: many(&["poppy", "azure_bluet", "oxeye_daisy", "cornflower"])?,
            },
            meadow: Provider::Dual {
                fast: sampler(-3, 1.)?,
                slow: sampler(-10, 1.)?,
                min: 1,
                max: 3,
                states: many(&[
                    "tall_grass",
                    "allium",
                    "poppy",
                    "azure_bluet",
                    "dandelion",
                    "cornflower",
                    "oxeye_daisy",
                    "short_grass",
                ])?,
            },
            default: Provider::Weighted(vec![(2, get("poppy")?), (3, get("dandelion")?)], 3),
            cherry: bed("minecraft:pink_petals")?,
            wild: bed("minecraft:wildflowers")?,
            swamp: Provider::Fixed(get("blue_orchid")?),
            pale: Provider::Fixed(get("closed_eyeblossom")?),
        })
    }

    // OverworldBiomes, filtered by FeatureTags.CAN_SPAWN_FROM_BONE_MEAL.
    // Preserve the placed-feature order and Util.getRandom draw even when
    // there is only one feature. The void and cave-only biomes can lack one.
    pub(crate) fn sample(
        &self,
        biome: &str,
        pos: [i32; 3],
        random: &mut impl RandomSource,
    ) -> Option<u32> {
        let features: &[&Provider] = match biome.strip_prefix("minecraft:")? {
            "birch_forest" | "old_growth_birch_forest" => &[&self.wild, &self.default],
            "meadow" => &[&self.meadow, &self.wild],
            "flower_forest" => &[&self.forest],
            "plains" | "sunflower_plains" | "dripstone_caves" | "deep_dark" => &[&self.plains],
            "swamp" => &[&self.swamp],
            "cherry_grove" => &[&self.cherry],
            "pale_garden" => &[&self.pale],
            "old_growth_pine_taiga"
            | "old_growth_spruce_taiga"
            | "sparse_jungle"
            | "jungle"
            | "bamboo_jungle"
            | "windswept_hills"
            | "windswept_gravelly_hills"
            | "windswept_forest"
            | "desert"
            | "snowy_plains"
            | "ice_spikes"
            | "savanna"
            | "savanna_plateau"
            | "windswept_savanna"
            | "ocean"
            | "deep_ocean"
            | "lukewarm_ocean"
            | "deep_lukewarm_ocean"
            | "cold_ocean"
            | "deep_cold_ocean"
            | "warm_ocean"
            | "frozen_ocean"
            | "deep_frozen_ocean"
            | "forest"
            | "taiga"
            | "snowy_taiga"
            | "dark_forest"
            | "river"
            | "frozen_river"
            | "beach"
            | "snowy_beach"
            | "stony_shore" => &[&self.default],
            _ => return None,
        };
        let provider = features[random.next_bounded(features.len() as i32) as usize];
        Some(provider.sample(pos, random).state)
    }
}
