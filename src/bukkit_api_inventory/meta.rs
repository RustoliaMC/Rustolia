//! Typed item meta and specialized data owned by an item snapshot.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

mod tags;
pub use tags::*;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MetaKind {
    #[default]
    Item,
    Armor,
    ArmorStand,
    AxolotlBucket,
    Banner,
    BlockState,
    Book,
    BookSigned,
    Bundle,
    ColorableArmor,
    Compass,
    Crossbow,
    EnchantedBook,
    EntityTag,
    Firework,
    FireworkEffect,
    KnowledgeBook,
    LeatherArmor,
    Map,
    MusicInstrument,
    OminousBottle,
    Potion,
    Shield,
    Skull,
    SpawnEgg,
    SuspiciousStew,
    TropicalFishBucket,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemMeta {
    pub custom_name: Option<String>,
    pub item_name: Option<String>,
    pub localized_name: Option<String>,
    lore: Option<Vec<String>>,
    pub custom_model_data: Option<CustomModelDataComponent>,
    enchantable: Option<i32>,
    pub enchantments: Enchantments,
    pub hidden_components: BTreeSet<Key>,
    pub hide_tooltip: bool,
    pub tooltip_style: Option<Key>,
    pub item_model: Option<Key>,
    pub unbreakable: bool,
    pub glint_override: Option<bool>,
    pub glider: bool,
    pub damage_resistant: Option<RegistrySet<Key>>,
    max_stack_size: Option<i32>,
    pub rarity: Option<ItemRarity>,
    pub use_remainder: Option<Box<ItemStack>>,
    pub use_cooldown: Option<UseCooldownComponent>,
    pub food: Option<FoodComponent>,
    pub tool: Option<ToolComponent>,
    pub equippable: Option<EquippableComponent>,
    pub jukebox_playable: Option<JukeboxPlayableComponent>,
    pub attributes: AttributeModifiers,
    pub custom_tags: CustomItemTagContainer,
    pub persistent_data: CustomItemTagContainer,
    pub destroyable_keys: BTreeSet<Key>,
    pub placeable_keys: BTreeSet<Key>,
    pub block_data: BlockDataMeta,
    pub damageable: Damageable,
    pub repairable: Repairable,
    pub data_version: Option<i32>,
    pub specialized: SpecializedMeta,
}

impl ItemMeta {
    pub fn new(kind: MetaKind) -> Self {
        Self {
            specialized: SpecializedMeta::new(kind),
            ..Self::default()
        }
    }
    pub fn kind(&self) -> MetaKind {
        self.specialized.kind()
    }
    pub fn is_empty(&self) -> bool {
        let mut empty = Self::new(self.kind());
        empty.data_version = self.data_version;
        *self == empty
    }
    pub fn flags(&self) -> impl Iterator<Item = ItemFlag> + '_ {
        ItemFlag::ALL
            .iter()
            .copied()
            .filter(|&flag| self.has_flag(flag))
    }
    pub fn has_flag(&self, flag: ItemFlag) -> bool {
        flag.hidden_components()
            .iter()
            .all(|name| self.hidden_components.contains(&Key::minecraft(name)))
    }
    pub fn add_flag(&mut self, flag: ItemFlag) {
        self.hidden_components.extend(
            flag.hidden_components()
                .iter()
                .map(|name| Key::minecraft(name)),
        );
    }
    pub fn remove_flag(&mut self, flag: ItemFlag) {
        if self.has_flag(flag) {
            for name in flag.hidden_components() {
                self.hidden_components.remove(&Key::minecraft(name));
            }
        }
    }
    pub fn lore(&self) -> Option<&[String]> {
        self.lore.as_deref()
    }
    pub fn set_lore(&mut self, lore: Option<Vec<String>>) -> InventoryResult<()> {
        if lore.as_ref().is_some_and(|lines| lines.len() > 256) {
            return Err(InventoryError::InvalidValue("lore"));
        }
        self.lore = lore;
        Ok(())
    }
    pub fn enchantable(&self) -> Option<i32> {
        self.enchantable
    }
    pub fn set_enchantable(&mut self, value: Option<i32>) -> InventoryResult<()> {
        self.enchantable = optional_range(value, 1, i32::MAX, "enchantable")?;
        Ok(())
    }
    pub fn max_stack_size(&self) -> Option<i32> {
        self.max_stack_size
    }
    pub fn set_max_stack_size(&mut self, value: Option<i32>) -> InventoryResult<()> {
        self.max_stack_size = optional_range(value, 1, 99, "max stack size")?;
        Ok(())
    }
    pub fn legacy_model_data(&self) -> Option<i32> {
        self.custom_model_data
            .as_ref()?
            .floats
            .first()
            .map(|value| *value as i32)
    }
    pub fn set_legacy_model_data(&mut self, data: Option<i32>) {
        self.custom_model_data = data.map(|value| CustomModelDataComponent {
            floats: vec![value as f32],
            ..CustomModelDataComponent::default()
        });
    }
    pub fn jukebox_snapshot(&self) -> JukeboxPlayableComponent {
        self.jukebox_playable.clone().unwrap_or_default()
    }
    pub fn food_snapshot(&self) -> FoodComponent {
        self.food.clone().unwrap_or_default()
    }
    pub fn tool_snapshot(&self) -> ToolComponent {
        self.tool.clone().unwrap_or_default()
    }
    pub fn cooldown_snapshot(&self) -> UseCooldownComponent {
        self.use_cooldown.clone().unwrap_or_default()
    }
    pub fn equippable_snapshot(&self) -> EquippableComponent {
        self.equippable.clone().unwrap_or_default()
    }
    pub fn custom_model_data_snapshot(&self) -> CustomModelDataComponent {
        self.custom_model_data.clone().unwrap_or_default()
    }
    pub fn is_fire_resistant(&self) -> bool {
        matches!(&self.damage_resistant, Some(RegistrySet::Tag(tag)) if tag.as_str() == "minecraft:is_fire")
    }
    pub fn set_fire_resistant(&mut self, enabled: bool) -> InventoryResult<()> {
        self.damage_resistant = if enabled {
            Some(RegistrySet::Tag(Key::new("is_fire")?))
        } else {
            None
        };
        Ok(())
    }
    pub fn project(&self, kind: MetaKind) -> InventoryResult<Self> {
        if self.kind() == MetaKind::Item
            || self.kind() == kind
            || matches!(
                (self.kind(), kind),
                (
                    MetaKind::Armor | MetaKind::LeatherArmor,
                    MetaKind::ColorableArmor
                ) | (
                    MetaKind::ColorableArmor,
                    MetaKind::Armor | MetaKind::LeatherArmor
                ) | (
                    MetaKind::Book | MetaKind::BookSigned,
                    MetaKind::Book | MetaKind::BookSigned
                ) | (MetaKind::Banner, MetaKind::Shield)
                    | (MetaKind::Shield, MetaKind::Banner)
            )
        {
            return Ok(self.convert(kind));
        }
        Err(InventoryError::InapplicableMeta)
    }
    pub fn convert(&self, kind: MetaKind) -> Self {
        use SpecializedMeta::*;
        let specialized = match (&self.specialized, kind) {
            (data, kind) if data.kind() == kind => data.clone(),
            (Armor(armor), MetaKind::ColorableArmor) => ColorableArmor(ColorableArmorMeta {
                armor: armor.clone(),
                ..ColorableArmorMeta::default()
            }),
            (LeatherArmor(leather), MetaKind::ColorableArmor) => {
                ColorableArmor(ColorableArmorMeta {
                    leather: leather.clone(),
                    ..ColorableArmorMeta::default()
                })
            }
            (ColorableArmor(colored), MetaKind::Armor) => Armor(colored.armor.clone()),
            (ColorableArmor(colored), MetaKind::LeatherArmor) => {
                LeatherArmor(colored.leather.clone())
            }
            (Book(pages), MetaKind::BookSigned) => BookSigned(BookMeta {
                pages: pages.clone(),
                ..BookMeta::default()
            }),
            (BookSigned(book), MetaKind::Book) => Book(book.pages.clone()),
            (Banner(banner), MetaKind::Shield) => Shield(ShieldMeta {
                banner: banner.clone(),
                ..ShieldMeta::default()
            }),
            (Shield(shield), MetaKind::Banner) => Banner(shield.banner.clone()),
            _ => SpecializedMeta::new(kind),
        };
        Self {
            specialized,
            ..self.clone()
        }
    }
}

