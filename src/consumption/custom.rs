//! The use components are independent. A food patch alone changes nutrition
//! but does not make an object consumable. A new consumable replaces the
//! prototype's operation list, preserving its listeners and use remainder.
use super::{Animation, Consumable, Item, Kind, RegistrySnapshot};
use crate::effects::Instance;
use crate::nbt::{Compound, Tag};

pub(crate) mod removal;

pub(crate) const FOOD: &str = "minecraft:food";
pub(crate) const USE: &str = "minecraft:consumable";
pub(crate) const REMAINDER: &str = "minecraft:use_remainder";
pub(crate) const COOLDOWN: &str = "minecraft:use_cooldown";
pub(crate) const USE_EFFECTS: &str = "minecraft:use_effects";
pub(crate) const DEATH_PROTECTION: &str = "minecraft:death_protection";
pub(crate) const TOTEM: &str = "minecraft:totem_of_undying";
pub(crate) const ANIMATIONS: [&str; 12] = [
    "none",
    "eat",
    "drink",
    "block",
    "bow",
    "trident",
    "crossbow",
    "spyglass",
    "toot_horn",
    "brush",
    "bundle",
    "spear",
];
pub(crate) const EAT_SOUND: &str = "minecraft:entity.generic.eat";
pub(crate) const STEPS: usize = 16;
pub(crate) const EFFECTS: usize = 16;

/// Item-side overrides do not become components of a placed entity.
/// They are interpreted on the original stack when the action commits.
pub(crate) fn use_only(key: &str) -> bool {
    matches!(
        key,
        FOOD | USE | COOLDOWN | REMAINDER | USE_EFFECTS | DEATH_PROTECTION | Item::MAX_STACK_SIZE
    ) || removal::KEYS.contains(&key)
}

pub(crate) fn default_remainder(id: &str) -> Option<&'static str> {
    match id {
        "minecraft:milk_bucket" => Some("minecraft:bucket"),
        "minecraft:honey_bottle" | "minecraft:potion" => Some("minecraft:glass_bottle"),
        "minecraft:mushroom_stew"
        | "minecraft:suspicious_stew"
        | "minecraft:rabbit_stew"
        | "minecraft:beetroot_soup" => Some("minecraft:bowl"),
        _ => None,
    }
}

pub(crate) fn remainder(stack: &Item, registry: &RegistrySnapshot) -> Option<Item> {
    if stack.components().get(removal::NO_REMAINDER).is_some() {
        return None;
    }
    if let Some(tag) = stack.components().get(REMAINDER) {
        let Component::Remainder(item) = Component::parse(REMAINDER, tag, Some(registry))? else {
            return None;
        };
        return Some(item);
    }
    Item::new(default_remainder(&stack.id)?, 1).ok()
}

// A UseRemainder contains one ItemStackTemplate. Reject another template
// or inventory before recursing into either the creative or the NBT codec.
pub(crate) fn remainder_key(key: &str) -> bool {
    if removal::KEYS.contains(&key) {
        return true;
    }
    matches!(
        key,
        FOOD | USE
            | COOLDOWN
            | USE_EFFECTS
            | DEATH_PROTECTION
            | super::drink::SCALE
            | crate::brewing::CONTENTS
            | crate::crafting::stew::COMPONENT
            | Item::OMINOUS_AMPLIFIER
            | Item::INSTRUMENT
            | Item::RECIPES
            | Item::MAX_STACK_SIZE
            | Item::LORE
            | crate::anvil::CUSTOM_NAME
            | "minecraft:dyed_color"
            | crate::enchantments::ACTIVE
            | crate::enchantments::STORED
            | "minecraft:damage"
            | Item::MAX_DAMAGE
            | Item::UNBREAKABLE
            | "minecraft:repair_cost"
    )
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Apply(Vec<Instance>, f32),
    Remove(Vec<Kind>),
    Clear,
    Teleport(f32, bool),
    Sound(String),
}

pub(crate) struct Cooldown {
    pub seconds: f32,
    pub group: Option<String>,
}

pub(crate) enum Component {
    Food(i32, f32, bool),
    DeathProtection(Vec<Step>),
    Use {
        seconds: f32,
        animation: u8,
        sound: String,
        particles: bool,
        steps: Vec<Step>,
    },
    UseEffects(bool, bool, f32),
    Remainder(Item),
    Cooldown(Cooldown),
}

