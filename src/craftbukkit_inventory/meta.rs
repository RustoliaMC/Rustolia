use super::{
    ComponentChange, ComponentPatch, ComponentValue, CraftItemStack, InventoryError,
    InventoryResult, Material, item::component_key,
};
use std::collections::BTreeMap;

macro_rules! projections {
    ($($kind:ident, $class:ident, $tag:literal => {$($key:literal : $name:literal),*}),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
        pub enum MetaKind {
            #[default]
            Item,
            $($kind),+
        }

        impl MetaKind {
            pub const ALL: &'static [Self] = &[Self::Item, $(Self::$kind),+];

            pub const fn serialized_type(self) -> &'static str {
                match self {
                    Self::Item => "UNSPECIFIC",
                    $(Self::$kind => $tag),+
                }
            }

            fn fields(self) -> &'static [(&'static str, &'static str)] {
                match self {
                    Self::Item => &[],
                    $(Self::$kind => &[$(($key, $name)),*]),+
                }
            }
        }

        $(
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct $class(CraftMetaItem);

            impl Default for $class {
                fn default() -> Self { Self(CraftMetaItem::new(MetaKind::$kind)) }
            }

            impl TryFrom<CraftMetaItem> for $class {
                type Error = InventoryError;
                fn try_from(meta: CraftMetaItem) -> InventoryResult<Self> {
                    if meta.kind() == MetaKind::$kind { Ok(Self(meta)) }
                    else { Err(InventoryError::InapplicableMeta) }
                }
            }

            impl $class {
                pub fn into_meta(self) -> CraftMetaItem { self.0 }
            }

            impl std::ops::Deref for $class {
                type Target = CraftMetaItem;
                fn deref(&self) -> &Self::Target { &self.0 }
            }

            impl std::ops::DerefMut for $class {
                fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
            }
        )+
    };
}

projections! {
    Armor, CraftMetaArmor, "ARMOR" => {"trim": "trim"},
    ArmorStand, CraftMetaArmorStand, "ARMOR_STAND" => {"entity_data": "entity-tag"},
    AxolotlBucket, CraftMetaAxolotlBucket, "AXOLOTL_BUCKET" => {
        "entity_data": "entity-tag", "bucket_entity_data": "bucket-entity-tag", "axolotl_variant": "axolotl-variant"
    },
    Banner, CraftMetaBanner, "BANNER" => {"banner_patterns": "patterns"},
    BlockState, CraftMetaBlockState, "TILE_ENTITY" => {
        "block_entity_data": "block-entity-tag", "container": "container", "container_loot": "container-loot",
        "bees": "bees", "pot_decorations": "pot-decorations"
    },
    Book, CraftMetaBook, "BOOK" => {"writable_book_content": "pages"},
    BookSigned, CraftMetaBookSigned, "BOOK_SIGNED" => {"written_book_content": "pages"},
    Bundle, CraftMetaBundle, "BUNDLE" => {"bundle_contents": "items"},
    FireworkEffect, CraftMetaCharge, "FIREWORK_EFFECT" => {"firework_explosion": "firework-effect"},
    ColorableArmor, CraftMetaColorableArmor, "COLORABLE_ARMOR" => {"trim": "trim", "dyed_color": "color"},
    Compass, CraftMetaCompass, "COMPASS" => {"lodestone_tracker": "lodestone"},
    Crossbow, CraftMetaCrossbow, "CROSSBOW" => {"charged_projectiles": "charged-projectiles"},
    EnchantedBook, CraftMetaEnchantedBook, "ENCHANTED" => {"stored_enchantments": "stored-enchants"},
    EntityTag, CraftMetaEntityTag, "ENTITY_TAG" => {"entity_data": "entity-tag"},
    Firework, CraftMetaFirework, "FIREWORK" => {"fireworks": "Fireworks"},
    KnowledgeBook, CraftMetaKnowledgeBook, "KNOWLEDGE_BOOK" => {"recipes": "Recipes"},
    LeatherArmor, CraftMetaLeatherArmor, "LEATHER_ARMOR" => {"dyed_color": "color"},
    Map, CraftMetaMap, "MAP" => {"map_id": "map-id", "map_post_processing": "scaling"},
    MusicInstrument, CraftMetaMusicInstrument, "MUSIC_INSTRUMENT" => {"instrument": "instrument"},
    OminousBottle, CraftMetaOminousBottle, "OMINOUS_BOTTLE" => {"ominous_bottle_amplifier": "ominous-bottle-amplifier"},
    Potion, CraftMetaPotion, "POTION" => {"potion_contents": "potion-contents"},
    Shield, CraftMetaShield, "SHIELD" => {"base_color": "base-color", "banner_patterns": "patterns"},
    Skull, CraftMetaSkull, "SKULL" => {"profile": "skull-owner", "note_block_sound": "note_block_sound"},
    SpawnEgg, CraftMetaSpawnEgg, "SPAWN_EGG" => {"entity_data": "entity-tag"},
    SuspiciousStew, CraftMetaSuspiciousStew, "SUSPICIOUS_STEW" => {"suspicious_stew_effects": "effects"},
    TropicalFishBucket, CraftMetaTropicalFishBucket, "TROPICAL_FISH_BUCKET" => {
        "entity_data": "entity-tag", "bucket_entity_data": "bucket-entity-tag", "tropical_fish_pattern": "fish-pattern",
        "tropical_fish_pattern_color": "fish-pattern-color", "tropical_fish_base_color": "fish-base-color"
    },
}

