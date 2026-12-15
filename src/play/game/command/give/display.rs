//! ItemStack.getDisplayName builds the hover item from the exact prototype.
//! Use only the trusted translation tree from the registry, or a plain
//! custom name. The console receives the corresponding English text.
use super::{Item, RegistrySnapshot, team};
use crate::nbt::{Compound, Tag};

pub(in crate::play::game::command) fn description(
    registry: &RegistrySnapshot,
    item: Option<&Item>,
) -> Option<team::Arg> {
    let id = item.map_or("minecraft:air", |i| i.id.as_str());
    let (mut display, text) = registry.item_display(registry.id("minecraft:item", id)?)?;
    let mut label = text.to_owned();
    if let Some(stack) = item.filter(|i| i.has_components())
        && let Tag::Compound(root) = &mut display
    {
        let fields = stack.components();
        if let Some(Tag::Compound(hover)) = root.get_mut("hover_event") {
            hover.insert("components", Tag::Compound(fields.clone()));
        }
        if matches!(fields.get(crate::enchantments::ACTIVE), Some(Tag::Compound(levels)) if !levels.is_empty())
            && let Some(Tag::String(color)) = root.get_mut("color")
        {
            *color = if *color == "white" || *color == "yellow" {
                "aqua".into()
            } else {
                "light_purple".into()
            };
        }
        if let Some(Tag::List(names)) = root.get_mut("with")
            && let [Tag::Compound(name)] = names.as_mut_slice()
        {
            if let Some(custom) = stack.custom_name() {
                label = format!("[{custom}]");
                name.insert("italic", Tag::Byte(1));
                name.insert("extra", Tag::List(vec![Tag::String(custom.into())]));
            } else if let Some((key, en)) = potion(stack) {
                let mut translation = Compound::new();
                translation.insert("translate", Tag::String(key.into()));
                name.insert("extra", Tag::List(vec![Tag::Compound(translation)]));
                label = format!("[{en}]");
            }
        }
    }
    Some(team::Arg(display, label))
}

fn potion(stack: &Item) -> Option<(String, String)> {
    let id = stack.id.strip_prefix("minecraft:")?;
    let prefix = match id {
        "potion" => "",
        "splash_potion" => "Splash ",
        "lingering_potion" => "Lingering ",
        "tipped_arrow" => "Arrow",
        _ => return None,
    };
    let Tag::Compound(data) = stack.components().get(crate::brewing::CONTENTS)? else {
        return None;
    };
    let contents = crate::consumption::drink::Bottle::parse(data, None)?;
    let base = contents
        .base
        .as_deref()
        .and_then(|s| s.strip_prefix("minecraft:"))
        .unwrap_or("empty");
    if base == "empty" && contents.name.is_none() {
        return None;
    }
    let suffix = contents.name.as_deref().unwrap_or_else(|| {
        base.strip_prefix("long_")
            .or_else(|| base.strip_prefix("strong_"))
            .unwrap_or(base)
    });
    let key = format!("item.minecraft.{id}.effect.{suffix}");
    let arrow = id == "tipped_arrow";
    let text = match suffix {
        "water" if arrow => "Arrow of Splashing".into(),
        "water" => format!("{prefix}Water Bottle"),
        "awkward" | "thick" | "mundane" if arrow => "Tipped Arrow".into(),
        "awkward" => format!("Awkward {prefix}Potion"),
        "thick" => format!("Thick {prefix}Potion"),
        "mundane" => format!("Mundane {prefix}Potion"),
        suffix => {
            let noun = if arrow {
                "Arrow".to_owned()
            } else {
                format!("{prefix}Potion")
            };
            let effect = match suffix {
                "turtle_master" => "the Turtle Master".to_owned(),
                "infested" => "Infestation".to_owned(),
                "wind_charged" => "Wind Charging".to_owned(),
                standard if contents.name.is_none() => standard
                    .split('_')
                    .map(|part| {
                        let mut chars = part.chars();
                        let Some(first) = chars.next() else {
                            return String::new();
                        };
                        format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => return Some((key.clone(), key)),
            };
            format!("{noun} of {effect}")
        }
    };
    Some((key, text))
}