pub(crate) fn totem_effects() -> Vec<Step> {
    vec![
        Step::Clear,
        Step::Apply(
            vec![
                Instance::visible(Kind::Regeneration, 900, 1),
                Instance::visible(Kind::Absorption, 100, 1),
                Instance::visible(Kind::FireResistance, 800, 0),
            ],
            1.,
        ),
    ]
}

pub(crate) fn death_protection(item: &Item, registry: &RegistrySnapshot) -> Option<Vec<Step>> {
    if item.components().get(removal::NO_PROTECTION).is_some() {
        return None;
    }
    match item.components().get(DEATH_PROTECTION) {
        Some(tag) => match Component::parse(DEATH_PROTECTION, tag, Some(registry))? {
            Component::DeathProtection(steps) => Some(steps),
            _ => None,
        },
        None => (item.id == TOTEM).then(totem_effects),
    }
}

fn float(tag: &Tag) -> Option<f32> {
    let Tag::Float(bits) = tag else { return None };
    let value = f32::from_bits(*bits);
    value.is_finite().then_some(value)
}

fn flag(fields: &Compound, name: &str, default: bool) -> Option<bool> {
    match fields.get(name) {
        None => Some(default),
        Some(Tag::Byte(n @ (0 | 1))) => Some(*n == 1),
        _ => None,
    }
}

fn name(tag: &Tag) -> Option<String> {
    let Tag::String(value) = tag else { return None };
    let id = value.to_string_lossy();
    let (namespace, path) = id.split_once(':')?;
    let plain =
        |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-');
    (!namespace.is_empty()
        && !path.is_empty()
        && id.len() <= 32767
        && namespace.bytes().all(plain)
        && path.bytes().all(|b| b == b'/' || plain(b)))
    .then_some(id)
}

fn optional_float(fields: &Compound, key: &str, default: f32) -> Option<f32> {
    fields.get(key).map_or(Some(default), float)
}

fn sound(tag: &Tag, registry: Option<&RegistrySnapshot>) -> Option<String> {
    let id = name(tag)?;
    registry
        .is_none_or(|r| r.id("minecraft:sound_event", &id).is_some())
        .then_some(id)
}

impl Step {
    fn parse(tag: &Tag, registry: Option<&RegistrySnapshot>) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let known = |kind: Kind| {
            registry.is_none_or(|r| r.id("minecraft:mob_effect", kind.name()).is_some())
        };
        match name(fields.get("type")?)?.as_str() {
            "minecraft:apply_effects" => {
                let Tag::List(list) = fields.get("effects")? else {
                    return None;
                };
                let probability = optional_float(fields, "probability", 1.)?;
                if list.len() > EFFECTS || !(0.0..=1.0).contains(&probability) {
                    return None;
                }
                let mut effects = Vec::new();
                for tag in list {
                    let Tag::Compound(fields) = tag else {
                        return None;
                    };
                    let effect = Instance::from_nbt(fields).ok()?;
                    if !known(effect.kind)
                        || effect.layers().len() != 1
                        || effect.current().duration == 0
                    {
                        return None;
                    }
                    effects.push(effect);
                }
                Some(Self::Apply(effects, probability))
            }
            "minecraft:remove_effects" => {
                let key = fields.get("effects")?;
                let list = match key {
                    Tag::List(values) if values.len() <= EFFECTS => values.as_slice(),
                    Tag::String(_) => std::slice::from_ref(key),
                    _ => return None,
                };
                let mut effects = Vec::new();
                for field in list {
                    let kind = Kind::lookup(&name(field)?)?;
                    if !known(kind) {
                        return None;
                    }
                    effects.push(kind);
                }
                Some(Self::Remove(effects))
            }
            "minecraft:clear_all_effects" => Some(Self::Clear),
            "minecraft:teleport_randomly" => {
                let diameter = optional_float(fields, "diameter", 16.)?;
                let particles = flag(fields, "directional_particles", true)?;
                (diameter > 0.).then_some(Self::Teleport(diameter, particles))
            }
            "minecraft:play_sound" => Some(Self::Sound(sound(fields.get("sound")?, registry)?)),
            _ => None,
        }
    }

    fn tag(&self) -> Tag {
        let mut fields = Compound::new();
        let id = match self {
            Self::Apply(effects, probability) => {
                fields.insert(
                    "effects",
                    Tag::List(effects.iter().map(|v| Tag::Compound(v.to_nbt())).collect()),
                );
                if *probability != 1. {
                    fields.insert("probability", Tag::Float(probability.to_bits()));
                }
                "minecraft:apply_effects"
            }
            Self::Remove(effects) => {
                let entry = |k: &Kind| Tag::String(k.name().into());
                let list = match effects.as_slice() {
                    [one] => entry(one),
                    other => Tag::List(other.iter().map(entry).collect()),
                };
                fields.insert("effects", list);
                "minecraft:remove_effects"
            }
            Self::Clear => "minecraft:clear_all_effects",
            Self::Teleport(diameter, particles) => {
                if *diameter != 16. {
                    fields.insert("diameter", Tag::Float(diameter.to_bits()));
                }
                if !particles {
                    fields.insert("directional_particles", Tag::Byte(0));
                }
                "minecraft:teleport_randomly"
            }
            Self::Sound(sound) => {
                fields.insert("sound", Tag::String(sound.as_str().into()));
                "minecraft:play_sound"
            }
        };
        fields.insert("type", Tag::String(id.into()));
        Tag::Compound(fields)
    }
}

