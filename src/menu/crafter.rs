//! CrafterMenu presents a 3x3 machine, the standard player inventory and
//! finally a preview at 45. Only the nine inputs are real container slots.
use super::*;
use crate::chunk::Crafter;
use crate::crafting::RecipeBook;
use crate::nbt::{Compound, Tag};

#[derive(Clone, Debug)]
pub(super) struct Screen {
    pub(super) disabled: [bool; 9],
    triggered: bool,
    pub(super) result: Option<Item>,
}

impl Menu {
    pub(crate) fn is_crafter(&self) -> bool {
        self.crafter.is_some()
    }

    pub(crate) fn crafter(
        id: u8,
        state: Crafter,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
        maps: Option<std::sync::Arc<crate::maps::MapStore>>,
    ) -> io::Result<Self> {
        if id == 0 {
            return Err(invalid("crafter requires a container id"));
        }
        let mut menu = Self {
            id,
            top: state.slots.into(),
            maps,
            crafter: Some(Box::new(Screen {
                disabled: state.disabled,
                triggered: state.triggered,
                result: None,
            })),
            ..Self::inventory()
        };
        menu.crafter_result(recipes, registry)?;
        Ok(menu)
    }

    pub(super) fn crafter_result(
        &mut self,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        self.crafter.as_mut().unwrap().result = match recipes {
            Some(book) => book
                .preview(&self.top, registry, self.maps.as_deref())?
                .map(|c| c.result),
            None => None,
        };
        Ok(())
    }

    pub(crate) fn open_crafter_packet(&self, registry: &RegistrySnapshot) -> io::Result<Vec<u8>> {
        let mut title = Compound::new();
        title.insert("translate", Tag::String("container.crafter".into()));
        self.open_with_title(Tag::Compound(title), registry)
    }

    pub(crate) fn sync_crafter(
        &mut self,
        state: Crafter,
        recipes: Option<&RecipeBook>,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<usize>> {
        let screen = self
            .crafter
            .as_mut()
            .ok_or_else(|| invalid("expected crafter"))?;
        screen.triggered = state.triggered;
        screen.disabled = state.disabled;
        let mut changed = Vec::new();
        for (i, slot) in state.slots.into_iter().enumerate() {
            if self.top[i] != slot {
                self.top[i] = slot;
                changed.push(i);
            }
        }
        if !changed.is_empty() {
            let old = screen.result.clone();
            self.crafter_result(recipes, registry)?;
            if self.crafter.as_ref().unwrap().result != old {
                changed.push(45);
            }
        }
        Ok(changed)
    }

    pub(crate) fn crafter_data(&self) -> [bool; 10] {
        let screen = self.crafter.as_ref().expect("crafter menu");
        std::array::from_fn(|i| {
            if i == 9 {
                screen.triggered
            } else {
                screen.disabled[i]
            }
        })
    }
}
