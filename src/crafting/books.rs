//! BookCloningRecipe copies one generation at a time. Writable drafts
//! qualify as material regardless of their pages.
use super::{Ingredient, Input, Item, invalid};
use serde_json::Value;
use std::io;
use std::ops::RangeInclusive;

/// MinMaxBounds.Ints accepts a single value or a range. BookCloningRecipe
/// requires the entire range to lie within generations zero through two.
pub(super) fn generations(raw: Option<&Value>) -> io::Result<RangeInclusive<u8>> {
    let Some(raw) = raw else {
        return Ok(0..=1);
    };
    let (min, max) = if raw.is_number() {
        (raw, raw)
    } else {
        (&raw["min"], &raw["max"])
    };
    match (min.as_u64(), max.as_u64()) {
        (Some(min), Some(max)) if min <= max && max <= 2 => Ok(min as u8..=max as u8),
        _ => Err(invalid("invalid book cloning generation range")),
    }
}

pub(super) fn assemble(
    grid: &Input<'_>,
    source: &Ingredient,
    material: &Ingredient,
    allowed: &RangeInclusive<u8>,
    result: &Item,
) -> Option<Item> {
    let mut original = None;
    for (id, stack) in grid.occupied() {
        if source.test(id) {
            if original.replace(stack).is_some() {
                return None;
            }
        } else if !material.test(id) {
            return None;
        }
    }
    let original = original?;
    let mut content = original.written_book()?;
    if !allowed.contains(&content.generation) {
        return None;
    }
    // TransmuteRecipe inherits the original patch and adds one copy
    // for each material slot beyond the first. The source count is ignored.
    let mut copy = original.clone();
    copy.id.clone_from(&result.id);
    copy.count = result.count.checked_add((grid.count - 2) as u8)?;
    content.generation += 1;
    copy.set_written_book(&content).ok()?;
    Some(copy)
}