pub type CraftMetaFireworkEffect = CraftMetaCharge;

const COMMON_FIELDS: &[(&str, &str)] = &[
    ("custom_name", "display-name"),
    ("item_name", "item-name"),
    ("lore", "lore"),
    ("custom_model_data", "custom-model-data"),
    ("enchantable", "enchantable"),
    ("enchantments", "enchants"),
    ("repair_cost", "repair-cost"),
    ("attribute_modifiers", "attribute-modifiers"),
    ("tooltip_display", "tool-tip-display"),
    ("tooltip_style", "tool-tip-style"),
    ("item_model", "item-model"),
    ("unbreakable", "Unbreakable"),
    ("enchantment_glint_override", "enchantment-glint-override"),
    ("glider", "glider"),
    ("damage_resistant", "damage-resistant"),
    ("max_stack_size", "max-stack-size"),
    ("rarity", "rarity"),
    ("use_remainder", "use-remainder"),
    ("use_cooldown", "use-cooldown"),
    ("food", "food"),
    ("tool", "tool"),
    ("equippable", "equippable"),
    ("jukebox_playable", "jukebox-playable"),
    ("damage", "Damage"),
    ("max_damage", "max-damage"),
    ("block_state", "BlockStateTag"),
    ("can_place_on", "can-place-on"),
    ("can_break", "can-break"),
];

/// An owned snapshot of the explicit component patch. Prototype defaults are supplied
/// by the item registry when the stack is used.
#[derive(Clone, Debug, Default)]
pub struct CraftMetaItem {
    kind: MetaKind,
    material: Option<Material>,
    common: ComponentPatch,
    specialized: ComponentPatch,
}

