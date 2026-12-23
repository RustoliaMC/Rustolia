//! AreaEffectCloud for potions, dragon breath and creeper effects. The owner supplies
//! the entity position, potion, and ordered list of living targets.
use super::{ActiveEffects, Details, Instance, Kind};
use crate::brewing::Effect;
use crate::consumption::drink::{self, Bottle};
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::registry::CollisionBox;
use std::io;
use std::sync::{Arc, OnceLock};

#[cfg(test)]
mod comparison;

const WAIT: i32 = 10;
const DURATION: i32 = 600;
const REAPPLY: i32 = 20;
const INITIAL: f32 = 3.;
const CREEPER_RADIUS: f32 = 2.5;
const CREEPER_DURATION: i32 = 300;
const MINIMUM: f32 = 0.5;
const PER_TICK: f32 = -INITIAL / DURATION as f32;
const PER_USE: f32 = -0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Breath {
    Fireball,
    Flame,
}

impl Breath {
    pub fn potion(self) -> &'static str {
        match self {
            Self::Fireball => "minecraft:strong_harming",
            Self::Flame => "minecraft:harming",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Idle,
    Apply,
    Discard,
}

/// Keep the saved base and custom layers intact. Resolving them once for
/// the world avoids rebuilding the effect list on every tracker update.
#[derive(Debug)]
pub(crate) struct LingeringContents {
    pub bottle: Bottle,
    resolved: OnceLock<Option<Vec<Effect>>>,
}

impl PartialEq for LingeringContents {
    fn eq(&self, other: &Self) -> bool {
        self.bottle == other.bottle
    }
}

impl LingeringContents {
    fn extra(bottle: Bottle) -> Option<Arc<Self>> {
        if bottle.effects.is_empty() && bottle.name.is_none() && bottle.color.is_none() {
            return None;
        }
        Some(Arc::new(Self {
            bottle,
            resolved: OnceLock::new(),
        }))
    }