impl Component {
    pub(crate) fn parse(key: &str, tag: &Tag, registry: Option<&RegistrySnapshot>) -> Option<Self> {
        let Tag::Compound(fields) = tag else {
            return None;
        };
        let steps = |key: &str| {
            let mut steps = Vec::new();
            if let Some(list) = fields.get(key) {
                let Tag::List(list) = list else { return None };
                if list.len() > STEPS {
                    return None;
                }
                for step in list {
                    steps.push(Step::parse(step, registry)?);
                }
            }
            Some(steps)
        };
        let value = match key {
            DEATH_PROTECTION => Self::DeathProtection(steps("death_effects")?),
            FOOD => {
                let &Tag::Int(n @ 0..) = fields.get("nutrition")? else {
                    return None;
                };
                Self::Food(
                    n,
                    float(fields.get("saturation")?)?,
                    flag(fields, "can_always_eat", false)?,
                )
            }
            USE => {
                let seconds = optional_float(fields, "consume_seconds", 1.6)?;
                if !(0.0..=3600.0).contains(&seconds) {
                    return None;
                }
                let animation = match fields.get("animation") {
                    None => 1,
                    Some(Tag::String(id)) => ANIMATIONS.iter().position(|name| *id == *name)? as u8,
                    _ => return None,
                };
                let sound = match fields.get("sound") {
                    None => EAT_SOUND.to_owned(),
                    Some(value) => sound(value, registry)?,
                };
                let particles = flag(fields, "has_consume_particles", true)?;
                let steps = steps("on_consume_effects")?;
                Self::Use {
                    seconds,
                    animation,
                    sound,
                    particles,
                    steps,
                }
            }
            USE_EFFECTS => {
                let multiplier = optional_float(fields, "speed_multiplier", 0.2)?;
                if !(0.0..=1.0).contains(&multiplier) {
                    return None;
                }
                Self::UseEffects(
                    flag(fields, "can_sprint", false)?,
                    flag(fields, "interact_vibrations", true)?,
                    multiplier,
                )
            }
            COOLDOWN => {
                let seconds = float(fields.get("seconds")?)?;
                if seconds <= 0. {
                    return None;
                }
                let group = match fields.get("cooldown_group") {
                    None => None,
                    Some(tag) => Some(name(tag)?),
                };
                Self::Cooldown(Cooldown { seconds, group })
            }
            REMAINDER => {
                if let Some(patch) = fields.get("components") {
                    let Tag::Compound(patch) = patch else {
                        return None;
                    };
                    if patch.len() > 16
                        || patch
                            .iter()
                            .any(|(key, _)| !remainder_key(&key.to_string_lossy()))
                    {
                        return None;
                    }
                }
                let item = Item::parse(fields).ok()?;
                if item.id == "minecraft:air" || !(1..=99).contains(&item.count) {
                    return None;
                }
                if let Some(r) = registry {
                    crate::menu::metadata(r, &item).ok()?;
                } else if !crate::menu::supported(&item) {
                    return None;
                }
                Self::Remainder(item)
            }
            _ => return None,
        };
        // Reject extra fields and noncanonical encodings. Otherwise the
        // saved NBT might disagree with the menu click's HashOps value.
        (value.fields() == *fields).then_some(value)
    }

