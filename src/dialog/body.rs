//! Text and item content displayed above a dialog's inputs and buttons.

use crate::{
    chat::{Component, ComponentSerialization},
    components::{ComponentValueCodec, DataComponentPatch},
    nbt::{Compound, Tag},
};

use super::{codec::*, registry::DIALOG_BODY_TYPE_REGISTRY};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogBody {
    Item(ItemBody),
    PlainMessage(PlainMessage),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainMessage {
    pub contents: Component,
    pub width: i32,
}

impl PlainMessage {
    pub const DEFAULT_WIDTH: i32 = 200;

    fn read_fields(fields: Fields<'_>) -> Result<Self> {
        Ok(Self {
            contents: fields.require("contents")?.component()?,
            width: fields.bounded("width", Self::DEFAULT_WIDTH, 1024)?,
        })
    }

    fn write_fields(&self, fields: &mut Object, ops: Ops) -> Result<()> {
        fields.put("contents", ops.component(&self.contents)?);
        let width = bounded("width", self.width, 1024)?;
        fields.nondefault("width", width, Self::DEFAULT_WIDTH, |v| ops.int(v));
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemBody {
    pub item: ItemStackTemplate,
    pub description: Option<PlainMessage>,
    pub show_decorations: bool,
    pub show_tooltip: bool,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStackTemplate {
    pub id: String,
    pub count: i32,
    pub components: DataComponentPatch,
}

impl Codec for ItemStackTemplate {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let (id, count, components) = if let Ok(fields) = value.object() {
            (
                fields.require("id")?.id()?,
                fields.bounded("count", 1, 99)?,
                fields
                    .opt("components", |value| match value {
                        Source::Json(value) => DataComponentPatch::from_json(value, registry),
                        Source::Nbt(Tag::Compound(value)) => {
                            DataComponentPatch::from_nbt(value, registry)
                        }
                        _ => Err(invalid("expected component patch")),
                    })?
                    .unwrap_or_default(),
            )
        } else {
            (value.id()?, 1, DataComponentPatch::default())
        };
        validate_item(&id, registry)?;
        Ok(Self {
            id,
            count,
            components,
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        let id = identifier(&self.id)?;
        validate_item(&id, registry)?;
        fields.put("id", ops.string(&id));
        fields.nondefault("count", bounded("count", self.count, 99)?, 1, |v| {
            ops.int(v)
        });
        if !self.components.is_empty() {
            let components = self.components.to_nbt(registry)?;
            fields.put("components", encode_patch(ops, components)?);
        }
        Ok(fields.finish())
    }
}

fn encode_patch(ops: Ops, components: Compound) -> Result<Encoded> {
    let Ops::Json = ops else {
        return Ok(Encoded::Nbt(Tag::Compound(components)));
    };
    let mut value = ops.dynamic_compound(components.clone())?.into_json();
    let patch = value
        .as_object_mut()
        .expect("a component patch is an object");
    for key in ["minecraft:custom_name", "minecraft:item_name"] {
        if let Some(tag) = components.get(key) {
            patch.insert(key.to_owned(), component_json(tag)?);
        }
    }
    if let Some(Tag::List(lines)) = components.get("minecraft:lore") {
        let lines = lines.iter().map(component_json).collect::<Result<_>>()?;
        patch.insert("minecraft:lore".to_owned(), serde_json::Value::Array(lines));
    }
    if let Some(Tag::Byte(value)) = components.get("minecraft:enchantment_glint_override") {
        patch.insert(
            "minecraft:enchantment_glint_override".to_owned(),
            (*value != 0).into(),
        );
    }
    Ok(Encoded::Json(value))
}

fn component_json(tag: &Tag) -> Result<serde_json::Value> {
    let component = ComponentSerialization::from_nbt(tag).map_err(invalid)?;
    ComponentSerialization::to_json(&component).map_err(invalid)
}

fn validate_item(id: &str, registry: &impl ComponentValueCodec) -> Result<()> {
    if id == "minecraft:air" {
        return Err(invalid("Item must be non-empty"));
    }
    registry.validate_holder("minecraft:item", id, false)
}

pub struct DialogBodyTypes;

impl DialogBodyTypes {
    pub const REGISTRY: &str = DIALOG_BODY_TYPE_REGISTRY;
    pub const IDS: [&str; 2] = ["minecraft:item", "minecraft:plain_message"];
}

impl Codec for DialogBody {
    fn decode(value: Source<'_>, registry: &impl ComponentValueCodec) -> Result<Self> {
        let fields = value.object()?;
        Ok(match fields.require("type")?.id()?.as_str() {
            "minecraft:plain_message" => Self::PlainMessage(PlainMessage::read_fields(fields)?),
            "minecraft:item" => Self::Item(ItemBody {
                item: ItemStackTemplate::decode(fields.require("item")?, registry)?,
                description: fields.opt("description", |v| PlainMessage::decode(v, registry))?,
                show_decorations: fields.default("show_decorations", true, Source::boolean)?,
                show_tooltip: fields.default("show_tooltip", true, Source::boolean)?,
                width: fields.bounded("width", 16, 256)?,
                height: fields.bounded("height", 16, 256)?,
            }),
            kind => return Err(invalid(format!("unknown dialog body type {kind}"))),
        })
    }

    fn encode(&self, ops: Ops, registry: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        match self {
            Self::PlainMessage(body) => {
                fields.put("type", ops.string("minecraft:plain_message"));
                body.write_fields(&mut fields, ops)?;
            }
            Self::Item(body) => {
                fields.put("type", ops.string("minecraft:item"));
                fields.put("item", body.item.encode(ops, registry)?);
                if let Some(description) = &body.description {
                    fields.put("description", description.encode(ops, registry)?);
                }
                fields.nondefault("show_decorations", body.show_decorations, true, |v| {
                    ops.boolean(v)
                });
                fields.nondefault("show_tooltip", body.show_tooltip, true, |v| ops.boolean(v));
                for (key, size) in [("width", body.width), ("height", body.height)] {
                    fields.nondefault(key, bounded(key, size, 256)?, 16, |v| ops.int(v));
                }
            }
        }
        Ok(fields.finish())
    }
}

impl Codec for PlainMessage {
    fn decode(value: Source<'_>, _: &impl ComponentValueCodec) -> Result<Self> {
        if let Ok(message) = value.object().and_then(Self::read_fields) {
            return Ok(message);
        }
        Ok(Self {
            contents: value.component()?,
            width: Self::DEFAULT_WIDTH,
        })
    }

    fn encode(&self, ops: Ops, _: &impl ComponentValueCodec) -> Result<Encoded> {
        let mut fields = ops.object();
        self.write_fields(&mut fields, ops)?;
        Ok(fields.finish())
    }
}

data_codec!(DialogBody, PlainMessage, ItemStackTemplate);
