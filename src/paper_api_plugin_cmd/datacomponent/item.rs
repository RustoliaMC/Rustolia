use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BannerPattern {
    pub pattern: Key,
    pub color: DyeColor,
}

list_component!(BannerPatternLayers, BannerPatternLayersBuilder, patterns: BannerPattern, add, add_all, |_value| Ok(()));
list_component!(BundleContents, BundleContentsBuilder, contents: ItemStack, add, add_all, |value|
    check(!value.contents.iter().any(ItemStack::is_empty), "bundle stacks cannot be empty"));
list_component!(ChargedProjectiles, ChargedProjectilesBuilder, projectiles: ItemStack, add, add_all, |value|
    check(!value.projectiles.iter().any(ItemStack::is_empty), "charged projectiles cannot be empty"));

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemContainerContents(Vec<ItemStack>);

impl ItemContainerContents {
    pub fn new(items: impl IntoIterator<Item = ItemStack>) -> Result<Self, ComponentError> {
        Self::builder().add_all(items).build()
    }

    pub fn builder() -> ItemContainerContentsBuilder {
        ItemContainerContentsBuilder(Self::default())
    }

    pub fn contents(&self) -> &[ItemStack] {
        &self.0
    }
}

#[derive(Clone, Debug)]
pub struct ItemContainerContentsBuilder(ItemContainerContents);

impl ItemContainerContentsBuilder {
    #[allow(clippy::should_implement_trait)] // Paper names its collection builder method add.
    pub fn add(mut self, item: ItemStack) -> Self {
        self.0.0.push(item);
        self
    }

    pub fn add_all(mut self, items: impl IntoIterator<Item = ItemStack>) -> Self {
        self.0.0.extend(items);
        self
    }

    pub fn build(self) -> Result<ItemContainerContents, ComponentError> {
        <Self as DataComponentBuilder<ItemContainerContents>>::build(self)
    }
}

