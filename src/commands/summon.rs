//! Local coordinates need the source's rotation, which is available at
//! execution time. Keep an explicit empty tag distinct from an omitted tag.
use super::*;
use crate::nbt::{Compound, Tag};

#[derive(Clone, Debug, PartialEq)]
pub struct SummonEntity {
    pub id: String,
    pub data: Option<Box<Compound>>,
    local: Option<[f64; 3]>,
}

impl fmt::Display for SummonEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id)
    }
}

impl SummonEntity {
    pub fn position(&self, pos: [f64; 3], rotation: [f32; 2]) -> [f64; 3] {
        let Some([x, y, z]) = self.local else {
            return pos;
        };
        local_position(pos, rotation, [x, y, z])
    }
}

pub(super) fn local_position(
    pos: [f64; 3],
    [yaw, pitch]: [f32; 2],
    [x, y, z]: [f64; 3],
) -> [f64; 3] {
    use crate::physics::sin_cos_degrees;
    let (s, c) = sin_cos_degrees(yaw + 90.);
    let (p, q) = sin_cos_degrees(-pitch);
    let (u, v) = sin_cos_degrees(-pitch + 90.);
    let forward = [c * q, p, s * q].map(f64::from);
    let up = [c * v, u, s * v].map(f64::from);
    std::array::from_fn(|i| {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let left = forward[k] * up[j] - forward[j] * up[k];
        pos[i] + (forward[i] * z + up[i] * y + left * x)
    })
}

impl SummonEntity {
    pub(crate) fn display_name(&self) -> Tag {
        if let Some(name @ Tag::String(_)) = self.data.as_ref().and_then(|c| c.get("CustomName")) {
            return name.clone();
        }
        let mut name = Compound::new();
        name.insert(
            "translate",
            Tag::String(format!("entity.{}", self.id.replace(':', ".")).into()),
        );
        Tag::Compound(name)
    }
}

pub(super) fn local(input: &str) -> Result<([f64; 3], &str), CommandError> {
    let mut fields = input.splitn(4, ' ');
    let mut point = [0f64; 3];
    for value in &mut point {
        let number = fields
            .next()
            .and_then(|s| s.strip_prefix('^'))
            .ok_or(COORDINATES)?;
        if !number.is_empty() {
            *value = number.parse().map_err(|_| COORDINATES)?;
            if !number.chars().all(numeric) || !value.is_finite() {
                return Err(COORDINATES);
            }
        }
    }
    Ok((point, fields.next().unwrap_or("")))
}

pub(super) fn parse(
    args: &str,
    origin: [f64; 3],
    registry: &RegistrySnapshot,
) -> Result<Command, CommandError> {
    let (name, tail) = args.split_once(' ').unwrap_or((args, ""));
    let id =
        summon_entity(name, registry).ok_or(CommandError("Unknown or unsupported entity type"))?;
    if args.ends_with(' ') {
        return Err(UNKNOWN);
    }
    let (pos, local, tag) = if tail.starts_with('^') {
        let (point, tag) = local(tail)?;
        (origin, Some(point), tag)
    } else if tail.is_empty() {
        (origin, None, "")
    } else {
        let (point, tag) = coordinates(tail, origin, false)?;
        (point, None, tag)
    };
    let data = if tag.is_empty() {
        None
    } else {
        let mut fields =
            crate::nbt::snbt::compound(tag).map_err(|_| CommandError("Invalid summon data"))?;
        // Literal component form from the current CustomName codec.
        if let Some(Tag::Compound(name)) = fields.get("CustomName")
            && name.len() == 1
            && let Some(text @ Tag::String(_)) = name.get("text")
        {
            fields.insert("CustomName", text.clone());
        }
        Some(Box::new(fields))
    };
    Ok(Command::Summon {
        entity: SummonEntity { id, data, local },
        pos,
    })
}
