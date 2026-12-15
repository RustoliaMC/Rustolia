use serde_json::{Value, json};
use std::{collections::BTreeSet, io};

use super::{
    CookingBookCategory, CookingKind, Ingredient, ItemStack, RecipeBuilder,
    RecipeCategory as Category, RecipeOutput, RecipeSet, ShapedRecipeBuilder,
    ShapelessRecipeBuilder, SimpleCookingRecipeBuilder, SingleItemRecipeBuilder,
    SmithingTransformRecipeBuilder, SmithingTrimRecipeBuilder, VanillaBrewingProvider,
};
use crate::data_core::{
    CachedOutput, DataProvider, Identifier, PackOutput,
    block_family::{BlockFamilies, BlockFamily, Variant},
    invalid, vanilla,
};

pub struct RecipeProvider<'a> {
    pub output: &'a mut dyn RecipeOutput,
}

pub fn has_item(ingredient: &Ingredient) -> io::Result<Value> {
    Ok(
        json!({"trigger": "minecraft:inventory_changed", "conditions": {"items": [{"items": ingredient.encode()?}]}}),
    )
}

fn has_name(item: &Identifier) -> String {
    format!("has_{}", item.path())
}

impl RecipeProvider<'_> {
    pub fn ore_cooking(
        &mut self,
        template: &SimpleCookingRecipeBuilder,
        sources: impl IntoIterator<Item = Identifier>,
    ) -> io::Result<()> {
        for source in sources {
            let ingredient = Ingredient::Item(source.clone());
            let id = Identifier::parse(&format!(
                "{}_from_{}_{}",
                template.result.item.path(),
                template.kind.serializer(),
                source.path(),
            ))?;
            let mut recipe = template.for_ingredient(ingredient.clone());
            recipe.unlocked_by(has_name(&source), has_item(&ingredient)?);
            recipe.save_as(self.output, id)?;
        }
        Ok(())
    }

    pub fn netherite_smithing(
        &mut self,
        base: Identifier,
        category: Category,
        result: Identifier,
    ) -> io::Result<()> {
        let id = Identifier::parse(&format!("{}_smithing", result.path()))?;
        let upgrade = Ingredient::Tag(Identifier::parse("netherite_tool_materials")?);
        let mut recipe = SmithingTransformRecipeBuilder::new(
            category,
            Ingredient::Item(Identifier::parse("netherite_upgrade_smithing_template")?),
            Ingredient::Item(base),
            upgrade.clone(),
            ItemStack::new(result, 1),
        );
        recipe.unlocked_by("has_netherite_ingot", has_item(&upgrade)?);
        recipe.save_as(self.output, id)
    }

    pub fn trim_smithing(
        &mut self,
        template: Identifier,
        pattern: Identifier,
        id: Identifier,
    ) -> io::Result<()> {
        let template = Ingredient::Item(template);
        let mut recipe = SmithingTrimRecipeBuilder::new(
            Category::Misc,
            template.clone(),
            Ingredient::Tag(Identifier::parse("trimmable_armor")?),
            Ingredient::Tag(Identifier::parse("trim_materials")?),
            pattern,
        );
        recipe.unlocked_by("has_smithing_trim_template", has_item(&template)?);
        recipe.save_as(self.output, id)
    }

    pub fn planks_from_logs(
        &mut self,
        planks: ItemStack,
        logs: Identifier,
        criterion: &str,
    ) -> io::Result<()> {
        let ingredient = Ingredient::Tag(logs);
        let mut recipe = ShapelessRecipeBuilder::new(Category::BuildingBlocks, planks);
        recipe
            .requires(ingredient.clone(), 1)?
            .group("planks")
            .unlocked_by(criterion, has_item(&ingredient)?);
        recipe.save(self.output)
    }

    pub fn two_by_two_packer(
        &mut self,
        category: Category,
        result: Identifier,
        ingredient: Identifier,
    ) -> io::Result<()> {
        let criterion = has_name(&ingredient);
        let ingredient = Ingredient::Item(ingredient);
        let mut recipe = ShapedRecipeBuilder::new(category, ItemStack::new(result, 1));
        recipe
            .define('#', ingredient.clone())?
            .pattern("##")?
            .pattern("##")?
            .unlocked_by(criterion, has_item(&ingredient)?);
        recipe.save(self.output)
    }

    pub fn three_by_three_packer(
        &mut self,
        category: Category,
        result: Identifier,
        ingredient: Identifier,
        criterion: Option<&str>,
    ) -> io::Result<()> {
        let criterion = criterion
            .map(str::to_owned)
            .unwrap_or_else(|| has_name(&ingredient));
        let ingredient = Ingredient::Item(ingredient);
        let mut recipe = ShapelessRecipeBuilder::new(category, ItemStack::new(result, 1));
        recipe
            .requires(ingredient.clone(), 9)?
            .unlocked_by(criterion, has_item(&ingredient)?);
        recipe.save(self.output)
    }

    pub fn conversion(
        &mut self,
        result: ItemStack,
        material: Identifier,
        group: &str,
    ) -> io::Result<()> {
        let id = Identifier::parse(&format!("{}_from_{}", result.item.path(), material.path()))?;
        let ingredient = Ingredient::Item(material.clone());
        let mut recipe = ShapelessRecipeBuilder::new(Category::Misc, result);
        recipe
            .requires(ingredient.clone(), 1)?
            .group(group)
            .unlocked_by(has_name(&material), has_item(&ingredient)?);
        recipe.save_as(self.output, id)
    }

    pub fn stonecutting(
        &mut self,
        category: Category,
        result: ItemStack,
        base: &Identifier,
    ) -> io::Result<()> {
        let id = Identifier::parse(&format!(
            "{}_from_{}_stonecutting",
            result.item.path(),
            base.path()
        ))?;
        let ingredient = Ingredient::Item(base.clone());
        let mut recipe =
            SingleItemRecipeBuilder::stonecutting(category, ingredient.clone(), result);
        recipe.unlocked_by(has_name(base), has_item(&ingredient)?);
        recipe.save_as(self.output, id)
    }

    pub fn generate_family(
        &mut self,
        families: &BlockFamilies,
        family: &BlockFamily,
        enabled: impl Fn(&Identifier) -> bool,
    ) -> io::Result<()> {
        for (&variant, result) in &family.variants {
            if !enabled(result) {
                continue;
            }
            let base = match variant.crafting_base() {
                Some(base) if family.generate_crafting || family.generate_smelting => {
                    family.get(base).ok_or_else(|| {
                        invalid(format!("missing {base:?} variant for {}", family.base))
                    })?
                }
                _ => &family.base,
            };
            if family.generate_crafting {
                self.family_crafting(family, variant, result, base)?;
            }
            if family.generate_smelting {
                match variant {
                    Variant::Cracked => self.family_smelting(result, base)?,
                    Variant::Cobbled => self.family_smelting(base, result)?,
                    _ => {}
                }
            }
            if family.generate_stonecutting {
                self.family_stonecutting(
                    families,
                    variant,
                    result,
                    &family.base,
                    &mut BTreeSet::new(),
                )?;
            }
        }
        Ok(())
    }

    fn family_crafting(
        &mut self,
        family: &BlockFamily,
        variant: Variant,
        result: &Identifier,
        base: &Identifier,
    ) -> io::Result<()> {
        use Variant::*;
        let ingredient = Ingredient::Item(base.clone());
        let criterion = if base != &family.base {
            format!(
                "has_{}",
                variant
                    .crafting_base()
                    .expect("alternate base")
                    .recipe_group()
            )
        } else {
            family
                .recipe_unlocked_by
                .clone()
                .unwrap_or_else(|| has_name(base))
        };
        let group = family
            .recipe_group_prefix
            .as_deref()
            .map(|prefix| variant.prefixed_recipe_group(prefix));
        if variant == Button {
            let mut recipe =
                ShapelessRecipeBuilder::new(Category::Redstone, ItemStack::new(result.clone(), 1));
            recipe
                .requires(ingredient.clone(), 1)?
                .group(group.unwrap_or_default())
                .unlocked_by(criterion, has_item(&ingredient)?);
            return recipe.save(self.output);
        }
        let (category, count, pattern, symbol, extra, default_group): (_, _, &[&str], _, _, _) =
            match variant {
                Chiseled => (Category::BuildingBlocks, 1, &["#", "#"], '#', None, ""),
                Carpet => (Category::Decorations, 3, &["##"], '#', None, "carpet"),
                Cut | Bricks | Tiles => (Category::BuildingBlocks, 4, &["##", "##"], '#', None, ""),
                Pillar => (Category::BuildingBlocks, 2, &["#", "#"], '#', None, ""),
                Door => (Category::Redstone, 3, &["##", "##", "##"], '#', None, ""),
                CustomFence | Fence if result.to_string() == "minecraft:nether_brick_fence" => (
                    Category::Decorations,
                    6,
                    &["W#W", "W#W"],
                    'W',
                    Some(('#', "nether_brick")),
                    "",
                ),
                CustomFence | Fence => (
                    Category::Decorations,
                    3,
                    &["W#W", "W#W"],
                    'W',
                    Some(('#', "stick")),
                    "",
                ),
                CustomFenceGate | FenceGate => (
                    Category::Redstone,
                    1,
                    &["#W#", "#W#"],
                    'W',
                    Some(('#', "stick")),
                    "",
                ),
                Sign => (
                    Category::Decorations,
                    3,
                    &["###", "###", " X "],
                    '#',
                    Some(('X', "stick")),
                    "sign",
                ),
                CustomHangingSign | HangingSign => (
                    Category::Decorations,
                    6,
                    &["X X", "###", "###"],
                    '#',
                    Some(('X', "iron_chain")),
                    "hanging_sign",
                ),
                Slab => (Category::BuildingBlocks, 6, &["###"], '#', None, ""),
                Stairs => (
                    Category::BuildingBlocks,
                    4,
                    &["#  ", "## ", "###"],
                    '#',
                    None,
                    "",
                ),
                PressurePlate => (Category::Redstone, 1, &["##"], '#', None, ""),
                Polished => (Category::BuildingBlocks, 4, &["SS", "SS"], 'S', None, ""),
                Trapdoor => (Category::Redstone, 2, &["###", "###"], '#', None, ""),
                Wall => (Category::Decorations, 6, &["###", "###"], '#', None, ""),
                _ => return Ok(()),
            };
        let mut recipe = ShapedRecipeBuilder::new(category, ItemStack::new(result.clone(), count));
        recipe.define(symbol, ingredient.clone())?;
        if let Some((symbol, item)) = extra {
            recipe.define(symbol, Ingredient::Item(Identifier::parse(item)?))?;
        }
        for row in pattern {
            recipe.pattern(*row)?;
        }
        recipe
            .group(group.as_deref().unwrap_or(default_group))
            .unlocked_by(criterion, has_item(&ingredient)?);
        recipe.save(self.output)
    }

    fn family_smelting(&mut self, result: &Identifier, base: &Identifier) -> io::Result<()> {
        let ingredient = Ingredient::Item(base.clone());
        let mut recipe = SimpleCookingRecipeBuilder::new(
            CookingKind::Smelting,
            Category::BuildingBlocks,
            CookingBookCategory::Blocks,
            ingredient.clone(),
            ItemStack::new(result.clone(), 1),
            0.1,
            200,
        );
        recipe.unlocked_by(has_name(base), has_item(&ingredient)?);
        recipe.save(self.output)
    }

    fn family_stonecutting(
        &mut self,
        families: &BlockFamilies,
        variant: Variant,
        result: &Identifier,
        base: &Identifier,
        active: &mut BTreeSet<Identifier>,
    ) -> io::Result<()> {
        use Variant::*;
        let (category, count, transitive) = match variant {
            Slab => (Category::BuildingBlocks, 2, false),
            Wall => (Category::Decorations, 1, false),
            Stairs | Chiseled => (Category::BuildingBlocks, 1, false),
            Polished | Cut | Bricks | Tiles | Pillar | Cobbled => {
                (Category::BuildingBlocks, 1, true)
            }
            _ => return Ok(()),
        };
        self.stonecutting(category, ItemStack::new(result.clone(), count), base)?;
        if transitive && let Some(child) = families.get(result) {
            if !active.insert(result.clone()) {
                return Err(invalid(format!("cyclic stonecutting family {result}")));
            }
            for (&variant, result) in &child.variants {
                self.family_stonecutting(families, variant, result, base, active)?;
            }
            active.remove(&child.base);
        }
        Ok(())
    }
}

