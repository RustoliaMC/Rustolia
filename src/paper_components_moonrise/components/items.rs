use super::*;
use std::collections::BTreeMap;

/// The sound holder is a registry reference when known and a variable-range event otherwise.
pub fn resolve_sound(key: Key, registered: impl FnOnce(&Key) -> bool) -> Sound {
    if registered(&key) {
        Sound::Reference(key)
    } else {
        Sound::Direct {
            sound_id: key,
            range: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemUseAnimation {
    None,
    #[default]
    Eat,
    Drink,
    Block,
    Bow,
    Trident,
    Crossbow,
    Spyglass,
    TootHorn,
    Brush,
    Bundle,
    Spear,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperConsumable {
    #[serde(default = "consume_time", skip_serializing_if = "default_consume_time")]
    pub consume_seconds: f32,
    #[serde(default, skip_serializing_if = "default_animation")]
    pub animation: ItemUseAnimation,
    #[serde(default = "eat_sound", skip_serializing_if = "default_eat_sound")]
    pub sound: Sound,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub has_consume_particles: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_consume_effects: Vec<PaperConsumableEffect>,
}

fn consume_time() -> f32 {
    1.6
}
fn default_consume_time(value: &f32) -> bool {
    *value == consume_time()
}
fn default_animation(value: &ItemUseAnimation) -> bool {
    *value == ItemUseAnimation::Eat
}
fn eat_sound() -> Sound {
    Sound::Reference(Key::parse("minecraft:entity.generic.eat").expect("constant sound key"))
}
fn default_eat_sound(value: &Sound) -> bool {
    *value == eat_sound()
}

impl Default for PaperConsumable {
    fn default() -> Self {
        Self {
            consume_seconds: consume_time(),
            animation: ItemUseAnimation::Eat,
            sound: eat_sound(),
            has_consume_particles: true,
            on_consume_effects: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperFoodProperties {
    pub nutrition: i32,
    pub saturation: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_always_eat: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperUseCooldown {
    pub seconds: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_group: Option<Key>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaperUseEffects {
    #[serde(skip_serializing_if = "is_false")]
    pub can_sprint: bool,
    #[serde(skip_serializing_if = "is_true")]
    pub interact_vibrations: bool,
    #[serde(skip_serializing_if = "default_use_speed")]
    pub speed_multiplier: f32,
}

fn default_use_speed(value: &f32) -> bool {
    *value == 0.2
}

impl Default for PaperUseEffects {
    fn default() -> Self {
        Self {
            can_sprint: false,
            interact_vibrations: true,
            speed_multiplier: 0.2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperOminousBottleAmplifier(pub i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperEnchantable {
    pub value: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperVillagerFood {
    pub nutrition: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperRepairable {
    pub items: HolderSet,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperDamageResistant {
    pub types: HolderSet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct PaperDyedItemColor(i32);

impl PaperDyedItemColor {
    pub const fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        Self(((red as i32) << 16) | ((green as i32) << 8) | blue as i32)
    }

    pub const fn rgb(self) -> [u8; 3] {
        [(self.0 >> 16) as u8, (self.0 >> 8) as u8, self.0 as u8]
    }
}

impl Default for PaperDyedItemColor {
    fn default() -> Self {
        Self(0xff_ffff)
    }
}

impl<'de> Deserialize<'de> for PaperDyedItemColor {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Form {
            Packed(i32),
            Channels([f32; 3]),
        }
        Ok(match Form::deserialize(source)? {
            Form::Packed(value) => Self(value),
            Form::Channels(rgb) => {
                let [r, g, b] = rgb.map(|channel| (channel * 255.0).floor() as u8);
                Self(Self::from_rgb(r, g, b).0 | (255 << 24))
            }
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    #[default]
    Black,
}

impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];
    pub fn from_wool_data(value: u8) -> Option<Self> {
        Self::ALL.get(usize::from(value)).copied()
    }
    pub const fn wool_data(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperBlockItemDataProperties(pub BTreeMap<String, String>);

impl PaperBlockItemDataProperties {
    pub fn property(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
    pub fn apply_to(&self, mut set_property: impl FnMut(&str, &str)) {
        for (name, value) in &self.0 {
            set_property(name, value);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperItemEnchantments(pub BTreeMap<Key, u8>);

impl PaperItemEnchantments {
    pub fn level(&self, enchantment: &Key) -> u8 {
        self.0.get(enchantment).copied().unwrap_or(0)
    }
    pub fn set(&mut self, key: Key, level: i32) -> Result<(), ComponentError> {
        check(
            (1..=255).contains(&level),
            "enchantment level must be in 1..=255",
        )?;
        self.0.insert(key, level as u8);
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperItemTool {
    pub rules: Vec<ToolRule>,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub default_mining_speed: f32,
    #[serde(default = "one_damage", skip_serializing_if = "is_one_damage")]
    pub damage_per_block: i32,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub can_destroy_blocks_in_creative: bool,
}

fn one_damage() -> i32 {
    1
}
fn is_one_damage(value: &i32) -> bool {
    *value == 1
}

impl Default for PaperItemTool {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            default_mining_speed: 1.0,
            damage_per_block: 1,
            can_destroy_blocks_in_creative: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolRule {
    pub blocks: HolderSet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correct_for_drops: Option<bool>,
}

impl PaperItemTool {
    pub fn mining_speed(&self, block: &Key, tags: impl Fn(&Key) -> Vec<Key>) -> f32 {
        self.rules
            .iter()
            .find_map(|rule| rule.speed.filter(|_| rule.blocks.contains(block, &tags)))
            .unwrap_or(self.default_mining_speed)
    }
    pub fn correct_for_drops(&self, block: &Key, tags: impl Fn(&Key) -> Vec<Key>) -> bool {
        self.rules
            .iter()
            .find_map(|rule| {
                rule.correct_for_drops
                    .filter(|_| rule.blocks.contains(block, &tags))
            })
            .unwrap_or(false)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperDeathProtection {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub death_effects: Vec<PaperConsumableEffect>,
}

pub fn clear_all_status_effects() -> PaperConsumableEffect {
    PaperConsumableEffect::ClearAllEffects
}
pub fn remove_status_effects(effects: HolderSet) -> PaperConsumableEffect {
    PaperConsumableEffect::RemoveEffects { effects }
}
pub fn play_sound(sound: Sound) -> PaperConsumableEffect {
    PaperConsumableEffect::PlaySound { sound }
}
pub fn apply_status_effects(
    effects: Vec<EffectInstance>,
    probability: f32,
) -> Result<PaperConsumableEffect, ComponentError> {
    check(
        (0.0..=1.0).contains(&probability),
        "effect probability must be in 0..=1",
    )?;
    Ok(PaperConsumableEffect::ApplyEffects {
        effects,
        probability,
    })
}
pub fn teleport_randomly(
    diameter: f32,
    directional_particles: bool,
) -> Result<PaperConsumableEffect, ComponentError> {
    check(
        diameter.is_finite() && diameter > 0.0,
        "teleport diameter must be positive",
    )?;
    Ok(PaperConsumableEffect::TeleportRandomly {
        diameter,
        directional_particles,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperMapId(pub i32);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperBannerPatternLayers(pub Vec<BannerPatternLayer>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BannerPatternLayer {
    pub pattern: RegistryValue<Value>,
    pub color: DyeColor,
}

impl BannerPatternLayer {
    pub fn pattern_key(&self) -> Result<&Key, ComponentError> {
        match &self.pattern {
            RegistryValue::Reference(key) => Ok(key),
            RegistryValue::Direct(_) => Err(ComponentError(
                "inlined banner pattern has no API key".into(),
            )),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperPotDecorations {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<ItemTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<ItemTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<ItemTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<ItemTemplate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperUseRemainder(pub ItemTemplate);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperBundleContents(pub Vec<ItemTemplate>);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperChargedProjectiles(pub Vec<ItemTemplate>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaperItemContainerContents(pub Vec<Option<ItemTemplate>>);

#[derive(Serialize, Deserialize)]
struct Slot {
    slot: u8,
    item: ItemTemplate,
}

impl Serialize for PaperItemContainerContents {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.len() > 256 {
            return Err(serde::ser::Error::custom("container exceeds 256 slots"));
        }
        self.0
            .iter()
            .enumerate()
            .filter_map(|(slot, item)| {
                item.as_ref().map(|item| Slot {
                    slot: slot as u8,
                    item: item.clone(),
                })
            })
            .collect::<Vec<_>>()
            .serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for PaperItemContainerContents {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        let slots = Vec::<Slot>::deserialize(source)?;
        let mut items = Vec::new();
        for Slot { slot, item } in slots {
            let index = usize::from(slot);
            if items.len() <= index {
                items.resize(index + 1, None);
            }
            items[index] = Some(item);
        }
        Ok(Self(items))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireworkShape {
    SmallBall,
    LargeBall,
    Star,
    Creeper,
    Burst,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FireworkExplosion {
    pub shape: FireworkShape,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<PaperDyedItemColor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fade_colors: Vec<PaperDyedItemColor>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_trail: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_twinkle: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperFireworks {
    #[serde(default, skip_serializing_if = "zero_byte")]
    pub flight_duration: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explosions: Vec<FireworkExplosion>,
}

fn zero_byte(value: &u8) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PaperPotionContents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub potion: Option<Key>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_color: Option<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom_effects: Vec<EffectInstance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
}

impl<'de> Deserialize<'de> for PaperPotionContents {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Form {
            Simple(Key),
            Full {
                potion: Option<Key>,
                custom_color: Option<i32>,
                #[serde(default)]
                custom_effects: Vec<EffectInstance>,
                custom_name: Option<String>,
            },
        }
        Ok(match Form::deserialize(source)? {
            Form::Simple(potion) => Self {
                potion: Some(potion),
                ..Self::default()
            },
            Form::Full {
                potion,
                custom_color,
                custom_effects,
                custom_name,
            } => Self {
                potion,
                custom_color,
                custom_effects,
                custom_name,
            },
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperSuspiciousStewEffects(pub Vec<StewEffect>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StewEffect {
    pub id: Key,
    #[serde(
        default = "stew_duration",
        skip_serializing_if = "default_stew_duration"
    )]
    pub duration: i32,
}

fn stew_duration() -> i32 {
    160
}
fn default_stew_duration(duration: &i32) -> bool {
    *duration == stew_duration()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaperJukeboxPlayable(pub RegistryValue<Value>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperItemArmorTrim {
    pub material: RegistryValue<Value>,
    pub pattern: RegistryValue<Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaperItemAdventurePredicate(pub Vec<Value>);

impl PaperItemAdventurePredicate {
    pub fn matches(&self, mut evaluate: impl FnMut(&Value) -> bool) -> bool {
        self.0.iter().any(&mut evaluate)
    }
}

impl Serialize for PaperItemAdventurePredicate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.as_slice() {
            [one] => one.serialize(serializer),
            many => many.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for PaperItemAdventurePredicate {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        match Value::deserialize(source)? {
            Value::Object(object) => Ok(Self(vec![Value::Object(object)])),
            Value::Array(values) if !values.is_empty() && values.iter().all(Value::is_object) => {
                Ok(Self(values))
            }
            _ => Err(serde::de::Error::custom(
                "expected one or more block predicates",
            )),
        }
    }
}
