use super::{Armor, DamageType, MODIFIER_IDS, Piece};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const MAX_BYTES: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    format: u32,
    protocol: u32,
    data_version: u32,
    base: [f64; 3],
    causes: Vec<Source>,
    items: Vec<Gear>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    name: String,
    bypass: bool,
    helmet: bool,
    exhaustion: f32,
    bypass_effects: bool,
    bypass_enchantments: bool,
    bypass_invulnerability: bool,
    fire: bool,
    fall: bool,
    explosion: bool,
    projectile: bool,
    burn_from_stepping: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gear {
    item: String,
    slot: u8,
    durability: u32,
    wear: bool,
    armor_enchantable: bool,
    resistant: Vec<usize>,
    modifiers: Vec<Modifier>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Modifier {
    id: String,
    attribute: usize,
    amount: f64,
}

impl Armor {
    pub fn load(path: impl AsRef<Path>, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes, registry)
    }

    pub fn from_bytes(bytes: &[u8], registry: &RegistrySnapshot) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("oversize armor metadata"));
        }
        let raw: Raw =
            serde_json::from_slice(bytes).map_err(|_| invalid("invalid armor metadata"))?;
        let damage = registry
            .entries("minecraft:damage_type")
            .ok_or_else(|| invalid("missing damage registry"))?;
        if raw.format != 2
            || raw.protocol != registry.protocol_version()
            || raw.data_version != registry.data_version()
            || raw.base != [0.; 3]
            || raw.causes.len() != damage.len()
            || damage.len() > 64
        {
            return Err(invalid("incompatible armor metadata"));
        }
        let mut sources = Vec::with_capacity(damage.len());
        for (cause, name) in raw.causes.into_iter().zip(damage) {
            if cause.name != *name || !(0.0..=40.0).contains(&cause.exhaustion) {
                return Err(invalid("invalid damage type metadata"));
            }
            sources.push(DamageType {
                bypass: cause.bypass,
                helmet: cause.helmet,
                exhaustion: cause.exhaustion,
                bypass_magic: cause.bypass_effects
                    || cause.bypass_enchantments
                    || cause.bypass_invulnerability,
                burn_from_stepping: cause.burn_from_stepping && !cause.bypass_invulnerability,
                fire: cause.fire,
                fall: cause.fall,
                explosion: cause.explosion,
                projectile: cause.projectile,
            });
        }
        let items = registry
            .entries("minecraft:item")
            .ok_or_else(|| invalid("missing item registry"))?;
        let mut pieces = vec![None; items.len()];
        for entry in raw.items {
            let id = registry
                .id("minecraft:item", &entry.item)
                .ok_or_else(|| invalid("unrecognized armor"))?;
            let meta = registry
                .item_metadata(id)
                .ok_or_else(|| invalid("missing armor metadata"))?;
            if !(2..=5).contains(&entry.slot)
                || meta.equipment_slot != Some(entry.slot)
                || meta.max_damage != entry.durability
                || pieces[id as usize].is_some()
                || (entry.wear && (entry.durability == 0 || meta.max_stack_size != 1))
            {
                return Err(invalid("invalid or duplicate armor entry"));
            }
            let slot = usize::from(entry.slot - 2);
            let mut resistant = 0u64;
            for cause in entry.resistant {
                if cause >= sources.len() || resistant & (1 << cause) != 0 {
                    return Err(invalid("invalid damage resistance"));
                }
                resistant |= 1 << cause;
            }
            let mut amounts = [None; 3];
            for row in entry.modifiers {
                if row.attribute >= 3
                    || row.id != MODIFIER_IDS[slot]
                    || !(0.0..=30.0).contains(&row.amount)
                    || amounts[row.attribute].replace(row.amount).is_some()
                {
                    return Err(invalid("invalid armor modifier"));
                }
            }
            let modifiers = match amounts {
                [None, None, None] => None,
                [Some(a), Some(t), k] => Some([a, t, k.unwrap_or_default()]),
                _ => return Err(invalid("incomplete armor modifiers")),
            };
            pieces[id as usize] = Some(Piece {
                slot,
                wear: entry.wear,
                armor_enchantable: entry.armor_enchantable,
                durability: entry.durability,
                resistant,
                modifiers,
            });
        }
        for (id, piece) in pieces.iter().enumerate() {
            let expected = registry
                .item_metadata(id as u32)
                .is_some_and(|m| matches!(m.equipment_slot, Some(2..=5)));
            if expected != piece.is_some() {
                return Err(invalid("incomplete armor snapshot"));
            }
        }
        Ok(Self { pieces, sources })
    }
}
