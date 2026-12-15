use super::*;

/// Compare only against the bounded, canonical encodings used by patrol
/// equipment. In particular never recurse into untrusted projectile stacks.
pub(super) fn read(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
    key: &str,
) -> io::Result<bool> {
    let Some(tag) = item.patrol_component(key) else {
        return Ok(false);
    };
    let mut encoded = Vec::new();
    write(&mut encoded, registry, key, &tag)?;
    let Some(rest) = data.strip_prefix(encoded.as_slice()) else {
        return Ok(false);
    };
    item.add_patrol_component(key)?;
    *data = rest;
    Ok(true)
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    key: &str,
    tag: &Tag,
) -> io::Result<()> {
    match key {
        Item::CHARGED_ARROW => {
            let arrow = registry
                .id("minecraft:item", "minecraft:arrow")
                .ok_or_else(|| invalid("missing arrow"))?;
            bytes.push(1);
            put_varint(bytes, arrow as usize);
            bytes.extend([1, 0, 0]); // ItemStackTemplate count, empty component patch
        }
        Item::HIDE_PATTERNS => {
            let patterns = registry
                .id(COMPONENTS, BANNER_PATTERNS)
                .ok_or_else(|| invalid("missing banner patterns"))?;
            bytes.extend([0, 1]); // hide_tooltip=false, one hidden component
            put_varint(bytes, patterns as usize);
        }
        Item::PATROL_NAME => bytes
            .extend(nbt::write_network(tag).map_err(|_| invalid("invalid ominous banner name"))?),
        Item::RARITY => bytes.push(1), // Rarity.UNCOMMON
        _ => return Err(invalid("unknown patrol component")),
    }
    Ok(())
}
