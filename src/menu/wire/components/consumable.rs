//! Bounded vanilla use component codecs. ConsumeEffect.Type is registered
//! in a fixed order. Removal uses direct sets of registry effects.
use super::*;
use crate::consumption::custom::{ANIMATIONS, Component, Cooldown, EFFECTS, STEPS, Step};
use crate::consumption::drink::Bottle;
use crate::effects::{Instance, Kind};
use crate::protocol::{put_string, read_string};

const SOUNDS: &str = "minecraft:sound_event";
const EFFECT: &str = "minecraft:mob_effect";

fn int(data: &mut &[u8]) -> Option<u32> {
    varint(data, 5).ok()
}

fn float(data: &mut &[u8]) -> Option<f32> {
    let (bytes, rest) = data.split_at_checked(4)?;
    *data = rest;
    let value = f32::from_be_bytes(bytes.try_into().ok()?);
    value.is_finite().then_some(value)
}

fn boolean(data: &mut &[u8]) -> Option<bool> {
    let (&byte, rest) = data.split_first()?;
    *data = rest;
    (byte <= 1).then_some(byte != 0)
}

fn sound(data: &mut &[u8], registry: &RegistrySnapshot) -> Option<String> {
    // Zero encodes an inline sound without a registry identity.
    Some(
        registry
            .name(SOUNDS, int(data)?.checked_sub(1)?)?
            .to_owned(),
    )
}

fn effect(data: &mut &[u8], registry: &RegistrySnapshot) -> Option<Instance> {
    let name = registry.name(EFFECT, int(data)?)?;
    let amplifier = u8::try_from(int(data)?).ok()?;
    let duration = int(data)? as i32;
    let mut fields = Compound::new();
    fields.insert("id", Tag::String(name.into()));
    fields.insert("amplifier", Tag::Byte(amplifier as i8));
    fields.insert("duration", Tag::Int(duration));
    for field in ["ambient", "show_particles", "show_icon"] {
        fields.insert(field, Tag::Byte(i8::from(boolean(data)?)));
    }
    if boolean(data)? {
        return None;
    } // hidden effect
    Instance::from_nbt(&fields).ok()
}

fn effects(data: &mut &[u8], registry: &RegistrySnapshot) -> Option<Vec<Instance>> {
    let n = int(data)? as usize;
    if n > EFFECTS {
        return None;
    }
    (0..n).map(|_| effect(data, registry)).collect()
}

pub(super) fn read_bottle(data: &mut &[u8], registry: &RegistrySnapshot) -> Option<Compound> {
    let base = if boolean(data)? {
        Some(registry.name(POTIONS, int(data)?)?.to_owned())
    } else {
        None
    };
    let color = if boolean(data)? {
        let (color, rest) = data.split_at_checked(4)?;
        *data = rest;
        Some(i32::from_be_bytes(color.try_into().ok()?))
    } else {
        None
    };
    let effects = effects(data, registry)?;
    let name = if boolean(data)? {
        Some(read_string(data, 32767).ok()?.to_owned())
    } else {
        None
    };
    let fields = Bottle {
        base,
        color,
        effects,
        name,
    }
    .fields();
    if !fields.is_empty() {
        Bottle::parse(&fields, Some(registry))?;
    }
    Some(fields)
}

pub(super) fn read_scale(data: &mut &[u8]) -> Option<f32> {
    float(data).filter(|v| *v >= 0.)
}

fn step(data: &mut &[u8], registry: &RegistrySnapshot) -> Option<Step> {
    match int(data)? {
        0 => Some(Step::Apply(effects(data, registry)?, float(data)?)),
        1 => {
            // HolderSet uses count+1, reserving zero for an effect tag.
            let n = int(data)?.checked_sub(1)? as usize;
            if n > EFFECTS {
                return None;
            }
            let kinds = (0..n)
                .map(|_| Kind::lookup(registry.name(EFFECT, int(data)?)?))
                .collect::<Option<_>>()?;
            Some(Step::Remove(kinds))
        }
        2 => Some(Step::Clear),
        3 => Some(Step::Teleport(float(data)?, boolean(data)?)),
        4 => Some(Step::Sound(sound(data, registry)?)),
        _ => None,
    }
}

