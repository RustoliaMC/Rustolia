use super::super::{
    component::*,
    consume_effects::{ConsumeEffect, EffectDetails, EffectInstance},
    equipment::{
        EquipmentSlot, Equippable, Sound,
        trim::{TrimMaterial, TrimPattern},
    },
};
use super::*;
use serde::{Serialize, de::DeserializeOwned};

pub(super) fn write_holder<T: StreamCodec>(
    holder: &RegistryValue<T>,
    out: &mut Writer,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<()> {
    match holder {
        RegistryValue::Reference(id) => holder_write(out, registry, kind, id),
        RegistryValue::Direct(value) => {
            out.var_int(0);
            value.write(out, registry)
        }
    }
}
pub(super) fn read_holder<T: StreamCodec>(
    input: &mut Reader<'_>,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<RegistryValue<T>> {
    match holder_read(input, registry, kind)? {
        Some(id) => Ok(RegistryValue::Reference(id)),
        None => T::read(input, registry).map(RegistryValue::Direct),
    }
}

impl StreamCodec for Sound {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        match self {
            Self::Reference(id) => holder_write(out, registry, "minecraft:sound_event", id),
            Self::Direct { sound_id, range } => {
                out.var_int(0);
                sound_id.write(out, registry)?;
                range.write(out, registry)
            }
        }
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        match holder_read(input, registry, "minecraft:sound_event")? {
            Some(id) => Ok(Self::Reference(id)),
            None => Ok(Self::Direct {
                sound_id: Identifier::read(input, registry)?,
                range: Option::read(input, registry)?,
            }),
        }
    }
}
impl StreamCodec for EquipmentSlot {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.var_int(*self as i32);
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self::from_id(input.var_int()?))
    }
}
impl StreamCodec for Equippable {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.slot.write(out, registry)?;
        self.equip_sound.write(out, registry)?;
        self.asset_id.write(out, registry)?;
        self.camera_overlay.write(out, registry)?;
        write_optional_set(
            self.allowed_entities.as_ref(),
            out,
            registry,
            "minecraft:entity_type",
        )?;
        for flag in [
            self.dispensable,
            self.swappable,
            self.damage_on_hurt,
            self.equip_on_interact,
            self.can_be_sheared,
        ] {
            flag.write(out, registry)?;
        }
        self.shearing_sound.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            slot: EquipmentSlot::read(input, registry)?,
            equip_sound: Sound::read(input, registry)?,
            asset_id: Option::read(input, registry)?,
            camera_overlay: Option::read(input, registry)?,
            allowed_entities: read_optional_set(input, registry, "minecraft:entity_type")?,
            dispensable: bool::read(input, registry)?,
            swappable: bool::read(input, registry)?,
            damage_on_hurt: bool::read(input, registry)?,
            equip_on_interact: bool::read(input, registry)?,
            can_be_sheared: bool::read(input, registry)?,
            shearing_sound: Sound::read(input, registry)?,
        })
    }
}

