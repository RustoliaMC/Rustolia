//! ItemContainerContents.STREAM_CODEC writes optional ItemStackTemplate
//! entries from zero through the last occupied slot, including any gaps.
use super::*;

pub(super) fn valid_contents(item: &Item, registry: Option<&RegistrySnapshot>, depth: u8) -> bool {
    // Bound indirect nesting through ordinary container items. A broken
    // shulker can wrap any admitted stack except another shulker box.
    let next = depth + u8::from(!item.is_shulker_box());
    if next > 4 {
        return false;
    }
    item.container_items().is_ok_and(|slots| {
        slots.into_iter().flatten().all(|child| {
            registry.is_none_or(|r| {
                child
                    .metadata(r)
                    .is_some_and(|m| m.enabled && child.count <= m.max_stack_size)
            }) && valid_nested(&child, registry, next)
        })
    })
}

pub(super) fn read(
    data: &mut &[u8],
    registry: &RegistrySnapshot,
    item: &mut Item,
    depth: u8,
) -> io::Result<bool> {
    let Some(capacity) = item.container_capacity() else {
        return Ok(false);
    };
    if depth >= 16 {
        return Ok(false);
    }
    let size = varint(data, 5)?;
    if size as usize > capacity {
        return Ok(false);
    }
    let mut slots = vec![None; size as usize];
    for slot in &mut slots {
        let Some((&present, rest)) = data.split_first() else {
            return Err(invalid("missing container slot flag"));
        };
        *data = rest;
        if present == 0 {
            continue;
        }
        if present != 1 {
            return Ok(false);
        }
        let id = varint(data, 5)?;
        let Some(name) = registry.name("minecraft:item", id) else {
            return Ok(false);
        };
        let count = varint(data, 5)?;
        if !(1..=99).contains(&count)
            || name == "minecraft:air"
            || (item.is_shulker_box() && Item::shulker_box_id(name))
            || !registry.item_metadata(id).is_some_and(|m| m.enabled)
        {
            return Ok(false);
        }
        let mut child = Item::new(name, count as u8)?;
        // Each slot has its own bundle capacity. The final stack is
        // checked as a tree once the templates have been decoded.
        let mut remaining = 99;
        if !read_values(
            data,
            registry,
            &mut child,
            PatchKind::Template,
            depth + 1,
            &mut remaining,
        )? || child
            .metadata(registry)
            .is_none_or(|meta| child.count > meta.max_stack_size)
        {
            return Ok(false);
        }
        *slot = Some(child);
    }
    item.set_container_templates(&slots, depth != 0)?;
    Ok(true)
}

pub(super) fn write(
    bytes: &mut Vec<u8>,
    registry: &RegistrySnapshot,
    item: &Item,
) -> io::Result<()> {
    let slots = item.container_items()?;
    let len = slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    put_varint(bytes, len);
    for slot in &slots[..len] {
        bytes.push(u8::from(slot.is_some()));
        if let Some(stack) = slot {
            let id = registry
                .id("minecraft:item", &stack.id)
                .ok_or_else(|| invalid("unknown container item"))?;
            put_varint(bytes, id as usize);
            put_varint(bytes, usize::from(stack.count));
            write_patch(bytes, registry, stack)?;
        }
    }
    Ok(())
}
