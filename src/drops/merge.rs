use super::*;
use std::collections::HashMap;

/// Process the due flags returned by item ticks on a single owner. The order
/// of candidates matters for ties and whole-stack limits. Positions do not
/// change during the merge pass, so a single index is sufficient.
pub fn merge_neighbors(
    items: &mut [(GroundItem, bool)],
    settings: &DropSettings,
    registry: &RegistrySnapshot,
    block: impl FnMut([i32; 3]) -> Option<u32>,
) -> io::Result<()> {
    merge_tracking_removals(items, settings, registry, block, |_| {}, |_, _, _| {})
}

/// Record successful discards in the order they happened. Swapping the
/// last entity into each removed chunk slot makes this order observable.
pub(crate) fn merge_tracking_removals(
    items: &mut [(GroundItem, bool)],
    settings: &DropSettings,
    registry: &RegistrySnapshot,
    mut block: impl FnMut([i32; 3]) -> Option<u32>,
    mut removed: impl FnMut(i32),
    mut transfer: impl FnMut([u8; 16], [u8; 16], u8),
) -> io::Result<()> {
    items.sort_unstable_by_key(|(item, _)| item.id());
    if !items.iter().any(|(_, due)| *due) {
        return Ok(());
    }
    let radius = settings.merge_radius;
    if !radius.is_finite() || radius < 0. {
        return Err(invalid("invalid item merge radius"));
    }

    // Both entities have half-width 0.125. Allow extra space for rounding
    // near a cell boundary. Vertical expansion depends on the Paper setting
    // and is resolved by the exact bounding box check.
    let width = (radius + 0.5).max(1.);
    let cell = |item: &GroundItem| {
        let [x, _, z] = item.pos();
        ((x / width).floor() as i32, (z / width).floor() as i32)
    };
    let mut bins = HashMap::<_, Vec<usize>>::new();
    if items.len() >= 64 {
        for (index, (item, _)) in items.iter().enumerate() {
            bins.entry(cell(item)).or_default().push(index);
        }
    }
    let mut nearby = Vec::new();
    for i in 0..items.len() {
        let (item, due) = &items[i];
        if !due || item.is_removed() {
            continue;
        }
        nearby.clear();
        if !bins.is_empty() {
            let (x, z) = cell(item);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(indices) = bins.get(&(x + dx, z + dz)) {
                        nearby.extend_from_slice(indices);
                    }
                }
            }
        }
        // For small or crowded batches the original ordered scan is cheaper.
        let dense = bins.is_empty() || nearby.len() > items.len() / 2;
        let scan = if dense {
            nearby.clear();
            items.len()
        } else {
            nearby.sort_unstable();
            0
        };
        let (before, rest) = items.split_at_mut(i);
        let ((item, _), after) = rest.split_first_mut().unwrap();
        for j in (0..scan).chain(nearby.iter().copied()) {
            let other = match j.cmp(&i) {
                std::cmp::Ordering::Less => &mut before[j].0,
                std::cmp::Ordering::Equal => continue,
                std::cmp::Ordering::Greater => &mut after[j - i - 1].0,
            };
            let before = item.item().unwrap().count;
            if item.try_merge_with(other, settings, registry, &mut block)? {
                let after = item.item().map_or(0, |stack| stack.count);
                if after < before {
                    transfer(item.uuid(), other.uuid(), before - after);
                } else {
                    transfer(other.uuid(), item.uuid(), after - before);
                }
                if item.is_removed() {
                    removed(item.id());
                    break;
                }
                if other.is_removed() {
                    removed(other.id());
                }
                if !item.can_merge(settings, stack_limit(item.item().unwrap(), registry)?) {
                    break;
                }
            }
        }
    }
    Ok(())
}