record!(AttackRange {
    min_reach,
    max_reach,
    min_creative_reach,
    max_creative_reach,
    hitbox_margin,
    mob_factor
});
record!(ItemDamageFunction {
    threshold,
    base,
    factor
});
record!(KineticWeapon {
    contact_cooldown_ticks,
    delay_ticks,
    dismount_conditions,
    knockback_conditions,
    damage_conditions,
    forward_movement,
    damage_multiplier,
    sound,
    hit_sound
});
record!(KineticCondition {
    max_duration_ticks,
    min_speed,
    min_relative_speed
});
record!(PiercingWeapon {
    deals_knockback,
    dismounts,
    sound,
    hit_sound
});
record!(Weapon {
    item_damage_per_attack,
    disable_blocking_for_seconds
});
record!(SwingAnimation { r#type, duration });
impl StreamCodec for SwingAnimationType {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.var_int(*self as i32);
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Ok(match input.var_int()? {
            1 => Self::Whack,
            2 => Self::Stab,
            _ => Self::None,
        })
    }
}

impl StreamCodec for BlocksAttacks {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.block_delay_seconds.write(out, registry)?;
        self.disable_cooldown_scale.write(out, registry)?;
        self.damage_reductions.write(out, registry)?;
        self.item_damage.write(out, registry)?;
        write_optional_set(
            self.bypassed_by.as_ref(),
            out,
            registry,
            "minecraft:damage_type",
        )?;
        self.block_sound.write(out, registry)?;
        self.disabled_sound.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            block_delay_seconds: f32::read(input, registry)?,
            disable_cooldown_scale: f32::read(input, registry)?,
            damage_reductions: Vec::read(input, registry)?,
            item_damage: ItemDamageFunction::read(input, registry)?,
            bypassed_by: read_optional_set(input, registry, "minecraft:damage_type")?,
            block_sound: Option::read(input, registry)?,
            disabled_sound: Option::read(input, registry)?,
        })
    }
}
impl StreamCodec for DamageReduction {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.horizontal_blocking_angle.write(out, registry)?;
        write_optional_set(self.r#type.as_ref(), out, registry, "minecraft:damage_type")?;
        self.base.write(out, registry)?;
        self.factor.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            horizontal_blocking_angle: f32::read(input, registry)?,
            r#type: read_optional_set(input, registry, "minecraft:damage_type")?,
            base: f32::read(input, registry)?,
            factor: f32::read(input, registry)?,
        })
    }
}
impl StreamCodec for MobVisibility {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        set_write(
            &self.targeting_entity_types,
            out,
            registry,
            "minecraft:entity_type",
        )?;
        self.visibility.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            targeting_entity_types: set_read(input, registry, "minecraft:entity_type")?,
            visibility: f32::read(input, registry)?,
        })
    }
}

impl StreamCodec for ResolvableInt {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        match self {
            Self::Constant(value) => {
                true.write(out, registry)?;
                out.fixed_int(*value);
                Ok(())
            }
            Self::Reference(key) => {
                false.write(out, registry)?;
                key.write(out, registry)
            }
        }
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        if bool::read(input, registry)? {
            input.fixed_int().map(Self::Constant)
        } else {
            Identifier::read(input, registry).map(Self::Reference)
        }
    }
}
impl StreamCodec for ResolvableFloat {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        match self {
            Self::Constant(value) => {
                true.write(out, registry)?;
                value.write(out, registry)
            }
            Self::Reference(key) => {
                false.write(out, registry)?;
                key.write(out, registry)
            }
        }
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        if bool::read(input, registry)? {
            f32::read(input, registry).map(Self::Constant)
        } else {
            Identifier::read(input, registry).map(Self::Reference)
        }
    }
}
record!(BrewingFuel {
    uses,
    speed_multiplier
});
record!(CookingFuel {
    burn_time,
    speed_multiplier
});
record!(Compostable { layers });
record!(LodestoneTracker { target, tracked });

