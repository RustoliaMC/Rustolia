use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use super::{Item, ItemId};

/// Component values use their registry codec's JSON representation.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct ComponentPatch(BTreeMap<Cow<'static, str>, Option<Cow<'static, str>>>);

fn component_key(key: &str) -> &str {
    key.strip_prefix("minecraft:").unwrap_or(key)
}

impl ComponentPatch {
    pub(crate) fn from_fields(fields: impl IntoIterator<Item = &'static str>) -> Self {
        Self(
            fields
                .into_iter()
                .map(|field| match field.split_once('=') {
                    Some((key, value)) => (Cow::Borrowed(key), Some(Cow::Borrowed(value))),
                    None => (Cow::Borrowed(field), None),
                })
                .collect(),
        )
    }

    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub fn set(&mut self, key: &str, value: impl Into<Cow<'static, str>>) {
        self.0
            .insert(Cow::Owned(component_key(key).into()), Some(value.into()));
    }

    pub fn remove(&mut self, key: &str) {
        self.0.insert(Cow::Owned(component_key(key).into()), None);
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.0
            .iter()
            .map(|(key, value)| (key.as_ref(), value.as_deref()))
    }

    pub fn apply(&mut self, additional: &Self) {
        self.0.extend(additional.0.clone());
    }
}

pub trait ItemInstance {
    fn item_id(&self) -> ItemId;
    fn count(&self) -> u32;
    fn patch(&self) -> &ComponentPatch;

