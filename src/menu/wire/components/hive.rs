//! TypedEntityData carries an EntityType registry id separately from its
//! network compound. The persistent codec and HashOps include the id in NBT.
use super::*;
use crate::chunk::Occupant;
use crate::protocol::{put_string, read_string};

const ENTITY: &str = "minecraft:entity_type";
const BEE: &str = "minecraft:bee";
const LEVEL: &str = "honey_level";

pub(super) fn valid(item: &Item, registry: Option<&RegistrySnapshot>) -> bool {
    item.is_hive()
        && item.hive().is_ok_and(|hive| {
            hive.bees.is_empty() || registry.is_none_or(|r| r.id(ENTITY, BEE).is_some())
        })
}

pub(super) fn read(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
    name: &str,
    delimited: bool,
) -> io::Result<bool> {
    if name == Item::BLOCK_STATE && crate::chunk::statue::named(&item.id) {
        if varint(data, 5)? != 1 || read_string(data, 32767)? != crate::chunk::statue::POSE {
            return Ok(false);
        }
        return Ok(item.set_statue_pose(&read_string(data, 32767)?).is_ok());
    }
    if !item.is_hive() {
        return Ok(false);
    }
    let mut hive = item.hive()?;
    let mut honey = item.honey_level()?;
    if name == Item::BEES {
        let count = varint(data, 5)?;
        if count > 3 {
            return Ok(false);
        }
        for _ in 0..count {
            if registry.name(ENTITY, varint(data, 5)?) != Some(BEE) {
                return Ok(false);
            }
            // Only native or generated occupants are editable. Limit the
            // cost of rejecting a foreign nested entity in a creative stack.
            let limits = nbt::Limits {
                max_bytes: 65_536,
                max_tags: 4096,
                max_depth: 64,
            };
            let Ok((Tag::Compound(mut entity), size)) = nbt::read_network_prefix(data, limits)
            else {
                return Ok(false);
            };
            *data = &data[size..];
            entity.insert("id", Tag::String(BEE.into()));
            let occupant = Occupant {
                entity,
                ticks: varint(data, 5)? as i32,
                minimum: varint(data, 5)? as i32,
            };
            if !occupant.supported() {
                return Ok(false);
            }
            hive.bees.push(occupant);
        }
    } else {
        if varint(data, 5)? != 1 || read_string(data, 32767)? != LEVEL {
            return Ok(false);
        }
        let [digit @ b'0'..=b'5'] = read_string(data, 32767)?.as_bytes() else {
            return Ok(false);
        };
        honey = *digit - b'0';
    }
    if !delimited {
        // Bare ItemStackTemplate patches preserve explicit prototype values.
        let Tag::Compound(mut fields) = item.compound(None) else {
            unreachable!()
        };
        let mut components = item.components().clone();
        let value = if name == Item::BEES {
            Tag::List(hive.bees.iter().map(Occupant::to_nbt).collect())
        } else {
            Tag::Compound(
                [(LEVEL, Tag::String(honey.to_string().into()))]
                    .into_iter()
                    .collect(),
            )
        };
        components.insert(name, value);
        fields.insert("components", Tag::Compound(components));
        *item = Item::parse_template(&fields)?;
    } else {
        item.set_hive(&hive, honey)?;
    }
    Ok(true)
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
    name: &str,
) -> io::Result<()> {
    if name == Item::BLOCK_STATE {
        if crate::chunk::statue::named(&item.id) {
            put_varint(bytes, 1);
            put_string(bytes, crate::chunk::statue::POSE);
            put_string(bytes, item.statue_pose()?);
            return Ok(());
        }
        let honey = item.honey_level()?;
        put_varint(bytes, 1);
        put_string(bytes, LEVEL);
        put_string(bytes, &honey.to_string());
        return Ok(());
    }
    let hive = item.hive()?;
    put_varint(bytes, hive.bees.len());
    for bee in hive.bees {
        let id = registry
            .id(ENTITY, BEE)
            .ok_or_else(|| invalid("missing bee entity type"))?;
        put_varint(bytes, id as usize);
        let mut entity = bee.entity;
        entity.remove("id");
        bytes.extend(
            nbt::write_network(&Tag::Compound(entity)).map_err(|_| invalid("invalid bee data"))?,
        );
        put_varint(bytes, bee.ticks as u32 as usize);
        put_varint(bytes, bee.minimum as u32 as usize);
    }
    Ok(())
}
