//! AbstractCookingRecipe.display and FurnaceRecipeDisplay.STREAM_CODEC.
//! Keep the resolved inputs for matching and the original HolderSet tag
//! for the client, including when the tag contains just one item.
use super::*;
use crate::furnace::{FurnaceKind, Recipe};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CookingHeader {
    id: u32,
    group: Option<u32>,
    category: String,
    notify: bool,
    tag: Option<String>,
}

impl CookingHeader {
    pub(crate) fn encode(
        self,
        registry: &RegistrySnapshot,
        kind: FurnaceKind,
        recipe: &Recipe,
        input: &[String],
    ) -> io::Result<CraftingDisplay> {
        if registry.id("minecraft:recipe", &recipe.id).is_none() {
            return Err(invalid("incompatible cooking display"));
        }
        if let Some(name) = self.tag.as_deref()
            && registry.tag_ids(ITEMS, name)? != Some(self.ids(registry, input)?)
        {
            return Err(invalid("incompatible cooking ingredient tag"));
        }
        self.encode_active(registry, kind, recipe, input)
    }

    pub(crate) fn active(id: u32, group: Option<u32>, raw: &serde_json::Value) -> io::Result<Self> {
        Ok(Self {
            id, group,
            category: raw["category"].as_str().unwrap_or("misc").to_owned(),
            notify: raw["show_notification"].as_bool().unwrap_or(true),
            tag: datapack::ingredient_tag(&raw["ingredient"])?,
        })
    }

    pub(crate) fn encode_active(self, registry: &RegistrySnapshot, kind: FurnaceKind, recipe: &Recipe, input: &[String]) -> io::Result<CraftingDisplay> {
        use FurnaceKind::*;
        let category = match (kind, self.category.as_str()) {
            (Furnace, "blocks") => "minecraft:furnace_blocks",
            (Furnace, "food") => "minecraft:furnace_food",
            (Furnace, "misc") => "minecraft:furnace_misc",
            (BlastFurnace, "blocks") => "minecraft:blast_furnace_blocks",
            (BlastFurnace, "food" | "misc") => "minecraft:blast_furnace_misc",
            (Smoker, "blocks" | "food" | "misc") => "minecraft:smoker_food",
            _ => return Err(invalid("unknown cooking category")),
        };
        let ids = self.ids(registry, input)?;
        let tag = self.tag.as_deref();
        let mut payload = Payload {
            registry,
            bytes: Vec::new(),
        };
        payload.id("minecraft:recipe_display", "minecraft:furnace")?;
        payload.slot("minecraft:tag")?;
        payload.holder_set(tag, &ids);
        payload.slot("minecraft:any_fuel")?;
        payload.result(&recipe.output)?;
        payload.slot("minecraft:item")?;
        payload.id(ITEMS, kind.name())?;
        put_varint(&mut payload.bytes, recipe.ticks as usize);
        payload.bytes.extend(recipe.experience.to_be_bytes());
        let display = std::mem::take(&mut payload.bytes);
        put_varint(
            &mut payload.bytes,
            self.group.map_or(0, |n| n as usize + 1),
        );
        payload.id("minecraft:recipe_book_category", category)?;
        payload.bytes.extend([1, 1]); // present, one required ingredient
        payload.holder_set(tag, &ids);
        Ok(CraftingDisplay {
            id: self.id,
            recipe: recipe.id.clone(),
            show_notification: self.notify,
            display,
            details: payload.bytes,
        })
    }

    fn ids(&self, registry: &RegistrySnapshot, input: &[String]) -> io::Result<Vec<u32>> {
        input
            .iter()
            .map(|item| {
                registry
                    .id(ITEMS, item)
                    .ok_or_else(|| invalid("unknown cooking display input"))
            })
            .collect::<io::Result<Vec<_>>>()
    }
}
