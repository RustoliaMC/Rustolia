use super::super::Error;
use super::{
    Identifier, LootOutput, LootTableBuilder, Registry, ResourceKey, Result, alternatives, item,
    single_roll,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

pub const NORMAL_LEAVES_SAPLING_CHANCES: [f32; 4] = [0.05, 0.0625, 0.083333336, 0.1];
const SILK_TOUCH: &str = "minecraft:tool/can_silk_touch";
const SHEARS: &str = "minecraft:tool/can_shear";
const LEAVES_STICK_CHANCES: [f32; 5] = [0.02, 0.022222223, 0.025, 0.033333335, 0.1];

/// Builders for block drops, plus coverage checks against the enabled blocks' loot keys.
#[derive(Default)]
pub struct BlockLootSubProvider {
    explosion_resistant: BTreeSet<Identifier>,
    tables: BTreeMap<Identifier, LootTableBuilder>,
}

impl BlockLootSubProvider {
    pub fn new(explosion_resistant: impl IntoIterator<Item = Identifier>) -> Self {
        Self {
            explosion_resistant: explosion_resistant.into_iter().collect(),
            tables: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, id: &str, builder: LootTableBuilder) -> Result<()> {
        let key = Registry::LootTable.key(id)?;
        match self.tables.entry(key.id.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(builder);
                Ok(())
            }
            Entry::Occupied(_) => Err(Error::Duplicate(key)),
        }
    }

    /// Shared default tables are emitted once even when multiple enabled blocks use them.
    pub fn emit(
        &self,
        enabled_tables: impl IntoIterator<Item = Identifier>,
        output: &mut LootOutput<'_, '_>,
    ) -> Result<()> {
        let expected: BTreeSet<_> = enabled_tables.into_iter().collect();
        let missing: Vec<_> = expected
            .iter()
            .filter(|id| !self.tables.contains_key(*id))
            .map(loot_key)
            .collect::<Result<_>>()?;
        if !missing.is_empty() {
            return Err(Error::Unbound(missing));
        }
        let extra: Vec<_> = self
            .tables
            .keys()
            .filter(|id| !expected.contains(*id))
            .map(loot_key)
            .collect::<Result<_>>()?;
        if !extra.is_empty() {
            return Err(Error::Unreferenced(extra));
        }
        for (id, table) in &self.tables {
            output.accept(&id.to_string(), table.clone())?;
        }
        Ok(())
    }

    pub fn no_drop() -> LootTableBuilder {
        LootTableBuilder::default()
    }

    pub fn single_drop(&self, drop: &str) -> Result<LootTableBuilder> {
        let pool = single_roll([item(drop)?]);
        LootTableBuilder::default().with_pool(self.explosion_condition(drop, pool)?)
    }

    pub fn single_drop_count(&self, drop: &str, count: Value) -> Result<LootTableBuilder> {
        let mut entry = item(drop)?;
        entry["modifier"] = self.explosion_modifiers(drop, vec![set_count(count)?])?;
        LootTableBuilder::default().with_pool(single_roll([entry]))
    }

    /// Use an item-drop branch for silk touch followed by a fallback entry.
    pub fn silk_touch_dispatch(&self, original: &str, fallback: Value) -> Result<LootTableBuilder> {
        self.dispatch(original, SILK_TOUCH.into(), fallback)
    }

    pub fn shears_dispatch(&self, original: &str, fallback: Value) -> Result<LootTableBuilder> {
        self.dispatch(original, SHEARS.into(), fallback)
    }

    pub fn silk_touch_or_shears_dispatch(
        &self,
        original: &str,
        fallback: Value,
    ) -> Result<LootTableBuilder> {
        self.dispatch(original, shears_or_silk_touch(), fallback)
    }

    pub fn single_drop_with_silk_touch(
        &self,
        original: &str,
        drop: &str,
    ) -> Result<LootTableBuilder> {
        self.silk_touch_dispatch(original, self.explosion_condition(original, item(drop)?)?)
    }

    pub fn single_drop_count_with_silk_touch(
        &self,
        original: &str,
        drop: &str,
        count: Value,
    ) -> Result<LootTableBuilder> {
        let mut entry = item(drop)?;
        entry["modifier"] = self.explosion_modifiers(original, vec![set_count(count)?])?;
        self.silk_touch_dispatch(original, entry)
    }

    pub fn silk_touch_only(&self, drop: &str) -> Result<LootTableBuilder> {
        self.conditioned_pool(drop, SILK_TOUCH.into())
    }

    pub fn shears_only(&self, drop: &str) -> Result<LootTableBuilder> {
        self.conditioned_pool(drop, SHEARS.into())
    }

    pub fn shears_or_silk_touch_only(&self, drop: &str) -> Result<LootTableBuilder> {
        self.conditioned_pool(drop, shears_or_silk_touch())
    }

    pub fn ore_drop(&self, original: &str, drop: &str) -> Result<LootTableBuilder> {
        self.ore_with_modifiers(original, drop, Vec::new(), bonus("ore_drops", None))
    }

    pub fn copper_ore_drop(&self, original: &str) -> Result<LootTableBuilder> {
        self.ore_with_modifiers(
            original,
            "minecraft:raw_copper",
            vec![set_count(uniform(2, 5))?],
            bonus("ore_drops", None),
        )
    }

    pub fn lapis_ore_drop(&self, original: &str) -> Result<LootTableBuilder> {
        self.ore_with_modifiers(
            original,
            "minecraft:lapis_lazuli",
            vec![set_count(uniform(4, 9))?],
            bonus("ore_drops", None),
        )
    }

    pub fn redstone_ore_drop(&self, original: &str) -> Result<LootTableBuilder> {
        self.ore_with_modifiers(
            original,
            "minecraft:redstone",
            vec![set_count(uniform(4, 5))?],
            bonus("uniform_bonus_count", Some(json!({"bonusMultiplier": 1}))),
        )
    }

    pub fn slab_drop(&self, slab: &str) -> Result<LootTableBuilder> {
        let mut entry = item(slab)?;
        let mut count = set_count(2.into())?;
        count["condition"] = match_block(slab, "type", "double")?;
        entry["modifier"] = self.explosion_modifiers(slab, vec![count])?;
        LootTableBuilder::default().with_pool(single_roll([entry]))
    }

    pub fn door_drop(&self, door: &str) -> Result<LootTableBuilder> {
        self.property_drop(door, "half", "lower")
    }

    pub fn property_drop(
        &self,
        block: &str,
        property: &str,
        value: &str,
    ) -> Result<LootTableBuilder> {
        let mut entry = item(block)?;
        entry["condition"] = match_block(block, property, value)?;
        LootTableBuilder::default()
            .with_pool(self.explosion_condition(block, single_roll([entry]))?)
    }

    pub fn potted_drop(&self, flower: &str) -> Result<LootTableBuilder> {
        let pot = self.explosion_condition(
            "minecraft:flower_pot",
            single_roll([item("minecraft:flower_pot")?]),
        )?;
        let plant = self.explosion_condition(flower, single_roll([item(flower)?]))?;
        LootTableBuilder::default().with_pool(pot)?.with_pool(plant)
    }

    pub fn nameable_block_entity_drop(&self, drop: &str) -> Result<LootTableBuilder> {
        self.block_entity_drop(drop, copy_components(&["minecraft:custom_name"]))
    }

    pub fn shulker_box_drop(&self, block: &str) -> Result<LootTableBuilder> {
        self.block_entity_drop(
            block,
            copy_components(&[
                "minecraft:custom_name",
                "minecraft:container",
                "minecraft:lock",
                "minecraft:container_loot",
            ]),
        )
    }

    pub fn banner_drop(&self, block: &str) -> Result<LootTableBuilder> {
        self.block_entity_drop(
            block,
            copy_components(&[
                "minecraft:custom_name",
                "minecraft:item_name",
                "minecraft:tooltip_display",
                "minecraft:banner_patterns",
                "minecraft:rarity",
            ]),
        )
    }

    pub fn copper_golem_statue_drop(&self, block: &str) -> Result<LootTableBuilder> {
        self.block_entity_drop(
            block,
            json!([
                copy_components(&["minecraft:custom_name"]),
                copy_state(block, "copper_golem_pose")?,
            ]),
        )
    }

    pub fn bee_nest_drop(&self, block: &str) -> Result<LootTableBuilder> {
        let mut pool = single_roll([bee_item(block)?]);
        pool["condition"] = SILK_TOUCH.into();
        LootTableBuilder::default().with_pool(pool)
    }

    pub fn beehive_drop(&self, block: &str) -> Result<LootTableBuilder> {
        let mut preserved = bee_item(block)?;
        preserved["condition"] = SILK_TOUCH.into();
        LootTableBuilder::default()
            .with_pool(single_roll([alternatives([preserved, item(block)?])]))
    }

    pub fn cave_vines_drop(&self, block: &str) -> Result<LootTableBuilder> {
        self.conditioned_pool(
            "minecraft:glow_berries",
            match_block(block, "berries", "true")?,
        )
    }

    pub fn mushroom_block_drop(&self, original: &str, mushroom: &str) -> Result<LootTableBuilder> {
        let mut entry = item(mushroom)?;
        entry["modifier"] = self.explosion_modifiers(
            original,
            vec![
                set_count(uniform(-6, 2))?,
                json!({"type": "minecraft:limit_count", "limit": {"min": 0}}),
            ],
        )?;
        self.silk_touch_dispatch(original, entry)
    }

    pub fn grass_drop(&self, grass: &str) -> Result<LootTableBuilder> {
        let mut seeds = item("minecraft:wheat_seeds")?;
        seeds["condition"] = seed_chance();
        seeds["modifier"] = self.explosion_modifiers(
            grass,
            vec![bonus(
                "uniform_bonus_count",
                Some(json!({"bonusMultiplier": 2})),
            )],
        )?;
        self.shears_dispatch(grass, seeds)
    }

    pub fn stem_drop(&self, block: &str, seeds: &str) -> Result<LootTableBuilder> {
        let mut entry = item(seeds)?;
        let modifiers = (0..=7)
            .map(|age| {
                let chance = (age + 1) as f32 / 15.0;
                let mut modifier = set_count(binomial(chance)?)?;
                modifier["condition"] = match_block(block, "age", &age.to_string())?;
                Ok(modifier)
            })
            .collect::<Result<Vec<_>>>()?;
        entry["modifier"] = codec_list(modifiers);
        LootTableBuilder::default()
            .with_pool(self.apply_explosion_decay(block, single_roll([entry]))?)
    }

    pub fn attached_stem_drop(&self, block: &str, seeds: &str) -> Result<LootTableBuilder> {
        let mut entry = item(seeds)?;
        entry["modifier"] = set_count(binomial(0.53333336)?)?;
        LootTableBuilder::default()
            .with_pool(self.apply_explosion_decay(block, single_roll([entry]))?)
    }

    pub fn multiface_drop(
        &self,
        block: &str,
        condition: Option<Value>,
    ) -> Result<LootTableBuilder> {
        let mut entry = item(block)?;
        if let Some(condition) = condition {
            validate_condition(&condition)?;
            entry["condition"] = condition;
        }
        let mut modifiers = ["down", "up", "north", "south", "west", "east"]
            .into_iter()
            .map(|face| {
                Ok(
                    json!({"type": "minecraft:set_count", "count": 1, "add": true,
                      "condition": match_block(block, face, "true")?}),
                )
            })
            .collect::<Result<Vec<_>>>()?;
        modifiers.push(json!({"type": "minecraft:set_count", "count": -1, "add": true}));
        entry["modifier"] = self.explosion_modifiers(block, modifiers)?;
        LootTableBuilder::default().with_pool(single_roll([entry]))
    }

    pub fn mossy_carpet_drop(&self, block: &str) -> Result<LootTableBuilder> {
        let mut entry = item(block)?;
        entry["condition"] = match_block(block, "bottom", "true")?;
        LootTableBuilder::default()
            .with_pool(single_roll([self.apply_explosion_decay(block, entry)?]))
    }

    pub fn leaves_drop(
        &self,
        original: &str,
        sapling: &str,
        chances: &[f32],
    ) -> Result<LootTableBuilder> {
        let mut drop = self.explosion_condition(original, item(sapling)?)?;
        add_condition(&mut drop, table_bonus(chances)?);
        let mut sticks = single_roll([self.leaves_stick(original)?]);
        sticks["condition"] = without_shears_or_silk_touch();
        self.silk_touch_or_shears_dispatch(original, drop)?
            .with_pool(sticks)
    }

    pub fn oak_leaves_drop(
        &self,
        original: &str,
        sapling: &str,
        chances: &[f32],
    ) -> Result<LootTableBuilder> {
        let mut apple = self.explosion_condition(original, item("minecraft:apple")?)?;
        add_condition(
            &mut apple,
            table_bonus(&[0.005, 0.0055555557, 0.00625, 0.008333334, 0.025])?,
        );
        let mut pool = single_roll([apple]);
        pool["condition"] = without_shears_or_silk_touch();
        self.leaves_drop(original, sapling, chances)?
            .with_pool(pool)
    }

    pub fn mangrove_leaves_drop(&self, block: &str) -> Result<LootTableBuilder> {
        self.silk_touch_or_shears_dispatch(block, self.leaves_stick("minecraft:mangrove_leaves")?)
    }

    pub fn crop_drop(
        &self,
        original: &str,
        crop: &str,
        seeds: &str,
        mature: Value,
    ) -> Result<LootTableBuilder> {
        validate_condition(&mature)?;
        let mut crop = item(crop)?;
        crop["condition"] = mature.clone();
        let harvest = single_roll([alternatives([crop, item(seeds)?])]);
        let mut seeds = item(seeds)?;
        seeds["modifier"] = bonus(
            "binomial_with_bonus_count",
            Some(json!({"extra": 3, "probability": 0.5714286})),
        );
        let mut extra = single_roll([seeds]);
        extra["condition"] = mature;
        let table = json!({"pools": [harvest, extra]});
        LootTableBuilder::from_value(self.apply_explosion_decay(original, table)?)
    }

    pub fn double_plant_shears_drop(&self, block: &str) -> Result<LootTableBuilder> {
        let mut entry = item(block)?;
        entry["modifier"] = set_count(2.into())?;
        let mut pool = single_roll([entry]);
        pool["condition"] = SHEARS.into();
        LootTableBuilder::default().with_pool(pool)
    }

    pub fn double_plant_seed_drop(&self, block: &str, drop: &str) -> Result<LootTableBuilder> {
        let id = Identifier::parse(block)?.to_string();
        let mut cut = item(drop)?;
        cut["condition"] = SHEARS.into();
        cut["modifier"] = set_count(2.into())?;
        let mut seeds = self.explosion_condition(block, item("minecraft:wheat_seeds")?)?;
        add_condition(&mut seeds, seed_chance());
        let branches = alternatives([cut, seeds]);
        let mut result = LootTableBuilder::default();
        for (half, opposite, offset) in [("lower", "upper", 1), ("upper", "lower", -1)] {
            let mut pool = single_roll([branches.clone()]);
            pool["condition"] = json!({"type": "minecraft:all_of", "terms": [
                match_block(block, "half", half)?,
                {"type": "minecraft:location_check", "offsetY": offset,
                 "predicate": {"block": {"blocks": id, "state": {"half": opposite}}}},
            ]});
            result = result.with_pool(pool)?;
        }
        Ok(result)
    }

    pub fn candle_drop(&self, block: &str) -> Result<LootTableBuilder> {
        self.count_by_property(block, "candles", 2..=4)
    }

    pub fn segmented_drop(
        &self,
        block: &str,
        amount_property: Option<&str>,
    ) -> Result<LootTableBuilder> {
        match amount_property {
            Some(property) => self.count_by_property(block, property, 1..=4),
            None => Ok(Self::no_drop()),
        }
    }

    pub fn candle_cake_drop(candle: &str) -> Result<LootTableBuilder> {
        LootTableBuilder::default().with_pool(single_roll([item(candle)?]))
    }

    pub fn nether_vines_drop(&self, vine: &str) -> Result<LootTableBuilder> {
        let mut drop = item(vine)?;
        drop["condition"] = table_bonus(&[0.33, 0.55, 0.77, 1.0])?;
        self.silk_touch_or_shears_dispatch(vine, drop)
    }

    fn block_entity_drop(&self, drop: &str, modifier: Value) -> Result<LootTableBuilder> {
        let mut entry = item(drop)?;
        entry["modifier"] = modifier;
        LootTableBuilder::default().with_pool(self.explosion_condition(drop, single_roll([entry]))?)
    }

    fn count_by_property(
        &self,
        block: &str,
        property: &str,
        counts: impl Iterator<Item = i32>,
    ) -> Result<LootTableBuilder> {
        let mut entry = item(block)?;
        let modifiers = counts
            .map(|count| {
                let mut modifier = set_count(count.into())?;
                modifier["condition"] = match_block(block, property, &count.to_string())?;
                Ok(modifier)
            })
            .collect::<Result<Vec<_>>>()?;
        entry["modifier"] = self.explosion_modifiers(block, modifiers)?;
        LootTableBuilder::default().with_pool(single_roll([entry]))
    }

    fn leaves_stick(&self, block: &str) -> Result<Value> {
        let mut stick = item("minecraft:stick")?;
        stick["condition"] = table_bonus(&LEAVES_STICK_CHANCES)?;
        stick["modifier"] = self.explosion_modifiers(block, vec![set_count(uniform(1, 2))?])?;
        Ok(stick)
    }

    fn apply_explosion_decay(&self, id: &str, mut value: Value) -> Result<Value> {
        if !self.explosion_resistant.contains(&Identifier::parse(id)?) {
            value["modifier"] = json!({"type": "minecraft:explosion_decay"});
        }
        Ok(value)
    }

    fn ore_with_modifiers(
        &self,
        original: &str,
        drop: &str,
        mut modifiers: Vec<Value>,
        bonus: Value,
    ) -> Result<LootTableBuilder> {
        modifiers.push(bonus);
        let mut entry = item(drop)?;
        entry["modifier"] = self.explosion_modifiers(original, modifiers)?;
        self.silk_touch_dispatch(original, entry)
    }

    fn conditioned_pool(&self, drop: &str, condition: Value) -> Result<LootTableBuilder> {
        let mut pool = single_roll([item(drop)?]);
        pool["condition"] = condition;
        LootTableBuilder::default().with_pool(pool)
    }

    fn dispatch(
        &self,
        original: &str,
        condition: Value,
        fallback: Value,
    ) -> Result<LootTableBuilder> {
        if !fallback.get("type").is_some_and(Value::is_string) {
            return Err(Error::data(
                "loot entry",
                "the fallback must have an entry type",
            ));
        }
        let mut entry = item(original)?;
        entry["condition"] = condition;
        LootTableBuilder::default().with_pool(single_roll([alternatives([entry, fallback])]))
    }

    fn explosion_condition(&self, id: &str, mut value: Value) -> Result<Value> {
        if !self.explosion_resistant.contains(&Identifier::parse(id)?) {
            add_condition(&mut value, json!({"type": "minecraft:survives_explosion"}));
        }
        Ok(value)
    }

    fn explosion_modifiers(&self, id: &str, mut modifiers: Vec<Value>) -> Result<Value> {
        if !self.explosion_resistant.contains(&Identifier::parse(id)?) {
            modifiers.push(json!({"type": "minecraft:explosion_decay"}));
        }
        Ok(codec_list(modifiers))
    }
}

fn loot_key(id: &Identifier) -> Result<ResourceKey> {
    Registry::LootTable.key(&id.to_string())
}

fn match_block(block: &str, property: &str, value: &str) -> Result<Value> {
    if property.is_empty() || value.is_empty() {
        return Err(Error::data(block, "property and value must be nonempty"));
    }
    Ok(
        json!({"type": "minecraft:match_block", "blocks": Identifier::parse(block)?.to_string(), "state": { (property): value }}),
    )
}

fn set_count(count: Value) -> Result<Value> {
    if !(count.is_number() || count.is_string() || count.is_object()) {
        return Err(Error::data("item count", "expected a number or provider"));
    }
    Ok(json!({"type": "minecraft:set_count", "count": count}))
}

fn uniform(min: i32, max: i32) -> Value {
    json!({"type": "minecraft:uniform", "min": min, "max": max})
}

fn bonus(formula: &str, parameters: Option<Value>) -> Value {
    let mut result = json!({"type": "minecraft:apply_bonus", "enchantment": "minecraft:fortune", "formula": format!("minecraft:{formula}")});
    if let Some(parameters) = parameters {
        result["parameters"] = parameters;
    }
    result
}

fn codec_list(mut items: Vec<Value>) -> Value {
    if items.len() == 1 {
        items.swap_remove(0)
    } else {
        Value::Array(items)
    }
}

fn copy_components(components: &[&str]) -> Value {
    json!({"type": "minecraft:copy_components", "include": components, "source": "block_entity"})
}

fn copy_state(block: &str, property: &str) -> Result<Value> {
    Ok(
        json!({"type": "minecraft:copy_state", "block": Identifier::parse(block)?.to_string(), "properties": [property]}),
    )
}

fn bee_item(block: &str) -> Result<Value> {
    let mut bee = item(block)?;
    bee["modifier"] = json!([
        copy_components(&["minecraft:bees"]),
        copy_state(block, "honey_level")?
    ]);
    Ok(bee)
}

fn seed_chance() -> Value {
    json!({"type": "minecraft:random_chance", "chance": 0.125})
}

fn validate_condition(condition: &Value) -> Result<()> {
    if let Some(id) = condition.as_str() {
        Identifier::parse(id)?;
    } else if !condition.get("type").is_some_and(Value::is_string) {
        return Err(Error::data(
            "loot condition",
            "expected a condition identifier or a typed condition",
        ));
    }
    Ok(())
}

fn add_condition(value: &mut Value, condition: Value) {
    value["condition"] = match value.get("condition") {
        Some(previous) => json!({"type": "minecraft:all_of", "terms": [previous, condition]}),
        None => condition,
    };
}

fn shears_or_silk_touch() -> Value {
    json!({"type": "minecraft:any_of", "terms": [SHEARS, SILK_TOUCH]})
}

fn without_shears_or_silk_touch() -> Value {
    json!({"type": "minecraft:inverted", "term": shears_or_silk_touch()})
}

fn probability(value: f32) -> Result<Value> {
    if !(0.0..=1.0).contains(&value) {
        return Err(Error::data(
            "loot probability",
            "expected a probability from zero to one",
        ));
    }
    // Encode the shortest decimal for the original float, before any widening to f64.
    Ok(json!(value))
}

fn table_bonus(chances: &[f32]) -> Result<Value> {
    if chances.is_empty() {
        return Err(Error::data(
            "loot chance table",
            "expected at least one chance",
        ));
    }
    let chances = chances
        .iter()
        .copied()
        .map(probability)
        .collect::<Result<Vec<_>>>()?;
    Ok(
        json!({"type": "minecraft:table_bonus", "enchantment": "minecraft:fortune", "chances": chances}),
    )
}

fn binomial(chance: f32) -> Result<Value> {
    Ok(json!({"type": "minecraft:binomial", "n": 3, "p": probability(chance)?}))
}