pub(super) fn read(data: &mut &[u8], registry: &RegistrySnapshot, key: &str) -> Option<Compound> {
    let value = match key {
        FOOD => Component::Food(
            i32::try_from(int(data)?).ok()?,
            float(data)?,
            boolean(data)?,
        ),
        COOLDOWN => {
            let seconds = float(data)?;
            let group = if boolean(data)? {
                Some(read_string(data, 32767).ok()?.to_owned())
            } else {
                None
            };
            Component::Cooldown(Cooldown { seconds, group })
        }
        USE_EFFECTS => Component::UseEffects(boolean(data)?, boolean(data)?, float(data)?),
        REMAINDER => {
            let id = registry.name("minecraft:item", int(data)?)?;
            let count = u8::try_from(int(data)?).ok()?;
            let mut item = Item::new(id, count).ok()?;
            let mut remaining = 0;
            if !read_values(
                data,
                registry,
                &mut item,
                PatchKind::Remainder,
                0,
                &mut remaining,
            )
            .ok()?
            {
                return None;
            }
            Component::Remainder(item)
        }
        DEATH_PROTECTION => {
            let count = int(data)? as usize;
            if count > STEPS {
                return None;
            }
            Component::DeathProtection(
                (0..count)
                    .map(|_| step(data, registry))
                    .collect::<Option<_>>()?,
            )
        }
        USE => {
            let seconds = float(data)?;
            let animation = u8::try_from(int(data)?).ok()?;
            ANIMATIONS.get(animation as usize)?;
            let sound = sound(data, registry)?;
            let particles = boolean(data)?;
            let count = int(data)? as usize;
            if count > STEPS {
                return None;
            }
            let steps = (0..count)
                .map(|_| step(data, registry))
                .collect::<Option<_>>()?;
            Component::Use {
                seconds,
                animation,
                sound,
                particles,
                steps,
            }
        }
        _ => return None,
    };
    let fields = value.fields();
    Component::parse(key, &Tag::Compound(fields.clone()), Some(registry))?;
    Some(fields)
}

fn id(registry: &RegistrySnapshot, table: &str, key: &str) -> io::Result<usize> {
    registry
        .id(table, key)
        .map(|id| id as usize)
        .ok_or_else(|| invalid("unknown consumable id"))
}

fn write_effects(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    effects: &[Instance],
) -> io::Result<()> {
    put_varint(bytes, effects.len());
    for effect in effects {
        put_varint(bytes, id(registry, EFFECT, effect.kind.name())?);
        let d = effect.current();
        put_varint(bytes, d.amplifier as usize);
        put_varint(bytes, d.duration as u32 as usize);
        bytes.extend([d.ambient as u8, d.visible as u8, d.icon as u8, 0]);
    }
    Ok(())
}

pub(super) fn write_bottle(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    fields: &Compound,
) -> io::Result<()> {
    let value =
        Bottle::parse(fields, Some(registry)).ok_or_else(|| invalid("invalid potion contents"))?;
    bytes.push(value.base.is_some() as u8);
    if let Some(base) = value.base {
        put_varint(bytes, id(registry, POTIONS, &base)?);
    }
    bytes.push(value.color.is_some() as u8);
    if let Some(color) = value.color {
        bytes.extend(color.to_be_bytes());
    }
    write_effects(bytes, registry, &value.effects)?;
    bytes.push(value.name.is_some() as u8);
    if let Some(name) = value.name {
        put_string(bytes, &name);
    }
    Ok(())
}

fn write_step(bytes: &mut Vec<u8>, registry: &RegistrySnapshot, step: &Step) -> io::Result<()> {
    match step {
        Step::Apply(effects, probability) => {
            bytes.push(0);
            write_effects(bytes, registry, effects)?;
            bytes.extend(probability.to_be_bytes());
        }
        Step::Remove(kinds) => {
            bytes.push(1);
            put_varint(bytes, kinds.len() + 1);
            for kind in kinds {
                put_varint(bytes, id(registry, EFFECT, kind.name())?);
            }
        }
        Step::Clear => bytes.push(2),
        Step::Teleport(diameter, particles) => {
            bytes.push(3);
            bytes.extend(diameter.to_be_bytes());
            bytes.push(*particles as u8);
        }
        Step::Sound(name) => {
            bytes.push(4);
            put_varint(bytes, id(registry, SOUNDS, name)? + 1);
        }
    }
    Ok(())
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    key: &str,
    tag: &Tag,
) -> io::Result<()> {
    match Component::parse(key, tag, Some(registry))
        .ok_or_else(|| invalid("invalid use component"))?
    {
        Component::Food(n, saturation, always) => {
            put_varint(bytes, n as usize);
            bytes.extend(saturation.to_be_bytes());
            bytes.push(always as u8);
        }
        Component::Cooldown(c) => {
            bytes.extend(c.seconds.to_be_bytes());
            bytes.push(c.group.is_some() as u8);
            if let Some(group) = c.group {
                put_string(bytes, &group);
            }
        }
        Component::UseEffects(sprint, vibrations, speed) => {
            bytes.extend([sprint as u8, vibrations as u8]);
            bytes.extend(speed.to_be_bytes());
        }
        Component::Remainder(item) => {
            put_varint(bytes, id(registry, "minecraft:item", &item.id)?);
            put_varint(bytes, item.count as usize);
            write_patch(bytes, registry, &item)?;
        }
        Component::DeathProtection(steps) => {
            put_varint(bytes, steps.len());
            for step in &steps {
                write_step(bytes, registry, step)?;
            }
        }
        Component::Use {
            seconds,
            animation,
            sound,
            particles,
            steps,
        } => {
            bytes.extend(seconds.to_be_bytes());
            bytes.push(animation);
            put_varint(bytes, id(registry, SOUNDS, &sound)? + 1);
            bytes.push(particles as u8);
            put_varint(bytes, steps.len());
            for step in &steps {
                write_step(bytes, registry, step)?;
            }
        }
    }
    Ok(())
}
