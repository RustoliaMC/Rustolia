//! PotionContents for drinking, projectile impacts and lingering clouds.
//! Preserve the plain potion_name contract for recipe inputs.
use super::*;
use crate::brewing::{CONTENTS, POTIONS};
use crate::effects::Instance;
use crate::nbt::{Compound, Tag};

pub(crate) const SCALE: &str = "minecraft:potion_duration_scale";
pub(crate) const POTION: &str = "minecraft:potion";

pub(crate) fn carries_contents(id: &str) -> bool {
    matches!(
        id,
        POTION
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:tipped_arrow"
            | "minecraft:arrow"
    )
}

pub(crate) fn default_scale(id: &str) -> Option<f32> {
    match id {
        "minecraft:lingering_potion" => Some(0.25),
        "minecraft:tipped_arrow" => Some(0.125),
        _ => None,
    }
}

pub(crate) fn scale(tag: &Tag) -> Option<f32> {
    let Tag::Float(bits) = tag else { return None };
    let n = f32::from_bits(*bits);
    (n >= 0. && n.is_finite()).then_some(n)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Bottle {
    pub base: Option<String>,
    pub color: Option<i32>,
    pub effects: Vec<Instance>,
    pub name: Option<String>,
}

impl Bottle {
    pub(crate) fn parse(data: &Compound, registry: Option<&RegistrySnapshot>) -> Option<Self> {
        if data.is_empty() || data.len() > 4 {
            return None;
        }
        let mut value = Self {
            base: None,
            color: None,
            effects: Vec::new(),
            name: None,
        };
        for (key, tag) in data.iter() {
            match (key.to_string_lossy().as_str(), tag) {
                ("potion", Tag::String(id)) => {
                    let id = String::from_utf16(id.as_utf16()).ok()?;
                    if let Some(registry) = registry {
                        registry.id(POTIONS, &id)?;
                    } else if !id.starts_with("minecraft:") {
                        return None;
                    }
                    value.base = Some(id);
                }
                ("custom_color", Tag::Int(color)) => value.color = Some(*color),
                ("custom_name", Tag::String(name)) if name.as_utf16().len() <= 32767 => {
                    value.name = Some(String::from_utf16(name.as_utf16()).ok()?);
                }
                ("custom_effects", Tag::List(values))
                    if (1..=custom::EFFECTS).contains(&values.len()) =>
                {
                    for field in values {
                        let Tag::Compound(fields) = field else {
                            return None;
                        };
                        let effect = Instance::from_nbt(fields).ok()?;
                        let d = effect.current();
                        if effect.layers().len() != 1
                            || effect.to_nbt() != *fields
                            || (!effect.kind.instantaneous() && d.duration == 0)
                            || (matches!(effect.kind, Kind::InstantHealth | Kind::InstantDamage)
                                && d.amplifier > 10)
                        {
                            return None;
                        }
                        if let Some(registry) = registry {
                            registry.id("minecraft:mob_effect", effect.kind.name())?;
                        }
                        value.effects.push(effect);
                    }
                }
                _ => return None,
            }
        }
        Some(value)
    }

    pub(crate) fn fields(&self) -> Compound {
        let mut fields = Compound::new();
        if let Some(base) = &self.base {
            fields.insert("potion", Tag::String(base.as_str().into()));
        }
        if let Some(color) = self.color {
            fields.insert("custom_color", Tag::Int(color));
        }
        if !self.effects.is_empty() {
            fields.insert(
                "custom_effects",
                Tag::List(
                    self.effects
                        .iter()
                        .map(|e| Tag::Compound(e.to_nbt()))
                        .collect(),
                ),
            );
        }
        if let Some(name) = &self.name {
            fields.insert("custom_name", Tag::String(name.as_str().into()));
        }
        fields
    }

    pub(crate) fn from_item(stack: &Item) -> Option<Self> {
        match stack.components().get(CONTENTS) {
            Some(Tag::Compound(data)) => Self::parse(data, None),
            None => Some(Self::default()),
            _ => None,
        }
    }

    pub(crate) fn duration_scale(stack: &Item) -> f32 {
        stack
            .components()
            .get(SCALE)
            .and_then(scale)
            .or_else(|| default_scale(&stack.id))
            .unwrap_or(1.)
    }

    pub(crate) fn water(&self) -> bool {
        self.effects.is_empty() && self.base.as_deref() == Some("minecraft:water")
    }

    // Splash rounds once, after multiplying by the target's intensity.
    // Clouds apply their duration scale only when dosing a target.
    pub(crate) fn raw_effects(&self, brewing: Option<&Brewing>) -> Option<Vec<Effect>> {
        let mut list = match &self.base {
            Some(name) => brewing?.effects(name)?.to_vec(),
            None => Vec::new(),
        };
        for effect in &self.effects {
            let d = effect.current();
            list.push(Effect {
                effect: effect.kind.name().to_owned(),
                duration: d.duration,
                amplifier: d.amplifier,
                ambient: d.ambient,
                visible: d.visible,
                icon: d.icon,
                instant: effect.kind.instantaneous(),
            });
        }
        ActiveEffects::supports(&list).then_some(list)
    }

    pub(super) fn effects(stack: &Item, brewing: Option<&Brewing>) -> Option<Vec<Effect>> {
        let mut list = Self::from_item(stack)?.raw_effects(brewing)?;
        let scale = Self::duration_scale(stack);
        for effect in &mut list {
            if effect.duration > 0 {
                effect.duration = ((effect.duration as f32 * scale).floor() as i32).max(1);
            }
        }
        Some(list)
    }
}