    pub(crate) fn fields(&self) -> Compound {
        let mut fields = Compound::new();
        match self {
            Self::DeathProtection(steps) => {
                if !steps.is_empty() {
                    fields.insert(
                        "death_effects",
                        Tag::List(steps.iter().map(Step::tag).collect()),
                    );
                }
            }
            Self::Food(n, saturation, always) => {
                fields.insert("nutrition", Tag::Int(*n));
                fields.insert("saturation", Tag::Float(saturation.to_bits()));
                if *always {
                    fields.insert("can_always_eat", Tag::Byte(1));
                }
            }
            Self::Use {
                seconds,
                animation,
                sound,
                particles,
                steps,
            } => {
                if *seconds != 1.6 {
                    fields.insert("consume_seconds", Tag::Float(seconds.to_bits()));
                }
                if *animation != 1 {
                    fields.insert(
                        "animation",
                        Tag::String(ANIMATIONS[*animation as usize].into()),
                    );
                }
                if sound != EAT_SOUND {
                    fields.insert("sound", Tag::String(sound.as_str().into()));
                }
                if !particles {
                    fields.insert("has_consume_particles", Tag::Byte(0));
                }
                if !steps.is_empty() {
                    fields.insert(
                        "on_consume_effects",
                        Tag::List(steps.iter().map(Step::tag).collect()),
                    );
                }
            }
            Self::UseEffects(sprint, vibrations, speed) => {
                if *sprint {
                    fields.insert("can_sprint", Tag::Byte(1));
                }
                if !vibrations {
                    fields.insert("interact_vibrations", Tag::Byte(0));
                }
                if *speed != 0.2 {
                    fields.insert("speed_multiplier", Tag::Float(speed.to_bits()));
                }
            }
            Self::Remainder(item) => {
                fields.insert("id", Tag::String(item.id.as_str().into()));
                if item.count != 1 {
                    fields.insert("count", Tag::Int(i32::from(item.count)));
                }
                if item.has_components() {
                    fields.insert("components", Tag::Compound(item.components().clone()));
                }
            }
            Self::Cooldown(value) => {
                fields.insert("seconds", Tag::Float(value.seconds.to_bits()));
                if let Some(group) = &value.group {
                    fields.insert("cooldown_group", Tag::String(group.as_str().into()));
                }
            }
        }
        fields
    }
}

pub(crate) fn cooldown(stack: &Item) -> Option<Cooldown> {
    match Component::parse(COOLDOWN, stack.components().get(COOLDOWN)?, None)? {
        Component::Cooldown(value) => Some(value),
        _ => None,
    }
}

pub(crate) fn use_vibrations(stack: &Item) -> bool {
    if stack.components().get(removal::NO_EFFECTS).is_some() {
        return false;
    }
    if let Some(tag) = stack.components().get(USE_EFFECTS)
        && let Some(Component::UseEffects(_, vibrates, _)) =
            Component::parse(USE_EFFECTS, tag, None)
    {
        return vibrates;
    }
    !stack.id.ends_with("_spear")
}

pub(super) fn resolve(mut entry: Option<Consumable>, stack: &Item) -> Option<Consumable> {
    if stack.components().get(removal::NO_USE).is_some() {
        return None;
    }
    if let Some(tag) = stack.components().get(USE) {
        let Component::Use {
            seconds,
            animation,
            sound,
            particles,
            steps,
        } = Component::parse(USE, tag, None)?
        else {
            return None;
        };
        // Only DRINK changes the sound and the completed game event.
        let animation = if animation == 2 {
            Animation::Drink
        } else {
            Animation::Eat
        };
        let base = entry.get_or_insert_with(|| Consumable {
            ticks: 0,
            animation,
            sound: String::new(),
            has_particles: false,
            food: false,
            nutrition: 0,
            saturation: 0.,
            can_always_eat: false,
            remainder: None,
            max_stack: 99,
            ominous: None,
            operation: None,
            steps: Vec::new(),
        });
        base.ticks = (seconds * 20.) as i32;
        base.animation = animation;
        base.sound = sound;
        base.has_particles = particles;
        base.operation = None;
        base.steps = steps;
    }
    let mut entry = entry?;
    if stack.components().get(removal::NO_FOOD).is_some() {
        entry.food = false;
        entry.nutrition = 0;
        entry.saturation = 0.;
        entry.can_always_eat = false;
    }
    if stack.components().get(removal::NO_REMAINDER).is_some() {
        entry.remainder = None;
    }
    if let Some(tag) = stack.components().get(FOOD) {
        let Component::Food(n, saturation, always) = Component::parse(FOOD, tag, None)? else {
            return None;
        };
        entry.food = true;
        entry.nutrition = n;
        entry.saturation = saturation;
        entry.can_always_eat = always;
    }
    if let Some(tag) = stack.components().get(REMAINDER) {
        let Component::Remainder(item) = Component::parse(REMAINDER, tag, None)? else {
            return None;
        };
        entry.remainder = Some(item);
    }
    Some(entry)
}
