//! AbstractCookingRecipe.display and FurnaceRecipeDisplay.STREAM_CODEC.
//! Keep the resolved inputs for matching and the original HolderSet tag
//! for the client, including when the tag contains just one item.
use super::*;
use crate::furnace::{FurnaceKind, Recipe};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CookingHeader {
    id: u16,
    group: Option<u16>,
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
        let ids = input
            .iter()
            .map(|item| {
                registry
                    .id(ITEMS, item)
                    .ok_or_else(|| invalid("unknown cooking display input"))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let tag = self.tag.as_deref();
        if registry.id("minecraft:recipe", &recipe.id).is_none() {
            return Err(invalid("incompatible cooking display"));
        }
        if let Some(name) = tag
            && registry.tag_ids(ITEMS, name)?.as_deref() != Some(ids.as_slice())
        {
            return Err(invalid("incompatible cooking ingredient tag"));
        }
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
            self.group.map_or(0, |n| usize::from(n) + 1),
        );
        payload.id("minecraft:recipe_book_category", category)?;
        payload.bytes.extend([1, 1]); // present, one required ingredient
        payload.holder_set(tag, &ids);
        Ok(CraftingDisplay {
            id: self.id.into(),
            recipe: recipe.id.clone(),
            show_notification: self.notify,
            display,
            details: payload.bytes,
        })
    }
}
