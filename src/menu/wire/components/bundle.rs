//! BundleContents.STREAM_CODEC uses a list of ItemStackTemplate values,
//! not regular stacks (ID before count and no empty sentinel).
use super::*;

pub(super) fn read(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
    depth: u8,
    entries_left: &mut u8,
) -> io::Result<bool> {
    if !item.is_bundle() {
        return Ok(false);
    }
    let size = varint(data, 5)?;
    // MAX_STACK_SIZE is at most 99. A nested bundle costs at least
    // 1/16. Refuse an impossible tree before allocating its children.
    if size > u32::from(*entries_left) || (depth >= 16 && size > 0) {
        return Ok(false);
    }
    *entries_left -= size as u8;
    let mut entries = Vec::with_capacity(size as usize);
    for _ in 0..size {
        let id = varint(data, 5)?;
        let Some(name) = registry.name("minecraft:item", id) else {
            return Ok(false);
        };
        let count = varint(data, 5)?;
        if name == "minecraft:air"
            || !(1..=99).contains(&count)
            || !registry.item_metadata(id).is_some_and(|meta| meta.enabled)
        {
            return Ok(false);
        }
        let mut child = Item::new(name, count as u8)?;
        if !read_values(
            data,
            registry,
            &mut child,
            PatchKind::Template,
            depth + 1,
            entries_left,
        )? {
            return Ok(false);
        }
        entries.push(child);
    }
    item.set_bundle_contents(&entries, depth != 0)?;
    Ok(true)
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
) -> io::Result<()> {
    let entries = item
        .bundle_contents()
        .ok_or_else(|| invalid("invalid bundle contents"))?;
    put_varint(bytes, entries.len());
    for item in entries {
        let id = registry
            .id("minecraft:item", &item.id)
            .ok_or_else(|| invalid("unknown bundled item"))?;
        put_varint(bytes, id as usize);
        put_varint(bytes, usize::from(item.count));
        write_patch(bytes, registry, &item)?;
    }
    Ok(())
}
