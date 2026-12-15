use super::super::crafting::*;
use super::*;

impl StreamCodec for Ingredient {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        set_write(self.holders(), out, registry, "minecraft:item")
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Self::try_from(set_read(input, registry, "minecraft:item")?)
    }
}

impl StreamCodec for ShapedRecipePattern {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.var_int(self.width() as i32);
        out.var_int(self.height() as i32);
        out.length(self.ingredients().len(), 9)?;
        for ingredient in self.ingredients() {
            if let Some(ingredient) = ingredient {
                ingredient.write(out, registry)?;
            } else {
                out.var_int(1);
            }
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let width = input.length(3)?;
        let height = input.length(3)?;
        let count = input.length(9)?;
        let ingredients = (0..count)
            .map(|_| {
                let set = set_read(input, registry, "minecraft:item")?;
                let empty = match &set {
                    HolderSet::Direct(items) => items.is_empty(),
                    HolderSet::Tag(tag) => registry
                        .tag_is_empty("minecraft:item", tag)
                        .unwrap_or(false),
                };
                if empty {
                    Ok(None)
                } else {
                    Ingredient::try_from(set).map(Some)
                }
            })
            .collect::<Result<_>>()?;
        Self::from_network(width, height, ingredients)
    }
}

impl StreamCodec for RecipePropertySet {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.length(self.0.len(), MAX_LIST)?;
        for item in &self.0 {
            key_write(out, registry, "minecraft:item", item)?;
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let count = input.length(MAX_LIST)?;
        (0..count)
            .map(|_| key_read(input, registry, "minecraft:item"))
            .collect::<Result<_>>()
            .map(Self)
    }
}

impl<R> StreamCodec for SelectableRecipe<R> {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.option_display.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            option_display: display::SlotDisplay::read(input, registry)?,
            recipe: None,
        })
    }
}
impl<R> StreamCodec for SingleInputEntry<R> {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.input.write(out, registry)?;
        self.recipe.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            input: Ingredient::read(input, registry)?,
            recipe: SelectableRecipe::read(input, registry)?,
        })
    }
}
impl<R> StreamCodec for SingleInputSet<R> {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.entries.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            entries: Vec::read(input, registry)?,
        })
    }
}

impl StreamCodec for TransmuteResult {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.item.is_some().write(out, registry)?;
        if let Some(id) = &self.item {
            key_write(out, registry, "minecraft:item", id)?;
        }
        self.count.write(out, registry)?;
        self.components.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let item = if bool::read(input, registry)? {
            Some(key_read(input, registry, "minecraft:item")?)
        } else {
            None
        };
        Ok(Self {
            item,
            count: i32::read(input, registry)?,
            components: ComponentPatch::read(input, registry)?,
        })
    }
}

macro_rules! category_codec {
    ($type:ty) => {
        impl StreamCodec for $type {
            fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
                out.var_int(*self as i32);
                Ok(())
            }
            fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
                Ok(Self::from_id(input.var_int()?))
            }
        }
    };
}
category_codec!(CraftingBookCategory);
category_codec!(CookingBookCategory);
record!(CommonInfo { show_notification });
record!(CraftingBookInfo { category, group });
record!(ShapedRecipe {
    common,
    book,
    pattern,
    result
});
record!(ShapelessRecipe {
    common,
    book,
    result,
    ingredients
});
record!(SingleItemRecipe {
    common,
    ingredient,
    result
});
record!(BrewingRecipe {
    input,
    reagent,
    output
});
impl StreamCodec for CampfireCookingRecipe {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.single.common.write(out, registry)?;
        self.category.write(out, registry)?;
        self.group.write(out, registry)?;
        self.single.ingredient.write(out, registry)?;
        self.single.result.write(out, registry)?;
        self.experience.write(out, registry)?;
        out.fixed_int(self.cooking_time);
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let common = CommonInfo::read(input, registry)?;
        let category = CookingBookCategory::read(input, registry)?;
        let group = String::read(input, registry)?;
        let ingredient = Ingredient::read(input, registry)?;
        let result = ItemTemplate::read(input, registry)?;
        Ok(Self {
            single: SingleItemRecipe {
                common,
                ingredient,
                result,
            },
            category,
            group,
            experience: f32::read(input, registry)?,
            cooking_time: input.fixed_int()?,
        })
    }
}
record!(PotionIngredient {
    item,
    potion_contents
});
impl StreamCodec for PotionsPredicate {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        write_optional_set(self.potions.as_ref(), out, registry, "minecraft:potion")?;
        self.effects.is_some().write(out, registry)?;
        if let Some(effects) = &self.effects {
            out.nbt(&predicate_to_nbt(effects.value(), 0)?)?;
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let potions = read_optional_set(input, registry, "minecraft:potion")?;
        let effects = if bool::read(input, registry)? {
            Some(PotionEffectsPredicate::try_from(predicate_from_nbt(
                &input.nbt()?,
                0,
            )?)?)
        } else {
            None
        };
        Ok(Self { potions, effects })
    }
}

fn predicate_to_nbt(value: &Value, depth: usize) -> Result<Tag> {
    if depth >= 64 {
        return Err(CodecError("potion predicate exceeds depth limit"));
    }
    Ok(match value {
        Value::Bool(value) => Tag::Byte(i8::from(*value)),
        Value::Number(value) => Tag::Int(
            value
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or(CodecError("invalid potion predicate number"))?,
        ),
        Value::Object(value) => Tag::Compound(
            value
                .iter()
                .map(|(key, value)| Ok((key.as_str(), predicate_to_nbt(value, depth + 1)?)))
                .collect::<Result<_>>()?,
        ),
        Value::Array(value) => Tag::List(
            value
                .iter()
                .map(|value| predicate_to_nbt(value, depth + 1))
                .collect::<Result<_>>()?,
        ),
        _ => return Err(CodecError("invalid potion predicate tag")),
    })
}
fn predicate_from_nbt(tag: &Tag, depth: usize) -> Result<Value> {
    if depth >= 64 {
        return Err(CodecError("potion predicate exceeds depth limit"));
    }
    Ok(match tag {
        Tag::Byte(value) => serde_json::json!(value),
        Tag::Short(value) => serde_json::json!(value),
        Tag::Int(value) => serde_json::json!(value),
        Tag::Long(value) => serde_json::json!(value),
        Tag::Compound(value) => Value::Object(
            value
                .iter()
                .map(|(key, value)| {
                    let key = key.to_string_lossy();
                    let value = match (key.as_str(), value) {
                        ("ambient" | "visible", Tag::Byte(flag)) => Value::Bool(*flag != 0),
                        _ => predicate_from_nbt(value, depth + 1)?,
                    };
                    Ok((key, value))
                })
                .collect::<Result<_>>()?,
        ),
        Tag::List(value) => Value::Array(
            value
                .iter()
                .map(|value| predicate_from_nbt(value, depth + 1))
                .collect::<Result<_>>()?,
        ),
        _ => return Err(CodecError("invalid potion predicate tag")),
    })
}