impl StreamCodec for GlobalPos {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.dimension.write(out, registry)?;
        let [x, y, z] = self.pos.map(i64::from);
        out.long(((x & 0x3ff_ffff) << 38) | ((z & 0x3ff_ffff) << 12) | (y & 0xfff));
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let dimension = Identifier::read(input, registry)?;
        let pos = input.long()?;
        Ok(Self {
            dimension,
            pos: [
                (pos >> 38) as i32,
                (pos << 52 >> 52) as i32,
                (pos << 26 >> 38) as i32,
            ],
        })
    }
}
impl StreamCodec for CustomModelData {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.floats.write(out, registry)?;
        self.flags.write(out, registry)?;
        self.strings.write(out, registry)?;
        out.length(self.colors.len(), MAX_LIST)?;
        for color in &self.colors {
            out.fixed_int(*color);
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let floats = Vec::read(input, registry)?;
        let flags = Vec::read(input, registry)?;
        let strings = Vec::read(input, registry)?;
        let length = input.length(MAX_LIST)?;
        let colors = (0..length)
            .map(|_| input.fixed_int())
            .collect::<Result<_>>()?;
        Ok(Self {
            floats,
            flags,
            strings,
            colors,
        })
    }
}
impl StreamCodec for CustomData {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.nbt(&Tag::Compound(self.tag().clone()))
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        match input.nbt()? {
            Tag::Compound(compound) => Ok(Self::new(compound)),
            _ => Err(CodecError("expected NBT compound")),
        }
    }
}
impl StreamCodec for ChargedProjectiles {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.nested(|out| {
            out.length(self.items().len(), Self::MAX_SIZE)?;
            for item in self.items() {
                item.write(out, registry)?;
            }
            Ok(())
        })
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        input.nested(|input| {
            let length = input.length(Self::MAX_SIZE)?;
            Self::try_from(
                (0..length)
                    .map(|_| ItemTemplate::read(input, registry))
                    .collect::<Result<Vec<_>>>()?,
            )
        })
    }
}
impl StreamCodec for SulfurCubeContent {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.0.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        ItemTemplate::read(input, registry).map(Self)
    }
}
impl StreamCodec for TooltipDisplay {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.hide_tooltip.write(out, registry)?;
        out.length(self.hidden_components.len(), MAX_LIST)?;
        for id in &self.hidden_components {
            key_write(out, registry, "minecraft:data_component_type", id)?;
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let hide_tooltip = bool::read(input, registry)?;
        let count = input.length(MAX_LIST)?;
        let mut seen = std::collections::BTreeSet::new();
        let mut hidden_components = Vec::new();
        for _ in 0..count {
            let id = key_read(input, registry, "minecraft:data_component_type")?;
            if seen.insert(id.clone()) {
                hidden_components.push(id);
            }
        }
        Ok(Self {
            hide_tooltip,
            hidden_components,
        })
    }
}

fn write_text(value: &Value, out: &mut Writer) -> Result<()> {
    use crate::chat::ComponentSerialization;
    let text = ComponentSerialization::from_json(value)
        .map_err(|_| CodecError("invalid text component"))?;
    out.nbt(
        &ComponentSerialization::to_nbt(&text).map_err(|_| CodecError("invalid text component"))?,
    )
}
fn read_text(input: &mut Reader<'_>) -> Result<Value> {
    use crate::chat::ComponentSerialization;
    let text = ComponentSerialization::from_nbt(&input.nbt()?)
        .map_err(|_| CodecError("invalid text component"))?;
    ComponentSerialization::to_json(&text).map_err(|_| CodecError("invalid text component"))
}

impl StreamCodec for Instrument {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.sound_event.write(out, registry)?;
        self.use_duration.write(out, registry)?;
        self.range.write(out, registry)?;
        self.durability_damage.write(out, registry)?;
        write_text(&self.description, out)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            sound_event: Sound::read(input, registry)?,
            use_duration: f32::read(input, registry)?,
            range: f32::read(input, registry)?,
            durability_damage: i32::read(input, registry)?,
            description: read_text(input)?,
        })
    }
}
impl StreamCodec for InstrumentComponent {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        write_holder(&self.0, out, registry, "minecraft:instrument")
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        read_holder(input, registry, "minecraft:instrument").map(Self)
    }
}
impl StreamCodec for TrimMaterial {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.palette_id.write(out, registry)?;
        write_text(&self.description, out)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            palette_id: Identifier::read(input, registry)?,
            description: read_text(input)?,
        })
    }
}
impl StreamCodec for TrimPattern {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.asset_id.write(out, registry)?;
        write_text(&self.description, out)?;
        self.decal.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            asset_id: Identifier::read(input, registry)?,
            description: read_text(input)?,
            decal: bool::read(input, registry)?,
        })
    }
}
impl StreamCodec for ProvidesTrimMaterial {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        write_holder(&self.0, out, registry, "minecraft:trim_material")
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        read_holder(input, registry, "minecraft:trim_material").map(Self)
    }
}

