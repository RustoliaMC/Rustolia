use super::Property;
use std::collections::{HashMap, HashSet};

pub struct FieldOrderPropertyUtils;

impl FieldOrderPropertyUtils {
    pub fn to_kebab_case(camel: &str) -> String {
        let mut result = String::with_capacity(camel.len());
        let mut previous_upper: Option<bool> = None;
        let mut chars = camel.chars().peekable();
        while let Some(ch) = chars.next() {
            // Java iterates UTF-16 code units. A supplementary character
            // is neither upper nor lower in a Character(char) test.
            let upper = ch.len_utf16() == 1 && ch.is_uppercase();
            if upper {
                let next_lower = chars
                    .peek()
                    .is_some_and(|next| next.len_utf16() == 1 && next.is_lowercase());
                if previous_upper.is_some_and(|upper| !upper || next_lower) {
                    result.push('-');
                }
                result.push(ch.to_lowercase().next().unwrap());
            } else {
                result.push(ch);
            }
            previous_upper = Some(upper);
        }
        result
    }

    pub fn to_camel_case(kebab: &str) -> String {
        if !kebab.contains('-') {
            return kebab.to_owned();
        }
        let mut result = String::with_capacity(kebab.len());
        let mut upper = false;
        for ch in kebab.chars() {
            if ch == '-' {
                upper = true;
            } else {
                result.push(if upper { java_upper(ch) } else { ch });
                upper = false;
            }
        }
        result
    }

    /// Names are in declaration order, with the most-derived class first.
    pub fn ordered_properties<'a>(
        hierarchy: &[&[&'a str]],
        properties: &[Property<'a>],
    ) -> Vec<Property<'a>> {
        Self::sort(
            hierarchy.iter().flat_map(|class| class.iter().copied()),
            properties.iter().copied(),
        )
    }

    /// Uses declaration metadata to exclude static fields before assigning
    /// order and to resolve shadowing before suppressing final properties.
    pub fn ordered_fields<'a>(hierarchy: &[&[Property<'a>]]) -> Vec<Property<'a>> {
        let declarations = hierarchy.iter().flat_map(|fields| fields.iter().copied());
        Self::sort(
            declarations
                .clone()
                .filter(|field| !field.is_static)
                .map(|field| field.name),
            declarations,
        )
    }

    fn sort<'a>(
        declarations: impl Iterator<Item = &'a str>,
        properties: impl Iterator<Item = Property<'a>>,
    ) -> Vec<Property<'a>> {
        let mut order = HashMap::new();
        for (index, name) in declarations.filter(|name| !is_part_field(name)).enumerate() {
            order.entry(name).or_insert(index);
        }
        let mut names = HashSet::new();
        let mut ordered: Vec<_> = properties
            .filter(|field| !field.is_static && !is_part_field(field.name))
            .filter(|field| names.insert(field.name) && !field.is_final)
            .collect();
        ordered.sort_by(|a, b| {
            let position =
                |field: &Property<'_>| order.get(field.name).copied().unwrap_or(usize::MAX);
            position(a)
                .cmp(&position(b))
                .then_with(|| a.name.encode_utf16().cmp(b.name.encode_utf16()))
        });
        let mut aliases = HashSet::new();
        ordered.retain(|field| aliases.insert(field.yaml_name()));
        ordered
    }

    pub fn get_property<'a>(
        properties: &'a [Property<'a>],
        yaml_name: &str,
    ) -> Option<&'a Property<'a>> {
        let name = Self::to_camel_case(yaml_name);
        properties
            .iter()
            .find(|property| !property.is_static && property.name == name)
    }

    pub fn require_property<'a>(
        properties: &'a [Property<'a>],
        class_name: &str,
        yaml_name: &str,
    ) -> Result<&'a Property<'a>, String> {
        Self::get_property(properties, yaml_name)
            .ok_or_else(|| format!("Unable to find property '{yaml_name}' on class: {class_name}"))
    }
}

fn is_part_field(name: &str) -> bool {
    matches!(name, "processor" | "definitionOverrides")
}

fn java_upper(ch: char) -> char {
    if ch.len_utf16() != 1 {
        return ch;
    }
    // These Greek letters have a simple uppercase as well as an expansion.
    match ch {
        '\u{1f80}'..='\u{1f87}' | '\u{1f90}'..='\u{1f97}' | '\u{1fa0}'..='\u{1fa7}' => {
            char::from_u32(u32::from(ch) + 8).unwrap()
        }
        '\u{1fb3}' => '\u{1fbc}',
        '\u{1fc3}' => '\u{1fcc}',
        '\u{1ff3}' => '\u{1ffc}',
        _ => {
            let mut upper = ch.to_uppercase();
            let first = upper.next().unwrap();
            if upper.next().is_some() { ch } else { first }
        }
    }
}