impl DataComponentBuilder<ItemContainerContents> for ItemContainerContentsBuilder {
    fn build(mut self) -> Result<ItemContainerContents, ComponentError> {
        let items = &mut self.0.0;
        check(
            items.len() <= 256,
            "container cannot contain more than 256 slots",
        )?;
        items.truncate(
            items
                .iter()
                .rposition(|item| !item.is_empty())
                .map_or(0, |last| last + 1),
        );
        for item in items.iter_mut().filter(|item| item.is_empty()) {
            *item = ItemStack::new(Key::minecraft("air"), 0);
        }
        Ok(self.0)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BlockItemDataProperties(BTreeMap<String, String>);

/// Block state properties are interpreted against the host's block state schema.
pub trait BlockStateRegistry {
    fn default_data(&self, block_type: &Key) -> BlockData;
    fn accepts_property(&self, block_type: &Key, name: &str, value: &str) -> bool;
}

impl BlockItemDataProperties {
    pub fn builder() -> BlockItemDataPropertiesBuilder {
        BlockItemDataPropertiesBuilder
    }

    /// Imports stored component data. The public Paper builder has no setters.
    pub fn from_properties(properties: BTreeMap<String, String>) -> Self {
        Self(properties)
    }

    pub fn create_block_data(
        &self,
        block_type: &Key,
        registry: &impl BlockStateRegistry,
    ) -> BlockData {
        self.apply_to(&registry.default_data(block_type), registry)
    }

    pub fn apply_to(
        &self,
        block_data: &BlockData,
        registry: &impl BlockStateRegistry,
    ) -> BlockData {
        let mut result = block_data.clone();
        for (property, value) in &self.0 {
            if registry.accepts_property(&block_data.block_type, property, value) {
                result.properties.insert(property.clone(), value.clone());
            }
        }
        result
    }
}

pub struct BlockItemDataPropertiesBuilder;

impl BlockItemDataPropertiesBuilder {
    pub fn build(self) -> Result<BlockItemDataProperties, ComponentError> {
        Ok(BlockItemDataProperties::default())
    }
}

impl DataComponentBuilder<BlockItemDataProperties> for BlockItemDataPropertiesBuilder {
    fn build(self) -> Result<BlockItemDataProperties, ComponentError> {
        self.build()
    }
}

component! {
    CustomModelData, CustomModelDataBuilder() {
        copy {}
        borrow {
            floats: Vec<f32> => [f32] = Vec::new(), flags: Vec<bool> => [bool] = Vec::new(),
            strings: Vec<String> => [String] = Vec::new(), colors: Vec<Color> => [Color] = Vec::new(),
        }
        optional {}
        set {}
        validate |_value| Ok(())
    }
}
append!(CustomModelDataBuilder, floats, add_float, add_floats, f32);
append!(CustomModelDataBuilder, flags, add_flag, add_flags, bool);
append!(
    CustomModelDataBuilder,
    strings,
    add_string,
    add_strings,
    String
);

impl CustomModelDataBuilder {
    pub fn add_color(mut self, color: Color) -> Self {
        self.0.colors.push(color.opaque());
        self
    }

    pub fn add_colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        self.0.colors.extend(colors.into_iter().map(Color::opaque));
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamageResistant(RegistryKeySet);

impl DamageResistant {
    pub fn new(types: RegistryKeySet) -> Self {
        Self(types)
    }
    pub fn types(&self) -> &RegistryKeySet {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repairable(RegistryKeySet);

impl Repairable {
    pub fn new(types: RegistryKeySet) -> Self {
        Self(types)
    }
    pub fn types(&self) -> &RegistryKeySet {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DyedItemColor(Color);

impl DyedItemColor {
    pub fn new(color: Color) -> Self {
        Self(color.opaque())
    }
    pub fn builder() -> DyedItemColorBuilder {
        DyedItemColorBuilder(Color::WHITE)
    }
    pub fn color(self) -> Color {
        self.0
    }
}

pub struct DyedItemColorBuilder(Color);

impl DyedItemColorBuilder {
    pub fn color(self, color: Color) -> Self {
        Self(color)
    }
    pub fn build(self) -> Result<DyedItemColor, ComponentError> {
        Ok(DyedItemColor::new(self.0))
    }
}

impl DataComponentBuilder<DyedItemColor> for DyedItemColorBuilder {
    fn build(self) -> Result<DyedItemColor, ComponentError> {
        self.build()
    }
}

/// A map color value for callers that use the pre-26.3 view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapItemColor(DyedItemColor);

impl MapItemColor {
    pub fn new(color: Color) -> Self {
        Self(DyedItemColor::new(color))
    }
    pub fn color(self) -> Color {
        self.0.color()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Enchantable(i32);

impl Enchantable {
    pub fn new(level: i32) -> Result<Self, ComponentError> {
        check(level > 0, "enchantability must be positive")?;
        Ok(Self(level))
    }
    pub fn value(self) -> i32 {
        self.0
    }
}

component! {
    Equippable, EquippableBuilder(slot: EquipmentSlot) {
        copy {
            slot: EquipmentSlot = slot, dispensable: bool = true, swappable: bool = true,
            damage_on_hurt: bool = true, equip_on_interact: bool = false, can_be_sheared: bool = false,
        }
        borrow {
            equip_sound: Key => Key = Key::minecraft("item.armor.equip_generic"),
            shear_sound: Key => Key = Key::minecraft("item.shears.snip"),
        }
        optional { asset_id: Key = None, camera_overlay: Key = None, allowed_entities: RegistryKeySet = None }
        set {
            equip_sound: Key, shear_sound: Key, dispensable: bool, swappable: bool, damage_on_hurt: bool,
            equip_on_interact: bool, can_be_sheared: bool, asset_id: Option<Key>,
            camera_overlay: Option<Key>, allowed_entities: Option<RegistryKeySet>,
        }
        validate |_value| Ok(())
    }
}
buildable!(Equippable, EquippableBuilder);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FireworkShape {
    Ball,
    LargeBall,
    Star,
    Creeper,
    Burst,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FireworkEffect {
    pub shape: FireworkShape,
    pub colors: Vec<Color>,
    pub fade_colors: Vec<Color>,
    pub trail: bool,
    pub flicker: bool,
}

component! {
    Fireworks, FireworksBuilder() {
        copy { flight_duration: i32 = 0 }
        borrow { effects: Vec<FireworkEffect> => [FireworkEffect] = Vec::new() }
        optional {}
        set { flight_duration: i32 }
        validate |value| {
            check((0..=255).contains(&value.flight_duration), "flight duration must be in 0..=255")?;
            check(value.effects.len() <= 256, "cannot have more than 256 firework effects")
        }
    }
}
append!(
    FireworksBuilder,
    effects,
    add_effect,
    add_effects,
    FireworkEffect
);

impl Fireworks {
    pub fn new(effects: Vec<FireworkEffect>, flight_duration: i32) -> Result<Self, ComponentError> {
        Self::builder()
            .add_effects(effects)
            .flight_duration(flight_duration)
            .build()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PropertyPredicate {
    Exact(String),
    Range {
        min: Option<String>,
        max: Option<String>,
    },
}

/// Host-readable representation of the block predicate used by adventure mode.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BlockPredicate {
    pub blocks: Option<RegistryKeySet>,
    pub state: BTreeMap<String, PropertyPredicate>,
    pub nbt_snbt: Option<String>,
}

list_component!(ItemAdventurePredicate, ItemAdventurePredicateBuilder,
    predicates: BlockPredicate, add_predicate, add_predicates, |_value| Ok(()));

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArmorTrim {
    pub material: Key,
    pub pattern: Key,
}

component! {
    ItemArmorTrim, ItemArmorTrimBuilder(armor_trim: ArmorTrim) {
        copy {}
        borrow { armor_trim: ArmorTrim => ArmorTrim = armor_trim }
        optional {}
        set { armor_trim: ArmorTrim }
        validate |_value| Ok(())
    }
}

component! {
    ItemEnchantments, ItemEnchantmentsBuilder() {
        copy {}
        borrow { enchantments: BTreeMap<Key, i32> => BTreeMap<Key, i32> = BTreeMap::new() }
        optional {}
        set {}
        validate |value| check(value.enchantments.values().all(|level| (1..=255).contains(level)), "enchantment levels must be in 1..=255")
    }
}

impl ItemEnchantments {
    pub fn new(enchantments: BTreeMap<Key, i32>) -> Result<Self, ComponentError> {
        Self::builder().add_all(enchantments).build()
    }
}

impl ItemEnchantmentsBuilder {
    pub fn add(mut self, enchantment: Key, level: i32) -> Self {
        self.0.enchantments.insert(enchantment, level);
        self
    }

    pub fn add_all(mut self, values: impl IntoIterator<Item = (Key, i32)>) -> Self {
        self.0.enchantments.extend(values);
        self
    }
}

component! {
    JukeboxPlayable, JukeboxPlayableBuilder(jukebox_song: Key) {
        copy {}
        borrow { jukebox_song: Key => Key = jukebox_song }
        optional {}
        set { jukebox_song: Key }
        validate |_value| Ok(())
    }
}

component! {
    LodestoneTracker, LodestoneTrackerBuilder() {
        copy { tracked: bool = true }
        borrow {}
        optional { location: Location = None }
        set { tracked: bool }
        validate |value| check(value.location.as_ref().is_none_or(|location| {
            [location.x, location.y, location.z].into_iter().all(|coord| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&coord))
        }), "lodestone position is out of bounds")
    }
}

impl LodestoneTracker {
    pub fn new(location: Option<Location>, tracked: bool) -> Result<Self, ComponentError> {
        Self::builder().location(location).tracked(tracked).build()
    }

    pub fn loaded_location(&self, is_loaded: impl FnOnce(&Key) -> bool) -> Option<&Location> {
        self.location()
            .filter(|location| is_loaded(&location.world))
    }
}

impl LodestoneTrackerBuilder {
    pub fn location(mut self, location: Option<Location>) -> Self {
        self.0.location = location.map(|location| Location {
            x: location.x.floor(),
            y: location.y.floor(),
            z: location.z.floor(),
            yaw: 0.0,
            pitch: 0.0,
            ..location
        });
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecorationEntry {
    pub decoration_type: Key,
    pub x: f64,
    pub z: f64,
    pub rotation: f32,
}

impl DecorationEntry {
    pub fn r#type(&self) -> &Key {
        &self.decoration_type
    }
    pub fn x(&self) -> f64 {
        self.x
    }
    pub fn z(&self) -> f64 {
        self.z
    }
    pub fn rotation(&self) -> f32 {
        self.rotation
    }
}

component! {
    MapDecorations, MapDecorationsBuilder() {
        copy {}
        borrow { decorations: BTreeMap<String, DecorationEntry> => BTreeMap<String, DecorationEntry> = BTreeMap::new() }
        optional {}
        set {}
        validate |_value| Ok(())
    }
}

impl MapDecorations {
    pub fn new(entries: BTreeMap<String, DecorationEntry>) -> Result<Self, ComponentError> {
        Self::builder().put_all(entries).build()
    }
    pub fn decoration_entry(
        decoration_type: Key,
        x: f64,
        z: f64,
        rotation: f32,
    ) -> DecorationEntry {
        DecorationEntry {
            decoration_type,
            x,
            z,
            rotation,
        }
    }
    pub fn decoration(&self, id: &str) -> Option<&DecorationEntry> {
        self.decorations.get(id)
    }
}

impl MapDecorationsBuilder {
    pub fn put(mut self, id: impl Into<String>, entry: DecorationEntry) -> Self {
        self.0.decorations.insert(id.into(), entry);
        self
    }
    pub fn put_all(mut self, entries: impl IntoIterator<Item = (String, DecorationEntry)>) -> Self {
        self.0.decorations.extend(entries);
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapId(i32);

impl MapId {
    pub fn new(id: i32) -> Self {
        Self(id)
    }
    pub fn id(self) -> i32 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MobVisibility {
    targeting_entity_types: RegistryKeySet,
    visibility: f32,
}

impl MobVisibility {
    pub fn new(
        targeting_entity_types: RegistryKeySet,
        visibility: f32,
    ) -> Result<Self, ComponentError> {
        check(
            float_range(visibility, 0.0, 10.0),
            "visibility must be in 0..=10",
        )?;
        Ok(Self {
            targeting_entity_types,
            visibility,
        })
    }
    pub fn targeting_entity_types(&self) -> &RegistryKeySet {
        &self.targeting_entity_types
    }
    pub fn visibility(&self) -> f32 {
        self.visibility
    }
}

component! {
    PotDecorations, PotDecorationsBuilder() {
        copy {}
        borrow {}
        optional { back: Key = None, left: Key = None, right: Key = None, front: Key = None }
        set { back: Option<Key>, left: Option<Key>, right: Option<Key>, front: Option<Key> }
        validate |_value| Ok(())
    }
}

impl PotDecorations {
    pub fn new(
        back: Option<Key>,
        left: Option<Key>,
        right: Option<Key>,
        front: Option<Key>,
    ) -> Self {
        Self {
            back,
            left,
            right,
            front,
        }
    }
}

component! {
    SeededContainerLoot, SeededContainerLootBuilder(loot_table: Key) {
        copy { seed: i64 = 0 }
        borrow { loot_table: Key => Key = loot_table }
        optional {}
        set { seed: i64, loot_table: Key }
        validate |_value| Ok(())
    }
}

impl SeededContainerLoot {
    pub fn new(loot_table: Key, seed: i64) -> Self {
        Self { loot_table, seed }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolRule {
    blocks: RegistryKeySet,
    speed: Option<f32>,
    correct_for_drops: TriState,
}

impl ToolRule {
    pub fn blocks(&self) -> &RegistryKeySet {
        &self.blocks
    }
    pub fn speed(&self) -> Option<f32> {
        self.speed
    }
    pub fn correct_for_drops(&self) -> TriState {
        self.correct_for_drops
    }
}

component! {
    Tool, ToolBuilder() {
        copy { default_mining_speed: f32 = 1.0, damage_per_block: i32 = 1, can_destroy_blocks_in_creative: bool = true }
        borrow { rules: Vec<ToolRule> => [ToolRule] = Vec::new() }
        optional {}
        set { default_mining_speed: f32, damage_per_block: i32, can_destroy_blocks_in_creative: bool }
        validate |value| check(value.damage_per_block >= 0, "damage per block must be nonnegative")
    }
}
append!(ToolBuilder, rules, add_rule, add_rules, ToolRule);

impl Tool {
    pub fn rule(
        blocks: RegistryKeySet,
        speed: Option<f32>,
        correct_for_drops: TriState,
    ) -> Result<ToolRule, ComponentError> {
        check(
            speed.is_none_or(positive),
            "tool rule speed must be positive",
        )?;
        Ok(ToolRule {
            blocks,
            speed,
            correct_for_drops,
        })
    }
}

component! {
    TooltipDisplay, TooltipDisplayBuilder() {
        copy { hide_tooltip: bool = false }
        borrow { hidden_components: Vec<DataComponentType> => [DataComponentType] = Vec::new() }
        optional {}
        set { hide_tooltip: bool }
        validate |_value| Ok(())
    }
}

impl TooltipDisplayBuilder {
    pub fn add_hidden_components(
        mut self,
        components: impl IntoIterator<Item = DataComponentType>,
    ) -> Self {
        for component in components {
            if !self.0.hidden_components.contains(&component) {
                self.0.hidden_components.push(component);
            }
        }
        self
    }
    pub fn hidden_components(
        self,
        components: impl IntoIterator<Item = DataComponentType>,
    ) -> Self {
        self.add_hidden_components(components)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UseRemainder(ItemStack);

impl UseRemainder {
    pub fn new(stack: ItemStack) -> Result<Self, ComponentError> {
        check(!stack.is_empty(), "use remainder cannot be empty")?;
        Ok(Self(stack))
    }
    pub fn transform_into(&self) -> ItemStack {
        self.0.clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SulfurCubeContent(ItemStack);

impl SulfurCubeContent {
    pub fn new(stack: ItemStack) -> Result<Self, ComponentError> {
        check(!stack.is_empty(), "absorbed item cannot be empty")?;
        Ok(Self(stack))
    }
    pub fn absorbed_item(&self) -> ItemStack {
        self.0.clone()
    }
}