impl StreamCodec for AttributeEntry {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        key_write(out, registry, "minecraft:attribute", &self.attribute)?;
        self.id.write(out, registry)?;
        self.amount.write(out, registry)?;
        out.var_int(self.operation as i32);
        out.var_int(self.slot as i32);
        self.display.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let attribute = key_read(input, registry, "minecraft:attribute")?;
        let id = Identifier::read(input, registry)?;
        let amount = f64::read(input, registry)?;
        let operation = match input.var_int()? {
            1 => AttributeOperation::AddMultipliedBase,
            2 => AttributeOperation::AddMultipliedTotal,
            _ => AttributeOperation::AddValue,
        };
        let slot = EquipmentSlotGroup::from_id(input.var_int()?);
        let display = AttributeDisplay::read(input, registry)?;
        Ok(Self {
            attribute,
            id,
            amount,
            operation,
            slot,
            display,
        })
    }
}
impl StreamCodec for AttributeDisplay {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        out.var_int(match self {
            Self::Default => 0,
            Self::Hidden => 1,
            Self::Override { .. } => 2,
        });
        if let Self::Override { value } = self {
            write_text(value, out)?;
        }
        Ok(())
    }
    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        Ok(match input.var_int()? {
            1 => Self::Hidden,
            2 => Self::Override {
                value: read_text(input)?,
            },
            _ => Self::Default,
        })
    }
}
impl StreamCodec for ItemAttributeModifiers {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.0.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Vec::read(input, registry).map(Self)
    }
}

impl StreamCodec for ConsumeEffect {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.var_int(match self {
            Self::ApplyEffects { .. } => 0,
            Self::RemoveEffects { .. } => 1,
            Self::ClearAllEffects => 2,
            Self::TeleportRandomly { .. } => 3,
            Self::PlaySound { .. } => 4,
        });
        match self {
            Self::ApplyEffects {
                effects,
                probability,
            } => {
                effects.write(out, registry)?;
                probability.write(out, registry)
            }
            Self::RemoveEffects { effects } => {
                set_write(effects, out, registry, "minecraft:mob_effect")
            }
            Self::ClearAllEffects => Ok(()),
            Self::TeleportRandomly {
                diameter,
                directional_particles,
            } => {
                diameter.write(out, registry)?;
                directional_particles.write(out, registry)
            }
            Self::PlaySound { sound } => sound.write(out, registry),
        }
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(match input.var_int()? {
            0 => Self::ApplyEffects {
                effects: Vec::read(input, registry)?,
                probability: f32::read(input, registry)?,
            },
            1 => Self::RemoveEffects {
                effects: set_read(input, registry, "minecraft:mob_effect")?,
            },
            2 => Self::ClearAllEffects,
            3 => Self::TeleportRandomly {
                diameter: f32::read(input, registry)?,
                directional_particles: bool::read(input, registry)?,
            },
            4 => Self::PlaySound {
                sound: Sound::read(input, registry)?,
            },
            _ => return Err(CodecError("unknown consume effect type")),
        })
    }
}
impl StreamCodec for EffectInstance {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        key_write(out, registry, "minecraft:mob_effect", &self.id)?;
        self.details.write(out, registry)
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        Ok(Self {
            id: key_read(input, registry, "minecraft:mob_effect")?,
            details: EffectDetails::read(input, registry)?,
        })
    }
}
impl StreamCodec for EffectDetails {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        out.nested(|out| {
            out.var_int(i32::from(self.amplifier));
            self.duration.write(out, registry)?;
            self.ambient.write(out, registry)?;
            self.show_particles.write(out, registry)?;
            self.shows_icon().write(out, registry)?;
            self.hidden_effect.is_some().write(out, registry)?;
            if let Some(hidden) = &self.hidden_effect {
                hidden.write(out, registry)?;
            }
            Ok(())
        })
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        input.nested(|input| {
            let amplifier = u8::try_from(input.var_int()?)
                .map_err(|_| CodecError("invalid effect amplifier"))?;
            let duration = i32::read(input, registry)?;
            let ambient = bool::read(input, registry)?;
            let show_particles = bool::read(input, registry)?;
            let show_icon = Some(bool::read(input, registry)?);
            let hidden_effect = if bool::read(input, registry)? {
                Some(Box::new(Self::read(input, registry)?))
            } else {
                None
            };
            Ok(Self {
                amplifier,
                duration,
                ambient,
                show_particles,
                show_icon,
                hidden_effect,
            })
        })
    }
}

