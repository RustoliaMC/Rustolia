//! Store the command value until the active world registries are available.
use super::{CommandError, RegistrySnapshot};
use crate::nbt::{Compound, Tag};
use serde_json::{Value, json};

const INVALID: CommandError = CommandError("Invalid inline loot table");

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table(pub(crate) Value);

impl Table {
    pub(super) fn parse(fields: Compound, _: &RegistrySnapshot) -> Result<Self, CommandError> {
        let value = json_value(&Tag::Compound(fields))?;
        crate::loot::LootTables::parse_inline_definition(value)
            .map(Self)
            .map_err(|_| INVALID)
    }
}

fn json_value(tag: &Tag) -> Result<Value, CommandError> {
    Ok(match tag {
        Tag::End => return Err(INVALID),
        Tag::Byte(0) => Value::Bool(false),
        Tag::Byte(1) => Value::Bool(true),
        Tag::Byte(n) => json!(n),
        Tag::Short(n) => json!(n),
        Tag::Int(n) => json!(n),
        Tag::Long(n) => json!(n),
        Tag::Float(n) => json!(f32::from_bits(*n)),
        Tag::Double(n) => json!(f64::from_bits(*n)),
        Tag::ByteArray(values) => json!(values),
        Tag::IntArray(values) => json!(values),
        Tag::LongArray(values) => json!(values),
        Tag::String(s) => Value::String(String::from_utf16(s.as_utf16()).map_err(|_| INVALID)?),
        Tag::List(values) => Value::Array(values.iter().map(json_value).collect::<Result<_, _>>()?),
        Tag::Compound(fields) => {
            let preserve_tag = matches!(fields.get("type").or_else(|| fields.get("function")),
                Some(Tag::String(kind)) if matches!(kind.to_string_lossy().as_str(),
                    "set_custom_data" | "minecraft:set_custom_data"));
            Value::Object(
                fields
                    .iter()
                    .map(|(key, value)| {
                        let key = String::from_utf16(key.as_utf16()).map_err(|_| INVALID)?;
                        // These payloads accept SNBT in the shared JSON codec.
                        let value = if matches!(value, Tag::Compound(_))
                            && (key == "nbt"
                                || matches!(key.as_str(), "minecraft:custom_data" | "custom_data")
                                || preserve_tag && key == "tag")
                        {
                            Value::String(crate::nbt::snbt::pretty(value).map_err(|_| INVALID)?)
                        } else {
                            json_value(value)?
                        };
                        Ok((key, value))
                    })
                    .collect::<Result<_, _>>()?,
            )
        }
    })
}
