//! Command and region clouds can vary independently of the bottle,
//! creeper and dragon defaults. Victim deadlines are session-local.
use super::*;
use crate::auxiliary::EntityRecord;
use crate::nbt::{Compound, Tag};

#[derive(Clone)]
pub(super) struct Settings {
    duration: i32,
    wait: i32,
    delay: i32,
    duration_on_use: i32,
    per_tick: f32,
    on_use: f32,
    particle: Option<Tag>,
    victims: HashMap<i32, i32>,
}

fn float(fields: &Compound, key: &str, default: f32) -> io::Result<f32> {
    let value = fields
        .get(key)
        .map(summon::number)
        .transpose()?
        .map_or(default, |n| n as f32);
    if !value.is_finite() {
        return Err(invalid("non-finite cloud setting"));
    }
    Ok(value)
}

impl Settings {
    pub(super) fn tuning(&self, radius: f32) -> CloudTuning {
        CloudTuning {
            radius,
            radius_on_use: self.on_use,
            radius_per_tick: self.per_tick,
            duration: self.duration,
            duration_on_use: self.duration_on_use,
            wait: self.wait,
            delay: self.delay,
        }
    }

    pub(super) fn from_state(state: &mut Cloud) -> Self {
        let defaults = state.tuning();
        let mut settings = Self {
            duration: defaults.duration,
            wait: defaults.wait,
            delay: defaults.delay,
            duration_on_use: defaults.duration_on_use,
            per_tick: defaults.radius_per_tick,
            on_use: defaults.radius_on_use,
            particle: None,
            victims: state.take_victims().collect(),
        };
        if state.breath.is_some() {
            settings.particle = Some(Tag::String("minecraft:dragon_breath".into()));
        }
        settings
    }

    pub(super) fn update(&mut self, state: &mut Cloud, tuning: CloudTuning) {
        state.radius = tuning.radius;
        self.duration = tuning.duration;
        self.wait = tuning.wait;
        self.delay = tuning.delay;
        self.duration_on_use = tuning.duration_on_use;
        self.per_tick = tuning.radius_per_tick;
        self.on_use = tuning.radius_on_use;
    }

    pub(super) fn update_particle(&mut self, particle: Compound, registry: &RegistrySnapshot) {
        let previous = self.particle.replace(Tag::Compound(particle));
        if self.particle(registry).is_err() {
            self.particle = previous;
        }
    }

    pub(super) fn particle(&self, registry: &RegistrySnapshot) -> io::Result<Option<Vec<u8>>> {
        let Some(tag) = &self.particle else {
            return Ok(None);
        };
        let mut options = Compound::new();
        let name = match tag {
            Tag::String(name) => name,
            Tag::Compound(fields) => {
                let Some(Tag::String(name)) = fields.get("type") else {
                    return Err(invalid("missing particle type"));
                };
                options = fields.clone();
                options.remove("type");
                name
            }
            _ => return Err(invalid("invalid cloud particle")),
        };
        let name = crate::commands::stopwatch_id(&name.to_string_lossy())
            .ok_or_else(|| invalid("invalid cloud particle ID"))?;
        crate::protocol::particle::options(registry, &name, &options)
            .map(Some)
            .ok_or_else(|| invalid("unsupported cloud particle"))
    }