fn optional_range(
    value: Option<i32>,
    min: i32,
    max: i32,
    name: &'static str,
) -> InventoryResult<Option<i32>> {
    if value.is_some_and(|value| !(min..=max).contains(&value)) {
        return Err(InventoryError::InvalidValue(name));
    }
    Ok(value)
}

macro_rules! specialized_meta {
    ($($variant:ident($data:ty)),+ $(,)?) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub enum SpecializedMeta {
            #[default]
            Item,
            $($variant($data)),+
        }
        impl SpecializedMeta {
            fn new(kind: MetaKind) -> Self {
                match kind { MetaKind::Item => Self::Item, $(MetaKind::$variant => Self::$variant(<$data>::default())),+ }
            }
            pub const fn kind(&self) -> MetaKind {
                match self { Self::Item => MetaKind::Item, $(Self::$variant(_) => MetaKind::$variant),+ }
            }
        }
    };
}

specialized_meta! {
    Armor(ArmorMeta), ArmorStand(CustomItemTagContainer), AxolotlBucket(AxolotlBucketMeta),
    Banner(BannerMeta), BlockState(BlockStateMeta), Book(WritableBookMeta), BookSigned(BookMeta),
    Bundle(BundleMeta), ColorableArmor(ColorableArmorMeta), Compass(CompassMeta), Crossbow(CrossbowMeta),
    EnchantedBook(EnchantmentStorageMeta), EntityTag(CustomItemTagContainer), Firework(FireworkMeta),
    FireworkEffect(FireworkEffectMeta), KnowledgeBook(KnowledgeBookMeta), LeatherArmor(LeatherArmorMeta),
    Map(MapMeta), MusicInstrument(MusicInstrumentMeta), OminousBottle(OminousBottleMeta),
    Potion(PotionMeta), Shield(ShieldMeta), Skull(SkullMeta), SpawnEgg(SpawnEggMeta),
    SuspiciousStew(SuspiciousStewMeta), TropicalFishBucket(TropicalFishBucketMeta),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Enchantments(BTreeMap<Key, i32>);

#[derive(Clone, Debug, PartialEq)]
pub struct Enchantment {
    pub key: Key,
    pub min_level: i32,
    pub max_level: i32,
    pub conflicts: BTreeSet<Key>,
}

impl Enchantments {
    pub fn entries(&self) -> &BTreeMap<Key, i32> {
        &self.0
    }
    pub fn level(&self, key: &Key) -> i32 {
        self.0.get(key).copied().unwrap_or(0)
    }
    pub fn add(&mut self, enchantment: &Enchantment, level: i32, ignore_restriction: bool) -> bool {
        if ignore_restriction || (enchantment.min_level..=enchantment.max_level).contains(&level) {
            return self.0.insert(enchantment.key.clone(), level) != Some(level);
        }
        false
    }
    pub fn remove(&mut self, key: &Key) -> bool {
        self.0.remove(key).is_some()
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn conflicts(&self, enchantment: &Enchantment) -> bool {
        enchantment
            .conflicts
            .iter()
            .any(|key| self.0.contains_key(key))
    }
}

pub type EnchantmentStorageMeta = Enchantments;

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    pub id: Key,
    pub amount: f64,
    pub operation: AttributeOperation,
    pub slot: EquipmentSlotGroup,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttributeOperation {
    AddNumber,
    AddScalar,
    MultiplyScalarOne,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttributeModifiers(BTreeMap<Key, Vec<AttributeModifier>>);

impl AttributeModifiers {
    pub fn entries(&self) -> &BTreeMap<Key, Vec<AttributeModifier>> {
        &self.0
    }
    pub fn for_slot(
        &self,
        slot: EquipmentSlot,
    ) -> impl Iterator<Item = (&Key, &AttributeModifier)> {
        self.0.iter().flat_map(move |(attribute, modifiers)| {
            modifiers
                .iter()
                .filter(move |modifier| modifier.slot.test(slot))
                .map(move |modifier| (attribute, modifier))
        })
    }
    pub fn add(&mut self, attribute: Key, modifier: AttributeModifier) -> InventoryResult<()> {
        let modifiers = self.0.entry(attribute).or_default();
        if modifiers.iter().any(|entry| entry.id == modifier.id) {
            return Err(InventoryError::InvalidValue("attribute modifier id"));
        }
        modifiers.push(modifier);
        Ok(())
    }
    pub fn remove_attribute(&mut self, attribute: &Key) -> bool {
        self.0.remove(attribute).is_some()
    }
    pub fn remove_for_slot(&mut self, slot: EquipmentSlot) -> bool {
        self.retain(|_, modifier| !modifier.slot.test(slot))
    }
    pub fn remove(&mut self, attribute: &Key, id: &Key) -> bool {
        self.retain(|key, modifier| key != attribute || &modifier.id != id)
    }
    fn retain(&mut self, mut keep: impl FnMut(&Key, &AttributeModifier) -> bool) -> bool {
        let mut changed = false;
        self.0.retain(|attribute, modifiers| {
            let old = modifiers.len();
            modifiers.retain(|modifier| keep(attribute, modifier));
            changed |= old != modifiers.len();
            !modifiers.is_empty()
        });
        changed
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Damageable {
    damage: Option<i32>,
    max_damage: Option<i32>,
}

impl Damageable {
    pub fn damage(&self) -> i32 {
        self.damage.unwrap_or(0)
    }
    pub fn has_damage(&self) -> bool {
        self.damage() > 0
    }
    pub fn has_damage_value(&self) -> bool {
        self.damage.is_some()
    }
    pub fn reset_damage(&mut self) {
        self.damage = None;
    }
    pub fn max_damage(&self) -> Option<i32> {
        self.max_damage
    }
    pub fn set_max_damage(&mut self, value: Option<i32>) -> InventoryResult<()> {
        self.max_damage = optional_range(value, 1, i32::MAX, "max damage")?;
        Ok(())
    }
    pub fn set_damage(&mut self, damage: i32) -> InventoryResult<()> {
        self.damage = optional_range(
            Some(damage),
            0,
            self.max_damage.unwrap_or(i32::MAX),
            "damage",
        )?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repairable {
    cost: i32,
}
impl Repairable {
    pub fn cost(&self) -> i32 {
        self.cost
    }
    pub fn has_cost(&self) -> bool {
        self.cost > 0
    }
    pub fn set_cost(&mut self, cost: i32) {
        self.cost = cost;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArmorMeta {
    pub trim: Option<ArmorTrim>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LeatherArmorMeta {
    pub dyed_color: Option<u32>,
}
impl LeatherArmorMeta {
    pub fn color(&self) -> u32 {
        self.dyed_color.unwrap_or(0xa06540)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorableArmorMeta {
    pub armor: ArmorMeta,
    pub leather: LeatherArmorMeta,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AxolotlVariant {
    Lucy,
    Wild,
    Gold,
    Cyan,
    Blue,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxolotlBucketMeta {
    pub variant: Option<AxolotlVariant>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DyeColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BannerPattern {
    pub pattern: Key,
    pub color: DyeColor,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BannerMeta {
    pub patterns: Vec<BannerPattern>,
}
impl BannerMeta {
    pub fn pattern(&self, index: usize) -> Option<&BannerPattern> {
        self.patterns.get(index)
    }
    pub fn set_pattern(&mut self, index: usize, pattern: BannerPattern) -> InventoryResult<()> {
        *self
            .patterns
            .get_mut(index)
            .ok_or(InventoryError::InvalidValue("pattern index"))? = pattern;
        Ok(())
    }
    pub fn remove_pattern(&mut self, index: usize) -> Option<BannerPattern> {
        (index < self.patterns.len()).then(|| self.patterns.remove(index))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockDataMeta {
    pub properties: BTreeMap<String, String>,
}
impl BlockDataMeta {
    pub fn block_data(&self, material: Material) -> InventoryResult<BlockData> {
        if !material.is_block() {
            return Err(InventoryError::InvalidMaterial);
        }
        Ok(BlockData {
            material,
            properties: self.properties.clone(),
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct BlockData {
    pub material: Material,
    pub properties: BTreeMap<String, String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct BlockState {
    pub data: BlockData,
    pub persistent_data: CustomItemTagContainer,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockStateMeta {
    pub state: Option<BlockState>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BundleMeta {
    items: Vec<ItemStack>,
}
impl BundleMeta {
    pub fn items(&self) -> &[ItemStack] {
        &self.items
    }
    pub fn set_items(&mut self, items: Vec<ItemStack>) -> InventoryResult<()> {
        if items.iter().any(ItemStack::is_empty) {
            return Err(InventoryError::EmptyChoice);
        }
        self.items = items;
        Ok(())
    }
    pub fn add_item(&mut self, item: ItemStack) -> InventoryResult<()> {
        if item.is_empty() {
            return Err(InventoryError::EmptyChoice);
        }
        self.items.push(item);
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompassMeta {
    pub lodestone: Option<Location>,
    pub tracked: Option<bool>,
}

impl CompassMeta {
    pub fn set_lodestone(&mut self, location: Option<Location>) {
        if let Some(mut location) = location {
            location.x = location.x.floor();
            location.y = location.y.floor();
            location.z = location.z.floor();
            location.yaw = 0.0;
            location.pitch = 0.0;
            self.lodestone = Some(location);
            self.tracked.get_or_insert(true);
        } else {
            self.lodestone = None;
        }
    }
    pub fn set_lodestone_tracked(&mut self, tracked: bool) {
        self.tracked = Some(tracked);
    }
    pub fn is_lodestone_compass(&self) -> bool {
        self.lodestone.is_some() || self.tracked.is_some()
    }
    pub fn is_lodestone_tracked(&self) -> bool {
        self.tracked.unwrap_or(false)
    }
    pub fn clear_lodestone(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CrossbowMeta {
    projectiles: Vec<ItemStack>,
}
impl CrossbowMeta {
    pub fn projectiles(&self) -> &[ItemStack] {
        &self.projectiles
    }
    pub fn set_projectiles(&mut self, projectiles: Vec<ItemStack>) -> InventoryResult<()> {
        for stack in &projectiles {
            Self::check_projectile(stack)?;
        }
        self.projectiles = projectiles;
        Ok(())
    }
    pub fn add_projectile(&mut self, projectile: ItemStack) -> InventoryResult<()> {
        Self::check_projectile(&projectile)?;
        self.projectiles.push(projectile);
        Ok(())
    }
    fn check_projectile(stack: &ItemStack) -> InventoryResult<()> {
        if stack.is_empty() {
            Err(InventoryError::EmptyChoice)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FireworkShape {
    Ball,
    BallLarge,
    Star,
    Burst,
    Creeper,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FireworkEffect {
    pub shape: FireworkShape,
    pub colors: Vec<u32>,
    pub fade_colors: Vec<u32>,
    pub flicker: bool,
    pub trail: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FireworkEffectMeta {
    pub effect: Option<FireworkEffect>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FireworkMeta {
    effects: Vec<FireworkEffect>,
    power: Option<i32>,
}
impl FireworkMeta {
    pub const MAX_EFFECTS: usize = 256;
    pub fn effects(&self) -> &[FireworkEffect] {
        &self.effects
    }
    pub fn clear_effects(&mut self) {
        self.effects.clear();
    }
    pub fn add_effect(&mut self, effect: FireworkEffect) -> InventoryResult<()> {
        self.add_effects([effect])
    }
    pub fn add_effects(
        &mut self,
        effects: impl IntoIterator<Item = FireworkEffect>,
    ) -> InventoryResult<()> {
        let slots = Self::MAX_EFFECTS - self.effects.len();
        let effects: Vec<_> = effects.into_iter().take(slots + 1).collect();
        if effects.len() > slots {
            return Err(InventoryError::InvalidValue("firework effects"));
        }
        self.effects.extend(effects);
        Ok(())
    }
    pub fn power(&self) -> Option<i32> {
        self.power
    }
    pub fn set_power(&mut self, power: i32) -> InventoryResult<()> {
        self.power = optional_range(Some(power), 0, 255, "firework power")?;
        Ok(())
    }
    pub fn remove_effect(&mut self, index: usize) -> Option<FireworkEffect> {
        (index < self.effects.len()).then(|| self.effects.remove(index))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnowledgeBookMeta {
    pub recipes: Vec<Key>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapMeta {
    pub map_id: Option<i32>,
    pub scaling: bool,
    pub color: Option<u32>,
}
impl MapMeta {
    pub fn map_view<T>(&self, lookup: impl FnOnce(i32) -> Option<T>) -> Option<T> {
        lookup(self.map_id?)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicInstrumentMeta {
    pub instrument: Option<Key>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OminousBottleMeta {
    amplifier: Option<i32>,
}
impl OminousBottleMeta {
    pub fn amplifier(&self) -> Option<i32> {
        self.amplifier
    }
    pub fn set_amplifier(&mut self, amplifier: i32) -> InventoryResult<()> {
        self.amplifier = optional_range(Some(amplifier), 0, 4, "ominous amplifier")?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PotionEffect {
    pub effect: Key,
    pub duration: i32,
    pub amplifier: i32,
    pub ambient: bool,
    pub particles: bool,
    pub icon: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PotionEffects(Vec<PotionEffect>);
impl PotionEffects {
    pub fn entries(&self) -> &[PotionEffect] {
        &self.0
    }
    pub fn has(&self, key: &Key) -> bool {
        self.0.iter().any(|effect| &effect.effect == key)
    }
    pub fn add(&mut self, effect: PotionEffect, overwrite: bool) -> bool {
        if let Some(current) = self
            .0
            .iter_mut()
            .find(|current| current.effect == effect.effect)
        {
            if !overwrite || *current == effect {
                return false;
            }
            *current = effect;
        } else {
            self.0.push(effect);
        }
        true
    }
    pub fn remove(&mut self, key: &Key) -> bool {
        let count = self.0.len();
        self.0.retain(|effect| &effect.effect != key);
        count != self.0.len()
    }
    pub fn clear(&mut self) -> bool {
        !std::mem::take(&mut self.0).is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PotionMeta {
    pub base_potion_type: Option<Key>,
    pub effects: PotionEffects,
    pub color: Option<u32>,
    pub custom_potion_name: Option<String>,
}
impl PotionMeta {
    pub fn set_main_effect(&mut self, key: &Key) -> bool {
        if let Some(index) = self
            .effects
            .0
            .iter()
            .position(|effect| &effect.effect == key)
            .filter(|index| *index > 0)
        {
            self.effects.0.swap(0, index);
            return true;
        }
        false
    }
    pub fn effective_color(
        &self,
        resolve: impl FnOnce(Option<&Key>, &[PotionEffect]) -> u32,
    ) -> u32 {
        self.color
            .unwrap_or_else(|| resolve(self.base_potion_type.as_ref(), self.effects.entries()))
    }
}
pub type SuspiciousStewMeta = PotionEffects;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShieldMeta {
    pub banner: BannerMeta,
    pub base_color: Option<DyeColor>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerProfile {
    pub id: Option<[u8; 16]>,
    pub name: Option<String>,
    pub properties: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkullMeta {
    pub profile: Option<PlayerProfile>,
    pub note_block_sound: Option<Key>,
}
impl SkullMeta {
    pub fn owner(&self) -> Option<&str> {
        self.profile.as_ref()?.name.as_deref()
    }
    pub fn set_owner(&mut self, name: Option<String>) -> bool {
        if name
            .as_ref()
            .is_some_and(|name| name.encode_utf16().count() > 16)
        {
            return false;
        }
        self.profile = name.map(|name| PlayerProfile {
            name: Some(name),
            ..PlayerProfile::default()
        });
        true
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    pub entity_type: Key,
    pub data: CustomItemTagContainer,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpawnEggMeta {
    pub entity: Option<EntitySnapshot>,
}
impl SpawnEggMeta {
    pub fn custom_spawned_type(&self) -> Option<&Key> {
        self.entity.as_ref().map(|entity| &entity.entity_type)
    }
    pub fn set_custom_spawned_type(&mut self, ty: Option<Key>) {
        self.entity = ty.map(|entity_type| EntitySnapshot {
            entity_type,
            data: CustomItemTagContainer::default(),
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TropicalFishPattern {
    Kob,
    Sunstreak,
    Snooper,
    Dasher,
    Brinely,
    Spotty,
    Flopper,
    Stripey,
    Glitter,
    Blockfish,
    Betty,
    Clayfish,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TropicalFishBucketMeta {
    pub pattern: Option<TropicalFishPattern>,
    pub body_color: Option<DyeColor>,
    pub pattern_color: Option<DyeColor>,
}
impl TropicalFishBucketMeta {
    pub fn has_variant(&self) -> bool {
        self.pattern.is_some() && self.body_color.is_some() && self.pattern_color.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WritableBookMeta {
    pages: Vec<String>,
}
impl WritableBookMeta {
    pub const MAX_PAGES: usize = 100;
    pub const MAX_PAGE_LENGTH: usize = 1024;
    pub fn pages(&self) -> &[String] {
        &self.pages
    }
    pub fn page(&self, page: usize) -> Option<&str> {
        self.pages.get(page.checked_sub(1)?).map(String::as_str)
    }
    pub fn set_page(&mut self, page: usize, content: String) -> InventoryResult<()> {
        let index = page
            .checked_sub(1)
            .ok_or(InventoryError::InvalidValue("book page"))?;
        *self
            .pages
            .get_mut(index)
            .ok_or(InventoryError::InvalidValue("book page"))? = bounded_page(content);
        Ok(())
    }
    pub fn set_pages(&mut self, pages: impl IntoIterator<Item = String>) {
        self.pages = pages
            .into_iter()
            .take(Self::MAX_PAGES)
            .map(bounded_page)
            .collect();
    }
    pub fn add_pages(&mut self, pages: impl IntoIterator<Item = String>) {
        self.pages.extend(
            pages
                .into_iter()
                .take(Self::MAX_PAGES - self.pages.len())
                .map(bounded_page),
        );
    }
}
fn bounded_page(mut content: String) -> String {
    let mut length = 0;
    let end = content.char_indices().find_map(|(index, ch)| {
        length += ch.len_utf16();
        (length > WritableBookMeta::MAX_PAGE_LENGTH).then_some(index)
    });
    if let Some(end) = end {
        content.truncate(end);
    }
    content
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BookGeneration {
    Original,
    CopyOfOriginal,
    CopyOfCopy,
    Tattered,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BookMeta {
    pub pages: WritableBookMeta,
    title: Option<String>,
    pub author: Option<String>,
    pub generation: Option<BookGeneration>,
}
impl BookMeta {
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
    pub fn set_title(&mut self, title: Option<String>) -> bool {
        if title
            .as_ref()
            .is_some_and(|title| title.encode_utf16().count() > 32)
        {
            return false;
        }
        self.title = title;
        true
    }
}
