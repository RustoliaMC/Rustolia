//! ServerRecipeBook.Packed stores resource keys, never the session's
//! RecipeDisplayId. Keep keys outside the native crafting subset intact.
use super::{Compound, PlayerData, Tag, child, child_mut};
use std::collections::BTreeSet;

// RecipeBookSettings.STREAM_CODEC order: crafting, furnace, blast furnace, smoker.
const FLAGS: [&str; 8] = [
    "isGuiOpen",
    "isFilteringCraftable",
    "isFurnaceGuiOpen",
    "isFurnaceFilteringCraftable",
    "isBlastingFurnaceGuiOpen",
    "isBlastingFurnaceFilteringCraftable",
    "isSmokerGuiOpen",
    "isSmokerFilteringCraftable",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RecipeBookState {
    pub settings: [bool; 8],
    pub known: BTreeSet<String>,
    pub highlight: BTreeSet<String>,
}

fn entries(fields: &Compound, key: &str) -> Option<BTreeSet<String>> {
    let Some(values) = fields.get(key) else {
        return Some(BTreeSet::new());
    };
    let Tag::List(values) = values else {
        return None;
    };
    values
        .iter()
        .map(|value| {
            let Tag::String(key) = value else { return None };
            let name = String::from_utf16(key.as_utf16()).ok()?;
            Some(if name.contains(':') {
                name
            } else {
                format!("minecraft:{name}")
            })
        })
        .collect()
}

impl PlayerData {
    // An unsupported record is opaque. Keep the rest of the profile
    // usable and do not overwrite this record during autosave.
    pub(crate) fn recipe_book(&self) -> Option<RecipeBookState> {
        let Some(fields) = child(&self.root, "recipeBook").ok()? else {
            return Some(RecipeBookState::default());
        };
        let mut settings = [false; 8];
        for (enabled, key) in settings.iter_mut().zip(FLAGS) {
            *enabled = match fields.get(key) {
                None => false,
                Some(Tag::Byte(n)) => *n != 0,
                Some(Tag::Short(n)) => *n != 0,
                Some(Tag::Int(n)) => *n != 0,
                Some(Tag::Long(n)) => *n != 0,
                Some(Tag::Float(n)) => f32::from_bits(*n) != 0.,
                Some(Tag::Double(n)) => f64::from_bits(*n) != 0.,
                _ => return None,
            };
        }
        Some(RecipeBookState {
            settings,
            known: entries(fields, "recipes")?,
            highlight: entries(fields, "toBeDisplayed")?,
        })
    }

    pub(crate) fn set_recipe_book(&mut self, state: &RecipeBookState) {
        let fields = child_mut(&mut self.root, "recipeBook");
        for (enabled, key) in state.settings.into_iter().zip(FLAGS) {
            if enabled {
                fields.insert(key, Tag::Byte(1));
            } else {
                fields.remove(key);
            }
        }
        for (key, entries) in [
            ("recipes", &state.known),
            ("toBeDisplayed", &state.highlight),
        ] {
            let names = entries
                .iter()
                .map(|s| Tag::String(s.as_str().into()))
                .collect();
            fields.insert(key, Tag::List(names));
        }
    }
}

#[test]
fn setting_recipe_book_retains_other_recipe_types_and_profile_extensions() {
    let id = [3; 16];
    let mut data = PlayerData::new_creative("Alex", id, Default::default()).unwrap();
    let fields = child_mut(&mut data.root, "recipeBook");
    fields.insert(
        "recipes",
        Tag::List(vec![Tag::String("minecraft:charcoal".into())]),
    );
    fields.insert("extension", Tag::Int(7));
    let mut state = data.recipe_book().unwrap();
    assert!(state.known.contains("minecraft:charcoal"));
    state.settings[4] = true;
    state.highlight.insert("minecraft:oak_planks".into());
    state.known.insert("minecraft:oak_planks".into());
    data.set_recipe_book(&state);
    let mut saved = PlayerData::from_nbt(data.into_nbt(), id).unwrap();
    assert_eq!(saved.recipe_book(), Some(state));
    let fields = child_mut(&mut saved.root, "recipeBook");
    assert_eq!(fields.get("extension"), Some(&Tag::Int(7)));
    assert_eq!(fields.get("isBlastingFurnaceGuiOpen"), Some(&Tag::Byte(1)));
    assert_eq!(fields.get("isGuiOpen"), None);
    fields.insert("recipes", Tag::List(vec![Tag::Int(123)]));
    assert_eq!(saved.recipe_book(), None);
}