    pub(super) fn save(&self, cloud: &Resident, fields: &mut Compound) -> io::Result<()> {
        let state = &cloud.state;
        for (key, value) in [
            ("Age", state.age),
            ("Duration", self.duration),
            ("WaitTime", self.wait),
            ("DurationOnUse", self.duration_on_use),
            ("ReapplicationDelay", self.delay),
        ] {
            fields.insert(key, Tag::Int(value));
        }
        for (key, value) in [
            ("Radius", state.radius),
            ("RadiusOnUse", self.on_use),
            ("RadiusPerTick", self.per_tick),
            ("potion_duration_scale", state.duration_scale),
        ] {
            fields.insert(key, Tag::Float(value.to_bits()));
        }
        if let Some(particle) = &self.particle {
            fields.insert("custom_particle", particle.clone());
        }
        if let Some(extra) = &state.lingering {
            fields.insert("potion_contents", Tag::Compound(extra.bottle.fields()));
        } else if let Some(breath) = state.breath {
            fields.insert("potion_contents", Tag::Compound(Cloud::effect_contents(dragon::damage(breath))?));
            let kind = match breath {
                Breath::Fireball => "fireball",
                Breath::Flame => "flame",
            };
            fields.insert("Rustolia.Breath", Tag::String(kind.into()));
        } else if let Some(effects) = &state.custom {
            fields.insert("potion_contents", Tag::Compound(Cloud::effect_contents(effects)?));
        } else if let Some(name) = &cloud.potion {
            fields.insert(
                "potion_contents",
                Tag::Compound(
                    [("potion", Tag::String(name.as_str().into()))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        Ok(())
    }

    fn adjust(state: &mut Cloud, delta: f32) -> bool {
        if delta == 0. {
            return true;
        }
        state.radius = (state.radius + delta).min(32.);
        state.radius >= 0.5
    }

    pub(super) fn tick(&mut self, state: &mut Cloud) -> Step {
        state.age = state.age.saturating_add(1);
        if self.duration != -1 && i64::from(state.age) - i64::from(self.wait) >= i64::from(self.duration) {
            return Step::Discard;
        }
        state.waiting = state.age < self.wait;
        if state.waiting {
            return Step::Idle;
        }
        if !Self::adjust(state, self.per_tick) {
            return Step::Discard;
        }
        if state.age % 5 != 0 {
            return Step::Idle;
        }
        self.victims.retain(|_, until| *until > state.age);
        Step::Apply
    }

    pub(super) fn eligible(&self, id: i32) -> bool {
        !self.victims.contains_key(&id)
    }

    pub(super) fn applied(&mut self, state: &mut Cloud, id: i32) -> Step {
        self.victims
            .insert(id, state.age.saturating_add(self.delay));
        if !Self::adjust(state, self.on_use) {
            return Step::Discard;
        }
        if self.duration != -1 && self.duration_on_use != 0 {
            self.duration = self.duration.saturating_add(self.duration_on_use);
            if self.duration <= 0 {
                return Step::Discard;
            }
        }
        Step::Apply
    }
}

impl Resident {
    pub(super) fn configured(
        id: i32,
        fields: &Compound,
        entity: &EntityRecord,
        shooter: Option<[u8; 16]>,
    ) -> io::Result<Self> {
        let int = |key, default| displays::integer(fields, key, default);
        let settings = Settings {
            duration: int("Duration", -1)?,
            wait: int("WaitTime", 20)?,
            delay: int("ReapplicationDelay", 20)?,
            duration_on_use: int("DurationOnUse", 0)?,
            per_tick: float(fields, "RadiusPerTick", 0.)?,
            on_use: float(fields, "RadiusOnUse", 0.)?,
            particle: fields.get("custom_particle").cloned(),
            victims: HashMap::new(),
        };
        let age = int("Age", 0)?;
        let scale = float(fields, "potion_duration_scale", 1.)?;
        if age < 0 || scale < 0. {
            return Err(invalid("invalid cloud timing"));
        }
        let mut contents = match fields.get("potion_contents") {
            None => Compound::new(),
            Some(Tag::String(name)) => [("potion", Tag::String(name.clone()))]
                .into_iter()
                .collect(),
            Some(Tag::Compound(tag)) => tag.clone(),
            _ => return Err(invalid("invalid cloud contents")),
        };
        if let Some(Tag::String(name)) = contents.get_mut("potion") {
            *name = crate::commands::stopwatch_id(&name.to_string_lossy())
                .ok_or_else(|| invalid("invalid potion ID"))?
                .into();
        }
        if let Some(Tag::List(effects)) = contents.get_mut("custom_effects") {
            for effect in effects {
                let Tag::Compound(data) = effect else {
                    return Err(invalid("invalid cloud effect"));
                };
                if let Some(Tag::Int(n @ 0..=255)) = data.get("amplifier") {
                    data.insert("amplifier", Tag::Byte(*n as i8));
                }
                if let Some(Tag::String(name)) = data.get_mut("id") {
                    *name = crate::commands::stopwatch_id(&name.to_string_lossy())
                        .ok_or_else(|| invalid("invalid effect ID"))?
                        .into();
                }
                *data = crate::effects::Instance::from_nbt(data)?.to_nbt();
            }
        }
        let bottle = if contents.is_empty() {
            Bottle::default()
        } else {
            Bottle::parse(&contents, None).ok_or_else(|| invalid("invalid cloud potion"))?
        };
        let breath = match fields.get("Rustolia.Breath") {
            None => None,
            Some(Tag::String(kind)) if *kind == "fireball" => Some(Breath::Fireball),
            Some(Tag::String(kind)) if *kind == "flame" => Some(Breath::Flame),
            _ => return Err(invalid("invalid dragon cloud origin")),
        };
        let potion = breath.map(|b| b.potion().to_owned()).or_else(|| bottle.base.clone());
        let mut state = if let Some(breath) = breath {
            Cloud::dragon(breath)
        } else {
            Cloud::lingering(bottle, scale)
        };
        state.duration_scale = scale;
        state.age = age;
        state.radius = float(fields, "Radius", 3.)?.clamp(0., 32.);
        Ok(Self {
            id,
            uuid: entity.uuid,
            pos: entity.pose.pos,
            shooter,
            potion,
            state,
            settings: Some(settings),
        })
    }
}

impl World {
    pub(in crate::play) fn cloud_particle(&self, cloud: &CloudSnapshot) -> Option<Vec<u8>> {
        let sim = self.mobs.get()?;
        let key = ChunkPos::new(
            cloud.pos[0].floor() as i32 >> 4,
            cloud.pos[2].floor() as i32 >> 4,
        );
        let group = sim.clouds.lock().unwrap().get(&key)?.clone();
        group
            .iter()
            .find(|v| v.id == cloud.id && v.uuid == cloud.uuid)?
            .settings
            .as_ref()?
            .particle(&sim.registry)
            .ok()?
    }
}

#[test]
fn cloud_wait_growth_reapplication_and_expiry() -> io::Result<()> {
    let fields=crate::nbt::snbt::compound("{WaitTime:5,Duration:11,Radius:4f,RadiusPerTick:0.25f,RadiusOnUse:-1f,ReapplicationDelay:6}").map_err(io::Error::other)?;
    let record = EntityRecord::create(
        "minecraft:area_effect_cloud",
        [3; 16],
        EntityPose::default(),
    )?;
    let mut actor = Resident::configured(1, &fields, &EntityRecord::read(&record)?, None)?;
    let settings = actor.settings.as_mut().unwrap();
    let state = &mut actor.state;
    for _ in 1..5 {
        assert_eq!(settings.tick(state), Step::Idle);
        assert!(state.waiting);
    }
    assert_eq!(settings.tick(state), Step::Apply);
    assert_eq!(state.radius, 4.25);
    assert_eq!(settings.applied(state, 39), Step::Apply);
    assert_eq!(state.radius, 3.25);
    for _ in 6..=10 {
        settings.tick(state);
    }
    assert!(!settings.eligible(39));
    for _ in 11..=15 {
        settings.tick(state);
    }
    assert!(settings.eligible(39));
    assert_eq!(settings.tick(state), Step::Discard);
    Ok(())
}

#[test]
fn cloud_listener_tuning_survives_checkpoint_and_keeps_existing_victim_deadlines() -> io::Result<()> {
    let uuid = [17, 17, 17, 17, 17, 17, 0x41, 17, 0x81, 17, 17, 17, 17, 17, 17, 17];
    let mut cloud = Resident {
        id: 42,
        uuid,
        pos: [9., 64., 9.],
        shooter: None,
        potion: Some("minecraft:swiftness".into()),
        state: Cloud::default(),
        settings: None,
    };
    for _ in 0..10 {
        cloud.state.tick();
    }
    assert_eq!(cloud.state.applied(90), Step::Apply);
    let mut settings = Settings::from_state(&mut cloud.state);
    let tuning = CloudTuning {
        radius: 6.,
        radius_on_use: -0.25,
        radius_per_tick: 0.125,
        duration: 850,
        duration_on_use: -2,
        wait: 5,
        delay: 35,
    };
    settings.update(&mut cloud.state, tuning);
    assert!(!settings.eligible(90));
    assert_eq!(settings.applied(&mut cloud.state, 91), Step::Apply);
    assert_eq!(settings.tuning(cloud.state.radius).radius, 5.75);
    assert_eq!(settings.tuning(cloud.state.radius).duration, 848);
    cloud.settings = Some(settings);
    let saved = cloud.save()?;
    let restored = Resident::load(43, &saved)?;
    let settings = restored.settings.unwrap();
    assert_eq!(settings.tuning(restored.state.radius), CloudTuning {
        radius: 5.75,
        duration: 848,
        ..tuning
    });
    assert!(settings.eligible(90));
    Ok(())
}