fn write_json<T: DeserializeOwned + StreamCodec>(
    value: &Value,
    out: &mut Writer,
    registry: &dyn RegistryCodec,
) -> Result<()> {
    T::deserialize(value)
        .map_err(|_| CodecError("invalid component value"))?
        .write(out, registry)
}
fn read_json<T: Serialize + StreamCodec>(
    input: &mut Reader<'_>,
    registry: &dyn RegistryCodec,
) -> Result<Value> {
    serde_json::to_value(T::read(input, registry)?)
        .map_err(|_| CodecError("invalid component value"))
}

macro_rules! component_codecs {
    ($($id:literal => $ty:ty),* $(,)?) => {
        pub(super) fn encode(key: &Identifier, value: &Value, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
            match key.as_str() {
                $($id => write_json::<$ty>(value,out,registry),)*
                "minecraft:entity_data" => write_entity_data(value,out,registry,"minecraft:entity_type"),
                "minecraft:block_entity_data" => write_entity_data(value,out,registry,"minecraft:block_entity_type"),
                _ => registry.encode_component(key,value,out),
            }
        }
        pub(super) fn decode(key: &Identifier, input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Value> {
            match key.as_str() {
                $($id => read_json::<$ty>(input,registry),)*
                "minecraft:entity_data" => read_entity_data(input,registry,"minecraft:entity_type"),
                "minecraft:block_entity_data" => read_entity_data(input,registry,"minecraft:block_entity_type"),
                _ => registry.decode_component(key,input),
            }
        }
    }
}
component_codecs! {
    "minecraft:attack_range" => AttackRange,
    "minecraft:blocks_attacks" => BlocksAttacks,
    "minecraft:brewing_fuel" => BrewingFuel,
    "minecraft:charged_projectiles" => ChargedProjectiles,
    "minecraft:compostable" => Compostable,
    "minecraft:cooking_fuel" => CookingFuel,
    "minecraft:custom_data" => CustomData,
    "minecraft:bucket_entity_data" => CustomData,
    "minecraft:custom_model_data" => CustomModelData,
    "minecraft:debug_stick_state" => DebugStickState,
    "minecraft:map_decorations" => MapDecorations,
    "minecraft:container_loot" => SeededContainerLoot,
    "minecraft:instrument" => InstrumentComponent,
    "minecraft:attribute_modifiers" => ItemAttributeModifiers,
    "minecraft:kinetic_weapon" => KineticWeapon,
    "minecraft:lodestone_tracker" => LodestoneTracker,
    "minecraft:mob_visibility" => MobVisibility,
    "minecraft:piercing_weapon" => PiercingWeapon,
    "minecraft:provides_trim_material" => ProvidesTrimMaterial,
    "minecraft:sulfur_cube_content" => SulfurCubeContent,
    "minecraft:swing_animation" => SwingAnimation,
    "minecraft:tooltip_display" => TooltipDisplay,
    "minecraft:weapon" => Weapon,
    "minecraft:equippable" => Equippable,
}
fn write_entity_data(
    value: &Value,
    out: &mut Writer,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<()> {
    let data: TypedEntityData = serde_json::from_value(value.clone())
        .map_err(|_| CodecError("invalid typed entity data"))?;
    key_write(out, registry, kind, data.entity_type())?;
    out.nbt(&Tag::Compound(data.tag().clone()))
}
fn read_entity_data(
    input: &mut Reader<'_>,
    registry: &dyn RegistryCodec,
    kind: &str,
) -> Result<Value> {
    let key = key_read(input, registry, kind)?;
    let Tag::Compound(tag) = input.nbt()? else {
        return Err(CodecError("expected typed entity compound"));
    };
    serde_json::to_value(TypedEntityData::new(key, tag))
        .map_err(|_| CodecError("invalid typed entity data"))
}

impl<T: StreamCodec> StreamCodec for TypedEntityData<T> {
    fn write(&self, out: &mut Writer, registry: &dyn RegistryCodec) -> Result<()> {
        self.entity_type().write(out, registry)?;
        out.nbt(&Tag::Compound(self.tag().clone()))
    }
    fn read(input: &mut Reader<'_>, registry: &dyn RegistryCodec) -> Result<Self> {
        let entity_type = T::read(input, registry)?;
        let Tag::Compound(data) = input.nbt()? else {
            return Err(CodecError("expected typed entity compound"));
        };
        Ok(Self::new(entity_type, data))
    }
}

fn string_tag(tag: Option<&Tag>) -> Result<String> {
    if let Some(Tag::String(value)) = tag {
        String::from_utf16(value.as_utf16()).map_err(|_| CodecError("invalid tag string"))
    } else {
        Err(CodecError("expected string tag"))
    }
}

fn numeric_tag(tag: Option<&Tag>) -> Result<f64> {
    Ok(match tag {
        Some(Tag::Byte(value)) => f64::from(*value),
        Some(Tag::Short(value)) => f64::from(*value),
        Some(Tag::Int(value)) => f64::from(*value),
        Some(Tag::Long(value)) => *value as f64,
        Some(Tag::Float(value)) => f64::from(f32::from_bits(*value)),
        Some(Tag::Double(value)) => f64::from_bits(*value),
        _ => return Err(CodecError("expected numeric tag")),
    })
}

impl StreamCodec for DebugStickState {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        let compound = self
            .0
            .iter()
            .map(|(id, property)| (id.as_str(), Tag::String(property.as_str().into())))
            .collect();
        out.nbt(&Tag::Compound(compound))
    }

    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        let Tag::Compound(compound) = input.nbt()? else {
            return Err(CodecError("expected debug stick state compound"));
        };
        compound
            .iter()
            .map(|(key, value)| {
                let key = String::from_utf16(key.as_utf16())
                    .map_err(|_| CodecError("invalid block key"))?;
                Ok((Identifier::parse(&key)?, string_tag(Some(value))?))
            })
            .collect::<Result<_>>()
            .map(Self)
    }
}