pub struct VanillaRecipeProvider;

impl VanillaRecipeProvider {
    /// Generate the pinned vanilla recipes and unlock advancements.
    pub fn recipes() -> io::Result<RecipeSet> {
        let mut recipes = RecipeSet::default();
        for (path, contents) in &vanilla::REGISTRIES["vanilla/Registries for reloadable"] {
            if let Some((id, advancement)) = recipe_path(path) {
                let target = if advancement {
                    &mut recipes.advancements
                } else {
                    &mut recipes.recipes
                };
                target.insert(Identifier::parse(id)?, serde_json::from_str(contents)?);
            }
        }
        VanillaBrewingProvider::build(&mut recipes)?;
        Ok(recipes)
    }
}

fn recipe_path(path: &str) -> Option<(&str, bool)> {
    let path = path
        .strip_prefix("data/minecraft/")?
        .strip_suffix(".json")?;
    if let Some(id) = path.strip_prefix("recipe/")
        && !id.starts_with("brewing/")
    {
        Some((id, false))
    } else if let Some(id) = path.strip_prefix("advancement/")
        && id.starts_with("recipes/")
    {
        Some((id, true))
    } else {
        None
    }
}

impl DataProvider for VanillaRecipeProvider {
    fn name(&self) -> &str {
        "Vanilla Recipes"
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        vanilla::write_files(
            &vanilla::REGISTRIES["vanilla/Registries for reloadable"],
            output,
            cache,
            |path| recipe_path(path).is_some(),
        )?;
        VanillaBrewingProvider.run(output, cache)
    }
}
