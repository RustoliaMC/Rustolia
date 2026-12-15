use super::*;
use crate::components::{boolean, compound, integer, json_tag, list, string, unsigned_byte};
use crate::nbt::{Compound, snbt};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct DamagePredicate {
    pub durability: Bounds<i32>,
    pub damage: Bounds<i32>,
}

impl DamagePredicate {
    pub(super) fn parse(value: &Value, _: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            durability: optional(fields, "durability", Bounds::from_json)?.unwrap_or_default(),
            damage: optional(fields, "damage", Bounds::from_json)?.unwrap_or_default(),
        })
    }

    pub fn matches(&self, components: &dyn DataComponentGetter, _: &dyn PredicateContext) -> bool {
        let Some(damage) = components.get("minecraft:damage").and_then(integer) else {
            return false;
        };
        let maximum = components
            .get("minecraft:max_damage")
            .and_then(integer)
            .unwrap_or(0);
        self.durability.matches(maximum.wrapping_sub(damage)) && self.damage.matches(damage)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CustomDataPredicate(pub Compound);

impl CustomDataPredicate {
    pub(super) fn parse(value: &Value, _: &impl ComponentValueCodec) -> io::Result<Self> {
        if let Some(snbt) = value.as_str() {
            return snbt::compound(snbt).map(Self);
        }
        match json_tag(value)? {
            Tag::Compound(tag) => Ok(Self(tag)),
            _ => Err(invalid("expected custom data compound")),
        }
    }

    pub fn matches(&self, components: &dyn DataComponentGetter, _: &dyn PredicateContext) -> bool {
        match components.get("minecraft:custom_data") {
            Some(Tag::Compound(actual)) => matches_compound(&self.0, actual),
            None => self.0.is_empty(),
            _ => false,
        }
    }
}

fn matches_compound(expected: &Compound, actual: &Compound) -> bool {
    actual.len() >= expected.len()
        && expected.iter().all(|(key, value)| {
            actual
                .get_utf16(key.as_utf16())
                .is_some_and(|actual| matches_nbt(value, actual))
        })
}

fn matches_nbt(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(expected), Tag::Compound(actual)) => matches_compound(expected, actual),
        (Tag::List(expected), Tag::List(actual)) => {
            if expected.is_empty() {
                return actual.is_empty();
            }
            actual.len() >= expected.len()
                && expected
                    .iter()
                    .all(|expected| actual.iter().any(|actual| matches_nbt(expected, actual)))
        }
        _ => expected == actual,
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnchantmentPredicate {
    pub enchantments: Option<HolderSet>,
    pub levels: Bounds<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct EnchantmentsPredicate<const STORED: bool>(pub Vec<EnchantmentPredicate>);

impl<const STORED: bool> EnchantmentsPredicate<STORED> {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        array(value)?
            .iter()
            .map(|value| {
                let fields = object(value)?;
                Ok(EnchantmentPredicate {
                    enchantments: optional(fields, "enchantments", |value| {
                        HolderSet::parse(value, "minecraft:enchantment", codecs)
                    })?,
                    levels: optional(fields, "levels", Bounds::from_json)?.unwrap_or_default(),
                })
            })
            .collect::<io::Result<_>>()
            .map(Self)
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        let key = if STORED {
            "minecraft:stored_enchantments"
        } else {
            "minecraft:enchantments"
        };
        component_matches(components, key, |value| {
            let Some(levels) = compound(value) else {
                return false;
            };
            self.0.iter().all(|test| {
                levels.iter().any(|(id, level)| {
                    let Some(level) = integer(level) else {
                        return false;
                    };
                    test.levels.matches(level)
                        && test.enchantments.as_ref().is_none_or(|set| {
                            level != 0
                                && set.contains(
                                    context,
                                    "minecraft:enchantment",
                                    &id.to_string_lossy(),
                                )
                        })
                })
            })
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct AttributeModifiersPredicate {
    pub modifiers: Option<CollectionPredicate<AttributeEntryPredicate>>,
}

#[derive(Clone, Debug, Default)]
pub struct AttributeEntryPredicate {
    pub attribute: Option<HolderSet>,
    pub id: Option<String>,
    pub amount: Bounds<f64>,
    pub operation: Option<AttributeOperation>,
    pub slot: Option<EquipmentSlotGroup>,
}

impl AttributeModifiersPredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Ok(Self {
            modifiers: optional(object(value)?, "modifiers", |value| {
                CollectionPredicate::from_json(value, |value| {
                    let fields = object(value)?;
                    Ok(AttributeEntryPredicate {
                        attribute: optional(fields, "attribute", |value| {
                            HolderSet::parse(value, "minecraft:attribute", codecs)
                        })?,
                        id: optional(fields, "id", |value| identifier(text(value)?))?,
                        amount: optional(fields, "amount", Bounds::from_json)?.unwrap_or_default(),
                        operation: optional(fields, "operation", decode)?,
                        slot: optional(fields, "slot", decode)?,
                    })
                })
            })?,
        })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:attribute_modifiers", |value| {
            self.modifiers.as_ref().is_none_or(|test| {
                list(value).is_some_and(|values| {
                    test.matches(values, |test, entry| test.matches(entry, context))
                })
            })
        })
    }
}

impl AttributeEntryPredicate {
    fn matches(&self, value: &Tag, context: &dyn PredicateContext) -> bool {
        let Some(fields) = compound(value) else {
            return false;
        };
        let attr_id = |key| fields.get(key).and_then(string);
        let amount = fields.get("amount").and_then(|value| match value {
            Tag::Double(value) => Some(f64::from_bits(*value)),
            Tag::Float(value) => Some(f32::from_bits(*value).into()),
            Tag::Long(value) => Some(*value as f64),
            _ => integer(value).map(f64::from),
        });
        self.attribute.as_ref().is_none_or(|set| {
            attr_id("type").is_some_and(|id| set.contains(context, "minecraft:attribute", &id))
        }) && self.id.as_ref().is_none_or(|expected| {
            attr_id("id").and_then(|id| identifier(&id).ok()).as_ref() == Some(expected)
        }) && amount.is_some_and(|amount| self.amount.matches(amount))
            && self.operation.is_none_or(|expected| {
                attr_id("operation").and_then(|s| decode(&Value::String(s)).ok()) == Some(expected)
            })
            && self.slot.is_none_or(|expected| {
                let slot = attr_id("slot").unwrap_or_else(|| "any".to_owned());
                decode(&Value::String(slot)).ok() == Some(expected)
            })
    }
}

#[derive(Clone, Debug, Default)]
pub struct PotionsPredicate {
    pub potions: Option<HolderSet>,
    pub effects: Option<CollectionPredicate<MobEffectsPredicate>>,
}

#[derive(Clone, Debug, Default)]
pub struct MobEffectsPredicate(pub BTreeMap<String, EffectPredicate>);

#[derive(Clone, Debug, Default)]
pub struct EffectPredicate {
    pub amplifier: Bounds<i32>,
    pub duration: Bounds<i32>,
    pub ambient: Option<bool>,
    pub visible: Option<bool>,
}

struct Effect {
    id: String,
    amplifier: i32,
    duration: i32,
    ambient: bool,
    visible: bool,
}

impl MobEffectsPredicate {
    fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let mut effects = BTreeMap::new();
        for (id, value) in object(value)? {
            let fields = object(value)?;
            let id = identifier(id)?;
            codecs.validate_holder("minecraft:mob_effect", &id, false)?;
            let effect = EffectPredicate {
                amplifier: optional(fields, "amplifier", Bounds::from_json)?.unwrap_or_default(),
                duration: optional(fields, "duration", Bounds::from_json)?.unwrap_or_default(),
                ambient: optional(fields, "ambient", decode)?,
                visible: optional(fields, "visible", decode)?,
            };
            if effects.insert(id, effect).is_some() {
                return Err(invalid("duplicate mob effect"));
            }
        }
        Ok(Self(effects))
    }

    fn matches(&self, effect: &Effect) -> bool {
        self.0.get(&effect.id).is_some_and(|test| {
            test.amplifier.matches(effect.amplifier)
                && test.duration.matches(effect.duration)
                && test.ambient.is_none_or(|value| value == effect.ambient)
                && test.visible.is_none_or(|value| value == effect.visible)
        })
    }
}

