//! PotDecorations uses four ItemStackTemplate values in this order.
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;

pub(crate) const ITEM: &str = "minecraft:decorated_pot";
pub(crate) const COMPONENT: &str = "minecraft:pot_decorations";
pub(crate) const SIDES: [&str; 4] = ["back", "left", "right", "front"];
const BRICK: &str = "minecraft:brick";

// The recipe tests the actual exported ingredient tags. Limit nested
// templates in saved and creative stacks to vanilla bricks and sherds.
pub(crate) fn is_side(id: &str) -> bool {
    id == BRICK || (id.starts_with("minecraft:") && id.ends_with("_pottery_sherd"))
}

pub(crate) fn decorations(sides: [Option<&Item>; 4]) -> Compound {
    let mut fields = Compound::new();
    for (name, side) in SIDES.into_iter().zip(sides) {
        let Some(side) = side else { continue };
        // fromNonEmptyStack(input, 1) copies the patch. The persistent
        // template codec omits the default count of one.
        let mut template = Compound::new();
        template.insert("id", Tag::String(side.id.as_str().into()));
        if side.has_components() {
            template.insert("components", Tag::Compound(side.components().clone()));
        }
        fields.insert(name, Tag::Compound(template));
    }
    fields
}

pub(crate) fn templates(fields: &Compound) -> Option<[Option<Item>; 4]> {
    let mut sides = [None, None, None, None];
    for (field, side) in SIDES.into_iter().zip(&mut sides) {
        let Some(value) = fields.get(field) else {
            continue;
        };
        let Tag::Compound(template) = value else {
            return None;
        };
        let Tag::String(id) = template.get("id")? else {
            return None;
        };
        let item = Item::parse_template(template).ok()?;
        if !is_side(&item.id)
            || !item.id.encode_utf16().eq(id.as_utf16().iter().copied())
            || template.len() != 1 + usize::from(item.has_components())
        {
            return None;
        }
        *side = Some(item);
    }
    (sides.iter().flatten().count() == fields.len()).then_some(sides)
}