impl CraftMetaItem {
    pub fn new(kind: MetaKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    pub fn kind(&self) -> MetaKind {
        self.kind
    }

    pub fn material(&self) -> Option<&Material> {
        self.material.as_ref()
    }

    pub fn from_patch(kind: MetaKind, material: Option<Material>, patch: ComponentPatch) -> Self {
        let mut meta = Self {
            kind,
            material,
            ..Self::default()
        };
        for (key, change) in patch {
            meta.set_change(&key, change);
        }
        meta
    }

    pub fn into_patch(mut self) -> ComponentPatch {
        self.common.append(&mut self.specialized);
        self.common
    }

    fn is_specialized(&self, key: &str) -> bool {
        let Some(key) = key.strip_prefix("minecraft:") else {
            return false;
        };
        self.kind
            .fields()
            .iter()
            .any(|&(component, _)| component == key)
    }

    pub fn change(&self, key: &str) -> Option<&ComponentChange> {
        let key = component_key(key);
        self.common.get(&key).or_else(|| self.specialized.get(&key))
    }

    pub fn component(&self, key: &str) -> Option<&ComponentValue> {
        match self.change(key) {
            Some(ComponentChange::Set(value)) => Some(value),
            _ => None,
        }
    }

    pub fn set_change(&mut self, key: &str, change: ComponentChange) {
        let key = component_key(key);
        if self.is_specialized(&key) && !matches!(change, ComponentChange::Remove) {
            self.common.remove(&key);
            self.specialized.insert(key, change);
        } else {
            self.specialized.remove(&key);
            self.common.insert(key, change);
        }
    }

    pub fn set_component(&mut self, key: &str, value: impl Into<ComponentValue>) {
        self.set_change(key, ComponentChange::Set(value.into()));
    }

    pub fn clear_component(&mut self, key: &str) {
        let key = component_key(key);
        self.common.remove(&key);
        self.specialized.remove(&key);
    }

    pub fn set_display_name(&mut self, name: Option<String>) {
        if let Some(name) = name {
            self.set_component("custom_name", name);
        } else {
            self.clear_component("custom_name");
        }
    }

    pub fn display_name(&self) -> Option<&str> {
        match self.component("custom_name") {
            Some(ComponentValue::Text(text)) => Some(text),
            _ => None,
        }
    }

    pub fn set_max_stack_size(&mut self, size: Option<u8>) -> InventoryResult<()> {
        match size {
            Some(size @ 1..=99) => self.set_component("max_stack_size", i32::from(size)),
            Some(_) => return Err(InventoryError::InvalidComponent),
            None => self.clear_component("max_stack_size"),
        }
        Ok(())
    }

    pub fn set_block_data(&mut self, data: CraftMetaBlockData) {
        let properties = data
            .0
            .into_iter()
            .map(|(key, value)| (key, value.into()))
            .collect();
        self.set_component("block_state", ComponentValue::Map(properties));
    }

    pub fn is_empty(&self) -> bool {
        self.common.is_empty()
            && self
                .specialized
                .iter()
                .all(|(key, value)| self.specialized_empty(key, value))
    }

    fn specialized_empty(&self, key: &str, change: &ComponentChange) -> bool {
        match (self.kind, key, change) {
            (
                MetaKind::ArmorStand,
                "minecraft:entity_data",
                ComponentChange::Set(ComponentValue::Map(map)),
            ) => map.is_empty(),
            _ => false,
        }
    }

    fn projection_owner(&self, key: &str) -> MetaKind {
        if key == "minecraft:trim" && self.kind == MetaKind::ColorableArmor {
            MetaKind::Armor
        } else {
            self.kind
        }
    }
}

impl PartialEq for CraftMetaItem {
    fn eq(&self, other: &Self) -> bool {
        let agrees = |left: &Self, right: &Self| {
            left.specialized.iter().all(|(key, value)| {
                if right.is_specialized(key)
                    && left.projection_owner(key) == right.projection_owner(key)
                {
                    right.specialized.get(key) == Some(value)
                } else {
                    left.specialized_empty(key, value)
                }
            })
        };
        self.common == other.common && agrees(self, other) && agrees(other, self)
    }
}

impl Eq for CraftMetaItem {}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CraftMetaBlockData(pub BTreeMap<String, String>);

#[derive(Clone, Copy, Debug, Default)]
pub struct CraftItemFactory;

impl CraftItemFactory {
    pub const DEFAULT_LEATHER_COLOR: u32 = 0xA06540;

    pub fn get_item_meta(self, material: &Material) -> Option<CraftMetaItem> {
        if material.key() == "minecraft:air" {
            return None;
        }
        let kind = material
            .definition()
            .map_or(MetaKind::Item, |(kind, _)| kind);
        Some(CraftMetaItem::from_patch(
            kind,
            Some(material.clone()),
            ComponentPatch::new(),
        ))
    }

    pub fn snapshot(self, stack: &CraftItemStack) -> Option<CraftMetaItem> {
        if stack.is_empty() {
            return None;
        }
        let kind = stack.material().definition()?.0;
        Some(CraftMetaItem::from_patch(
            kind,
            Some(stack.material().clone()),
            stack.patch().clone(),
        ))
    }

    pub fn is_applicable(self, meta: Option<&CraftMetaItem>, material: &Material) -> bool {
        let Some(meta) = meta else {
            return false;
        };
        let Some((kind, _)) = material.definition() else {
            return false;
        };
        if material.is_air() {
            return false;
        }
        match meta.kind() {
            MetaKind::Item => true,
            MetaKind::LeatherArmor => {
                matches!(kind, MetaKind::LeatherArmor | MetaKind::ColorableArmor)
            }
            kind_of_meta => kind_of_meta == kind,
        }
    }

