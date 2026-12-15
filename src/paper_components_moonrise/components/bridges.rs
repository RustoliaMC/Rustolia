use super::*;
use crate::chat::Component;

/// Factory for Paper's item-specific builder defaults and constructors.
pub struct ItemComponentTypesBridge;

macro_rules! default_builders {
    ($($method:ident -> $ty:ty),+ $(,)?) => {
        $(
            pub fn $method() -> ComponentBuilder<$ty> {
                ComponentBuilder::default()
            }
        )+
    };
}

impl ItemComponentTypesBridge {
    default_builders! {
        attack_range -> PaperAttackRange,
        banner_pattern_layers -> PaperBannerPatternLayers,
        block_item_state_properties -> PaperBlockItemDataProperties,
        bundle_contents -> PaperBundleContents,
        charged_projectiles -> PaperChargedProjectiles,
        consumable -> PaperConsumable,
        custom_model_data -> PaperCustomModelData,
        death_protection -> PaperDeathProtection,
        dyed_item_color -> PaperDyedItemColor,
        enchantments -> PaperItemEnchantments,
        fireworks -> PaperFireworks,
        food -> PaperFoodProperties,
        item_adventure_predicate -> PaperItemAdventurePredicate,
        item_container_contents -> PaperItemContainerContents,
        lore -> PaperItemLore,
        map_decorations -> PaperMapDecorations,
        modifiers -> PaperItemAttributeModifiers,
        pot_decorations -> PaperPotDecorations,
        potion_contents -> PaperPotionContents,
        resolvable_profile -> PaperResolvableProfile,
        sign_text -> PaperSignText,
        suspicious_stew_effects -> PaperSuspiciousStewEffects,
        swing_animation -> PaperSwingAnimation,
        tool -> PaperItemTool,
        tooltip_display -> PaperTooltipDisplay,
        use_effects -> PaperUseEffects,
        writable_book -> PaperWritableBookContent,
    }

    pub fn blocks_attacks() -> ComponentBuilder<PaperBlocksAttacks> {
        ComponentBuilder::new(PaperBlocksAttacks {
            damage_reductions: Vec::new(),
            ..PaperBlocksAttacks::default()
        })
    }

    pub fn lodestone_tracker() -> ComponentBuilder<PaperLodestoneTracker> {
        ComponentBuilder::new(PaperLodestoneTracker {
            target: None,
            tracked: true,
        })
    }

    pub fn weapon() -> ComponentBuilder<PaperWeapon> {
        ComponentBuilder::new(PaperWeapon {
            item_damage_per_attack: 1,
            disable_blocking_for_seconds: 0.0,
        })
    }

    pub fn kinetic_weapon() -> ComponentBuilder<PaperKineticWeapon> {
        ComponentBuilder::new(PaperKineticWeapon {
            contact_cooldown_ticks: 10,
            delay_ticks: 0,
            dismount_conditions: None,
            knockback_conditions: None,
            damage_conditions: None,
            forward_movement: 0.0,
            damage_multiplier: 1.0,
            sound: None,
            hit_sound: None,
        })
    }

    pub fn kinetic_weapon_condition(
        max_duration_ticks: i32,
        min_speed: f32,
        min_relative_speed: f32,
    ) -> Result<KineticCondition, ComponentError> {
        check(
            min_relative_speed.is_finite() && min_relative_speed >= 0.0,
            "minimum relative speed must be finite and nonnegative",
        )?;
        Ok(KineticCondition {
            max_duration_ticks,
            min_speed,
            min_relative_speed,
        })
    }

    pub fn piercing_weapon() -> ComponentBuilder<PaperPiercingWeapon> {
        ComponentBuilder::new(PaperPiercingWeapon {
            deals_knockback: true,
            dismounts: false,
            sound: None,
            hit_sound: None,
        })
    }

    pub fn equippable(slot: EquipmentSlot) -> ComponentBuilder<PaperEquippable> {
        ComponentBuilder::new(PaperEquippable::new(slot))
    }

    pub fn written_book(
        title: Filtered<String>,
        author: String,
    ) -> ComponentBuilder<PaperWrittenBookContent> {
        ComponentBuilder::new(PaperWrittenBookContent::new(title, author))
    }

    pub fn use_cooldown(
        seconds: f32,
    ) -> Result<ComponentBuilder<PaperUseCooldown>, ComponentError> {
        check(
            seconds.is_finite() && seconds > 0.0,
            "cooldown must be positive and finite",
        )?;
        Ok(ComponentBuilder::new(PaperUseCooldown {
            seconds,
            cooldown_group: None,
        }))
    }