impl PotionsPredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            potions: optional(fields, "potions", |value| {
                HolderSet::parse(value, "minecraft:potion", codecs)
            })?,
            effects: optional(fields, "effects", |value| {
                CollectionPredicate::from_json(value, |value| {
                    MobEffectsPredicate::from_json(value, codecs)
                })
            })?,
        })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:potion_contents", |value| {
            let fields = compound(value);
            let potion = fields
                .and_then(|fields| fields.get("potion"))
                .or_else(|| string(value).is_some().then_some(value));
            let potion = potion.and_then(string).and_then(|id| identifier(&id).ok());
            self.potions.as_ref().is_none_or(|set| {
                potion
                    .as_ref()
                    .is_some_and(|id| set.contains(context, "minecraft:potion", id))
            }) && self.effects.as_ref().is_none_or(|test| {
                let base = potion
                    .as_deref()
                    .and_then(|id| context.potion_effects(id))
                    .unwrap_or_default()
                    .iter()
                    .map(|effect| Effect {
                        id: effect.effect.clone(),
                        amplifier: effect.amplifier.into(),
                        duration: effect.duration,
                        ambient: effect.ambient,
                        visible: effect.visible,
                    });
                let custom = fields
                    .and_then(|fields| fields.get("custom_effects"))
                    .and_then(list)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|value| {
                        let fields = compound(value)?;
                        Some(Effect {
                            id: identifier(&string(fields.get("id")?)?).ok()?,
                            amplifier: fields.get("amplifier").and_then(unsigned_byte).unwrap_or(0),
                            duration: fields.get("duration").and_then(integer).unwrap_or(0),
                            ambient: fields.get("ambient").and_then(boolean).unwrap_or(false),
                            visible: fields
                                .get("show_particles")
                                .and_then(boolean)
                                .unwrap_or(true),
                        })
                    });
                let effects: Vec<_> = base.chain(custom).collect();
                test.matches(&effects, MobEffectsPredicate::matches)
            })
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrimPredicate {
    pub material: Option<HolderSet>,
    pub pattern: Option<HolderSet>,
}