    pub fn equals(self, left: Option<&CraftMetaItem>, right: Option<&CraftMetaItem>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(meta), None) | (None, Some(meta)) => meta.is_empty(),
            (Some(left), Some(right)) => left == right,
        }
    }

    pub fn as_meta_for(self, source: &CraftMetaItem, material: &Material) -> Option<CraftMetaItem> {
        let mut dest = self.get_item_meta(material)?;
        for (key, value) in &source.common {
            dest.set_change(key, value.clone());
        }
        let same_block = source.kind != MetaKind::BlockState
            || source
                .material
                .as_ref()
                .is_none_or(|previous| previous == material);
        for (key, value) in source.specialized.iter().filter(|_| same_block) {
            if dest.is_specialized(key)
                && dest.projection_owner(key) == source.projection_owner(key)
            {
                dest.set_change(key, value.clone());
            }
        }
        match (source.kind, dest.kind) {
            (MetaKind::Book, MetaKind::BookSigned) => {
                if let Some(pages) = source.component("writable_book_content") {
                    dest.set_component(
                        "written_book_content",
                        ComponentValue::Map(BTreeMap::from([("pages".into(), pages.clone())])),
                    );
                }
            }
            (MetaKind::BookSigned, MetaKind::Book) => {
                if let Some(ComponentValue::Map(book)) = source.component("written_book_content")
                    && let Some(pages) = book.get("pages")
                {
                    dest.set_component("writable_book_content", pages.clone());
                }
            }
            _ => {}
        }
        Some(dest)
    }
}

pub type CraftItemMetas = CraftItemFactory;
pub type MetaMap = BTreeMap<String, ComponentValue>;

/// Configuration map for Rust snapshots, with Bukkit's meta discriminators and
/// field names where a field has a direct component representation.
pub struct SerializableMeta;

