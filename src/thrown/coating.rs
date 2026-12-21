//! Arrow and SpectralArrow resolve coatings from the original pickup item.
//! Several skeleton types use custom effects on ordinary arrows. The scale
//! is one, unlike Items.TIPPED_ARROW's POTION_DURATION_SCALE of 0.125.
use crate::brewing::{Brewing, CONTENTS};
use crate::consumption::drink::Bottle;
use crate::effects::{Details, Kind, potion_color};
use crate::player_data::Item;

const ARROW: &str = "minecraft:arrow";
const SPECTRAL: &str = "minecraft:spectral_arrow";
const TIPPED: &str = "minecraft:tipped_arrow";

pub(crate) fn item_id(item: &Item) -> Option<&'static str> {
    [ARROW, SPECTRAL, TIPPED]
        .into_iter()
        .find(|&id| item.id == id)
}

pub(crate) fn valid(ammo: &Item, brewing: Option<&Brewing>) -> bool {
    if ammo.count == 0 || item_id(ammo).is_none() {
        return false;
    }
    // Customized ammunition (names, lore, custom data) keeps firing; every
    // component must still be one the item codec understands, and any coating
    // must resolve to effects the port can apply.
    !ammo.has_components()
        || (crate::menu::supported(ammo)
            && Bottle::from_item(ammo)
                .and_then(|b| b.raw_effects(brewing))
                .is_some())
}

pub(crate) fn color(
    ammo: &Item,
    stray: bool,
    bogged: bool,
    parched: bool,
    brewing: Option<&Brewing>,
) -> Option<i32> {
    if parched {
        return Some((0xff00_0000u32 | 4738376) as i32); // MobEffects.WEAKNESS
    }
    if bogged {
        return Some((0xff00_0000u32 | 8889187) as i32); // MobEffects.POISON
    }
    if stray {
        return Some((0xff00_0000u32 | 9154528) as i32); // MobEffects.SLOWNESS
    }
    if !decays(ammo, false) {
        return None;
    }
    let bottle = Bottle::from_item(ammo)?;
    Some(bottle.color.unwrap_or_else(|| {
        bottle
            .raw_effects(brewing)
            .and_then(|effects| potion_color(&effects))
            .unwrap_or(0xff385dc6) as i32
    }))
}

/// Arrow.tick compares against PotionContents.EMPTY, even for a water
/// holder with no effects. Spectral arrows have no coating to wear off.
pub(crate) fn decays(ammo: &Item, custom: bool) -> bool {
    custom || ammo.components().get(CONTENTS).is_some()
}

// The effect duration belongs to the projectile, not its pickup stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Ammunition {
    item: Item,
    duration: i32,
}

impl Ammunition {
    pub(crate) fn new(item: Item, duration: i32) -> Self {
        Self { item, duration }
    }
}

impl std::ops::Deref for Ammunition {
    type Target = Item;
    fn deref(&self) -> &Item {
        &self.item
    }
}

pub(crate) fn effects(
    ammo: &Ammunition,
    stray: bool,
    bogged: bool,
    parched: bool,
    brewing: Option<&Brewing>,
) -> Option<Vec<(Kind, Details)>> {
    if !valid(ammo, brewing) {
        return None;
    }
    if stray || bogged || parched || ammo.id == SPECTRAL {
        let (kind, duration) = if parched {
            (Kind::Weakness, 600)
        } else if bogged {
            (Kind::Poison, 100)
        } else if stray {
            (Kind::Slowness, 600)
        } else {
            if ammo.duration == 0 {
                return Some(Vec::new());
            }
            (Kind::Glowing, ammo.duration)
        };
        return Some(vec![(
            kind,
            Details {
                duration,
                amplifier: 0,
                ambient: false,
                visible: true,
                icon: true,
            },
        )]);
    }
    if !decays(ammo, false) {
        return Some(Vec::new());
    }
    // Arrow.doPostHurtEffects uses addEffect even for instant effects.
    // MobEffectInstance.withScaledDuration keeps infinite durations intact.
    let scale = Bottle::duration_scale(ammo);
    Bottle::from_item(ammo)?
        .raw_effects(brewing)?
        .iter()
        .map(|effect| {
            let duration = match effect.duration {
                -1 | 0 => effect.duration,
                ticks => ((ticks as f32 * scale).floor() as i32).max(1),
            };
            Some((
                Kind::lookup(&effect.effect)?,
                Details {
                    duration,
                    amplifier: effect.amplifier,
                    ambient: effect.ambient,
                    visible: effect.visible,
                    icon: effect.icon,
                },
            ))
        })
        .collect()
}
