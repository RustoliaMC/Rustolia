//! ParticleOptions payloads for ClientboundLevelParticlesPacket.
use super::{Packet, pack_position, put_varint};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::registry::RegistrySnapshot;

pub(crate) const REGISTRY: &str = "minecraft:particle_type";

fn number(t: &Tag) -> Option<f64> {
    let n = match *t {
        Tag::Byte(x) => f64::from(x),
        Tag::Short(x) => f64::from(x),
        Tag::Int(x) => f64::from(x),
        Tag::Long(x) => x as f64,
        Tag::Float(b) => f32::from_bits(b) as f64,
        Tag::Double(b) => f64::from_bits(b),
        _ => return None,
    };
    n.is_finite().then_some(n)
}

fn integer(t: &Tag) -> Option<i32> {
    let n = number(t)?;
    (n.trunc() == n && (i32::MIN as f64..=i32::MAX as f64).contains(&n)).then_some(n as i32)
}

fn vector<const N: usize>(value: &Tag) -> Option<[f64; N]> {
    let mut out = [0.; N];
    match value {
        Tag::List(v) if v.len() == N => {
            for (slot, t) in out.iter_mut().zip(v) {
                *slot = number(t)?;
            }
        }
        Tag::IntArray(v) if v.len() == N => {
            for (slot, t) in out.iter_mut().zip(v.iter()) {
                *slot = f64::from(*t);
            }
        }
        _ => return None,
    }
    Some(out)
}

fn color(t: &Tag, alpha: bool) -> Option<[u8; 4]> {
    if let Some(value) = integer(t) {
        return Some(value.to_be_bytes());
    }
    let [r, g, b, a] = if alpha {
        vector(t)?
    } else {
        let [r, g, b] = vector(t)?;
        [r, g, b, 1.]
    };
    Some([a, r, g, b].map(|n| (n as f32 * 255.).floor() as i32 as u8))
}

fn text(t: &Tag) -> Option<String> {
    let Tag::String(t) = t else { return None };
    Some(t.to_string_lossy())
}

fn block_state(t: &Tag, registry: &RegistrySnapshot) -> Option<u32> {
    let (name, props) = match t {
        Tag::Compound(fields) => (text(fields.get("Name")?)?, fields.get("Properties")),
        _ => (text(t)?, None),
    };
    let name = crate::commands::stopwatch_id(&name)?;
    let default = registry.default_block_state(&name)?;
    let Some(options) = props else {
        return Some(default);
    };
    let Tag::Compound(options) = options else {
        return None;
    };
    let state = registry.block_state(default)?;
    let mut pairs = state
        .pairs()
        .map(|(k, v)| (k, v.to_owned()))
        .collect::<Vec<_>>();
    for (key, value) in options.iter() {
        let k = key.to_string_lossy();
        let (_, v) = pairs.iter_mut().find(|(key, _)| *key == k)?;
        *v = text(value)?;
    }
    let pairs = pairs
        .iter()
        .map(|(k, v)| (*k, v.as_str()))
        .collect::<Vec<_>>();
    registry.block_state_id(&name, &pairs)
}

pub(crate) fn options(registry: &RegistrySnapshot, name: &str, data: &Compound) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    put_varint(&mut out, registry.id(REGISTRY, name)? as usize);
    let float = |key: &str| {
        let v = number(data.get(key)?)? as f32;
        v.is_finite().then_some(v)
    };
    let power = || {
        if data.get("power").is_none() {
            Some(1.)
        } else {
            float("power")
        }
    };
    let positive = |key: &str| integer(data.get(key)?).filter(|n| *n > 0);
    match name.strip_prefix("minecraft:")? {
        "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => {
            put_varint(
                &mut out,
                block_state(data.get("block_state")?, registry)? as usize,
            );
        }
        "dust" | "dust_color_transition" => {
            if name == "minecraft:dust" {
                out.extend(color(data.get("color")?, false)?);
            } else {
                out.extend(color(data.get("from_color")?, false)?);
                out.extend(color(data.get("to_color")?, false)?);
            }
            let scale = float("scale")?;
            if !(0.01..=4.).contains(&scale) {
                return None;
            }
            out.extend(scale.to_be_bytes());
        }
        "geyser" | "geyser_plume" | "geyser_base" | "geyser_poof" => {
            out.extend(positive("water_blocks")?.to_be_bytes());
            if matches!(name, "minecraft:geyser_base" | "minecraft:geyser_poof") {
                out.extend(float("burst_impulse_base")?.to_be_bytes());
            }
        }
        "flash" | "tinted_leaves" | "entity_effect" => out.extend(color(data.get("color")?, true)?),
        "effect" | "instant_effect" => {
            out.extend(match data.get("color") {
                Some(t) => color(t, false)?,
                None => [255; 4],
            });
            out.extend(power()?.to_be_bytes());
        }
        "dragon_breath" => out.extend(power()?.to_be_bytes()),
        "sculk_charge" => out.extend(float("roll")?.to_be_bytes()),
        "shriek" => put_varint(&mut out, integer(data.get("delay")?)? as u32 as usize),
        "trail" => {
            for v in vector::<3>(data.get("target")?)? {
                out.extend(v.to_be_bytes())
            }
            out.extend(color(data.get("color")?, false)?);
            put_varint(&mut out, positive("duration")? as usize);
        }
        "vibration" => {
            let Tag::Compound(dest) = data.get("destination")? else {
                return None;
            };
            if crate::commands::stopwatch_id(&text(dest.get("type")?)?)? != "minecraft:block" {
                return None;
            }
            let pos = vector::<3>(dest.get("pos")?)?;
            if !pos.iter().all(|v| *v == (*v as i32) as f64) {
                return None;
            }
            put_varint(&mut out, 0);
            out.extend(pack_position(pos.map(|v| v as i32)).to_be_bytes());
            put_varint(
                &mut out,
                integer(data.get("arrival_in_ticks")?)? as u32 as usize,
            );
        }
        "item" => {
            let t = data.get("item")?;
            let item = match t {
                Tag::Compound(t) => {
                    let mut fields = t.clone();
                    let id = crate::commands::stopwatch_id(&text(fields.get("id")?)?)?;
                    fields.insert("id", Tag::String(id.into()));
                    Item::parse_template(&fields).ok()?
                }
                _ => Item::new(&crate::commands::stopwatch_id(&text(t)?)?, 1).ok()?,
            };
            put_varint(&mut out, registry.id("minecraft:item", &item.id)? as usize);
            put_varint(&mut out, item.count as usize);
            crate::menu::write_patch(&mut out, registry, &item).ok()?;
        }
        _ => {}
    }
    Some(out)
}

pub(crate) fn packet(
    payload: Vec<u8>,
    force: bool,
    center: [f64; 3],
    motion: [f32; 6],
    count: usize,
) -> Packet {
    packet_with_randomization(payload, force, center, motion, count, 0)
}

pub(crate) fn packet_with_randomization(
    mut payload: Vec<u8>,
    force: bool,
    center: [f64; 3],
    motion: [f32; 6],
    count: usize,
    randomization: u8,
) -> Packet {
    payload.extend([force as u8, 0]);
    for value in center {
        payload.extend(value.to_be_bytes())
    }
    for value in motion {
        payload.extend(value.to_be_bytes())
    }
    put_varint(&mut payload, count);
    payload.push(randomization);
    Packet { id: 48, payload }
}
