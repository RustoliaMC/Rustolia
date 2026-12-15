use std::collections::HashSet;
use std::sync::OnceLock;

use super::{ComponentPatch, ItemId, ItemInstance, ItemStack, ItemStackLinkedSet};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TabRow {
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabType {
    Category,
    Inventory,
    Hotbar,
    Search,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabVisibility {
    ParentAndSearch,
    ParentOnly,
    SearchOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreativeTabError {
    StackSize,
    DuplicateStack,
    SpecialTabContents,
    DuplicatePosition,
}

#[derive(Clone, Debug)]
pub struct CreativeModeTab {
    pub id: &'static str,
    pub row: TabRow,
    pub column: u8,
    pub title: &'static str,
    pub icon: ItemId,
    pub kind: TabType,
    pub aligned_right: bool,
    pub show_title: bool,
    pub can_scroll: bool,
    pub background: &'static str,
    display: ItemStackLinkedSet,
    search: ItemStackLinkedSet,
}

impl CreativeModeTab {
    pub fn category(
        id: &'static str,
        row: TabRow,
        column: u8,
        title: &'static str,
        icon: ItemId,
    ) -> Self {
        Self {
            id,
            row,
            column,
            title,
            icon,
            kind: TabType::Category,
            aligned_right: false,
            show_title: true,
            can_scroll: true,
            background: "items",
            display: ItemStackLinkedSet::default(),
            search: ItemStackLinkedSet::default(),
        }
    }

    pub fn texture_location(&self) -> String {
        format!(
            "minecraft:textures/gui/container/creative_inventory/tab_{}.png",
            self.background
        )
    }

    pub fn add(
        &mut self,
        stack: ItemStack,
        visibility: TabVisibility,
        enabled: impl FnMut(&str) -> bool,
    ) -> Result<(), CreativeTabError> {
        if matches!(self.kind, TabType::Hotbar | TabType::Inventory) {
            return Err(CreativeTabError::SpecialTabContents);
        }
        if stack.count() != 1 {
            return Err(CreativeTabError::StackSize);
        }
        if visibility != TabVisibility::SearchOnly && self.display.contains(&stack) {
            return Err(CreativeTabError::DuplicateStack);
        }
        if stack.item().is_enabled(enabled) {
            if visibility != TabVisibility::SearchOnly {
                self.display.insert(stack.clone());
            }
            if visibility != TabVisibility::ParentOnly {
                self.search.insert(stack);
            }
        }
        Ok(())
    }

    pub fn should_display(&self) -> bool {
        self.kind != TabType::Category || !self.display_items().is_empty()
    }

    pub fn display_items(&self) -> &[ItemStack] {
        self.display.as_slice()
    }

    pub fn search_items(&self) -> &[ItemStack] {
        self.search.as_slice()
    }

    pub fn contains(&self, stack: &ItemStack) -> bool {
        self.search.contains(stack)
    }
}

#[derive(Clone, Debug)]
pub struct CreativeModeTabs {
    tabs: Vec<CreativeModeTab>,
}

impl CreativeModeTabs {
    pub fn vanilla(has_permissions: bool) -> &'static Self {
        static REGULAR: OnceLock<CreativeModeTabs> = OnceLock::new();
        static OPERATOR: OnceLock<CreativeModeTabs> = OnceLock::new();
        if has_permissions { &OPERATOR } else { &REGULAR }
            .get_or_init(|| Self::load(has_permissions))
    }

    pub fn from_tabs(tabs: Vec<CreativeModeTab>) -> Result<Self, CreativeTabError> {
        let mut positions = HashSet::new();
        for tab in &tabs {
            if !positions.insert((tab.row, tab.column)) {
                return Err(CreativeTabError::DuplicatePosition);
            }
            if matches!(tab.kind, TabType::Hotbar | TabType::Inventory)
                && !tab.display_items().is_empty()
            {
                return Err(CreativeTabError::SpecialTabContents);
            }
        }
        let mut tabs = Self { tabs };
        tabs.rebuild_search();
        Ok(tabs)
    }

    pub fn all_tabs(&self) -> &[CreativeModeTab] {
        &self.tabs
    }

    pub fn tabs(&self) -> impl Iterator<Item = &CreativeModeTab> {
        self.tabs.iter().filter(|tab| tab.should_display())
    }

    pub fn by_name(&self, key: &str) -> Option<&CreativeModeTab> {
        let key = key.strip_prefix("minecraft:").unwrap_or(key);
        self.tabs.iter().find(|tab| tab.id == key)
    }

    pub fn default_tab(&self) -> Option<&CreativeModeTab> {
        self.by_name("building_blocks")
    }

    pub fn search_tab(&self) -> Option<&CreativeModeTab> {
        self.by_name("search")
    }

    pub fn rebuild_search(&mut self) {
        let mut contents = ItemStackLinkedSet::default();
        for tab in self.tabs.iter().filter(|tab| tab.kind != TabType::Search) {
            for stack in tab.search_items() {
                contents.insert(stack.clone());
            }
        }
        for tab in self
            .tabs
            .iter_mut()
            .filter(|tab| tab.kind == TabType::Search)
        {
            tab.display = contents.clone();
            tab.search = contents.clone();
        }
    }

    fn load(has_permissions: bool) -> Self {
        use ItemId as I;
        use TabRow::{Bottom, Top};

        let definitions = [
            (
                "building_blocks",
                Top,
                0,
                "itemGroup.buildingBlocks",
                I::BRICKS,
            ),
            (
                "colored_blocks",
                Top,
                1,
                "itemGroup.coloredBlocks",
                I::CYAN_WOOL,
            ),
            (
                "natural_blocks",
                Top,
                2,
                "itemGroup.natural",
                I::GRASS_BLOCK,
            ),
            (
                "functional_blocks",
                Top,
                3,
                "itemGroup.functional",
                I::OAK_SIGN,
            ),
            ("redstone_blocks", Top, 4, "itemGroup.redstone", I::REDSTONE),
            ("hotbar", Top, 5, "itemGroup.hotbar", I::BOOKSHELF),
            ("search", Top, 6, "itemGroup.search", I::COMPASS),
            (
                "tools_and_utilities",
                Bottom,
                0,
                "itemGroup.tools",
                I::DIAMOND_PICKAXE,
            ),
            ("combat", Bottom, 1, "itemGroup.combat", I::NETHERITE_SWORD),
            (
                "food_and_drinks",
                Bottom,
                2,
                "itemGroup.foodAndDrink",
                I::GOLDEN_APPLE,
            ),
            (
                "ingredients",
                Bottom,
                3,
                "itemGroup.ingredients",
                I::IRON_INGOT,
            ),
            (
                "spawn_eggs",
                Bottom,
                4,
                "itemGroup.spawnEggs",
                I::CREEPER_SPAWN_EGG,
            ),
            ("op_blocks", Bottom, 5, "itemGroup.op", I::COMMAND_BLOCK),
            ("inventory", Bottom, 6, "itemGroup.inventory", I::CHEST),
        ];
        let mut tabs = definitions.map(|(id, row, column, title, icon)| {
            let mut tab = CreativeModeTab::category(id, row, column, title, icon);
            tab.kind = match id {
                "hotbar" => TabType::Hotbar,
                "search" => TabType::Search,
                "inventory" => TabType::Inventory,
                _ => TabType::Category,
            };
            tab.aligned_right = tab.kind != TabType::Category || id == "op_blocks";
            if tab.kind == TabType::Inventory {
                tab.background = "inventory";
                tab.can_scroll = false;
                tab.show_title = false;
            } else if tab.kind == TabType::Search {
                tab.background = "item_search";
            }
            tab
        });

        for row in include_str!("creative.tsv").lines() {
            let mut fields = row.split('\t');
            let id = fields.next().expect("creative tab id");
            let display = fields.next() == Some("D");
            if id == "op_blocks" && !has_permissions {
                continue;
            }
            let item = fields
                .next()
                .and_then(|value| value.parse().ok())
                .and_then(ItemId::by_protocol_id)
                .expect("creative item id");
            let patch = ComponentPatch::from_fields(fields);

            let tab = tabs
                .iter_mut()
                .find(|tab| tab.id == id)
                .expect("registered creative tab");
            let stack = ItemStack::with_patch(item, 1, patch);
            if display {
                tab.display.insert(stack);
            } else {
                tab.search.insert(stack);
            }
        }

        Self::from_tabs(Vec::from(tabs)).expect("valid built-in creative tabs")
    }
}