impl StreamCodec for MapDecorations {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        let decorations = self
            .0
            .iter()
            .map(|(key, entry)| {
                let compound = [
                    ("type", Tag::String(entry.r#type.as_str().into())),
                    ("x", Tag::Double(entry.x.to_bits())),
                    ("z", Tag::Double(entry.z.to_bits())),
                    ("rotation", Tag::Float(entry.rotation.to_bits())),
                ]
                .into_iter()
                .collect();
                (key.as_str(), Tag::Compound(compound))
            })
            .collect();
        out.nbt(&Tag::Compound(decorations))
    }

    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        let Tag::Compound(compound) = input.nbt()? else {
            return Err(CodecError("expected map decorations compound"));
        };
        compound
            .iter()
            .map(|(key, value)| {
                let key = String::from_utf16(key.as_utf16())
                    .map_err(|_| CodecError("invalid decoration key"))?;
                let Tag::Compound(value) = value else {
                    return Err(CodecError("expected map decoration compound"));
                };
                Ok((
                    key,
                    MapDecoration {
                        r#type: Identifier::parse(&string_tag(value.get("type"))?)?,
                        x: numeric_tag(value.get("x"))?,
                        z: numeric_tag(value.get("z"))?,
                        rotation: numeric_tag(value.get("rotation"))? as f32,
                    },
                ))
            })
            .collect::<Result<_>>()
            .map(Self)
    }
}

impl StreamCodec for SeededContainerLoot {
    fn write(&self, out: &mut Writer, _: &dyn RegistryCodec) -> Result<()> {
        let mut compound = nbt::Compound::new();
        compound.insert("loot_table", Tag::String(self.loot_table.as_str().into()));
        if self.seed != 0 {
            compound.insert("seed", Tag::Long(self.seed));
        }
        out.nbt(&Tag::Compound(compound))
    }

    fn read(input: &mut Reader<'_>, _: &dyn RegistryCodec) -> Result<Self> {
        let Tag::Compound(value) = input.nbt()? else {
            return Err(CodecError("expected container loot compound"));
        };
        let loot_table = Identifier::parse(&string_tag(value.get("loot_table"))?)?;
        let seed = match value.get("seed") {
            None => 0,
            Some(Tag::Long(seed)) => *seed,
            Some(seed) => numeric_tag(Some(seed))? as i64,
        };
        Ok(Self { loot_table, seed })
    }
}