    pub fn item_armor_trim(
        material: RegistryValue<Value>,
        pattern: RegistryValue<Value>,
    ) -> ComponentBuilder<PaperItemArmorTrim> {
        ComponentBuilder::new(PaperItemArmorTrim { material, pattern })
    }

    pub fn seeded_container_loot(loot_table: Key) -> ComponentBuilder<PaperSeededContainerLoot> {
        ComponentBuilder::new(PaperSeededContainerLoot {
            loot_table,
            seed: 0,
        })
    }

    pub fn jukebox_playable(song: RegistryValue<Value>) -> ComponentBuilder<PaperJukeboxPlayable> {
        ComponentBuilder::new(PaperJukeboxPlayable(song))
    }

    pub fn map_decoration_entry(r#type: Key, x: f64, z: f64, rotation: f32) -> MapDecoration {
        MapDecoration {
            r#type,
            x,
            z,
            rotation,
        }
    }

    pub fn tool_rule(
        blocks: HolderSet,
        speed: Option<f32>,
        correct_for_drops: Option<bool>,
    ) -> Result<ToolRule, ComponentError> {
        check(
            speed.is_none_or(|speed| speed.is_finite() && speed > 0.0),
            "rule speed must be positive and finite",
        )?;
        Ok(ToolRule {
            blocks,
            speed,
            correct_for_drops,
        })
    }

    pub fn skin_patch() -> SkinPatch {
        SkinPatch::default()
    }

    pub fn use_remainder(
        item: ItemTemplate,
    ) -> Result<PaperValue<PaperUseRemainder>, ComponentError> {
        ComponentBuilder::new(PaperUseRemainder(item)).build(USE_REMAINDER)
    }

    pub fn sulfur_cube_content(
        item: ItemTemplate,
    ) -> Result<PaperValue<PaperSulfurCubeContent>, ComponentError> {
        ComponentBuilder::new(PaperSulfurCubeContent(item)).build(SULFUR_CUBE_CONTENT)
    }

    pub fn ominous_bottle_amplifier(
        amplifier: i32,
    ) -> Result<PaperValue<PaperOminousBottleAmplifier>, ComponentError> {
        ComponentBuilder::new(PaperOminousBottleAmplifier(amplifier))
            .build(OMINOUS_BOTTLE_AMPLIFIER)
    }

    pub fn enchantable(value: i32) -> Result<PaperValue<PaperEnchantable>, ComponentError> {
        ComponentBuilder::new(PaperEnchantable { value }).build(ENCHANTABLE)
    }

    pub fn villager_food(nutrition: i32) -> Result<PaperValue<PaperVillagerFood>, ComponentError> {
        ComponentBuilder::new(PaperVillagerFood { nutrition }).build(VILLAGER_FOOD)
    }

    pub fn mob_visibility(
        targeting_entity_types: HolderSet,
        visibility: f32,
    ) -> Result<PaperValue<PaperMobVisibility>, ComponentError> {
        ComponentBuilder::new(PaperMobVisibility {
            targeting_entity_types,
            visibility,
        })
        .build(MOB_VISIBILITY)
    }

    pub fn map_id(id: i32) -> PaperMapId {
        PaperMapId(id)
    }

    pub fn repairable(items: HolderSet) -> PaperRepairable {
        PaperRepairable { items }
    }

    pub fn damage_resistant(types: HolderSet) -> PaperDamageResistant {
        PaperDamageResistant { types }
    }
}

pub struct BlocksAttacksBridge;

impl BlocksAttacksBridge {
    pub fn damage_reduction() -> PaperDamageReduction {
        PaperDamageReduction::default()
    }

    pub fn item_damage_function() -> PaperItemDamageFunction {
        PaperItemDamageFunction::default()
    }
}

pub struct AttributeModifierDisplayBridge;

impl AttributeModifierDisplayBridge {
    pub fn reset() -> PaperAttributeModifierDisplay {
        PaperAttributeModifierDisplay::Default
    }

    pub fn hidden() -> PaperAttributeModifierDisplay {
        PaperAttributeModifierDisplay::Hidden
    }

    pub fn override_text(
        text: &Component,
    ) -> Result<PaperAttributeModifierDisplay, ComponentError> {
        let value = super::super::adventure::AdventureCodecs::to_json(text)
            .map_err(|error| ComponentError(error.to_string()))?;
        Ok(PaperAttributeModifierDisplay::Override { value })
    }
}
