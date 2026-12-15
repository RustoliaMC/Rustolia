use super::*;

component! {
    AttackRange, AttackRangeBuilder() {
        copy {
            min_reach: f32 = 0.0, max_reach: f32 = 3.0,
            min_creative_reach: f32 = 0.0, max_creative_reach: f32 = 5.0,
            hitbox_margin: f32 = 0.3, mob_factor: f32 = 1.0,
        }
        borrow {}
        optional {}
        set { min_reach: f32, max_reach: f32, min_creative_reach: f32, max_creative_reach: f32, hitbox_margin: f32, mob_factor: f32 }
        validate |value| {
            check([value.min_reach, value.max_reach, value.min_creative_reach, value.max_creative_reach]
                .into_iter().all(|reach| float_range(reach, 0.0, 64.0)), "reach must be in 0..=64")?;
            check(float_range(value.hitbox_margin, 0.0, 1.0), "hitbox margin must be in 0..=1")?;
            check(float_range(value.mob_factor, 0.0, 2.0), "mob factor must be in 0..=2")
        }
    }
}

component! {
    DamageReduction, DamageReductionBuilder() {
        copy { horizontal_blocking_angle: f32 = 90.0, base: f32 = 0.0, factor: f32 = 1.0 }
        borrow {}
        optional { damage_type: RegistryKeySet = None }
        set { horizontal_blocking_angle: f32, base: f32, factor: f32, damage_type: Option<RegistryKeySet> }
        validate |value| check(positive(value.horizontal_blocking_angle), "horizontal blocking angle must be positive")
    }
}

impl DamageReduction {
    pub fn r#type(&self) -> Option<&RegistryKeySet> {
        self.damage_type()
    }
}

impl DamageReductionBuilder {
    pub fn r#type(self, value: Option<RegistryKeySet>) -> Self {
        self.damage_type(value)
    }
}

component! {
    ItemDamageFunction, ItemDamageFunctionBuilder() {
        copy { threshold: f32 = 1.0, base: f32 = 0.0, factor: f32 = 1.0 }
        borrow {}
        optional {}
        set { threshold: f32, base: f32, factor: f32 }
        validate |value| check(nonnegative(value.threshold), "item damage threshold must be nonnegative")
    }
}

impl ItemDamageFunction {
    pub fn damage_to_apply(&self, damage: f32) -> i32 {
        if damage < self.threshold {
            0
        } else {
            (self.base + self.factor * damage).floor() as i32
        }
    }
}

component! {
    BlocksAttacks, BlocksAttacksBuilder() {
        copy { block_delay_seconds: f32 = 0.0, disable_cooldown_scale: f32 = 1.0 }
        borrow {
            damage_reductions: Vec<DamageReduction> => [DamageReduction] = Vec::new(),
            item_damage: ItemDamageFunction => ItemDamageFunction = ItemDamageFunction::builder().0,
        }
        optional { bypassed_by: RegistryKeySet = None, block_sound: Key = None, disable_sound: Key = None }
        set {
            block_delay_seconds: f32, disable_cooldown_scale: f32,
            damage_reductions: Vec<DamageReduction>, item_damage: ItemDamageFunction,
            bypassed_by: Option<RegistryKeySet>, block_sound: Option<Key>, disable_sound: Option<Key>,
        }
        validate |value| {
            check(nonnegative(value.block_delay_seconds), "block delay must be nonnegative")?;
            check(nonnegative(value.disable_cooldown_scale), "disable cooldown scale must be nonnegative")
        }
    }
}
append!(
    BlocksAttacksBuilder,
    damage_reductions,
    add_damage_reduction,
    add_damage_reductions,
    DamageReduction
);

#[derive(Clone, Debug, PartialEq)]
pub struct KineticCondition {
    max_duration_ticks: i32,
    min_speed: f32,
    min_relative_speed: f32,
}

impl KineticCondition {
    pub fn new(
        max_duration_ticks: i32,
        min_speed: f32,
        min_relative_speed: f32,
    ) -> Result<Self, ComponentError> {
        check(
            max_duration_ticks >= 0,
            "condition duration must be nonnegative",
        )?;
        check(
            nonnegative(min_relative_speed),
            "minimum relative speed must be nonnegative",
        )?;
        Ok(Self {
            max_duration_ticks,
            min_speed,
            min_relative_speed,
        })
    }

    pub fn max_duration_ticks(&self) -> i32 {
        self.max_duration_ticks
    }
    pub fn min_speed(&self) -> f32 {
        self.min_speed
    }
    pub fn min_relative_speed(&self) -> f32 {
        self.min_relative_speed
    }
}

component! {
    KineticWeapon, KineticWeaponBuilder() {
        copy { contact_cooldown_ticks: i32 = 10, delay_ticks: i32 = 0, forward_movement: f32 = 0.0, damage_multiplier: f32 = 1.0 }
        borrow {}
        optional {
            dismount_conditions: KineticCondition = None,
            knockback_conditions: KineticCondition = None,
            damage_conditions: KineticCondition = None,
            sound: Key = None, hit_sound: Key = None,
        }
        set {
            contact_cooldown_ticks: i32, delay_ticks: i32, forward_movement: f32, damage_multiplier: f32,
            dismount_conditions: Option<KineticCondition>, knockback_conditions: Option<KineticCondition>,
            damage_conditions: Option<KineticCondition>, sound: Option<Key>, hit_sound: Option<Key>,
        }
        validate |value| check(value.contact_cooldown_ticks >= 0 && value.delay_ticks >= 0, "kinetic weapon ticks must be nonnegative")
    }
}

