//! Argument type registration order and network property payloads for protocol 777.

use super::{
    basic::TimeArgument,
    resources::{InlineRegistry, normalize_identifier},
    scoreboard::ScoreHolderArgument,
};
use crate::protocol::{put_string, put_varint, read_string, varint};
use std::io;

macro_rules! argument_types {
    ($($name:ident = $id:literal => $key:literal),+ $(,)?) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum ArgumentType { $($name = $id),+ }

        impl ArgumentType {
            pub fn key(self) -> &'static str {
                match self { $(Self::$name => concat!("minecraft:", $key)),+ }
            }

            pub fn id(self) -> u8 {
                self as u8
            }

            pub fn from_id(id: u32) -> Option<Self> {
                match id { $($id => Some(Self::$name),)+ _ => None }
            }
        }
    };
}

argument_types! {
    BlockPos = 8 => "block_pos",
    ColumnPos = 9 => "column_pos",
    Vec3 = 10 => "vec3",
    Vec2 = 11 => "vec2",
    BlockState = 12 => "block_state",
    BlockPredicate = 13 => "block_predicate",
    ItemPredicate = 15 => "item_predicate",
    TeamColor = 16 => "team_color",
    HexColor = 17 => "hex_color",
    Component = 18 => "component",
    Style = 19 => "style",
    CompoundTag = 21 => "nbt_compound_tag",
    NbtTag = 22 => "nbt_tag",
    Objective = 24 => "objective",
    ObjectiveCriteria = 25 => "objective_criteria",
    Operation = 26 => "operation",
    Angle = 28 => "angle",
    Rotation = 29 => "rotation",
    ScoreboardSlot = 30 => "scoreboard_slot",
    ScoreHolder = 31 => "score_holder",
    Swizzle = 32 => "swizzle",
    Team = 33 => "team",
    Slot = 34 => "item_slot",
    Slots = 35 => "item_slots",
    Identifier = 36 => "resource_location",
    Function = 37 => "function",
    EntityAnchor = 38 => "entity_anchor",
    Dimension = 41 => "dimension",
    Time = 43 => "time",
    ResourceOrTag = 44 => "resource_or_tag",
    ResourceOrTagKey = 45 => "resource_or_tag_key",
    Resource = 46 => "resource",
    ResourceKey = 47 => "resource_key",
    ResourceSelector = 48 => "resource_selector",
    TemplateMirror = 49 => "template_mirror",
    TemplateRotation = 50 => "template_rotation",
    Heightmap = 51 => "heightmap",
    LootTable = 52 => "loot_table",
    LootPredicate = 53 => "loot_predicate",
    LootModifier = 54 => "loot_modifier",
    ContextFloatProvider = 55 => "context_float_provider",
    ContextIntProvider = 56 => "context_int_provider",
    SlotSource = 57 => "slot_source",
    Dialog = 58 => "dialog",
    Feature = 59 => "feature",
    SwingAnimation = 60 => "swing_animation",
    Uuid = 61 => "uuid",
}

