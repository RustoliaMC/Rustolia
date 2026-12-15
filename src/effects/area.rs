//! Player effect calculations for ThrownSplashPotion and AreaEffectCloud.
use super::{ActiveEffects, Details, Effect, Event, io};
use crate::registry::CollisionBox;

fn nearby(at: [f64; 3], target: CollisionBox) -> Option<CollisionBox> {
    let [x, y, z] = at;
    let potion = CollisionBox {
        min: [x - 0.125, y, z - 0.125],
        max: [x + 0.125, y + 0.25, z + 0.125],
    };
    let range = [4., 2., 4.];
    let search = CollisionBox {
        min: std::array::from_fn(|i| potion.min[i] - range[i]),
        max: std::array::from_fn(|i| potion.max[i] + range[i]),
    };
    search.intersects_entity(&target).then_some(potion)
}

/// AbstractThrownPotion.affectEntitiesAround checks the entity positions
/// from the projectile's current location, independent of potion intensity.
pub fn water_bottle_contact(at: [f64; 3], target: CollisionBox, pos: [f64; 3]) -> bool {
    let [dx, dy, dz] = std::array::from_fn(|i| pos[i] - at[i]);
    nearby(at, target).is_some() && dx * dx + dy * dy + dz * dz < 16.
}

/// Paper centers the projectile box at the hit result. The broad search
/// uses the uninflated victim, then the distance check includes its margin.
pub fn splash_intensity(at: [f64; 3], ticks: i32, target: CollisionBox) -> Option<f64> {
    let potion = nearby(at, target)?;
    let margin = f64::from((ticks.saturating_sub(2) as f32 / 20.).clamp(0., 0.3));
    let mut distance = 0.;
    for axis in 0..3 {
        let gap = (potion.min[axis] - (target.max[axis] + margin))
            .max(target.min[axis] - margin - potion.max[axis])
            .max(0.);
        distance += gap * gap;
    }
    (distance < 16.).then(|| 1. - distance.sqrt() / 4.)
}

/// PotionContents.getColor for registered potion holders. The snapshot
/// resolves effect identities; RGB constants come from MobEffects.
pub fn potion_color(effects: &[Effect]) -> Option<u32> {
    let mut sum = [0u64; 3];
    let mut total = 0;
    for effect in effects.iter().filter(|effect| effect.visible) {
        let rgb: u32 = match effect.effect.strip_prefix("minecraft:")? {
            "absorption" => 2445989,
            "bad_omen" => 745784,
            "blindness" => 2039587,
            "breath_of_the_nautilus" => 65518,
            "dolphins_grace" => 8954814,
            "hero_of_the_village" => 4521796,
            "hunger" => 5797459,
            "levitation" => 13565951,
            "nausea" => 5578058,
            "raid_omen" => 14565464,
            "saturation" => 16262179,
            "trial_omen" => 1484454,
            "wither" => 7561558,
            "speed" => 3402751,
            "slowness" => 9154528,
            "haste" => 14270531,
            "mining_fatigue" => 4866583,
            "conduit_power" => 1950417,
            "strength" => 16762624,
            "health_boost" => 16284963,
            "instant_health" => 16262179,
            "instant_damage" => 11101546,
            "jump_boost" => 16646020,
            "regeneration" => 13458603,
            "resistance" => 9520880,
            "fire_resistance" => 16750848,
            "water_breathing" => 10017472,
            "invisibility" => 16185078,
            "glowing" => 9740385,
            "darkness" => 2696993,
            "night_vision" => 12779366,
            "weakness" => 4738376,
            "poison" => 8889187,
            "luck" => 5882118,
            "unluck" => 12624973,
            "slow_falling" => 15978425,
            "wind_charged" => 12438015,
            "weaving" => 7891290,
            "oozing" => 10092451,
            "infested" => 9214860,
            _ => return None,
        };
        let weight = u64::from(effect.amplifier) + 1;
        total += weight;
        let [_, r, g, b] = rgb.to_be_bytes();
        for (sum, channel) in sum.iter_mut().zip([r, g, b]) {
            *sum += weight * u64::from(channel);
        }
    }
    if total == 0 {
        return Some(0xff385dc6);
    }
    let [r, g, b] = sum.map(|n| (n / total) as u8);
    Some(u32::from_be_bytes([255, r, g, b]))
}

#[derive(Clone, Copy)]
pub(crate) enum Delivery {
    Drink,
    Splash(f64, f32),
    Cloud(f32),
}

impl Delivery {
    pub(crate) fn instant(self, amount: i32) -> i32 {
        let scale = match self {
            Self::Drink => return amount,
            Self::Splash(intensity, _) => intensity,
            Self::Cloud(_) => 0.5,
        };
        (f64::from(amount) * scale + 0.5) as i32
    }

    pub(super) fn timed(self, effect: &Effect) -> Option<Details> {
        let mut duration = effect.duration;
        let mut icon = effect.icon;
        match self {
            Self::Splash(intensity, scale) => {
                // The five-argument constructor sets showIcon to visible.
                icon = effect.visible;
                if duration != -1 {
                    duration = (intensity * f64::from(duration) * f64::from(scale) + 0.5) as i32;
                    if duration <= 20 {
                        return None;
                    }
                }
            }
            Self::Cloud(scale) if duration != -1 => {
                duration = ((duration as f32 * scale) as i32).max(1);
            }
            Self::Drink | Self::Cloud(_) => {}
        }
        Some(Details {
            duration,
            amplifier: effect.amplifier,
            ambient: effect.ambient,
            visible: effect.visible,
            icon,
        })
    }
}

impl ActiveEffects {
    /// Apply one splash to this player using the approved intensity.
    pub fn splash(&mut self, effects: &[Effect], intensity: f64) -> io::Result<Vec<Event>> {
        self.apply(effects, Delivery::Splash(intensity, 1.))
    }

    /// One application of a standard lingering potion. The cloud owner
    /// determines the recipients and reapplication interval.
    pub fn cloud(&mut self, effects: &[Effect]) -> io::Result<Vec<Event>> {
        self.apply(effects, Delivery::Cloud(0.25))
    }
}

#[test]
fn water_bottles_use_strict_feet_distance_and_vertical_search() {
    let at = [0.; 3];
    let body = |x: f64, y: f64| CollisionBox {
        min: [x - 0.3, y, -0.3],
        max: [x + 0.3, y + 1.8, 0.3],
    };
    assert!(water_bottle_contact(at, body(3.99, 0.), [3.99, 0., 0.]));
    assert!(!water_bottle_contact(at, body(4., 0.), [4., 0., 0.]));
    assert!(splash_intensity(at, 0, body(4., 0.)).is_some());
    assert!(!water_bottle_contact(at, body(0., 2.25), [0., 2.25, 0.]));
}