impl KineticWeapon {
    pub fn condition(
        duration: i32,
        min_speed: f32,
        min_relative_speed: f32,
    ) -> Result<KineticCondition, ComponentError> {
        KineticCondition::new(duration, min_speed, min_relative_speed)
    }
}

component! {
    PiercingWeapon, PiercingWeaponBuilder() {
        copy { deals_knockback: bool = true, dismounts: bool = false }
        borrow {}
        optional { sound: Key = None, hit_sound: Key = None }
        set { deals_knockback: bool, dismounts: bool, sound: Option<Key>, hit_sound: Option<Key> }
        validate |_value| Ok(())
    }
}

component! {
    Weapon, WeaponBuilder() {
        copy { item_damage_per_attack: i32 = 1, disable_blocking_for_seconds: f32 = 0.0 }
        borrow {}
        optional {}
        set { item_damage_per_attack: i32, disable_blocking_for_seconds: f32 }
        validate |value| {
            check(value.item_damage_per_attack >= 0, "item damage per attack must be nonnegative")?;
            check(nonnegative(value.disable_blocking_for_seconds), "blocking disable time must be nonnegative")
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwingAnimationType {
    None,
    Whack,
    Stab,
}

component! {
    SwingAnimation, SwingAnimationBuilder() {
        copy { animation: SwingAnimationType = SwingAnimationType::Whack, duration: i32 = 6 }
        borrow {}
        optional {}
        set { animation: SwingAnimationType, duration: i32 }
        validate |value| check(value.duration >= 0, "swing duration must be nonnegative")
    }
}
impl SwingAnimation {
    pub fn r#type(&self) -> SwingAnimationType {
        self.animation()
    }
}
impl SwingAnimationBuilder {
    pub fn r#type(self, value: SwingAnimationType) -> Self {
        self.animation(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AttributeModifierDisplay {
    Default,
    Hidden,
    OverrideText(Component),
}

impl AttributeModifierDisplay {
    pub const fn reset() -> Self {
        Self::Default
    }
    pub const fn hidden() -> Self {
        Self::Hidden
    }
    pub fn override_text(text: Component) -> Self {
        Self::OverrideText(text)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttributeOperation {
    AddNumber,
    AddScalar,
    MultiplyScalar1,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    pub key: Key,
    pub amount: f64,
    pub operation: AttributeOperation,
    pub slot_group: EquipmentSlotGroup,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifierEntry {
    attribute: Key,
    modifier: AttributeModifier,
    display: AttributeModifierDisplay,
}

impl AttributeModifierEntry {
    pub fn attribute(&self) -> &Key {
        &self.attribute
    }
    pub fn modifier(&self) -> &AttributeModifier {
        &self.modifier
    }
    pub fn group(&self) -> EquipmentSlotGroup {
        self.modifier.slot_group
    }
    pub fn display(&self) -> &AttributeModifierDisplay {
        &self.display
    }
}

component! {
    ItemAttributeModifiers, ItemAttributeModifiersBuilder() {
        copy {}
        borrow { modifiers: Vec<AttributeModifierEntry> => [AttributeModifierEntry] = Vec::new() }
        optional {}
        set {}
        validate |value| {
            let mut seen = BTreeSet::new();
            check(value.modifiers.iter().all(|entry| seen.insert((&entry.attribute, &entry.modifier.key))),
                "an attribute cannot contain the same modifier key twice")
        }
    }
}

impl ItemAttributeModifiersBuilder {
    pub fn add_modifier(self, attribute: Key, modifier: AttributeModifier) -> Self {
        self.add_displayed_modifier(attribute, modifier, AttributeModifierDisplay::reset())
    }

    pub fn add_group_modifier(
        self,
        attribute: Key,
        modifier: AttributeModifier,
        group: EquipmentSlotGroup,
    ) -> Self {
        self.add_group_displayed_modifier(
            attribute,
            modifier,
            group,
            AttributeModifierDisplay::reset(),
        )
    }

    pub fn add_displayed_modifier(
        self,
        attribute: Key,
        modifier: AttributeModifier,
        display: AttributeModifierDisplay,
    ) -> Self {
        let group = modifier.slot_group;
        self.add_group_displayed_modifier(attribute, modifier, group, display)
    }

    pub fn add_group_displayed_modifier(
        mut self,
        attribute: Key,
        mut modifier: AttributeModifier,
        group: EquipmentSlotGroup,
        display: AttributeModifierDisplay,
    ) -> Self {
        modifier.slot_group = group;
        self.0.modifiers.push(AttributeModifierEntry {
            attribute,
            modifier,
            display,
        });
        self
    }
}