impl SerializableMeta {
    pub fn serialize(meta: &CraftMetaItem) -> MetaMap {
        let mut output = BTreeMap::from([("meta-type".into(), meta.kind.serialized_type().into())]);
        if meta.kind == MetaKind::BlockState
            && let Some(material) = &meta.material
        {
            let key = material
                .key()
                .strip_prefix("minecraft:")
                .unwrap_or(material.key());
            output.insert("blockMaterial".into(), key.to_ascii_uppercase().into());
        }
        let mut unhandled = BTreeMap::new();
        let mut removed = Vec::new();
        for (key, change) in meta.common.iter().chain(&meta.specialized) {
            match change {
                ComponentChange::Remove => removed.push(ComponentValue::Text(key.clone())),
                ComponentChange::Set(value) => {
                    let name = key.strip_prefix("minecraft:").and_then(|key| {
                        meta.kind
                            .fields()
                            .iter()
                            .chain(COMMON_FIELDS)
                            .find_map(|&(component, name)| (key == component).then_some(name))
                    });
                    if let Some(name) = name {
                        if key == "minecraft:written_book_content"
                            || key == "minecraft:potion_contents"
                            || key == "minecraft:fireworks"
                        {
                            serialize_group(key, value, &mut output);
                        } else {
                            output.insert(name.into(), value.clone());
                        }
                    } else {
                        unhandled.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        if !unhandled.is_empty() {
            output.insert("unhandled".into(), ComponentValue::Map(unhandled));
        }
        if !removed.is_empty() {
            output.insert("removed".into(), ComponentValue::List(removed));
        }
        output
    }

    pub fn deserialize(mut map: MetaMap) -> InventoryResult<CraftMetaItem> {
        let Some(ComponentValue::Text(tag)) = map.remove("meta-type") else {
            return Err(InventoryError::InvalidComponent);
        };
        let kind = MetaKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.serialized_type() == tag)
            .ok_or(InventoryError::InvalidComponent)?;
        let material = match map.remove("blockMaterial") {
            Some(ComponentValue::Text(key)) => Some(Material::new(key.to_ascii_lowercase())?),
            Some(_) => return Err(InventoryError::InvalidComponent),
            None => None,
        };
        let mut result = CraftMetaItem::from_patch(kind, material, ComponentPatch::new());
        if let Some(value) = map.remove("unhandled") {
            let ComponentValue::Map(values) = value else {
                return Err(InventoryError::InvalidComponent);
            };
            for (key, value) in values {
                result.set_component(&key, value);
            }
        }
        let group = match kind {
            MetaKind::BookSigned => Some("minecraft:written_book_content"),
            MetaKind::Potion => Some("minecraft:potion_contents"),
            MetaKind::Firework => Some("minecraft:fireworks"),
            _ => None,
        };
        if let Some(group) = group
            && let Some(value) = deserialize_group(group, &mut map)
        {
            result.set_component(group, value);
        }
        for &(key, name) in kind.fields().iter().chain(COMMON_FIELDS) {
            if let Some(value) = map.remove(name) {
                result.set_component(key, value);
            }
        }
        if let Some(value) = map.remove("removed") {
            let ComponentValue::List(values) = value else {
                return Err(InventoryError::InvalidComponent);
            };
            for value in values {
                let ComponentValue::Text(key) = value else {
                    return Err(InventoryError::InvalidComponent);
                };
                result.set_change(&key, ComponentChange::Remove);
            }
        }
        Ok(result)
    }
}

fn group_fields(key: &str) -> (&'static str, &'static [(&'static str, &'static str)]) {
    match key {
        "minecraft:written_book_content" => (
            "written-book-content",
            &[
                ("pages", "pages"),
                ("title", "title"),
                ("author", "author"),
                ("generation", "generation"),
                ("resolved", "resolved"),
            ],
        ),
        "minecraft:potion_contents" => (
            "potion-contents",
            &[
                ("potion", "potion-type"),
                ("custom_effects", "custom-effects"),
                ("custom_color", "custom-color"),
                ("custom_name", "custom-name"),
            ],
        ),
        _ => (
            "Fireworks",
            &[
                ("flight_duration", "power"),
                ("explosions", "firework-effects"),
            ],
        ),
    }
}

fn serialize_group(key: &str, value: &ComponentValue, output: &mut MetaMap) {
    let (fallback, fields) = group_fields(key);
    if let ComponentValue::Map(map) = value
        && !map.is_empty()
        && map
            .keys()
            .all(|key| fields.iter().any(|&(field, _)| key == field))
    {
        for &(field, name) in fields {
            if let Some(value) = map.get(field) {
                output.insert(name.into(), value.clone());
            }
        }
    } else {
        output.insert(fallback.into(), value.clone());
    }
}

fn deserialize_group(key: &str, map: &mut MetaMap) -> Option<ComponentValue> {
    let (fallback, fields) = group_fields(key);
    if let Some(value) = map.remove(fallback) {
        return Some(value);
    }
    let fields: MetaMap = fields
        .iter()
        .filter_map(|&(field, name)| map.remove(name).map(|value| (field.into(), value)))
        .collect();
    (!fields.is_empty()).then_some(ComponentValue::Map(fields))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CraftItemFlag {
    Enchants,
    Attributes,
    Unbreakable,
    Destroys,
    PlacedOn,
    AdditionalTooltip,
    Dye,
    ArmorTrim,
    StoredEnchants,
}

impl CraftItemFlag {
    pub fn component(self) -> &'static str {
        match self {
            Self::Enchants => "enchantments",
            Self::Attributes => "attribute_modifiers",
            Self::Unbreakable => "unbreakable",
            Self::Destroys => "can_break",
            Self::PlacedOn => "can_place_on",
            Self::AdditionalTooltip => "additional_tooltip",
            Self::Dye => "dyed_color",
            Self::ArmorTrim => "trim",
            Self::StoredEnchants => "stored_enchantments",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftTrimMaterial {
    pub key: String,
    pub description: ComponentValue,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftTrimPattern {
    pub key: String,
    pub asset_id: String,
    pub description: ComponentValue,
    pub decal: bool,
}

impl CraftMetaArmor {
    pub fn set_trim(&mut self, material: &CraftTrimMaterial, pattern: &CraftTrimPattern) {
        self.0.set_component(
            "trim",
            ComponentValue::Map(BTreeMap::from([
                ("material".into(), material.key.clone().into()),
                ("pattern".into(), pattern.key.clone().into()),
            ])),
        );
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DeprecatedCustomTagContainer(MetaMap);

pub trait DeprecatedItemTagType {
    type Value;
    fn encode(&self, value: Self::Value, context: &DeprecatedItemAdapterContext) -> ComponentValue;
    fn decode(
        &self,
        value: &ComponentValue,
        context: &DeprecatedItemAdapterContext,
    ) -> Option<Self::Value>;
}

pub use DeprecatedItemTagType as DeprecatedContainerTagType;

#[derive(Clone, Copy, Debug, Default)]
pub struct DeprecatedItemAdapterContext;

impl DeprecatedItemAdapterContext {
    pub fn new_tag_container(self) -> DeprecatedCustomTagContainer {
        DeprecatedCustomTagContainer::default()
    }
}

impl DeprecatedCustomTagContainer {
    pub fn put<T: DeprecatedItemTagType>(&mut self, key: &str, tag: &T, value: T::Value) {
        self.0
            .insert(key.into(), tag.encode(value, &DeprecatedItemAdapterContext));
    }

    pub fn get<T: DeprecatedItemTagType>(&self, key: &str, tag: &T) -> Option<T::Value> {
        tag.decode(self.0.get(key)?, &DeprecatedItemAdapterContext)
    }

    pub fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl CraftItemFlag {
    pub const ALL: &'static [Self] = &[
        Self::Enchants,
        Self::Attributes,
        Self::Unbreakable,
        Self::Destroys,
        Self::PlacedOn,
        Self::AdditionalTooltip,
        Self::Dye,
        Self::ArmorTrim,
        Self::StoredEnchants,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enchants => "HIDE_ENCHANTS",
            Self::Attributes => "HIDE_ATTRIBUTES",
            Self::Unbreakable => "HIDE_UNBREAKABLE",
            Self::Destroys => "HIDE_DESTROYS",
            Self::PlacedOn => "HIDE_PLACED_ON",
            Self::AdditionalTooltip => "HIDE_ADDITIONAL_TOOLTIP",
            Self::Dye => "HIDE_DYE",
            Self::ArmorTrim => "HIDE_ARMOR_TRIM",
            Self::StoredEnchants => "HIDE_STORED_ENCHANTS",
        }
    }
}

impl std::str::FromStr for CraftItemFlag {
    type Err = InventoryError;
    fn from_str(name: &str) -> InventoryResult<Self> {
        match name {
            "HIDE_POTION_EFFECTS" | "HIDE_ITEM_SPECIFICS" => Ok(Self::AdditionalTooltip),
            _ => Self::ALL
                .iter()
                .copied()
                .find(|flag| flag.as_str() == name)
                .ok_or(InventoryError::InvalidComponent),
        }
    }
}

impl CraftMetaItem {
    pub fn custom_tag_container(&self) -> DeprecatedCustomTagContainer {
        let Some(ComponentValue::Map(data)) = self.component("custom_data") else {
            return DeprecatedCustomTagContainer::default();
        };
        match data.get("PublicBukkitValues") {
            Some(ComponentValue::Map(tags)) => DeprecatedCustomTagContainer(tags.clone()),
            _ => DeprecatedCustomTagContainer::default(),
        }
    }

    pub fn set_custom_tag_container(&mut self, tags: DeprecatedCustomTagContainer) {
        self.update_group(
            "custom_data",
            "PublicBukkitValues",
            (!tags.0.is_empty()).then_some(ComponentValue::Map(tags.0)),
        );
    }

    fn update_group(&mut self, component: &str, key: &str, value: Option<ComponentValue>) {
        let mut fields = match self.component(component) {
            Some(ComponentValue::Map(fields)) => fields.clone(),
            _ => MetaMap::new(),
        };
        if let Some(value) = value {
            fields.insert(key.into(), value);
        } else {
            fields.remove(key);
        }
        if fields.is_empty() {
            self.clear_component(component);
        } else {
            self.set_component(component, ComponentValue::Map(fields));
        }
    }

    fn group_field(&self, component: &str, key: &str) -> Option<&ComponentValue> {
        match self.component(component) {
            Some(ComponentValue::Map(fields)) => fields.get(key),
            _ => None,
        }
    }

    fn int_field(&self, component: &str) -> Option<i32> {
        match self.component(component) {
            Some(ComponentValue::Int(value)) => i32::try_from(*value).ok(),
            _ => None,
        }
    }
}

macro_rules! component_projection {
    ($class:ident, $get:ident, $set:ident, $key:literal) => {
        impl $class {
            pub fn $get(&self) -> Option<&ComponentValue> {
                self.0.component($key)
            }
            pub fn $set(&mut self, value: Option<ComponentValue>) {
                if let Some(value) = value {
                    self.0.set_component($key, value);
                } else {
                    self.0.clear_component($key);
                }
            }
        }
    };
}

component_projection!(CraftMetaArmor, trim, set_trim_component, "trim");
component_projection!(CraftMetaColorableArmor, trim, set_trim_component, "trim");
component_projection!(
    CraftMetaArmorStand,
    entity_data,
    set_entity_data,
    "entity_data"
);
component_projection!(
    CraftMetaAxolotlBucket,
    variant,
    set_variant,
    "axolotl_variant"
);
component_projection!(
    CraftMetaAxolotlBucket,
    bucket_data,
    set_bucket_data,
    "bucket_entity_data"
);
component_projection!(CraftMetaBanner, patterns, set_patterns, "banner_patterns");
component_projection!(
    CraftMetaBlockState,
    block_entity_data,
    set_block_entity_data,
    "block_entity_data"
);
component_projection!(
    CraftMetaCompass,
    lodestone_tracker,
    set_lodestone_tracker,
    "lodestone_tracker"
);
component_projection!(
    CraftMetaEnchantedBook,
    stored_enchantments,
    set_stored_enchantments,
    "stored_enchantments"
);
component_projection!(
    CraftMetaEntityTag,
    entity_data,
    set_entity_data,
    "entity_data"
);
component_projection!(CraftMetaCharge, effect, set_effect, "firework_explosion");
component_projection!(CraftMetaKnowledgeBook, recipes, set_recipes, "recipes");
component_projection!(
    CraftMetaMusicInstrument,
    instrument,
    set_instrument,
    "instrument"
);
component_projection!(CraftMetaPotion, contents, set_contents, "potion_contents");
component_projection!(CraftMetaShield, base_color, set_base_color, "base_color");
component_projection!(CraftMetaShield, patterns, set_patterns, "banner_patterns");
component_projection!(CraftMetaSkull, profile, set_profile, "profile");
component_projection!(
    CraftMetaSkull,
    note_block_sound,
    set_note_block_sound,
    "note_block_sound"
);
component_projection!(
    CraftMetaSpawnEgg,
    entity_data,
    set_entity_data,
    "entity_data"
);
component_projection!(
    CraftMetaSuspiciousStew,
    effects,
    set_effects,
    "suspicious_stew_effects"
);
component_projection!(
    CraftMetaTropicalFishBucket,
    pattern,
    set_pattern,
    "tropical_fish_pattern"
);
component_projection!(
    CraftMetaTropicalFishBucket,
    body_color,
    set_body_color,
    "tropical_fish_base_color"
);
component_projection!(
    CraftMetaTropicalFishBucket,
    pattern_color,
    set_pattern_color,
    "tropical_fish_pattern_color"
);

macro_rules! dyed_armor {
    ($class:ident) => {
        impl $class {
            pub fn color(&self) -> u32 {
                self.0
                    .int_field("dyed_color")
                    .map_or(CraftItemFactory::DEFAULT_LEATHER_COLOR, |color| {
                        (color as u32) & 0xff_ffff
                    })
            }
            pub fn set_color(&mut self, color: Option<u32>) -> InventoryResult<()> {
                match color {
                    Some(color @ 0..=0xff_ffff) => self.0.set_component("dyed_color", color as i32),
                    Some(_) => return Err(InventoryError::InvalidComponent),
                    None => self.0.clear_component("dyed_color"),
                }
                Ok(())
            }
        }
    };
}

dyed_armor!(CraftMetaColorableArmor);
dyed_armor!(CraftMetaLeatherArmor);

impl CraftMetaOminousBottle {
    pub fn amplifier(&self) -> Option<i32> {
        self.0.int_field("ominous_bottle_amplifier")
    }
    pub fn set_amplifier(&mut self, amplifier: i32) -> InventoryResult<()> {
        if !(0..=4).contains(&amplifier) {
            return Err(InventoryError::InvalidComponent);
        }
        self.0.set_component("ominous_bottle_amplifier", amplifier);
        Ok(())
    }
}

impl CraftMetaMap {
    pub fn map_id(&self) -> Option<i32> {
        self.0.int_field("map_id")
    }
    pub fn set_map_id(&mut self, id: i32) {
        self.0.set_component("map_id", id);
    }
    pub fn is_scaling(&self) -> bool {
        self.0.component("map_post_processing") == Some(&"scale".into())
    }
    pub fn set_scaling(&mut self, scaling: bool) {
        if scaling {
            self.0.set_component("map_post_processing", "scale");
        } else {
            self.0.clear_component("map_post_processing");
        }
    }
}

fn set_item_list(
    meta: &mut CraftMetaItem,
    key: &str,
    items: Vec<CraftItemStack>,
) -> InventoryResult<()> {
    if items.iter().any(CraftItemStack::is_empty) {
        return Err(InventoryError::InvalidComponent);
    }
    if items.is_empty() {
        meta.clear_component(key);
    } else {
        meta.set_component(
            key,
            ComponentValue::List(
                items
                    .into_iter()
                    .map(|item| ComponentValue::Stack(Box::new(item)))
                    .collect(),
            ),
        );
    }
    Ok(())
}

fn item_list<'a>(
    meta: &'a CraftMetaItem,
    key: &str,
) -> impl Iterator<Item = &'a CraftItemStack> + use<'a> {
    let values = match meta.component(key) {
        Some(ComponentValue::List(values)) => values.as_slice(),
        _ => &[],
    };
    values.iter().filter_map(|value| match value {
        ComponentValue::Stack(item) => Some(item.as_ref()),
        _ => None,
    })
}

impl CraftMetaBundle {
    pub fn items(&self) -> impl Iterator<Item = &CraftItemStack> {
        item_list(&self.0, "bundle_contents")
    }
    pub fn set_items(&mut self, items: Vec<CraftItemStack>) -> InventoryResult<()> {
        set_item_list(&mut self.0, "bundle_contents", items)
    }
}

impl CraftMetaCrossbow {
    pub fn charged_projectiles(&self) -> impl Iterator<Item = &CraftItemStack> {
        item_list(&self.0, "charged_projectiles")
    }
    pub fn set_charged_projectiles(&mut self, items: Vec<CraftItemStack>) -> InventoryResult<()> {
        set_item_list(&mut self.0, "charged_projectiles", items)
    }
}

impl CraftMetaFirework {
    pub fn power(&self) -> Option<i32> {
        match self.0.group_field("fireworks", "flight_duration") {
            Some(ComponentValue::Int(value)) => i32::try_from(*value).ok(),
            _ => None,
        }
    }
    pub fn set_power(&mut self, power: i32) -> InventoryResult<()> {
        if !(0..=255).contains(&power) {
            return Err(InventoryError::InvalidComponent);
        }
        self.0
            .update_group("fireworks", "flight_duration", Some(power.into()));
        Ok(())
    }
    pub fn effects(&self) -> &[ComponentValue] {
        match self.0.group_field("fireworks", "explosions") {
            Some(ComponentValue::List(values)) => values,
            _ => &[],
        }
    }
    pub fn set_effects(&mut self, effects: Vec<ComponentValue>) -> InventoryResult<()> {
        if effects.len() > 256 {
            return Err(InventoryError::InvalidComponent);
        }
        self.0.update_group(
            "fireworks",
            "explosions",
            (!effects.is_empty()).then_some(ComponentValue::List(effects)),
        );
        Ok(())
    }
}

fn pages(values: Option<&ComponentValue>) -> impl Iterator<Item = &str> {
    let list = match values {
        Some(ComponentValue::List(values)) => values.as_slice(),
        _ => &[],
    };
    list.iter().filter_map(|page| match page {
        ComponentValue::Text(page) => Some(page.as_str()),
        _ => None,
    })
}

fn plain_pages(values: impl IntoIterator<Item = String>) -> Option<ComponentValue> {
    let pages: Vec<_> = values
        .into_iter()
        .take(100)
        .map(|page| {
            let prefix: Vec<_> = page.encode_utf16().take(1024).collect();
            ComponentValue::Text(String::from_utf16_lossy(&prefix))
        })
        .collect();
    (!pages.is_empty()).then_some(ComponentValue::List(pages))
}

impl CraftMetaBook {
    pub fn pages(&self) -> impl Iterator<Item = &str> {
        pages(self.0.component("writable_book_content"))
    }
    pub fn set_pages(&mut self, values: impl IntoIterator<Item = String>) {
        if let Some(values) = plain_pages(values) {
            self.0.set_component("writable_book_content", values);
        } else {
            self.0.clear_component("writable_book_content");
        }
    }
}

impl CraftMetaBookSigned {
    pub fn pages(&self) -> impl Iterator<Item = &str> {
        pages(self.0.group_field("written_book_content", "pages"))
    }
    pub fn set_pages(&mut self, values: impl IntoIterator<Item = String>) {
        self.0
            .update_group("written_book_content", "pages", plain_pages(values));
    }
    pub fn set_title(&mut self, title: Option<String>) -> InventoryResult<()> {
        if title
            .as_ref()
            .is_some_and(|value| value.encode_utf16().count() > 32)
        {
            return Err(InventoryError::InvalidComponent);
        }
        self.0.update_group(
            "written_book_content",
            "title",
            title.map(ComponentValue::Text),
        );
        Ok(())
    }
    pub fn set_author(&mut self, author: Option<String>) {
        self.0.update_group(
            "written_book_content",
            "author",
            author.map(ComponentValue::Text),
        );
    }
}