impl TrimPredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            material: optional(fields, "material", |value| {
                HolderSet::parse(value, "minecraft:trim_material", codecs)
            })?,
            pattern: optional(fields, "pattern", |value| {
                HolderSet::parse(value, "minecraft:trim_pattern", codecs)
            })?,
        })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:trim", |value| {
            let Some(fields) = compound(value) else {
                return false;
            };
            let matches = |test: &Option<HolderSet>, field, registry| {
                test.as_ref().is_none_or(|set| {
                    fields
                        .get(field)
                        .and_then(string)
                        .is_some_and(|id| set.contains(context, registry, &id))
                })
            };
            matches(&self.material, "material", "minecraft:trim_material")
                && matches(&self.pattern, "pattern", "minecraft:trim_pattern")
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct JukeboxPlayablePredicate {
    pub song: Option<HolderSet>,
}

impl JukeboxPlayablePredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        Ok(Self {
            song: optional(object(value)?, "song", |value| {
                HolderSet::parse(value, "minecraft:jukebox_song", codecs)
            })?,
        })
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:jukebox_playable", |value| {
            self.song.as_ref().is_none_or(|set| {
                string(value).is_some_and(|id| set.contains(context, "minecraft:jukebox_song", &id))
            })
        })
    }
}

#[derive(Clone, Debug)]
pub struct VillagerTypePredicate(pub HolderSet);

impl VillagerTypePredicate {
    pub(super) fn parse(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        HolderSet::parse(value, "minecraft:villager_type", codecs).map(Self)
    }

    pub fn matches(
        &self,
        components: &dyn DataComponentGetter,
        context: &dyn PredicateContext,
    ) -> bool {
        component_matches(components, "minecraft:villager/variant", |value| {
            string(value).is_some_and(|id| self.0.contains(context, "minecraft:villager_type", &id))
        })
    }
}
