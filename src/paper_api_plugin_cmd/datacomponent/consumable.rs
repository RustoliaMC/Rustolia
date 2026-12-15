use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ItemUseAnimation {
    None,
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

#[derive(Clone, Debug, PartialEq)]
pub struct PotionEffect {
    pub effect_type: Key,
    pub duration: i32,
    pub amplifier: u8,
    pub ambient: bool,
    pub particles: bool,
    pub icon: bool,
    pub color: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApplyStatusEffects {
    effects: Vec<PotionEffect>,
    probability: f32,
}

impl ApplyStatusEffects {
    pub fn effects(&self) -> &[PotionEffect] {
        &self.effects
    }
    pub fn probability(&self) -> f32 {
        self.probability
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeleportRandomly {
    diameter: f32,
    directional_particles: bool,
}

impl TeleportRandomly {
    pub fn diameter(&self) -> f32 {
        self.diameter
    }
    pub fn directional_particles(&self) -> bool {
        self.directional_particles
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConsumeEffect {
    ApplyStatusEffects(ApplyStatusEffects),
    RemoveStatusEffects(RegistryKeySet),
    ClearAllStatusEffects,
    PlaySound(Key),
    TeleportRandomly(TeleportRandomly),
}

impl ConsumeEffect {
    pub fn apply_status_effects(
        effects: Vec<PotionEffect>,
        probability: f32,
    ) -> Result<Self, ComponentError> {
        check(
            float_range(probability, 0.0, 1.0),
            "probability must be in 0..=1",
        )?;
        Ok(Self::ApplyStatusEffects(ApplyStatusEffects {
            effects,
            probability,
        }))
    }

    pub fn remove_effects(types: RegistryKeySet) -> Self {
        Self::RemoveStatusEffects(types)
    }

    pub fn clear_all_status_effects() -> Self {
        Self::ClearAllStatusEffects
    }

    pub fn play_sound_consume_effect(sound: Key) -> Self {
        Self::PlaySound(sound)
    }

    pub fn teleport_randomly_effect(diameter: f32) -> Result<Self, ComponentError> {
        Self::teleport_randomly_with_particles(diameter, true)
    }

    pub fn teleport_randomly_with_particles(
        diameter: f32,
        directional_particles: bool,
    ) -> Result<Self, ComponentError> {
        check(positive(diameter), "teleport diameter must be positive")?;
        Ok(Self::TeleportRandomly(TeleportRandomly {
            diameter,
            directional_particles,
        }))
    }
}

component! {
    Consumable, ConsumableBuilder() {
        copy { consume_seconds: f32 = 1.6, animation: ItemUseAnimation = ItemUseAnimation::Eat, has_consume_particles: bool = true }
        borrow {
            sound: Key => Key = Key::minecraft("entity.generic.eat"),
            consume_effects: Vec<ConsumeEffect> => [ConsumeEffect] = Vec::new(),
        }
        optional {}
        set { consume_seconds: f32, animation: ItemUseAnimation, sound: Key, has_consume_particles: bool }
        validate |value| check(nonnegative(value.consume_seconds), "consume time must be nonnegative")
    }
}
append!(
    ConsumableBuilder,
    consume_effects,
    add_effect,
    add_effects,
    ConsumeEffect
);
buildable!(Consumable, ConsumableBuilder);

impl ConsumableBuilder {
    pub fn effects(mut self, effects: Vec<ConsumeEffect>) -> Self {
        self.0.consume_effects = effects;
        self
    }
}

list_component!(DeathProtection, DeathProtectionBuilder, death_effects: ConsumeEffect, add_effect, add_effects, |_value| Ok(()));

component! {
    FoodProperties, FoodPropertiesBuilder() {
        copy { nutrition: i32 = 0, saturation: f32 = 0.0, can_always_eat: bool = false }
        borrow {}
        optional {}
        set { nutrition: i32, saturation: f32, can_always_eat: bool }
        validate |value| check(value.nutrition >= 0, "nutrition must be nonnegative")
    }
}
buildable!(FoodProperties, FoodPropertiesBuilder);

component! {
    UseCooldown, UseCooldownBuilder(seconds: f32) {
        copy { seconds: f32 = seconds }
        borrow {}
        optional { cooldown_group: Key = None }
        set { cooldown_group: Option<Key> }
        validate |value| check(positive(value.seconds), "cooldown seconds must be positive")
    }
}

component! {
    UseEffects, UseEffectsBuilder() {
        copy { can_sprint: bool = false, interact_vibrations: bool = true, speed_multiplier: f32 = 0.2 }
        borrow {}
        optional {}
        set { can_sprint: bool, interact_vibrations: bool, speed_multiplier: f32 }
        validate |value| check(float_range(value.speed_multiplier, 0.0, 1.0), "speed multiplier must be in 0..=1")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PotionType {
    pub key: Key,
    pub effects: Vec<PotionEffect>,
}

component! {
    PotionContents, PotionContentsBuilder() {
        copy { custom_color: Option<Color> = None }
        borrow { custom_effects: Vec<PotionEffect> => [PotionEffect] = Vec::new() }
        optional { potion: PotionType = None, custom_name: String = None }
        set { potion: Option<PotionType>, custom_color: Option<Color>, custom_name: Option<String> }
        validate |value| check(value.custom_name.as_ref().is_none_or(|name| name.encode_utf16().count() <= 32_767),
            "custom potion name cannot exceed 32767 UTF-16 code units")
    }
}
append!(
    PotionContentsBuilder,
    custom_effects,
    add_custom_effect,
    add_custom_effects,
    PotionEffect
);

impl PotionContents {
    pub fn all_effects(&self) -> impl Iterator<Item = &PotionEffect> {
        self.potion
            .iter()
            .flat_map(|potion| potion.effects.iter())
            .chain(&self.custom_effects)
    }

    pub fn compute_effective_color(&self) -> Color {
        if let Some(color) = self.custom_color {
            return color;
        }
        let sum = self.all_effects().filter(|effect| effect.particles).fold(
            [0_u64; 4],
            |mut sum, effect| {
                let [red, green, blue] = effect.color.channels();
                let weight = u64::from(effect.amplifier) + 1;
                sum[0] += weight * u64::from(red);
                sum[1] += weight * u64::from(green);
                sum[2] += weight * u64::from(blue);
                sum[3] += weight;
                sum
            },
        );
        let [red, green, blue, weight] = sum;
        let Some(weight) = std::num::NonZeroU64::new(weight) else {
            return Color::from_argb(0xff38_5dc6);
        };
        let weight = weight.get();
        Color::rgb(
            (red / weight) as u8,
            (green / weight) as u8,
            (blue / weight) as u8,
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SuspiciousEffectEntry {
    pub effect_type: Key,
    pub duration: i32,
}

list_component!(SuspiciousStewEffects, SuspiciousStewEffectsBuilder, effects: SuspiciousEffectEntry, add, add_all, |_value| Ok(()));

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VillagerFood(i32);

impl VillagerFood {
    pub fn new(nutrition: i32) -> Result<Self, ComponentError> {
        check(nutrition > 0, "villager nutrition must be positive")?;
        Ok(Self(nutrition))
    }

    pub fn nutrition(self) -> i32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OminousBottleAmplifier(i32);

impl OminousBottleAmplifier {
    pub fn new(amplifier: i32) -> Result<Self, ComponentError> {
        check(
            (0..=4).contains(&amplifier),
            "ominous bottle amplifier must be in 0..=4",
        )?;
        Ok(Self(amplifier))
    }

    pub fn amplifier(self) -> i32 {
        self.0
    }
}
