use super::super::{CodecError, Identifier};
use super::{TooltipContext, TooltipProvider};
use crate::{
    components::{ComponentValueCodec, NbtValues},
    nbt::{Compound, Tag},
    predicates::NbtPredicate,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomData(Compound);

impl CustomData {
    pub fn new(tag: Compound) -> Self {
        Self(tag)
    }
    pub fn to_snbt(&self) -> std::io::Result<String> {
        crate::nbt::snbt::pretty(&Tag::Compound(self.0.clone()))
    }

    pub fn set_component(
        &self,
        stack: &mut super::ItemTemplate,
        component: &Identifier,
    ) -> Result<(), CodecError> {
        if self.is_empty() {
            stack.components.remove(component.as_str());
            stack.components.insert(format!("!{component}"), json!({}));
        } else {
            let source = self
                .to_snbt()
                .map_err(|_| CodecError("custom data exceeds SNBT codec limits"))?;
            stack.components.remove(&format!("!{component}"));
            stack
                .components
                .insert(component.to_string(), Value::String(source));
        }
        Ok(())
    }

    pub fn tag(&self) -> &Compound {
        &self.0
    }
    pub fn contains(&self, key: &str) -> bool {
        self.0.get(key).is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn matched_by(&self, expected: &Compound) -> bool {
        NbtPredicate(expected.clone()).matches_compound(&self.0)
    }
    pub fn update(&self, update: impl FnOnce(&mut Compound)) -> Self {
        let mut tag = self.0.clone();
        update(&mut tag);
        Self(tag)
    }
}

fn merge(target: &mut Compound, patch: &Compound) {
    for (key, tag) in patch.iter() {
        if let (Some(Tag::Compound(target)), Tag::Compound(patch)) =
            (target.get_mut_utf16(key.as_utf16()), tag)
        {
            merge(target, patch);
        } else {
            target.insert(key.clone(), tag.clone());
        }
    }
}

fn check_json_depth(value: &Value) -> Result<(), CodecError> {
    let mut values = vec![(value, 0)];
    let mut count = 0;
    while let Some((value, depth)) = values.pop() {
        count += 1;
        if depth > 64 || count > 32_768 {
            return Err(CodecError("custom data exceeds codec limits"));
        }
        match value {
            Value::Object(fields) => {
                if fields.len() > 32_768 - count {
                    return Err(CodecError("custom data exceeds codec limits"));
                }
                values.extend(fields.values().map(|value| (value, depth + 1)));
            }
            Value::Array(items) => {
                if items.len() > 32_768 - count {
                    return Err(CodecError("custom data exceeds codec limits"));
                }
                values.extend(items.iter().map(|value| (value, depth + 1)));
            }
            _ => {}
        }
    }
    Ok(())
}
fn encode_json(tag: &Tag, depth: usize) -> Result<Value, CodecError> {
    if depth > 64 {
        return Err(CodecError("custom data exceeds codec limits"));
    }
    Ok(match tag {
        Tag::End => return Err(CodecError("end tag cannot be represented as JSON")),
        Tag::Byte(value) => json!(value),
        Tag::Short(value) => json!(value),
        Tag::Int(value) => json!(value),
        Tag::Long(value) => json!(value),
        Tag::Float(value) => json!(f32::from_bits(*value)),
        Tag::Double(value) => json!(f64::from_bits(*value)),
        Tag::String(value) => json!(value.to_string_lossy()),
        Tag::ByteArray(value) => Value::Array(value.iter().map(|v| json!(*v as i8)).collect()),
        Tag::IntArray(value) => json!(value),
        Tag::LongArray(value) => json!(value),
        Tag::List(items) => Value::Array(
            items
                .iter()
                .map(|value| encode_json(value, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        Tag::Compound(tag) => Value::Object(
            tag.iter()
                .map(|(key, value)| Ok((key.to_string_lossy(), encode_json(value, depth + 1)?)))
                .collect::<Result<_, CodecError>>()?,
        ),
    })
}
impl Serialize for CustomData {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        encode_json(&Tag::Compound(self.0.clone()), 0)
            .map_err(serde::ser::Error::custom)?
            .serialize(out)
    }
}
impl<'de> Deserialize<'de> for CustomData {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(input)?;
        check_json_depth(&value).map_err(serde::de::Error::custom)?;
        match NbtValues
            .decode_json("minecraft:custom_data", &value)
            .map_err(serde::de::Error::custom)?
        {
            Tag::Compound(tag) => Ok(Self(tag)),
            _ => Err(serde::de::Error::custom("expected compound tag")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedEntityData<T = Identifier> {
    kind: T,
    data: CustomData,
}
impl<T> TypedEntityData<T> {
    pub fn new(kind: T, mut data: Compound) -> Self {
        data.remove("id");
        Self {
            kind,
            data: CustomData(data),
        }
    }
    pub fn entity_type(&self) -> &T {
        &self.kind
    }
    pub fn tag(&self) -> &Compound {
        self.data.tag()
    }
    pub fn contains(&self, name: &str) -> bool {
        self.data.contains(name)
    }
    pub fn load_into_entity(&self, entity_tag: &mut Compound) {
        let uuid = entity_tag.get("UUID").cloned();
        merge(entity_tag, self.tag());
        if let Some(uuid) = uuid {
            entity_tag.insert("UUID", uuid);
        } else {
            entity_tag.remove("UUID");
        }
    }
    pub fn load_into_spawn(&self, spawn_tag: &mut Compound, key: &Identifier) -> bool {
        let old = spawn_tag.clone();
        spawn_tag.insert("id", Tag::String(key.as_str().into()));
        merge(spawn_tag, self.tag());
        old != *spawn_tag
    }
    pub fn load_into_block<E>(
        &self,
        old: &Compound,
        mut apply: impl FnMut(&Compound) -> Result<(), E>,
    ) -> Result<bool, E> {
        let mut updated = old.clone();
        merge(&mut updated, self.tag());
        if updated == *old {
            return Ok(false);
        }
        if let Err(error) = apply(&updated) {
            let _ = apply(old);
            return Err(error);
        }
        Ok(true)
    }
}

impl<T: Serialize> Serialize for TypedEntityData<T> {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        let mut map = serde_json::to_value(&self.data).map_err(serde::ser::Error::custom)?;
        let Some(map) = map.as_object_mut() else {
            return Err(serde::ser::Error::custom("expected compound tag"));
        };
        map.insert(
            "id".into(),
            serde_json::to_value(&self.kind).map_err(serde::ser::Error::custom)?,
        );
        map.serialize(out)
    }
}
impl<'de, T: DeserializeOwned> Deserialize<'de> for TypedEntityData<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let mut data = CustomData::deserialize(input)?;
        let id = data
            .0
            .remove("id")
            .ok_or_else(|| serde::de::Error::missing_field("id"))?;
        let id = encode_json(&id, 0).map_err(serde::de::Error::custom)?;
        let kind = serde_json::from_value(id).map_err(serde::de::Error::custom)?;
        Ok(Self { kind, data })
    }
}
impl TooltipProvider for TypedEntityData {
    fn add_to_tooltip(&self, context: &dyn TooltipContext, output: &mut dyn FnMut(Value)) {
        if context.is_peaceful() && context.entity_is_disallowed_in_peaceful(self.entity_type()) {
            output(json!({"translate":"item.spawn_egg.peaceful","color":"red"}));
        }
    }
}
