//! Scoreboard number formatting and its protocol 777 registry dispatch.

use super::serialization::{self, value::Node};
use super::{CodecError, Component, ComponentSerialization, Style, TextColor};
use crate::{
    nbt::{self, Limits, Tag},
    protocol::{put_varint, varint},
};
use serde_json::Value;
use std::io;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlankFormat;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedFormat(pub Component);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyledFormat(pub Style);

impl StyledFormat {
    pub const NO_STYLE: Self = Self(Style::EMPTY);

    pub fn sidebar_default() -> Self {
        Self(Style::EMPTY.with_color(TextColor::named("red").unwrap()))
    }

    pub fn player_list_default() -> Self {
        Self(Style::EMPTY.with_color(TextColor::named("yellow").unwrap()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFormatType {
    Blank,
    Styled,
    Fixed,
}

impl NumberFormatType {
    pub const fn id(self) -> u32 {
        match self {
            Self::Blank => 0,
            Self::Styled => 1,
            Self::Fixed => 2,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Blank => "minecraft:blank",
            Self::Styled => "minecraft:styled",
            Self::Fixed => "minecraft:fixed",
        }
    }

    fn from_name(name: &str) -> Result<Self, CodecError> {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "blank" => Ok(Self::Blank),
            "styled" => Ok(Self::Styled),
            "fixed" => Ok(Self::Fixed),
            _ => Err(CodecError::new("unknown number format type")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NumberFormat {
    Blank(BlankFormat),
    Styled(StyledFormat),
    Fixed(FixedFormat),
}

impl NumberFormat {
    pub fn format(&self, number: i32) -> Component {
        match self {
            Self::Blank(_) => Component::empty(),
            Self::Styled(format) => {
                Component::literal(number.to_string()).with_style(format.0.clone())
            }
            Self::Fixed(format) => format.0.clone(),
        }
    }

    pub fn kind(&self) -> NumberFormatType {
        match self {
            Self::Blank(_) => NumberFormatType::Blank,
            Self::Styled(_) => NumberFormatType::Styled,
            Self::Fixed(_) => NumberFormatType::Fixed,
        }
    }
}

pub struct NumberFormatTypes;

impl NumberFormatTypes {
    fn decode(node: Node) -> Result<NumberFormat, CodecError> {
        let fields = node.fields()?;
        Ok(
            match NumberFormatType::from_name(&fields.string("type")?)? {
                NumberFormatType::Blank => NumberFormat::Blank(BlankFormat),
                NumberFormatType::Styled => {
                    NumberFormat::Styled(StyledFormat(serialization::decode_style_node(&node)?))
                }
                NumberFormatType::Fixed => NumberFormat::Fixed(FixedFormat(
                    serialization::decode_component(fields.required("value")?, 0)?,
                )),
            },
        )
    }

    fn encode(format: &NumberFormat) -> Result<Node, CodecError> {
        let mut fields = match format {
            NumberFormat::Styled(style) => serialization::encode_style_node(&style.0)?
                .fields()?
                .clone(),
            _ => Default::default(),
        };
        if let NumberFormat::Fixed(component) = format {
            fields.put("value", serialization::encode_component(&component.0, 0)?);
        }
        fields.put("type", Node::text(format.kind().name()));
        Ok(Node::Map(fields))
    }

    pub fn from_json(value: &Value) -> Result<NumberFormat, CodecError> {
        Self::decode(Node::from_json(value))
    }

    pub fn to_json(format: &NumberFormat) -> Result<Value, CodecError> {
        Ok(Self::encode(format)?.into_json())
    }

    pub fn from_nbt(value: &Tag) -> Result<NumberFormat, CodecError> {
        Self::decode(Node::from_nbt(value))
    }

    pub fn to_nbt(format: &NumberFormat) -> Result<Tag, CodecError> {
        Self::encode(format)?.into_nbt()
    }

    pub fn read_network(input: &mut &[u8], limits: Limits) -> io::Result<NumberFormat> {
        let mut rest = *input;
        let result = match varint(&mut rest, 5)? {
            0 => NumberFormat::Blank(BlankFormat),
            1 => {
                let (tag, length) =
                    nbt::read_network_prefix(rest, limits).map_err(io::Error::other)?;
                let style = serialization::decode_style_node(&Node::from_nbt(&tag))
                    .map_err(io::Error::other)?;
                rest = &rest[length..];
                NumberFormat::Styled(StyledFormat(style))
            }
            2 => NumberFormat::Fixed(FixedFormat(ComponentSerialization::read_network(
                &mut rest, limits,
            )?)),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unknown number format registry id",
                ));
            }
        };
        *input = rest;
        Ok(result)
    }

    pub fn write_network(format: &NumberFormat) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        put_varint(&mut out, format.kind().id() as usize);
        match format {
            NumberFormat::Blank(_) => {}
            NumberFormat::Styled(format) => {
                let tag = serialization::encode_style_node(&format.0)
                    .and_then(Node::into_nbt)
                    .map_err(io::Error::other)?;
                out.extend(nbt::write_network(&tag).map_err(io::Error::other)?);
            }
            NumberFormat::Fixed(format) => {
                out.extend(ComponentSerialization::write_network(&format.0)?)
            }
        }
        Ok(out)
    }

    pub fn read_optional_network(
        input: &mut &[u8],
        limits: Limits,
    ) -> io::Result<Option<NumberFormat>> {
        let (&present, mut rest) = input.split_first().ok_or(io::ErrorKind::UnexpectedEof)?;
        let value = if present == 0 {
            None
        } else {
            Some(Self::read_network(&mut rest, limits)?)
        };
        *input = rest;
        Ok(value)
    }

    pub fn write_optional_network(format: Option<&NumberFormat>) -> io::Result<Vec<u8>> {
        let mut out = vec![u8::from(format.is_some())];
        if let Some(format) = format {
            out.extend(Self::write_network(format)?);
        }
        Ok(out)
    }
}