    fn item(&self) -> &'static Item {
        self.item_id().item()
    }

    fn component(&self, key: &str) -> Option<&str> {
        match self.patch().0.get(component_key(key)) {
            Some(value) => value.as_deref(),
            None => self.item().component(key),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ItemStack {
    item: ItemId,
    count: u32,
    patch: ComponentPatch,
}

impl ItemInstance for ItemStack {
    fn item_id(&self) -> ItemId {
        self.item
    }

    fn count(&self) -> u32 {
        self.count
    }

    fn patch(&self) -> &ComponentPatch {
        &self.patch
    }
}

impl ItemStack {
    pub const EMPTY: Self = Self {
        item: ItemId::AIR,
        count: 0,
        patch: ComponentPatch::new(),
    };

    pub fn new(item: ItemId, count: u32) -> Self {
        Self::with_patch(item, count, ComponentPatch::new())
    }

    pub fn with_patch(item: ItemId, count: u32, patch: ComponentPatch) -> Self {
        if count == 0 || item == ItemId::AIR {
            Self::EMPTY
        } else {
            Self { item, count, patch }
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn patch_mut(&mut self) -> &mut ComponentPatch {
        &mut self.patch
    }

    pub fn copy_with_count(&self, count: u32) -> Self {
        Self::with_patch(self.item, count, self.patch.clone())
    }

    pub fn split(&mut self, count: u32) -> Self {
        let count = count.min(self.count);
        let removed = self.copy_with_count(count);
        self.count -= count;
        if self.count == 0 {
            *self = Self::EMPTY;
        }
        removed
    }

    pub fn max_stack_size(&self) -> u32 {
        self.component("max_stack_size")
            .and_then(|value| value.parse().ok())
            .unwrap_or(1)
    }

    pub fn max_damage(&self) -> u32 {
        self.component("max_damage")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    }

    pub fn damage(&self) -> u32 {
        self.component("damage")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    }

    pub fn bar_width(&self) -> u8 {
        let max = self.max_damage();
        if max == 0 {
            return 0;
        }
        let width = f32::from(Item::MAX_BAR_WIDTH);
        (width - self.damage() as f32 * width / max as f32)
            .round()
            .clamp(0.0, width) as u8
    }

    pub fn is_simple_for_crafting(&self) -> bool {
        !self.is_empty()
            && self.component("custom_name").is_none()
            && self.damage() == 0
            && self
                .component("enchantments")
                .is_none_or(|value| value == "{}")
    }

    fn changes(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.patch.0.iter().filter_map(|(key, value)| {
            let value = value.as_deref();
            (self.item().component(key) != value).then_some((key.as_ref(), value))
        })
    }

    pub fn same_item_and_components(&self, other: &Self) -> bool {
        self.item == other.item && self.changes().eq(other.changes())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemStackTemplate(ItemStack);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateError {
    Empty,
    CountOutsideCodecRange,
}

impl ItemStackTemplate {
    pub fn new(item: ItemId, count: u32, patch: ComponentPatch) -> Result<Self, TemplateError> {
        let stack = ItemStack::with_patch(item, count, patch);
        Self::from_stack(&stack)
    }

    pub fn from_encoded(
        item: ItemId,
        count: u32,
        patch: ComponentPatch,
    ) -> Result<Self, TemplateError> {
        if !(1..=99).contains(&count) {
            return Err(TemplateError::CountOutsideCodecRange);
        }
        Self::new(item, count, patch)
    }

    pub fn from_stack(stack: &ItemStack) -> Result<Self, TemplateError> {
        if stack.is_empty() {
            return Err(TemplateError::Empty);
        }
        Ok(Self(stack.clone()))
    }

    pub fn with_count(&self, count: u32) -> Result<Self, TemplateError> {
        Self::new(self.item_id(), count, self.patch().clone())
    }

    pub fn create(&self) -> ItemStack {
        self.apply(self.count(), &ComponentPatch::new())
    }

    pub fn apply(&self, count: u32, additional: &ComponentPatch) -> ItemStack {
        let mut patch = additional.clone();
        patch.apply(self.patch());
        let stack = ItemStack::with_patch(self.item_id(), count, patch);
        let max = stack.max_stack_size();
        if max == 0
            || max > u32::from(Item::ABSOLUTE_MAX_STACK_SIZE)
            || count > max
            || (max > 1 && stack.max_damage() > 0)
        {
            ItemStack::EMPTY
        } else {
            stack
        }
    }
}

impl ItemInstance for ItemStackTemplate {
    fn item_id(&self) -> ItemId {
        self.0.item_id()
    }

    fn count(&self) -> u32 {
        self.0.count()
    }

    fn patch(&self) -> &ComponentPatch {
        self.0.patch()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ItemStackLinkedSet {
    entries: Vec<ItemStack>,
    keys: HashSet<(ItemId, ComponentPatch)>,
}

impl ItemStackLinkedSet {
    fn key(stack: &ItemStack) -> (ItemId, ComponentPatch) {
        let entries = stack
            .changes()
            .map(|(key, value)| {
                (
                    Cow::Owned(key.into()),
                    value.map(|value| Cow::Owned(value.into())),
                )
            })
            .collect();
        (stack.item_id(), ComponentPatch(entries))
    }

    pub fn insert(&mut self, stack: ItemStack) -> bool {
        if !self.keys.insert(Self::key(&stack)) {
            return false;
        }
        self.entries.push(stack);
        true
    }

    pub fn contains(&self, stack: &ItemStack) -> bool {
        self.keys.contains(&Self::key(stack))
    }

    pub fn as_slice(&self) -> &[ItemStack] {
        &self.entries
    }
}

pub trait ItemProvider {
    fn peek(&mut self) -> Option<&ItemStack>;
    fn next(&mut self) -> Option<ItemStack>;
    fn restart(&mut self);
    fn find_next(&mut self, predicate: &mut dyn FnMut(&ItemStack) -> bool) -> bool;

    fn has_next(&mut self) -> bool {
        self.peek().is_some()
    }

    fn find_next_non_empty(&mut self) -> bool {
        self.find_next(&mut |stack| !stack.is_empty())
    }
}

#[derive(Clone, Debug)]
pub struct ArrayItemProvider {
    items: Vec<ItemStack>,
    position: usize,
    cyclic: bool,
}

impl ArrayItemProvider {
    pub fn new(items: Vec<ItemStack>) -> Self {
        Self {
            items,
            position: 0,
            cyclic: false,
        }
    }

    pub fn cycle(items: Vec<ItemStack>) -> Self {
        Self {
            cyclic: true,
            ..Self::new(items)
        }
    }

    pub fn or_else_provide(self, fallback: ItemStack) -> FallbackItemProvider<Self> {
        FallbackItemProvider::new(self, fallback)
    }
}

impl ItemProvider for ArrayItemProvider {
    fn peek(&mut self) -> Option<&ItemStack> {
        self.items.get(self.position)
    }

    fn next(&mut self) -> Option<ItemStack> {
        let stack = self.peek()?.clone();
        self.position += 1;
        if self.cyclic && self.position == self.items.len() {
            self.position = 0;
        }
        Some(stack)
    }

    fn restart(&mut self) {
        self.position = 0;
    }

    fn find_next(&mut self, predicate: &mut dyn FnMut(&ItemStack) -> bool) -> bool {
        let remaining = self.items.iter().enumerate().skip(self.position);
        let wrap = self
            .items
            .iter()
            .enumerate()
            .take(if self.cyclic { self.position } else { 0 });
        if let Some((position, _)) = remaining.chain(wrap).find(|(_, stack)| predicate(stack)) {
            self.position = position;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug)]
pub struct FallbackItemProvider<P> {
    primary: P,
    fallback: ItemStack,
    using_fallback: bool,
}

impl<P> FallbackItemProvider<P> {
    pub fn new(primary: P, fallback: ItemStack) -> Self {
        Self {
            primary,
            fallback,
            using_fallback: false,
        }
    }
}

impl<P: ItemProvider> ItemProvider for FallbackItemProvider<P> {
    fn peek(&mut self) -> Option<&ItemStack> {
        if !self.using_fallback {
            if let Some(next) = self.primary.peek() {
                return Some(next);
            }
            self.using_fallback = true;
        }
        Some(&self.fallback)
    }

    fn next(&mut self) -> Option<ItemStack> {
        if !self.using_fallback {
            if let Some(next) = self.primary.next() {
                return Some(next);
            }
            self.using_fallback = true;
        }
        Some(self.fallback.clone())
    }

    fn restart(&mut self) {
        self.primary.restart();
        self.using_fallback = false;
    }

    fn find_next(&mut self, predicate: &mut dyn FnMut(&ItemStack) -> bool) -> bool {
        if !self.using_fallback && self.primary.find_next(predicate) {
            return true;
        }
        if predicate(&self.fallback) {
            self.using_fallback = true;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BlockPredicate {
    pub blocks: Option<Vec<String>>,
    pub properties: BTreeMap<String, String>,
    pub entity_data: Option<BTreeMap<String, String>>,
}

pub struct BlockInWorld<'a> {
    pub block: &'a str,
    pub properties: &'a BTreeMap<String, String>,
    pub entity_data: Option<&'a BTreeMap<String, String>>,
}

impl BlockPredicate {
    pub fn matches(&self, block: &BlockInWorld<'_>) -> bool {
        self.blocks
            .as_ref()
            .is_none_or(|blocks| blocks.iter().any(|id| id == block.block))
            && self
                .properties
                .iter()
                .all(|(key, value)| block.properties.get(key) == Some(value))
            && self.entity_data.as_ref().is_none_or(|expected| {
                block.entity_data.is_some_and(|actual| {
                    expected
                        .iter()
                        .all(|(key, value)| actual.get(key) == Some(value))
                })
            })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdventureModePredicate {
    predicates: Vec<BlockPredicate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdventureTooltip<'a> {
    Unknown,
    Blocks(Vec<&'a str>),
}

impl AdventureModePredicate {
    pub const CAN_BREAK_HEADER: &str = "item.canBreak";
    pub const CAN_PLACE_HEADER: &str = "item.canPlace";
    pub const UNKNOWN_USE: &str = "item.canUse.unknown";

    pub fn new(predicates: Vec<BlockPredicate>) -> Option<Self> {
        (!predicates.is_empty()).then_some(Self { predicates })
    }

    pub fn test(&self, block: &BlockInWorld<'_>) -> bool {
        self.predicates
            .iter()
            .any(|predicate| predicate.matches(block))
    }

    pub fn tooltip(&self) -> AdventureTooltip<'_> {
        let mut seen = HashSet::new();
        let mut contents = Vec::new();
        for predicate in &self.predicates {
            let Some(blocks) = &predicate.blocks else {
                return AdventureTooltip::Unknown;
            };
            contents.extend(
                blocks
                    .iter()
                    .map(String::as_str)
                    .filter(|block| seen.insert(*block)),
            );
        }
        AdventureTooltip::Blocks(contents)
    }
}

/// Find a field in a component codec object, keeping its raw JSON value.
/// Nested objects, arrays, and escaped strings are scanned as single values.
pub(crate) fn object_field<'a>(object: &'a str, key: &str) -> Option<&'a str> {
    fn end_value(value: &str) -> Option<usize> {
        let mut nesting = 0_usize;
        let mut quoted = false;
        let mut escaped = false;
        for (index, byte) in value.bytes().enumerate() {
            if quoted {
                match byte {
                    _ if escaped => escaped = false,
                    b'\\' => escaped = true,
                    b'"' => quoted = false,
                    _ => {}
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'[' | b'{' => nesting += 1,
                b',' | b'}' if nesting == 0 => return Some(index),
                b']' | b'}' => nesting = nesting.checked_sub(1)?,
                _ => {}
            }
        }
        None
    }

    let mut remaining = object.trim_start().strip_prefix('{')?.trim_start();
    while let Some(field) = remaining.strip_prefix('"') {
        // Component codec field names are ASCII identifiers.
        let (name, after) = field.split_once('"')?;
        let value = after.trim_start().strip_prefix(':')?.trim_start();
        let end = end_value(value)?;
        if name == key {
            return Some(value[..end].trim_end());
        }
        remaining = value[end..].strip_prefix(',')?.trim_start();
    }
    None
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BaseItemUse {
    Consume,
    SwapEquipment,
    StartBlocking,
    StartKineticWeapon,
    Pass,
}

impl ItemStack {
    pub fn base_use(&self) -> BaseItemUse {
        if self.component("consumable").is_some() {
            BaseItemUse::Consume
        } else if self
            .component("equippable")
            .is_some_and(|value| object_field(value, "swappable") != Some("false"))
        {
            BaseItemUse::SwapEquipment
        } else if self.component("blocks_attacks").is_some() {
            BaseItemUse::StartBlocking
        } else if self.component("kinetic_weapon").is_some() {
            BaseItemUse::StartKineticWeapon
        } else {
            BaseItemUse::Pass
        }
    }

    pub fn use_duration(&self) -> i32 {
        match self.item().behavior {
            "BowItem" | "CrossbowItem" => return Item::USE_DURATION,
            "EnderEyeItem" => return 0,
            _ => {}
        }
        if let Some(consumable) = self.component("consumable") {
            let seconds = object_field(consumable, "consume_seconds")
                .and_then(|seconds| seconds.parse::<f32>().ok())
                .unwrap_or(1.6);
            (seconds * 20.0).max(0.0) as i32
        } else if self.component("blocks_attacks").is_some()
            || self.component("kinetic_weapon").is_some()
        {
            Item::USE_DURATION
        } else {
            0
        }
    }

    pub fn use_animation(&self) -> &str {
        match self.item().behavior {
            "BowItem" => "bow",
            "CrossbowItem" => "crossbow",
            _ => {
                if let Some(consumable) = self.component("consumable") {
                    object_field(consumable, "animation")
                        .map_or("eat", |animation| animation.trim_matches('"'))
                } else if self.component("blocks_attacks").is_some() {
                    "block"
                } else if self.component("kinetic_weapon").is_some() {
                    "spear"
                } else {
                    "none"
                }
            }
        }
    }

    pub fn can_destroy_block(&self, creative: bool) -> bool {
        self.item_id() != ItemId::DEBUG_STICK
            && (!creative
                || self.component("tool").is_none_or(|tool| {
                    object_field(tool, "can_destroy_blocks_in_creative") != Some("false")
                }))
    }

    pub fn is_foil(&self) -> bool {
        match self.component("enchantment_glint_override") {
            Some("true") => true,
            Some("false") => false,
            _ => {
                self.component("enchantments")
                    .is_some_and(|value| value != "{}")
                    || (self.item_id() == ItemId::COMPASS
                        && self.component("lodestone_tracker").is_some())
            }
        }
    }
}
