//! CaveFeatures.SCULK_PATCH_ANCIENT_CITY is a sequence: the spread must
//! succeed before the independent catalyst and shrieker placements run.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::registry::RegistrySnapshot;
use crate::sculk::{Cursor, Level, Rules};

type Pos = [i32; 3];
const CATALYST: &str = "minecraft:sculk_catalyst";
const SHRIEKER: &str = "minecraft:sculk_shrieker";
const SENSOR: &str = "minecraft:sculk_sensor";

pub(in crate::terrain) struct Sculk {
    rules: Rules,
    catalyst: u32,
    shrieker: u32,
    entities: Compound,
    sensors: Vec<u32>,
    shriekers: Vec<u32>,
}

impl Sculk {
    pub(in crate::terrain) fn read(
        registry: &RegistrySnapshot,
        entities: &Compound,
    ) -> io::Result<Self> {
        for name in [SENSOR, SHRIEKER, CATALYST] {
            let Some(Tag::Compound(tag)) = entities.get(name) else {
                return Err(invalid("missing sculk block entity"));
            };
            if !matches!(tag.get("id"),Some(Tag::String(id)) if *id==name) {
                return Err(invalid("mismatched sculk block entity"));
            }
        }
        let states = |block: &str| {
            registry
                .block_states()
                .iter()
                .enumerate()
                .filter_map(|(id, s)| (s.name == block).then_some(id as u32))
                .collect()
        };
        Ok(Self {
            sensors: states(SENSOR),
            shriekers: states(SHRIEKER),
            rules: Rules::load(registry)?,
            catalyst: registry
                .default_block_state(CATALYST)
                .ok_or_else(|| invalid("missing sculk catalyst"))?,
            shrieker: registry
                .block_state_id(
                    SHRIEKER,
                    &[
                        ("can_summon", "true"),
                        ("shrieking", "false"),
                        ("waterlogged", "false"),
                    ],
                )
                .ok_or_else(|| invalid("missing world generation shrieker"))?,
            entities: entities.clone(),
        })
    }

    pub(in crate::terrain) fn install(
        self: &Arc<Self>,
        terrain: &mut TerrainDecorator,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let features = &mut terrain.0;
        let deep_dark = registry
            .id(BIOMES, "minecraft:deep_dark")
            .ok_or_else(|| invalid("missing deep dark biome"))? as usize;
        let mut biomes = vec![false; features.biome_count];
        *biomes
            .get_mut(deep_dark)
            .ok_or_else(|| invalid("invalid deep dark biome"))? = true;
        for (key, count, kind) in [
            (
                "minecraft:sculk_vein",
                Count::Uniform(204, 250),
                Feature::SculkVein(self.clone()),
            ),
            (
                "minecraft:sculk_patch_deep_dark",
                Count::Fixed(256),
                Feature::SculkPatch(self.clone()),
            ),
        ] {
            let Some(Tag::IntArray(seed)) = self.entities.get(key) else {
                return Err(invalid("missing deep dark feature index"));
            };
            let &[step, index] = seed.as_slice() else {
                return Err(invalid("invalid deep dark feature index"));
            };
            if !(0..=15).contains(&step)
                || !(0..10_000).contains(&index)
                || features
                    .features
                    .iter()
                    .any(|f| (f.step, f.index) == (step, index))
            {
                return Err(invalid("conflicting deep dark feature index"));
            }
            features.features.push(Placed {
                name: key.into(),
                step,
                index,
                biomes: biomes.clone(),
                count,
                placement: Placement::Range(Height {
                    low: features.min_y,
                    high: 256,
                    plateau: None,
                }),
                kind,
            });
        }
        features.features.sort_by_key(|f| (f.step, f.index));
        Ok(())
    }

    pub(super) fn patch(
        &self,
        grid: &mut Grid<'_, '_>,
        random: &mut Random,
        pos: Pos,
    ) -> io::Result<bool> {
        Patch { sculk: self, grid }.place(random, pos, false)
    }

