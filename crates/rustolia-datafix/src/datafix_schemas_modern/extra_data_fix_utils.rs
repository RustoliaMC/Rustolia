use super::TypeTemplate;
use crate::nbt::{NbtString, Tag};

pub(crate) fn int_value(tag: &Tag) -> Option<i32> {
    Some(match *tag {
        Tag::Byte(value) => i32::from(value),
        Tag::Short(value) => i32::from(value),
        Tag::Int(value) => value,
        Tag::Long(value) => value as i32,
        Tag::Float(value) => f32::from_bits(value) as i32,
        Tag::Double(value) => f64::from_bits(value) as i32,
        _ => return None,
    })
}

pub fn create_block_pos(x: i32, y: i32, z: i32) -> Tag {
    Tag::IntArray(vec![x, y, z])
}

fn read_block_pos(tag: &Tag, x: &str, y: &str, z: &str) -> Option<Tag> {
    let Tag::Compound(fields) = tag else {
        return None;
    };
    Some(create_block_pos(
        int_value(fields.get(x)?)?,
        int_value(fields.get(y)?)?,
        int_value(fields.get(z)?)?,
    ))
}

/// Replaces a compound containing numeric X, Y, and Z with an integer array.
pub fn fix_block_pos(input: Tag) -> Tag {
    read_block_pos(&input, "X", "Y", "Z").unwrap_or(input)
}

/// Replaces three numeric fields with an integer array under `new_field`.
pub fn fix_inline_block_pos(mut input: Tag, x: &str, y: &str, z: &str, new_field: &str) -> Tag {
    if let Some(pos) = read_block_pos(&input, x, y, z)
        && let Tag::Compound(fields) = &mut input
    {
        for key in [x, y, z] {
            fields.remove(key);
        }
        fields.insert(new_field, pos);
    }
    input
}

pub fn fix_string_field(input: &mut Tag, field: &str, fix: impl FnOnce(&NbtString) -> NbtString) {
    if let Tag::Compound(fields) = input
        && let Some(Tag::String(value)) = fields.get_mut(field)
    {
        *value = fix(value);
    }
}

pub fn get_plain_translation_key(input: &Tag) -> Option<&NbtString> {
    let Tag::Compound(fields) = input else {
        return None;
    };
    if fields.len() == 1
        && let Some(Tag::String(key)) = fields.get("translate")
    {
        return Some(key);
    }
    None
}

pub fn dye_color_id_to_name(id: i32) -> &'static str {
    const COLORS: [&str; 16] = [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ];
    COLORS.get(id as usize).copied().unwrap_or(COLORS[0])
}

/// A value paired with its schema template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed<'a, T> {
    pub template: &'a TypeTemplate,
    pub value: T,
}

impl<'a, T> Typed<'a, T> {
    /// Changes the associated template while keeping the underlying value.
    pub fn cast(self, template: &'a TypeTemplate) -> Self {
        Self {
            template,
            value: self.value,
        }
    }

    /// Decodes the field value before invoking the setter.
    pub fn read_and_set<V, E>(
        &mut self,
        input: &Tag,
        read: impl FnOnce(&Tag) -> Result<V, E>,
        set: impl FnOnce(&mut T, V),
    ) -> Result<(), E> {
        set(&mut self.value, read(input)?);
        Ok(())
    }
}

pub fn chain_all_filters<T, F>(filters: impl IntoIterator<Item = F>) -> impl Fn(T) -> T
where
    F: Fn(T) -> T,
{
    let filters: Vec<_> = filters.into_iter().collect();
    move |value| filters.iter().fold(value, |value, filter| filter(value))
}

/// Replaces matching descendants of a template, preserving its outer expression.
pub fn patch_sub_type(
    template: &TypeTemplate,
    find: &TypeTemplate,
    replace: &TypeTemplate,
) -> TypeTemplate {
    fn visit(template: &mut TypeTemplate, find: &TypeTemplate, replace: &TypeTemplate) {
        if template == find {
            *template = replace.clone();
        } else {
            children(template, find, replace);
        }
    }

    fn children(template: &mut TypeTemplate, find: &TypeTemplate, replace: &TypeTemplate) {
        use TypeTemplate::*;
        let patch = |child: &mut TypeTemplate| visit(child, find, replace);
        match template {
            List(child)
            | Optional(child)
            | Field(_, child)
            | Hook {
                template: child, ..
            } => patch(child),
            CompoundList(key, value) | Or(key, value) => {
                patch(key);
                patch(value);
            }
            And(terms) => terms.iter_mut().for_each(patch),
            Fields { fields, tail, .. } => {
                for (_, term) in fields {
                    patch(term);
                }
                if let Some(tail) = tail {
                    patch(tail);
                }
            }
            TaggedChoice { key, choices, .. } => {
                patch(key);
                choices.values_mut().for_each(patch);
            }
            RegistryChoice { key, .. } => patch(key),
            Remainder | Int | String | NamespacedString | Ref(_) => {}
        }
    }

    let mut result = template.clone();
    children(&mut result, find, replace);
    result
}
