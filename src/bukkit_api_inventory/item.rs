//! Equipment, registry keys, item values and factory contracts.
use super::{InventoryError, InventoryResult, ItemMeta, MetaKind};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Key(String);

impl Key {
    pub fn new(value: impl AsRef<str>) -> InventoryResult<Self> {
        let (namespace, path) = value
            .as_ref()
            .split_once(':')
            .unwrap_or(("minecraft", value.as_ref()));
        let valid =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte);
        if namespace.is_empty()
            || path.is_empty()
            || !namespace.bytes().all(valid)
            || !path.bytes().all(|byte| valid(byte) || byte == b'/')
        {
            return Err(InventoryError::InvalidKey);
        }
        Ok(Self(format!("{namespace}:{path}")))
    }

    pub(super) fn minecraft(path: &'static str) -> Self {
        Self(format!("minecraft:{path}"))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum EquipmentSlot {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

impl EquipmentSlot {
    pub const ALL: [Self; 8] = [
        Self::Hand,
        Self::OffHand,
        Self::Feet,
        Self::Legs,
        Self::Chest,
        Self::Head,
        Self::Body,
        Self::Saddle,
    ];

    pub const fn group(self) -> EquipmentSlotGroup {
        match self {
            Self::Hand => EquipmentSlotGroup::MainHand,
            Self::OffHand => EquipmentSlotGroup::OffHand,
            Self::Feet => EquipmentSlotGroup::Feet,
            Self::Legs => EquipmentSlotGroup::Legs,
            Self::Chest => EquipmentSlotGroup::Chest,
            Self::Head => EquipmentSlotGroup::Head,
            Self::Body => EquipmentSlotGroup::Body,
            Self::Saddle => EquipmentSlotGroup::Saddle,
        }
    }

    pub const fn is_hand(self) -> bool {
        matches!(self, Self::Hand | Self::OffHand)
    }
    pub const fn is_armor(self) -> bool {
        matches!(
            self,
            Self::Feet | Self::Legs | Self::Chest | Self::Head | Self::Body
        )
    }
    pub const fn opposite_hand(self) -> Option<Self> {
        match self {
            Self::Hand => Some(Self::OffHand),
            Self::OffHand => Some(Self::Hand),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum EquipmentSlotGroup {
    Any,
    MainHand,
    OffHand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}

impl EquipmentSlotGroup {
    pub const ALL: [Self; 11] = [
        Self::Any,
        Self::MainHand,
        Self::OffHand,
        Self::Hand,
        Self::Feet,
        Self::Legs,
        Self::Chest,
        Self::Head,
        Self::Armor,
        Self::Body,
        Self::Saddle,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::MainHand => "mainhand",
            Self::OffHand => "offhand",
            Self::Hand => "hand",
            Self::Feet => "feet",
            Self::Legs => "legs",
            Self::Chest => "chest",
            Self::Head => "head",
            Self::Armor => "armor",
            Self::Body => "body",
            Self::Saddle => "saddle",
        }
    }
    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|group| group.name().eq_ignore_ascii_case(name))
    }
    pub const fn example(self) -> EquipmentSlot {
        match self {
            Self::Any | Self::MainHand | Self::Hand => EquipmentSlot::Hand,
            Self::OffHand => EquipmentSlot::OffHand,
            Self::Feet => EquipmentSlot::Feet,
            Self::Legs => EquipmentSlot::Legs,
            Self::Chest | Self::Armor => EquipmentSlot::Chest,
            Self::Head => EquipmentSlot::Head,
            Self::Body => EquipmentSlot::Body,
            Self::Saddle => EquipmentSlot::Saddle,
        }
    }
    pub fn test(self, slot: EquipmentSlot) -> bool {
        match self {
            Self::Any => true,
            Self::Hand => slot.is_hand(),
            Self::Armor => slot.is_armor(),
            _ => slot.group() == self,
        }
    }
}

impl fmt::Display for EquipmentSlotGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

macro_rules! named_enum {
    ($name:ident { $($variant:ident => $java:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn name(self) -> &'static str { match self { $(Self::$variant => $java),+ } }
        }
    };
}

named_enum!(ItemFlag {
    HideEnchants => "HIDE_ENCHANTS", HideAttributes => "HIDE_ATTRIBUTES",
    HideUnbreakable => "HIDE_UNBREAKABLE", HideDestroys => "HIDE_DESTROYS",
    HidePlacedOn => "HIDE_PLACED_ON", HideAdditionalTooltip => "HIDE_ADDITIONAL_TOOLTIP",
    HideDye => "HIDE_DYE", HideArmorTrim => "HIDE_ARMOR_TRIM",
    HideStoredEnchants => "HIDE_STORED_ENCHANTS",
});

impl ItemFlag {
    pub const fn hidden_components(self) -> &'static [&'static str] {
        match self {
            Self::HideEnchants => &["enchantments"],
            Self::HideAttributes => &["attribute_modifiers"],
            Self::HideUnbreakable => &["unbreakable"],
            Self::HideDestroys => &["can_break"],
            Self::HidePlacedOn => &["can_place_on"],
            Self::HideDye => &["dyed_color"],
            Self::HideArmorTrim => &["trim"],
            Self::HideStoredEnchants => &["stored_enchantments"],
            Self::HideAdditionalTooltip => &[
                "banner_patterns",
                "bees",
                "block_entity_data",
                "block_state",
                "bundle_contents",
                "charged_projectiles",
                "container",
                "container_loot",
                "firework_explosion",
                "fireworks",
                "instrument",
                "jukebox_playable",
                "map_id",
                "painting_variant",
                "pot_decorations",
                "potion_contents",
                "tropical_fish_pattern",
                "written_book_content",
            ],
        }
    }
}

named_enum!(CreativeCategory {
    BuildingBlocks => "itemGroup.buildingBlocks", Decorations => "itemGroup.decorations",
    Redstone => "itemGroup.redstone", Transportation => "itemGroup.transportation",
    Misc => "itemGroup.misc", Food => "itemGroup.food", Tools => "itemGroup.tools",
    Combat => "itemGroup.combat", Brewing => "itemGroup.brewing",
});

named_enum!(ItemRarity { Common => "COMMON", Uncommon => "UNCOMMON", Rare => "RARE", Epic => "EPIC" });

impl ItemRarity {
    pub const fn color(self) -> u32 {
        match self {
            Self::Common => 0xffffff,
            Self::Uncommon => 0xffff55,
            Self::Rare => 0x55ffff,
            Self::Epic => 0xff55ff,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Material(Key);

impl Material {
    pub fn new(key: impl AsRef<str>) -> InventoryResult<Self> {
        Key::new(key).map(Self)
    }
    pub fn air() -> Self {
        Self(Key("minecraft:air".into()))
    }
    pub fn key(&self) -> &Key {
        &self.0
    }
    pub fn is_air(&self) -> bool {
        matches!(
            self.0.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }
    pub fn is_item(&self) -> bool {
        self.definition().is_some()
    }
    pub fn is_block(&self) -> bool {
        let Some(path) = self.0.as_str().strip_prefix("minecraft:") else {
            return false;
        };
        BLOCKS.binary_search(&path).is_ok()
    }
    pub fn item_type(&self) -> Option<ItemType> {
        self.is_item().then(|| ItemType(self.clone()))
    }
    fn definition(&self) -> Option<&'static ItemDefinition> {
        let path = self.0.as_str().strip_prefix("minecraft:")?;
        Some(&ITEMS[ITEMS.binary_search_by_key(&path, |entry| entry.0).ok()?].1)
    }
}

include!("registry.rs");

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ItemType(Material);

impl ItemType {
    pub fn material(&self) -> &Material {
        &self.0
    }
    pub fn key(&self) -> &Key {
        self.0.key()
    }
    pub fn max_stack_size(&self) -> i32 {
        self.0
            .definition()
            .map_or(64, |definition| definition.max_stack)
    }
    pub fn meta_kind(&self) -> MetaKind {
        self.0
            .definition()
            .map_or(MetaKind::Item, |definition| definition.kind)
    }
    pub fn create_stack(&self, amount: i32) -> ItemStack {
        ItemStack::from_type(self.clone(), amount)
    }
    pub fn max_damage(&self) -> i32 {
        self.0
            .definition()
            .map_or(0, |definition| definition.max_damage)
    }
    pub fn rarity(&self) -> ItemRarity {
        self.0
            .definition()
            .map_or(ItemRarity::Common, |definition| definition.rarity)
    }
    pub fn translation_key(&self) -> &str {
        self.0
            .definition()
            .map_or(self.key().as_str(), |definition| definition.translation_key)
    }
    pub fn is_edible(&self) -> bool {
        self.0
            .definition()
            .is_some_and(|definition| definition.defaults & 1 != 0)
    }
    pub fn is_record(&self) -> bool {
        self.0
            .definition()
            .is_some_and(|definition| definition.defaults & 2 != 0)
    }
    pub fn creative_category(&self) -> CreativeCategory {
        CreativeCategory::BuildingBlocks
    }
    pub fn create_with_meta(
        &self,
        amount: i32,
        configure: impl FnOnce(&mut ItemMeta),
    ) -> InventoryResult<ItemStack> {
        let mut stack = self.create_stack(amount);
        stack.edit_meta(configure)?;
        Ok(stack)
    }
    pub fn all() -> impl Iterator<Item = Self> {
        ITEMS
            .iter()
            .map(|(name, _)| Self(Material(Key(format!("minecraft:{name}")))))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConfigurationValue {
    Boolean(bool),
    Integer(i32),
    Float(f32),
    Color(u32),
    Text(String),
    List(Vec<ConfigurationValue>),
    Map(Configuration),
    Meta(Box<ItemMeta>),
}
pub type Configuration = BTreeMap<String, ConfigurationValue>;
pub type SerializedComponents = BTreeMap<String, String>;

#[derive(Clone, Debug)]
pub struct ItemStack {
    item_type: Option<ItemType>,
    amount: i32,
    meta: Option<Box<ItemMeta>>,
    components: SerializedComponents,
}

impl Default for ItemStack {
    fn default() -> Self {
        Self::empty()
    }
}

impl ItemStack {
    pub fn new(material: Material, amount: i32) -> InventoryResult<Self> {
        if material == Material::air() {
            return Ok(Self::empty());
        }
        Self::of(material, amount)
    }
    pub fn of(material: Material, amount: i32) -> InventoryResult<Self> {
        let ty = material
            .item_type()
            .ok_or(InventoryError::InvalidMaterial)?;
        if amount < 1 {
            return Err(InventoryError::InvalidValue("item count"));
        }
        Ok(Self::from_type(ty, amount))
    }
    pub const fn empty() -> Self {
        Self {
            item_type: None,
            amount: 0,
            meta: None,
            components: BTreeMap::new(),
        }
    }
    fn from_type(item_type: ItemType, amount: i32) -> Self {
        if item_type.material().is_air() || amount <= 0 {
            return Self::empty();
        }
        Self {
            item_type: Some(item_type),
            amount,
            ..Self::empty()
        }
    }
    pub fn item_type(&self) -> Option<&ItemType> {
        self.item_type.as_ref().filter(|_| !self.is_empty())
    }
    pub fn material(&self) -> Material {
        self.item_type()
            .map_or_else(Material::air, |ty| ty.material().clone())
    }
    pub fn amount(&self) -> i32 {
        self.amount.max(0)
    }
    pub fn set_amount(&mut self, amount: i32) {
        if self.item_type.is_some() {
            self.amount = amount;
        }
    }
    pub fn is_empty(&self) -> bool {
        self.item_type.is_none() || self.amount <= 0
    }
    pub fn with_quantity(&self, amount: i32) -> Self {
        let mut copy = if self.is_empty() {
            Self::empty()
        } else {
            self.clone()
        };
        copy.set_amount(amount);
        copy
    }
    pub fn max_stack_size(&self) -> i32 {
        self.meta
            .as_ref()
            .and_then(|meta| meta.max_stack_size())
            .unwrap_or_else(|| self.item_type.as_ref().map_or(64, ItemType::max_stack_size))
    }
    pub fn add(&mut self, amount: i32) -> &mut Self {
        self.set_amount(
            self.amount()
                .wrapping_add(amount)
                .min(self.max_stack_size()),
        );
        self
    }
    pub fn subtract(&mut self, amount: i32) -> &mut Self {
        self.set_amount(self.amount().wrapping_sub(amount).max(0));
        self
    }
    pub fn is_similar(&self, other: &Self) -> bool {
        match (&self.item_type, &other.item_type) {
            (None, None) => true,
            (Some(_), Some(_)) if self.is_empty() && other.is_empty() => true,
            (Some(a), Some(b)) => {
                a == b
                    && self.is_empty() == other.is_empty()
                    && self.meta == other.meta
                    && self.components == other.components
            }
            _ => false,
        }
    }
    pub fn meta(&self) -> Option<ItemMeta> {
        self.item_type().map(|ty| {
            self.meta
                .as_deref()
                .cloned()
                .unwrap_or_else(|| ItemMeta::new(ty.meta_kind()))
        })
    }
    pub fn has_meta(&self) -> bool {
        self.meta.is_some() || !self.components.is_empty()
    }
    pub fn edit_meta(&mut self, configure: impl FnOnce(&mut ItemMeta)) -> InventoryResult<bool> {
        let Some(mut meta) = self.meta() else {
            return Ok(false);
        };
        configure(&mut meta);
        self.set_meta(Some(&meta))?;
        Ok(true)
    }
    pub fn with_material(&self, material: Material) -> InventoryResult<Self> {
        let ty = material
            .item_type()
            .ok_or(InventoryError::InvalidMaterial)?;
        let mut stack = ty.create_stack(self.amount());
        if let Some(meta) = self.meta().filter(|_| !stack.is_empty()) {
            stack.set_meta(Some(&meta.convert(ty.meta_kind())))?;
            stack.components = self.components.clone();
        }
        Ok(stack)
    }
    pub fn set_material(&mut self, material: Material) -> InventoryResult<()> {
        let ty = material
            .item_type()
            .ok_or(InventoryError::InvalidMaterial)?;
        if self.item_type.is_none() {
            *self = ty.create_stack(1);
        } else if material.is_air() {
            *self = Self::empty();
        } else if self.item_type.as_ref() != Some(&ty) {
            self.meta = self
                .meta
                .as_ref()
                .map(|meta| Box::new(meta.convert(ty.meta_kind())))
                .filter(|meta| !meta.is_empty());
            self.item_type = Some(ty);
        }
        Ok(())
    }
    pub fn durability(&self) -> i32 {
        if self.item_type.is_none() {
            return -1;
        }
        self.meta
            .as_ref()
            .map_or(0, |meta| meta.damageable.damage()) as i16 as i32
    }
    pub fn set_durability(&mut self, durability: i16) -> InventoryResult<()> {
        let Some(ty) = self.item_type() else {
            return Ok(());
        };
        let default_max = ty.max_damage();
        let Some(mut meta) = self.meta() else {
            return Ok(());
        };
        let damage =
            i32::from(durability).clamp(0, meta.damageable.max_damage().unwrap_or(default_max));
        if damage == 0 && default_max > 0 {
            meta.damageable.reset_damage();
        } else {
            meta.damageable.set_damage(damage)?;
        }
        self.set_meta(Some(&meta))
    }
    pub fn as_one(&self) -> Self {
        self.with_quantity(1)
    }
    pub fn rarity(&self) -> ItemRarity {
        self.meta
            .as_ref()
            .and_then(|meta| meta.rarity)
            .unwrap_or_else(|| {
                self.item_type()
                    .map_or(ItemRarity::Common, ItemType::rarity)
            })
    }
    pub fn translation_key(&self) -> &str {
        self.item_type()
            .map_or("block.minecraft.air", ItemType::translation_key)
    }
    pub fn enchantment_level(&self, key: &Key) -> i32 {
        self.meta
            .as_ref()
            .map_or(0, |meta| meta.enchantments.level(key))
    }
    pub fn add_enchantment(
        &mut self,
        enchantment: &super::Enchantment,
        level: i32,
        ignore_restriction: bool,
    ) -> InventoryResult<bool> {
        let Some(mut meta) = self.meta() else {
            return Ok(false);
        };
        let changed = meta
            .enchantments
            .add(enchantment, level, ignore_restriction);
        if changed {
            self.set_meta(Some(&meta))?;
        }
        Ok(changed)
    }
    pub fn remove_enchantment(&mut self, key: &Key) -> InventoryResult<i32> {
        let Some(mut meta) = self.meta() else {
            return Ok(0);
        };
        let level = meta.enchantments.level(key);
        if meta.enchantments.remove(key) {
            self.set_meta(Some(&meta))?;
        }
        Ok(level)
    }
    pub fn persistent_data(&self) -> Option<&super::CustomItemTagContainer> {
        self.meta.as_ref().map(|meta| &meta.persistent_data)
    }

    pub fn set_meta(&mut self, meta: Option<&ItemMeta>) -> InventoryResult<()> {
        self.meta = match (self.item_type(), meta) {
            (Some(_), None) => None,
            (Some(ty), Some(meta)) => {
                let projected = meta.project(ty.meta_kind())?;
                (!projected.is_empty()).then(|| Box::new(projected))
            }
            (None, _) => return Err(InventoryError::InapplicableMeta),
        };
        if self.meta.is_none() {
            self.components.clear();
        }
        Ok(())
    }
    pub fn components(&self) -> &SerializedComponents {
        &self.components
    }
    pub fn set_component_snbt(&mut self, key: Key, value: Option<String>) {
        if self.is_empty() {
            return;
        }
        if let Some(value) = value {
            self.components.insert(key.to_string(), value);
        } else {
            self.components.remove(key.as_str());
        }
    }

    /// A lossless Rust configuration snapshot of meta and unhandled component patches.
    pub fn snapshot(&self) -> Configuration {
        use ConfigurationValue::{Integer, Map, Meta, Text};
        let mut values = Configuration::from([
            ("id".into(), Text(self.material().key().to_string())),
            ("count".into(), Integer(self.amount())),
        ]);
        if !self.is_empty() {
            if let Some(meta) = &self.meta {
                values.insert("meta".into(), Meta(meta.clone()));
            }
            if !self.components.is_empty() {
                values.insert(
                    "components".into(),
                    Map(self
                        .components
                        .iter()
                        .map(|(key, value)| (key.clone(), Text(value.clone())))
                        .collect()),
                );
            }
        }
        values
    }

    pub fn from_snapshot(values: &Configuration) -> InventoryResult<Self> {
        use ConfigurationValue::{Integer, Meta, Text};
        let Some(Text(id)) = values.get("id") else {
            return Err(InventoryError::InvalidSerialization);
        };
        let Some(Integer(count)) = values.get("count") else {
            return Err(InventoryError::InvalidSerialization);
        };
        let mut stack = Self::new(Material::new(id)?, *count)?;
        if let Some(value) = values.get("meta") {
            let Meta(meta) = value else {
                return Err(InventoryError::InvalidSerialization);
            };
            stack.set_meta(Some(meta))?;
        }
        stack.components = read_components(values)?;
        Ok(stack)
    }

    /// The current Paper schema with SNBT component payloads supplied by the codec.
    pub fn serialize(
        &self,
        data_version: i32,
        codec: &impl ItemStackCodec,
    ) -> InventoryResult<Configuration> {
        use ConfigurationValue::{Integer, Map, Text};
        let mut values = Configuration::from([
            (
                "id".into(),
                Text(
                    if self.is_empty() {
                        Material::air()
                    } else {
                        self.material()
                    }
                    .key()
                    .to_string(),
                ),
            ),
            ("DataVersion".into(), Integer(data_version)),
            ("schema_version".into(), Integer(1)),
        ]);
        if !self.is_empty() {
            if self.amount() > 99 {
                return Err(InventoryError::InvalidSerialization);
            }
            values.insert("count".into(), Integer(self.amount()));
            let components = codec.encode_components(self)?;
            if !components.is_empty() {
                values.insert(
                    "components".into(),
                    Map(components
                        .into_iter()
                        .map(|(key, data)| (key, Text(data)))
                        .collect()),
                );
            }
        }
        Ok(values)
    }

    pub fn deserialize(
        values: &Configuration,
        data_version: i32,
        codec: &impl ItemStackCodec,
    ) -> InventoryResult<Self> {
        use ConfigurationValue::{Integer, Text};
        match values.get("schema_version") {
            None => return codec.decode_legacy(values),
            Some(Integer(1)) => {}
            _ => return Err(InventoryError::InvalidSerialization),
        }
        if values.keys().any(|key| {
            !matches!(
                key.as_str(),
                "==" | "schema_version" | "id" | "count" | "components" | "DataVersion"
            )
        }) {
            return Err(InventoryError::InvalidSerialization);
        }
        let Some(Text(id)) = values.get("id") else {
            return Err(InventoryError::InvalidSerialization);
        };
        let source_version = match values.get("DataVersion") {
            Some(Integer(version)) => *version,
            None => data_version,
            _ => return Err(InventoryError::InvalidSerialization),
        };
        let count = match values.get("count") {
            None => 1,
            Some(Integer(n)) if (1..=99).contains(n) => *n,
            _ => return Err(InventoryError::InvalidSerialization),
        };
        let components = read_components(values)?;
        let (material, components) = codec.upgrade(id, components, source_version, data_version)?;
        let mut stack = Self::new(material, count)?;
        if !stack.is_empty() {
            let decoded = codec.decode_components(&stack, components)?;
            stack.set_meta(decoded.meta.as_ref())?;
            stack.components = decoded.remaining;
        }
        Ok(stack)
    }
}

impl PartialEq for ItemStack {
    fn eq(&self, other: &Self) -> bool {
        self.amount() == other.amount() && self.is_similar(other)
    }
}

fn read_components(values: &Configuration) -> InventoryResult<SerializedComponents> {
    use ConfigurationValue::{Map, Text};
    let Some(value) = values.get("components") else {
        return Ok(BTreeMap::new());
    };
    let Map(map) = value else {
        return Err(InventoryError::InvalidSerialization);
    };
    map.iter()
        .map(|(key, value)| {
            let Text(snbt) = value else {
                return Err(InventoryError::InvalidSerialization);
            };
            Ok((key.clone(), snbt.clone()))
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecodedItemComponents {
    pub meta: Option<ItemMeta>,
    pub remaining: SerializedComponents,
}

/// Registry-aware configuration hooks for SNBT and legacy material/data conversion.
pub trait ItemStackCodec {
    fn encode_components(&self, stack: &ItemStack) -> InventoryResult<SerializedComponents>;
    fn decode_components(
        &self,
        stack: &ItemStack,
        components: SerializedComponents,
    ) -> InventoryResult<DecodedItemComponents>;
    fn decode_legacy(&self, values: &Configuration) -> InventoryResult<ItemStack>;
    fn upgrade(
        &self,
        id: &str,
        components: SerializedComponents,
        from: i32,
        to: i32,
    ) -> InventoryResult<(Material, SerializedComponents)>;
}

/// Factory services whose implementation depends on the host's registries and world.
pub trait ItemFactory {
    fn create_item_stack(&self, input: &str) -> InventoryResult<ItemStack>;
    fn spawn_egg(&self, entity: &Key) -> Option<Material>;
    fn enchant_item(
        &self,
        context: EnchantContext<'_>,
        item: &ItemStack,
        level: i32,
        allow_treasures: bool,
    ) -> InventoryResult<ItemStack>;
    fn display_name(&self, item: &ItemStack) -> String;
    fn i18n_display_name(&self, item: Option<&ItemStack>) -> Option<String>;
    fn ensure_server_conversions(&self, item: &ItemStack) -> InventoryResult<ItemStack>;
    fn hover_item(&self, item: &ItemStack) -> HoverItem;
    fn hover_entity(&self, entity: &Key, custom_name: Option<&str>) -> HoverEntity;
    fn item_meta(&self, material: &Material) -> Option<ItemMeta> {
        material
            .item_type()
            .filter(|_| !material.is_air())
            .map(|ty| ItemMeta::new(ty.meta_kind()))
    }
    fn is_applicable(&self, meta: Option<&ItemMeta>, material: Option<&Material>) -> bool {
        match (meta, material.and_then(Material::item_type)) {
            (None, _) => false,
            (Some(meta), Some(ty)) => {
                !ty.material().is_air() && meta.project(ty.meta_kind()).is_ok()
            }
            _ => false,
        }
    }
    fn meta_equals(&self, first: Option<&ItemMeta>, second: Option<&ItemMeta>) -> bool {
        first.filter(|meta| !meta.is_empty()) == second.filter(|meta| !meta.is_empty())
    }
    fn as_meta_for(&self, meta: &ItemMeta, material: &Material) -> InventoryResult<ItemMeta> {
        let ty = material
            .item_type()
            .filter(|_| !material.is_air())
            .ok_or(InventoryError::InapplicableMeta)?;
        Ok(meta.convert(ty.meta_kind()))
    }
    fn default_leather_color(&self) -> u32 {
        0xa06540
    }
    fn as_hover_event(
        &self,
        item: &ItemStack,
        transform: impl FnOnce(HoverItem) -> HoverItem,
    ) -> HoverItem
    where
        Self: Sized,
    {
        transform(self.hover_item(item))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum EnchantContext<'a> {
    Default,
    Entity(&'a Key),
    World(&'a Key),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoverItem {
    pub item: ItemStack,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HoverEntity {
    pub entity: Key,
    pub custom_name: Option<String>,
}