    pub(super) fn vein(
        &self,
        grid: &mut Grid<'_, '_>,
        random: &mut Random,
        pos: Pos,
    ) -> io::Result<bool> {
        self.rules
            .place_vein(&mut Patch { sculk: self, grid }, pos, random)
    }

    pub(in crate::terrain) fn rottable(&self, id: u32) -> bool {
        self.rules.rottable(id)
    }
    pub(in crate::terrain) fn protected(&self, id: u32) -> bool {
        self.rules.protected(id)
    }
}

struct Patch<'a, 'b, 'c> {
    sculk: &'a Sculk,
    grid: &'a mut Grid<'b, 'c>,
}

impl Level for Patch<'_, '_, '_> {
    fn state(&self, pos: Pos) -> Option<u32> {
        Some(self.grid.state_id(pos))
    }

    fn set(&mut self, source: Option<Pos>, pos: Pos, id: u32) -> io::Result<bool> {
        if self.grid.index(pos).is_none() {
            return Ok(false);
        }
        if source.is_some() && self.sculk.rules.is_vein(id) {
            self.grid.post_processing.push(pos);
        }
        self.grid.set(pos, id);
        // Unlike clipped template blocks, feature blocks can reach a
        // neighbour. Carry their block entities alongside other grid writes.
        let block = if id == self.sculk.catalyst {
            CATALYST
        } else if self.sculk.sensors.contains(&id) {
            SENSOR
        } else if self.sculk.shriekers.contains(&id) {
            SHRIEKER
        } else {
            return Ok(true);
        };
        if let Some(Tag::Compound(template)) = self.sculk.entities.get(block) {
            let mut data = template.clone();
            for (key, n) in ["x", "y", "z"].into_iter().zip(pos) {
                data.insert(key, Tag::Int(n));
            }
            self.grid.room_entities.retain(|e| e.pos != pos);
            self.grid.room_entities.push(TemplateBlockEntity {
                pos,
                block: block.to_owned(),
                data,
            });
        }
        Ok(true)
    }

    fn sound(&mut self, _: Pos, _: &'static str) {}
}

impl Patch<'_, '_, '_> {
    fn supported(&self, [x, y, z]: Pos) -> bool {
        self.sculk
            .rules
            .sturdy_top(self.grid.state_id([x, y - 1, z]))
    }

    fn place(&mut self, random: &mut Random, origin: Pos, city: bool) -> io::Result<bool> {
        let sculk = self.sculk;
        if !sculk.rules.can_start(self, origin) {
            return Ok(false);
        }
        // Ten independent cursors. Only live catalyst cursors merge.
        let mut cursors = [Cursor::new(origin, 32); 10];
        for _ in 0..64 {
            let mut active = false;
            for cursor in &mut cursors {
                if cursor.charge > 0 {
                    cursor.update(&sculk.rules, self, origin, random, true)?;
                    active |= cursor.charge > 0;
                }
            }
            if !active {
                break;
            }
        }
        let catalyst = random.next_float() < 0.5
            && self.supported(origin)
            && self.set(None, origin, sculk.catalyst)?;
        if !city {
            return Ok(catalyst);
        }
        for _ in 0..1 + random.next_bounded(3) {
            let pos = origin.map(|n| n + random.next_bounded(5) - 2);
            if self.grid.air(pos) && self.supported(pos) {
                self.set(None, pos, sculk.shrieker)?;
            }
        }
        Ok(true)
    }
}

impl Grid<'_, '_> {
    pub(in crate::terrain) fn ancient_sculk(
        &mut self,
        sculk: &Sculk,
        random: &mut Random,
        origin: Pos,
    ) -> io::Result<Vec<(Pos, u32)>> {
        self.village_writes = Some(Vec::new());
        let result = Patch { sculk, grid: self }.place(random, origin, true);
        let writes = self.village_writes.take().unwrap();
        result?;
        Ok(writes)
    }
}
