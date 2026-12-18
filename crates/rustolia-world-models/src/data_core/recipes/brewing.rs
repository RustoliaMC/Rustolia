use serde_json::{Value, json};
use std::{collections::BTreeSet, io};

use super::{
    ItemStack, RecipeAdvancement, RecipeBuilder, RecipeOutput, RecipeSet, invalid, item_id,
};
use crate::data_core::{CachedOutput, DataProvider, Identifier, PackOutput};

pub struct BrewingRecipeBuilder {
    pub container: Identifier,
    pub potion: Identifier,
    pub reagent: Identifier,
    pub output_container: Identifier,
    pub output_potion: Identifier,
}

impl BrewingRecipeBuilder {
    pub fn mix(
        container: Identifier,
        potion: Identifier,
        reagent: Identifier,
        output_potion: Identifier,
    ) -> Self {
        Self {
            output_container: container.clone(),
            container,
            potion,
            reagent,
            output_potion,
        }
    }

    pub fn transform(
        container: Identifier,
        potion: Identifier,
        reagent: Identifier,
        output_container: Identifier,
    ) -> Self {
        Self {
            output_potion: potion.clone(),
            container,
            potion,
            reagent,
            output_container,
        }
    }
}

impl RecipeBuilder for BrewingRecipeBuilder {
    fn default_id(&self) -> Option<Identifier> {
        self.container
            .with_path(&format!(
                "brewing/{}_{}_{}",
                self.container.path(),
                self.potion.path(),
                self.reagent.path()
            ))
            .ok()
    }

    fn build(&self, _: &Identifier) -> io::Result<(Value, Option<RecipeAdvancement>)> {
        let mut output = ItemStack::new(self.output_container.clone(), 1);
        output.components.insert(
            "minecraft:potion_contents".into(),
            json!({"potion": self.output_potion.to_string()}),
        );
        Ok((
            json!({
                "type": "minecraft:brewing",
                "input": {"item": item_id(&self.container)?, "potion_contents": {"potions": self.potion.to_string()}},
                "reagent": {"item": item_id(&self.reagent)?},
                "output": output.encode()?,
            }),
            None,
        ))
    }
}

#[derive(Default)]
pub struct BrewingProvider {
    containers: Vec<Identifier>,
    transformations: Vec<(Identifier, Identifier, Identifier)>,
    potions: BTreeSet<Identifier>,
}

impl BrewingProvider {
    pub fn add_container(&mut self, container: Identifier) {
        self.containers.push(container);
    }

    pub fn add_transformation(
        &mut self,
        container: Identifier,
        reagent: Identifier,
        result: Identifier,
    ) -> io::Result<()> {
        if !self.containers.contains(&container) {
            return Err(invalid("unknown brewing container"));
        }
        self.transformations.push((container, reagent, result));
        Ok(())
    }

    pub fn mix(
        &mut self,
        recipes: &mut dyn RecipeOutput,
        input: Identifier,
        reagent: Identifier,
        output: Identifier,
    ) -> io::Result<()> {
        for container in &self.containers {
            BrewingRecipeBuilder::mix(
                container.clone(),
                input.clone(),
                reagent.clone(),
                output.clone(),
            )
            .save(recipes)?;
        }
        self.potions.extend([input, output]);
        Ok(())
    }

    pub fn start_mix(
        &mut self,
        recipes: &mut dyn RecipeOutput,
        reagent: Identifier,
        output: Identifier,
    ) -> io::Result<()> {
        self.mix(
            recipes,
            Identifier::parse("water")?,
            reagent.clone(),
            Identifier::parse("mundane")?,
        )?;
        self.mix(recipes, Identifier::parse("awkward")?, reagent, output)
    }

    pub fn build_transformations(&self, recipes: &mut dyn RecipeOutput) -> io::Result<()> {
        for (container, reagent, output) in &self.transformations {
            for potion in &self.potions {
                BrewingRecipeBuilder::transform(
                    container.clone(),
                    potion.clone(),
                    reagent.clone(),
                    output.clone(),
                )
                .save(recipes)?;
            }
        }
        Ok(())
    }
}

pub struct VanillaBrewingProvider;