impl From<InlineRegistry> for ArgumentType {
    fn from(kind: InlineRegistry) -> Self {
        match kind {
            InlineRegistry::LootTable => Self::LootTable,
            InlineRegistry::LootPredicate => Self::LootPredicate,
            InlineRegistry::LootModifier => Self::LootModifier,
            InlineRegistry::ContextFloatProvider => Self::ContextFloatProvider,
            InlineRegistry::ContextIntProvider => Self::ContextIntProvider,
            InlineRegistry::SlotSource => Self::SlotSource,
            InlineRegistry::Dialog => Self::Dialog,
            InlineRegistry::Feature => Self::Feature,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegistryArgumentType {
    ResourceOrTag,
    ResourceOrTagKey,
    Resource,
    ResourceKey,
    ResourceSelector,
}

impl RegistryArgumentType {
    fn from_argument(kind: ArgumentType) -> Option<Self> {
        Some(match kind {
            ArgumentType::ResourceOrTag => Self::ResourceOrTag,
            ArgumentType::ResourceOrTagKey => Self::ResourceOrTagKey,
            ArgumentType::Resource => Self::Resource,
            ArgumentType::ResourceKey => Self::ResourceKey,
            ArgumentType::ResourceSelector => Self::ResourceSelector,
            _ => return None,
        })
    }

    pub fn argument_type(self) -> ArgumentType {
        match self {
            Self::ResourceOrTag => ArgumentType::ResourceOrTag,
            Self::ResourceOrTagKey => ArgumentType::ResourceOrTagKey,
            Self::Resource => ArgumentType::Resource,
            Self::ResourceKey => ArgumentType::ResourceKey,
            Self::ResourceSelector => ArgumentType::ResourceSelector,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ArgumentInfo {
    Singleton(ArgumentType),
    ScoreHolder {
        multiple: bool,
    },
    Time {
        minimum: i32,
    },
    Registry {
        kind: RegistryArgumentType,
        registry: String,
    },
}

impl From<TimeArgument> for ArgumentInfo {
    fn from(value: TimeArgument) -> Self {
        Self::Time {
            minimum: value.minimum,
        }
    }
}

impl From<ScoreHolderArgument> for ArgumentInfo {
    fn from(value: ScoreHolderArgument) -> Self {
        Self::ScoreHolder {
            multiple: value.multiple,
        }
    }
}

impl ArgumentInfo {
    pub fn argument_type(&self) -> ArgumentType {
        match *self {
            Self::Singleton(kind) => kind,
            Self::ScoreHolder { .. } => ArgumentType::ScoreHolder,
            Self::Time { .. } => ArgumentType::Time,
            Self::Registry { kind, .. } => kind.argument_type(),
        }
    }

    /// Write the VarInt type ID followed by its properties.
    pub fn write(&self, out: &mut Vec<u8>) -> io::Result<()> {
        let kind = self.argument_type();
        if matches!(self, Self::Singleton(_))
            && (RegistryArgumentType::from_argument(kind).is_some()
                || matches!(kind, ArgumentType::ScoreHolder | ArgumentType::Time))
        {
            return Err(invalid("argument type requires properties"));
        }
        let registry = if let Self::Registry { registry, .. } = self {
            Some(
                normalize_identifier(registry)
                    .ok_or_else(|| invalid("invalid registry identifier"))?,
            )
        } else {
            None
        };
        put_varint(out, kind.id() as usize);
        match self {
            Self::ScoreHolder { multiple } => out.push(u8::from(*multiple)),
            Self::Time { minimum } => out.extend(minimum.to_be_bytes()),
            Self::Registry { .. } => {
                put_string(out, registry.as_deref().expect("registry properties"))
            }
            Self::Singleton(_) => {}
        }
        Ok(())
    }

    pub fn read(input: &mut &[u8]) -> io::Result<Self> {
        let mut rest = *input;
        let kind = ArgumentType::from_id(varint(&mut rest, 5)?)
            .ok_or_else(|| invalid("unknown argument type"))?;
        let info = match kind {
            ArgumentType::ScoreHolder => {
                let (&flags, tail) = rest.split_first().ok_or(io::ErrorKind::UnexpectedEof)?;
                rest = tail;
                Self::ScoreHolder {
                    multiple: flags & 1 != 0,
                }
            }
            ArgumentType::Time => {
                let (bytes, tail) = rest
                    .split_first_chunk::<4>()
                    .ok_or(io::ErrorKind::UnexpectedEof)?;
                rest = tail;
                Self::Time {
                    minimum: i32::from_be_bytes(*bytes),
                }
            }
            _ => match RegistryArgumentType::from_argument(kind) {
                Some(kind) => {
                    let registry = normalize_identifier(read_string(&mut rest, 32_767)?)
                        .ok_or_else(|| invalid("invalid registry identifier"))?;
                    Self::Registry { kind, registry }
                }
                None => Self::Singleton(kind),
            },
        };
        *input = rest;
        Ok(info)
    }

    pub fn json_properties(&self) -> serde_json::Value {
        match self {
            Self::Singleton(_) => serde_json::json!({}),
            Self::Time { minimum } => serde_json::json!({ "min": minimum }),
            Self::ScoreHolder { multiple } => {
                serde_json::json!({ "amount": if *multiple { "multiple" } else { "single" } })
            }
            Self::Registry { registry, .. } => serde_json::json!({ "registry": registry }),
        }
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
