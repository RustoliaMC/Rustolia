use super::super::{
    crafting::{Ingredient, RecipeBookCategory, display::*},
    equipment::trim::TrimPattern,
};
use super::components::{read_holder, write_holder};
use super::*;

impl StreamCodec for SlotDisplay {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.nested(|out| {
            out.var_int(self.stream_id());
            match self {
                Self::Empty | Self::AnyFuel => Ok(()),
                Self::WithAnyPotion { contents } => contents.write(out, registry),
                Self::OnlyWithComponent {
                    contents,
                    component,
                } => {
                    contents.write(out, registry)?;
                    key_write(out, registry, "minecraft:data_component_type", component)
                }
                Self::Item { item } => key_write(out, registry, "minecraft:item", item),
                Self::ItemStack { item } => item.write(out, registry),
                Self::Tag { tag } => set_write(tag, out, registry, "minecraft:item"),
                Self::Dyed { dye, target } => {
                    dye.write(out, registry)?;
                    target.write(out, registry)
                }
                Self::SmithingTrim {
                    base,
                    material,
                    pattern,
                } => {
                    base.write(out, registry)?;
                    material.write(out, registry)?;
                    write_holder(pattern, out, registry, "minecraft:trim_pattern")
                }
                Self::WithRemainder { input, remainder } => {
                    input.write(out, registry)?;
                    remainder.write(out, registry)
                }
                Self::Composite { contents } => contents.write(out, registry),
            }
        })
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        input.nested(|input| {
            let id = input.var_int()?;
            let slot = |input: &mut Reader<'_>| Self::read(input, registry).map(Box::new);
            Ok(match id {
                0 => Self::Empty,
                1 => Self::AnyFuel,
                2 => Self::WithAnyPotion {
                    contents: slot(input)?,
                },
                3 => Self::OnlyWithComponent {
                    contents: slot(input)?,
                    component: key_read(input, registry, "minecraft:data_component_type")?,
                },
                4 => Self::Item {
                    item: key_read(input, registry, "minecraft:item")?,
                },
                5 => Self::ItemStack {
                    item: ItemTemplate::read(input, registry)?,
                },
                6 => Self::Tag {
                    tag: set_read(input, registry, "minecraft:item")?,
                },
                7 => Self::Dyed {
                    dye: slot(input)?,
                    target: slot(input)?,
                },
                8 => Self::SmithingTrim {
                    base: slot(input)?,
                    material: slot(input)?,
                    pattern: read_holder::<TrimPattern>(input, registry, "minecraft:trim_pattern")?,
                },
                9 => Self::WithRemainder {
                    input: slot(input)?,
                    remainder: slot(input)?,
                },
                10 => Self::Composite {
                    contents: Vec::read(input, registry)?,
                },
                _ => return Err(CodecError("unknown slot display type")),
            })
        })
    }
}

record!(ShapelessCraftingRecipeDisplay {
    ingredients,
    result,
    crafting_station
});
record!(ShapedCraftingRecipeDisplay {
    width,
    height,
    ingredients,
    result,
    crafting_station
});

impl StreamCodec for RecipeDisplay {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.var_int(self.stream_id());
        match self {
            Self::CraftingShapeless(recipe) => recipe.write(out, registry),
            Self::CraftingShaped(recipe) => recipe.write(out, registry),
            Self::Furnace {
                ingredient,
                fuel,
                result,
                crafting_station,
                duration,
                experience,
            } => {
                for slot in [ingredient, fuel, result, crafting_station] {
                    slot.write(out, registry)?;
                }
                duration.write(out, registry)?;
                experience.write(out, registry)
            }
            Self::Stonecutter {
                input,
                result,
                crafting_station,
            } => {
                for slot in [input, result, crafting_station] {
                    slot.write(out, registry)?;
                }
                Ok(())
            }
            Self::Smithing {
                template,
                base,
                addition,
                result,
                crafting_station,
            } => {
                for slot in [template, base, addition, result, crafting_station] {
                    slot.write(out, registry)?;
                }
                Ok(())
            }
        }
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let id = input.var_int()?;
        let slot = |input: &mut Reader<'_>| SlotDisplay::read(input, registry);
        Ok(match id {
            0 => Self::CraftingShapeless(ShapelessCraftingRecipeDisplay::read(input, registry)?),
            1 => Self::CraftingShaped(ShapedCraftingRecipeDisplay::read(input, registry)?),
            2 => Self::Furnace {
                ingredient: slot(input)?,
                fuel: slot(input)?,
                result: slot(input)?,
                crafting_station: slot(input)?,
                duration: i32::read(input, registry)?,
                experience: f32::read(input, registry)?,
            },
            3 => Self::Stonecutter {
                input: slot(input)?,
                result: slot(input)?,
                crafting_station: slot(input)?,
            },
            4 => Self::Smithing {
                template: slot(input)?,
                base: slot(input)?,
                addition: slot(input)?,
                result: slot(input)?,
                crafting_station: slot(input)?,
            },
            _ => return Err(CodecError("unknown recipe display type")),
        })
    }
}
impl StreamCodec for RecipeBookCategory {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.var_int(*self as i32);
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Self::from_id(input.var_int()?).ok_or(CodecError("unknown recipe book category"))
    }
}
impl StreamCodec for RecipeDisplayId {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.0.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        i32::read(input, registry).map(Self)
    }
}
impl StreamCodec for RecipeDisplayEntry {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.id.write(out, registry)?;
        self.display.write(out, registry)?;
        out.var_int(self.group.map_or(0, |group| group.wrapping_add(1)));
        self.category.write(out, registry)?;
        self.crafting_requirements.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let id = RecipeDisplayId::read(input, registry)?;
        let display = RecipeDisplay::read(input, registry)?;
        let group = input.var_int()?;
        Ok(Self {
            id,
            display,
            group: (group != 0).then_some(group.wrapping_sub(1)),
            category: RecipeBookCategory::read(input, registry)?,
            crafting_requirements: Option::<Vec<Ingredient>>::read(input, registry)?,
        })
    }
}