impl VanillaBrewingProvider {
    pub fn build(recipes: &mut dyn RecipeOutput) -> io::Result<()> {
        let mut brewing = BrewingProvider::default();
        for container in ["lingering_potion", "potion", "splash_potion"] {
            brewing.add_container(Identifier::parse(container)?);
        }
        for (input, reagent, output) in [
            ("potion", "gunpowder", "splash_potion"),
            ("splash_potion", "dragon_breath", "lingering_potion"),
        ] {
            brewing.add_transformation(
                Identifier::parse(input)?,
                Identifier::parse(reagent)?,
                Identifier::parse(output)?,
            )?;
        }
        for (input, reagent, output) in [
            ("water", "glowstone_dust", "thick"),
            ("water", "redstone", "mundane"),
            ("water", "nether_wart", "awkward"),
            ("water", "breeze_rod", "mundane"),
            ("awkward", "breeze_rod", "wind_charged"),
            ("water", "slime_block", "mundane"),
            ("awkward", "slime_block", "oozing"),
            ("water", "stone", "mundane"),
            ("awkward", "stone", "infested"),
            ("water", "cobweb", "mundane"),
            ("awkward", "cobweb", "weaving"),
            ("awkward", "golden_carrot", "night_vision"),
            ("night_vision", "redstone", "long_night_vision"),
            ("night_vision", "fermented_spider_eye", "invisibility"),
            (
                "long_night_vision",
                "fermented_spider_eye",
                "long_invisibility",
            ),
            ("invisibility", "redstone", "long_invisibility"),
            ("water", "magma_cream", "mundane"),
            ("awkward", "magma_cream", "fire_resistance"),
            ("fire_resistance", "redstone", "long_fire_resistance"),
            ("water", "rabbit_foot", "mundane"),
            ("awkward", "rabbit_foot", "leaping"),
            ("leaping", "redstone", "long_leaping"),
            ("leaping", "glowstone_dust", "strong_leaping"),
            ("leaping", "fermented_spider_eye", "slowness"),
            ("long_leaping", "fermented_spider_eye", "long_slowness"),
            ("slowness", "redstone", "long_slowness"),
            ("slowness", "glowstone_dust", "strong_slowness"),
            ("awkward", "turtle_helmet", "turtle_master"),
            ("turtle_master", "redstone", "long_turtle_master"),
            ("turtle_master", "glowstone_dust", "strong_turtle_master"),
            ("swiftness", "fermented_spider_eye", "slowness"),
            ("long_swiftness", "fermented_spider_eye", "long_slowness"),
            ("water", "sugar", "mundane"),
            ("awkward", "sugar", "swiftness"),
            ("swiftness", "redstone", "long_swiftness"),
            ("swiftness", "glowstone_dust", "strong_swiftness"),
            ("awkward", "pufferfish", "water_breathing"),
            ("water_breathing", "redstone", "long_water_breathing"),
            ("water", "glistering_melon_slice", "mundane"),
            ("awkward", "glistering_melon_slice", "healing"),
            ("healing", "glowstone_dust", "strong_healing"),
            ("healing", "fermented_spider_eye", "harming"),
            ("strong_healing", "fermented_spider_eye", "strong_harming"),
            ("harming", "glowstone_dust", "strong_harming"),
            ("poison", "fermented_spider_eye", "harming"),
            ("long_poison", "fermented_spider_eye", "harming"),
            ("strong_poison", "fermented_spider_eye", "strong_harming"),
            ("water", "spider_eye", "mundane"),
            ("awkward", "spider_eye", "poison"),
            ("poison", "redstone", "long_poison"),
            ("poison", "glowstone_dust", "strong_poison"),
            ("water", "ghast_tear", "mundane"),
            ("awkward", "ghast_tear", "regeneration"),
            ("regeneration", "redstone", "long_regeneration"),
            ("regeneration", "glowstone_dust", "strong_regeneration"),
            ("water", "blaze_powder", "mundane"),
            ("awkward", "blaze_powder", "strength"),
            ("strength", "redstone", "long_strength"),
            ("strength", "glowstone_dust", "strong_strength"),
            ("water", "fermented_spider_eye", "weakness"),
            ("weakness", "redstone", "long_weakness"),
            ("awkward", "phantom_membrane", "slow_falling"),
            ("slow_falling", "redstone", "long_slow_falling"),
        ] {
            brewing.mix(
                recipes,
                Identifier::parse(input)?,
                Identifier::parse(reagent)?,
                Identifier::parse(output)?,
            )?;
        }
        brewing.build_transformations(recipes)
    }
}

impl DataProvider for VanillaBrewingProvider {
    fn name(&self) -> &str {
        "Vanilla Brewing"
    }
    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        let mut recipes = RecipeSet::default();
        Self::build(&mut recipes)?;
        recipes.run(output, cache)
    }
}
