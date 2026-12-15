//! Consumption effect dispatch and application.
use super::{
    HolderSet, Identifier,
    component::{positive_float, probability},
    context::Vec3,
    equipment::Sound,
    is_false, is_true, yes,
};
use serde::{Deserialize, Serialize};

super::identifiers! {
    APPLY_EFFECTS => "apply_effects",
    REMOVE_EFFECTS => "remove_effects",
    CLEAR_ALL_EFFECTS => "clear_all_effects",
    TELEPORT_RANDOMLY => "teleport_randomly",
    PLAY_SOUND => "play_sound",
}
fn always() -> f32 {
    1.0
}
fn is_always(value: &f32) -> bool {
    *value == 1.0
}
fn diameter() -> f32 {
    16.0
}
fn is_default_diameter(value: &f32) -> bool {
    *value == 16.0
}
fn is_zero_byte(value: &u8) -> bool {
    *value == 0
}
fn is_zero(value: &i32) -> bool {
    *value == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectInstance {
    pub id: Identifier,
    #[serde(flatten)]
    pub details: EffectDetails,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectDetails {
    #[serde(default, skip_serializing_if = "is_zero_byte")]
    pub amplifier: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub duration: i32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ambient: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub show_particles: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_icon: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_effect: Option<Box<EffectDetails>>,
}
impl EffectDetails {
    pub fn shows_icon(&self) -> bool {
        self.show_icon.unwrap_or(self.show_particles)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ConsumeEffect {
    #[serde(rename = "minecraft:apply_effects", alias = "apply_effects")]
    ApplyEffects {
        effects: Vec<EffectInstance>,
        #[serde(
            default = "always",
            deserialize_with = "probability",
            skip_serializing_if = "is_always"
        )]
        probability: f32,
    },
    #[serde(rename = "minecraft:remove_effects", alias = "remove_effects")]
    RemoveEffects { effects: HolderSet },
    #[serde(rename = "minecraft:clear_all_effects", alias = "clear_all_effects")]
    ClearAllEffects,
    #[serde(rename = "minecraft:teleport_randomly", alias = "teleport_randomly")]
    TeleportRandomly {
        #[serde(
            default = "diameter",
            deserialize_with = "positive_float",
            skip_serializing_if = "is_default_diameter"
        )]
        diameter: f32,
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        directional_particles: bool,
    },
    #[serde(rename = "minecraft:play_sound", alias = "play_sound")]
    PlaySound { sound: Sound },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportResult {
    Failed,
    Cancelled,
    Succeeded,
}

pub trait ConsumeEffectContext {
    fn random_float(&mut self) -> f32;
    fn random_double(&mut self) -> f64;
    fn add_effect(&mut self, effect: &EffectInstance) -> bool;
    fn effect_tag(&self, tag: &Identifier) -> Vec<Identifier>;
    fn remove_effect(&mut self, id: &Identifier) -> bool;
    fn clear_effects(&mut self) -> bool;
    fn play_sound(&mut self, sound: &Sound);
    fn position(&self) -> Vec3;
    fn teleport_height(&self) -> (f64, f64);
    fn dismount(&mut self);
    fn try_teleport(&mut self, position: Vec3) -> TeleportResult;
    fn teleported(&mut self, old_pos: Vec3, directional_particles: bool);
}
impl ConsumeEffect {
    pub fn apply(&self, target: &mut dyn ConsumeEffectContext) -> bool {
        match self {
            Self::ApplyEffects {
                effects,
                probability,
            } => {
                if target.random_float() >= *probability {
                    return false;
                }
                effects
                    .iter()
                    .fold(false, |applied, effect| applied | target.add_effect(effect))
            }
            Self::RemoveEffects { effects } => {
                let ids = match effects {
                    HolderSet::Tag(tag) => target.effect_tag(tag),
                    HolderSet::Direct(ids) => ids.clone(),
                };
                ids.iter()
                    .fold(false, |removed, id| removed | target.remove_effect(id))
            }
            Self::ClearAllEffects => target.clear_effects(),
            Self::PlaySound { sound } => {
                target.play_sound(sound);
                true
            }
            Self::TeleportRandomly {
                diameter,
                directional_particles,
            } => {
                for _ in 0..16 {
                    let position = target.position();
                    let mut next = position
                        .map(|value| value + (target.random_double() - 0.5) * f64::from(*diameter));
                    let (min, max) = target.teleport_height();
                    next[1] = next[1].max(min).min(max);
                    target.dismount();
                    let old = target.position();
                    match target.try_teleport(next) {
                        TeleportResult::Cancelled => break,
                        TeleportResult::Succeeded => {
                            target.teleported(old, *directional_particles);
                            return true;
                        }
                        TeleportResult::Failed => {}
                    }
                }
                false
            }
        }
    }
}