    pub(crate) fn effects(&self, brewing: Option<&crate::brewing::Brewing>) -> Option<&[Effect]> {
        self.resolved
            .get_or_init(|| self.bottle.raw_effects(brewing))
            .as_deref()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cloud {
    pub age: i32,
    pub radius: f32,
    pub waiting: bool,
    pub(crate) breath: Option<Breath>,
    pub(crate) custom: Option<Arc<[Effect]>>,
    pub(crate) lingering: Option<Arc<LingeringContents>>,
    pub(crate) duration_scale: f32,
    victims: Vec<(i32, i32)>,
}

impl Default for Cloud {
    fn default() -> Self {
        Self {
            age: 0,
            radius: INITIAL,
            // The synced flag starts false and changes on the first server tick.
            waiting: false,
            breath: None,
            custom: None,
            lingering: None,
            duration_scale: 0.25,
            victims: Vec::new(),
        }
    }
}

/// AreaEffectCloud.getDimensions. The initial query includes the corners
/// outside the dosing circle and entities still on their reapplication delay.
pub(crate) fn bounds([x, y, z]: [f64; 3], radius: f32) -> CollisionBox {
    let r = f64::from(radius);
    CollisionBox {
        min: [x - r, y, z - r],
        max: [x + r, y + 0.5, z + r],
    }
}

/// Test the entity slice bounding box, then the horizontal distance between
/// entity positions. Java computes the square of the radius in float first.
pub fn contact(point: [f64; 3], radius: f32, body: CollisionBox, pos: [f64; 3]) -> bool {
    let dx = pos[0] - point[0];
    let dz = pos[2] - point[2];
    bounds(point, radius).intersects_entity(&body)
        && dx * dx + dz * dz <= f64::from(radius * radius)
}

impl Cloud {
    pub(crate) fn lingering(bottle: Bottle, duration_scale: f32) -> Self {
        Self {
            lingering: LingeringContents::extra(bottle),
            duration_scale,
            ..Self::default()
        }
    }

    pub(crate) fn dragon(breath: Breath) -> Self {
        Self {
            radius: if breath == Breath::Flame { 5. } else { 3. },
            breath: Some(breath),
            ..Self::default()
        }
    }

    /// Creeper.spawnLingeringCloud copies each active MobEffectInstance.
    /// Its copy constructor copies only the top layer, never hidden effects.
    pub(crate) fn creeper(active: &ActiveEffects) -> io::Result<Self> {
        let effects: Arc<[Effect]> = active
            .iter()
            .map(|instance| {
                let top = instance.current();
                Effect {
                    effect: instance.kind.name().into(),
                    duration: top.duration,
                    amplifier: top.amplifier,
                    ambient: top.ambient,
                    visible: top.visible,
                    icon: top.icon,
                    instant: matches!(instance.kind, Kind::InstantHealth | Kind::InstantDamage),
                }
            })
            .collect();
        if effects.is_empty() || !ActiveEffects::supports(&effects) {
            return Err(invalid("invalid custom cloud effects"));
        }
        Ok(Self {
            radius: CREEPER_RADIUS,
            custom: Some(effects),
            ..Self::default()
        })
    }

    pub(crate) fn take_victims(&mut self) -> impl Iterator<Item = (i32, i32)> {
        std::mem::take(&mut self.victims).into_iter()
    }

    pub(crate) fn tuning(&self) -> crate::play::CloudTuning {
        crate::play::CloudTuning {
            radius: self.radius,
            radius_on_use: if self.breath.is_some() { 0. } else { PER_USE },
            radius_per_tick: self.per_tick(),
            duration: self.duration(),
            duration_on_use: 0,
            wait: self.wait(),
            delay: REAPPLY,
        }
    }

    fn wait(&self) -> i32 {
        if self.breath.is_some() { 20 } else { WAIT }
    }

    fn duration(&self) -> i32 {
        if self.custom.is_some() {
            CREEPER_DURATION
        } else if self.breath == Some(Breath::Flame) {
            200
        } else {
            DURATION
        }
    }

    fn per_tick(&self) -> f32 {
        match self.breath {
            Some(Breath::Fireball) => 4. / 600.,
            Some(Breath::Flame) => 0.,
            None if self.custom.is_some() => -CREEPER_RADIUS / CREEPER_DURATION as f32,
            None => PER_TICK,
        }
    }

    fn shrink(&mut self, by: f32) -> bool {
        let next = self.radius + by;
        if next < MINIMUM {
            return false;
        }
        self.radius = next;
        true
    }

    /// Includes the age increment done by ServerLevel before ticking an entity.
    /// Paper inactive ticks only advance the lifetime check.
    pub fn inactive_tick(&mut self) -> Step {
        self.age += 1;
        if self.age - self.wait() >= self.duration() {
            Step::Discard
        } else {
            Step::Idle
        }
    }

    pub fn tick(&mut self) -> Step {
        if self.inactive_tick() == Step::Discard {
            return Step::Discard;
        }
        self.waiting = self.age < self.wait();
        if self.waiting {
            return Step::Idle;
        }
        let change = self.per_tick();
        if change != 0. && !self.shrink(change) {
            return Step::Discard;
        }
        if self.age % 5 != 0 {
            return Step::Idle;
        }
        self.victims.retain(|&(_, until)| self.age < until);
        Step::Apply
    }

    /// On Step::Apply, collect all recipients at this radius before any
    /// application. The owner excludes spectators, dead and immune entities.
    pub fn eligible(&self, id: i32, point: [f64; 3], body: CollisionBox, pos: [f64; 3]) -> bool {
        !self.victims.iter().any(|&(victim, _)| victim == id)
            && contact(point, self.radius, body, pos)
    }

    /// Commit each approved target in order, even if it already had a stronger
    /// effect. The target that makes the cloud too small still gets its dose.
    pub fn applied(&mut self, id: i32) -> Step {
        self.victims.push((id, self.age + REAPPLY));
        if self.breath.is_some() || self.shrink(PER_USE) {
            Step::Apply
        } else {
            Step::Discard
        }
    }

    fn validate(&self) -> io::Result<()> {
        let valid = match self.breath {
            // BottleItem can reduce a waiting or active cloud all the way
            // to zero. A stationary cloud does not run the growth check.
            Some(Breath::Flame) => (0.0..=5.).contains(&self.radius),
            // Float accumulation can put the last step slightly above 7.
            Some(Breath::Fireball) => {
                (0.0..=7.001).contains(&self.radius)
                    && (self.age >= self.wait() || self.radius <= INITIAL)
            }
            None => {
                let initial = if self.custom.is_some() {
                    CREEPER_RADIUS
                } else {
                    INITIAL
                };
                (MINIMUM..=initial).contains(&self.radius)
                    && (self.age >= self.wait() || self.radius == initial)
            }
        };
        if !(0..self.wait() + self.duration()).contains(&self.age) || !valid {
            return Err(invalid("invalid lingering cloud age or radius"));
        }
        Ok(())
    }

    /// Shared fields of the native lingering potion checkpoint. The caller
    /// stores the entity, Owner and potion_contents in the same compound.
    pub fn save(&self, fields: &mut Compound) -> io::Result<()> {
        self.validate()?;
        fields.insert("Age", Tag::Int(self.age));
        fields.insert("Radius", Tag::Float(self.radius.to_bits()));
        for (key, value) in settings(self) {
            fields.insert(key, value);
        }
        if self.breath.is_some() {
            fields.insert("custom_particle", breath_particle());
        } else if let Some(contents) = &self.lingering {
            fields.insert("potion_contents", Tag::Compound(contents.bottle.fields()));
        } else if let Some(custom) = &self.custom {
            let contents = Self::effect_contents(custom)?;
            fields.insert("potion_contents", Tag::Compound(contents));
        }
        Ok(())
    }

    pub(crate) fn effect_contents(effects: &[Effect]) -> io::Result<Compound> {
        let effects = effects.iter().map(|effect| {
            let instance = Instance {
                kind: Kind::lookup(&effect.effect)
                    .ok_or_else(|| invalid("unknown cloud effect"))?,
                layers: vec![Details {
                    duration: effect.duration,
                    amplifier: effect.amplifier,
                    ambient: effect.ambient,
                    visible: effect.visible,
                    icon: effect.icon,
                }],
            };
            Ok(Tag::Compound(instance.to_nbt()))
        }).collect::<io::Result<_>>()?;
        let mut contents = Compound::new();
        contents.insert("custom_effects", Tag::List(effects));
        Ok(contents)
    }

    /// Neither the waiting metadata flag nor session-local victim identities
    /// are saved by AreaEffectCloud. Both start fresh when it is reloaded.
    pub fn load(fields: &Compound) -> io::Result<Self> {
        let (Some(&Tag::Int(age)), Some(&Tag::Float(bits))) =
            (fields.get("Age"), fields.get("Radius"))
        else {
            return Err(invalid("missing lingering cloud age or radius"));
        };
        let breath = match fields.get("custom_particle") {
            None => None,
            Some(particle) if *particle == breath_particle() => {
                Some(match fields.get("Duration") {
                    Some(Tag::Int(200)) => Breath::Flame,
                    _ => Breath::Fireball,
                })
            }
            _ => return Err(invalid("unsupported cloud particle")),
        };
        let custom =
            if breath.is_none() && fields.get("Duration") == Some(&Tag::Int(CREEPER_DURATION)) {
                let Some(Tag::Compound(contents)) = fields.get("potion_contents") else {
                    return Err(invalid("missing custom cloud contents"));
                };
                let Some(Tag::List(list)) = contents.get("custom_effects") else {
                    return Err(invalid("missing custom cloud effects"));
                };
                Self::creeper(&ActiveEffects::parse(list)?)?.custom
            } else {
                None
            };
        let mut cloud = Self {
            age,
            radius: f32::from_bits(bits),
            breath,
            custom,
            ..Self::default()
        };
        if cloud.breath.is_none() && cloud.custom.is_none() {
            cloud.duration_scale = fields
                .get("potion_duration_scale")
                .and_then(drink::scale)
                .ok_or_else(|| invalid("invalid cloud duration scale"))?;
            if let Some(contents) = fields.get("potion_contents") {
                let Tag::Compound(contents) = contents else {
                    return Err(invalid("invalid lingering potion contents"));
                };
                let bottle = Bottle::parse(contents, None)
                    .ok_or_else(|| invalid("invalid lingering potion"))?;
                cloud.lingering = LingeringContents::extra(bottle);
            }
        }
        if settings(&cloud)
            .into_iter()
            .any(|(key, value)| fields.get(key) != Some(&value))
        {
            return Err(invalid("unsupported lingering cloud settings"));
        }
        cloud.validate()?;
        Ok(cloud)
    }
}

fn breath_particle() -> Tag {
    let mut fields = Compound::new();
    fields.insert("type", Tag::String("minecraft:dragon_breath".into()));
    fields.insert("power", Tag::Float(1f32.to_bits()));
    Tag::Compound(fields)
}

fn settings(cloud: &Cloud) -> [(&'static str, Tag); 7] {
    let per_use = if cloud.breath.is_some() { 0. } else { PER_USE };
    [
        ("Duration", Tag::Int(cloud.duration())),
        ("WaitTime", Tag::Int(cloud.wait())),
        ("ReapplicationDelay", Tag::Int(REAPPLY)),
        ("DurationOnUse", Tag::Int(0)),
        ("RadiusOnUse", Tag::Float(per_use.to_bits())),
        ("RadiusPerTick", Tag::Float(cloud.per_tick().to_bits())),
        (
            "potion_duration_scale",
            Tag::Float(cloud.duration_scale.to_bits()),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(x: f64, y: f64) -> CollisionBox {
        CollisionBox {
            min: [x - 0.3, y, -0.3],
            max: [x + 0.3, y + 1.8, 0.3],
        }
    }

    #[test]
    fn lingering_cloud_wait_and_reapplication_follow_entity_age() {
        let mut cloud = Cloud::default();
        assert!(!cloud.waiting);
        let mut hits = Vec::new();
        for age in 1..=90 {
            let step = cloud.tick();
            assert_eq!(cloud.waiting, age < 10);
            if age < 10 || age % 5 != 0 {
                assert_eq!(step, Step::Idle);
                continue;
            }
            assert_eq!(step, Step::Apply);
            if cloud.eligible(42, [0.; 3], body(0., 0.), [0.; 3]) {
                hits.push(age);
                let expected = if age == 90 {
                    Step::Discard
                } else {
                    Step::Apply
                };
                assert_eq!(cloud.applied(42), expected);
            }
        }
        assert_eq!(hits, [10, 30, 50, 70, 90]);
    }

    #[test]
    fn lingering_cloud_shrinks_in_float_and_expires_while_inactive() {
        let mut active = Cloud::default();
        for _ in 1..509 {
            assert_ne!(active.tick(), Step::Discard);
        }
        let last = active.radius;
        assert_eq!(active.tick(), Step::Discard);
        assert_eq!(active.radius, last);
        let mut inactive = Cloud::default();
        for _ in 1..610 {
            assert_eq!(inactive.inactive_tick(), Step::Idle);
        }
        assert_eq!(inactive.radius, 3.);
        assert_eq!(inactive.inactive_tick(), Step::Discard);
    }

    #[test]
    fn lingering_cloud_slice_and_horizontal_center_use_different_boundaries() {
        let at = [0.; 3];
        let box_query = bounds(at, 3.);
        let corner = CollisionBox::standing([2.5, 0., 2.5]);
        assert!(box_query.intersects_entity(&corner));
        assert!(!contact(at, 3., corner, [2.5, 0., 2.5]));
        assert!(box_query.intersects_entity(&body(3.01, 0.)));
        assert!(!box_query.intersects_entity(&body(0., 0.5)));
        assert!(contact(at, 3., body(3., 0.), [3., 0., 0.]));
        assert!(!contact(at, 3., body(3.01, 0.), [3.01, 0., 0.]));
        assert!(!contact(at, 3., body(0., 0.5), [0., 0.5, 0.]));
        assert!(contact(at, 3., body(0., 0.5 - 1e-9), [0., 0.5 - 1e-9, 0.]));
    }

    #[test]
    fn lingering_cloud_reload_keeps_radius_and_age_but_forgets_victims() -> io::Result<()> {
        let mut before = Cloud::default();
        for _ in 0..10 {
            before.tick();
        }
        assert_eq!(before.applied(7), Step::Apply);
        let mut fields = Compound::new();
        before.save(&mut fields)?;
        let mut after = Cloud::load(&fields)?;
        assert_eq!((before.age, before.radius), (after.age, after.radius));
        for _ in 0..5 {
            assert_eq!(before.tick(), after.tick());
        }
        assert!(!before.eligible(7, [0.; 3], body(0., 0.), [0.; 3]));
        assert!(after.eligible(7, [0.; 3], body(0., 0.), [0.; 3]));
        fields.insert("Radius", Tag::Float(f32::NAN.to_bits()));
        assert!(Cloud::load(&fields).is_err());
        before.save(&mut fields)?;
        fields.insert("WaitTime", Tag::Int(20));
        assert!(Cloud::load(&fields).is_err());
        Ok(())
    }
}
