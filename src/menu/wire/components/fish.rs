use super::*;

pub(super) fn component(key: &str) -> bool {
    matches!(
        key,
        Item::BUCKET_DATA
            | Item::AXOLOTL_VARIANT
            | Item::SALMON_SIZE
            | Item::TROPICAL_PATTERN
            | Item::TROPICAL_BASE
            | Item::TROPICAL_COLOR
    )
}

pub(super) fn read(data: &mut &[u8], item: &mut Item, key: &str) -> io::Result<bool> {
    let tag = if key == Item::BUCKET_DATA {
        let limits = nbt::Limits {
            max_bytes: 4096,
            max_tags: 16,
            max_depth: 4,
        };
        let Ok((tag, size)) = nbt::read_network_prefix(data, limits) else {
            return Ok(false);
        };
        *data = &data[size..];
        tag
    } else {
        let Some(tag) = Item::fish_variant(key, varint(data, 5)?) else {
            return Ok(false);
        };
        tag
    };
    Ok(item.add_fish_component(key, tag))
}

pub(super) fn write(bytes: &mut Vec<u8>, key: &str, tag: &Tag) -> io::Result<()> {
    if key == Item::BUCKET_DATA {
        bytes.extend(nbt::write_network(tag).map_err(|_| invalid("invalid fish bucket data"))?);
    } else {
        let id =
            Item::fish_variant_id(key, tag).ok_or_else(|| invalid("invalid fish appearance"))?;
        put_varint(bytes, id as usize);
    }
    Ok(())
}
