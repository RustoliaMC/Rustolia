//! Argument templates, command tree export, and named suggestions.

pub mod brigadier;
mod suggestions;

pub use suggestions::{
    RegisteredSuggestion, Suggestion, SuggestionContext, SuggestionError, SuggestionProviders,
    SuggestionSource, SummonableEntity,
};

use crate::{
    command_args::wire::ArgumentInfo,
    protocol::{put_varint, varint},
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    io::{self, Read},
    sync::Arc,
};

use brigadier::{
    DoubleArgumentInfo, FloatArgumentInfo, IntegerArgumentInfo, LongArgumentInfo,
    StringArgumentSerializer,
};

/// A template carries the data needed to recreate an argument in a build context.
pub trait ArgumentTypeInfo: Sized {
    type Argument;
    type Context: ?Sized;

    fn unpack(argument: &Self::Argument) -> Self;
    fn instantiate(&self, context: &Self::Context) -> Self::Argument;
    fn write_properties(&self, output: &mut Vec<u8>);
    fn read_properties(input: &mut &[u8]) -> io::Result<Self>;
    fn json_properties(&self) -> Map<String, Value>;
    fn parser_key(&self) -> &'static str;
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArgumentTemplate {
    Bool,
    Float(FloatArgumentInfo),
    Double(DoubleArgumentInfo),
    Integer(IntegerArgumentInfo),
    Long(LongArgumentInfo),
    String(StringArgumentSerializer),
    Entity { single: bool, players_only: bool },
    GameProfile,
    ItemStack,
    Message,
    NbtPath,
    Particle,
    IntRange,
    FloatRange,
    GameMode,
    Minecraft(ArgumentInfo),
}

impl ArgumentTemplate {
    fn has_value_equality(&self) -> bool {
        matches!(
            self,
            Self::Float(_) | Self::Double(_) | Self::Integer(_) | Self::Long(_)
        )
    }

    pub fn parser_key(&self) -> &'static str {
        match self {
            Self::Bool => "brigadier:bool",
            Self::Float(value) => value.parser_key(),
            Self::Double(value) => value.parser_key(),
            Self::Integer(value) => value.parser_key(),
            Self::Long(value) => value.parser_key(),
            Self::String(value) => value.parser_key(),
            Self::Entity { .. } => "minecraft:entity",
            Self::GameProfile => "minecraft:game_profile",
            Self::ItemStack => "minecraft:item_stack",
            Self::Message => "minecraft:message",
            Self::NbtPath => "minecraft:nbt_path",
            Self::Particle => "minecraft:particle",
            Self::IntRange => "minecraft:int_range",
            Self::FloatRange => "minecraft:float_range",
            Self::GameMode => "minecraft:gamemode",
            Self::Minecraft(value) => value.argument_type().key(),
        }
    }

    pub fn wire_id(&self) -> u8 {
        match self {
            Self::Bool => 0,
            Self::Float(_) => 1,
            Self::Double(_) => 2,
            Self::Integer(_) => 3,
            Self::Long(_) => 4,
            Self::String(_) => 5,
            Self::Entity { .. } => 6,
            Self::GameProfile => 7,
            Self::ItemStack => 14,
            Self::Message => 20,
            Self::NbtPath => 23,
            Self::Particle => 27,
            Self::IntRange => 39,
            Self::FloatRange => 40,
            Self::GameMode => 42,
            Self::Minecraft(value) => value.argument_type().id(),
        }
    }

    /// Writes the parser's registry VarInt followed by its property payload.
    pub fn write(&self, output: &mut Vec<u8>) -> io::Result<()> {
        if let Self::Minecraft(info) = self {
            return info.write(output);
        }
        put_varint(output, usize::from(self.wire_id()));
        match self {
            Self::Float(value) => value.write_properties(output),
            Self::Double(value) => value.write_properties(output),
            Self::Integer(value) => value.write_properties(output),
            Self::Long(value) => value.write_properties(output),
            Self::String(value) => value.write_properties(output),
            Self::Entity {
                single,
                players_only,
            } => output.push(ArgumentUtils::number_flags(*single, *players_only)),
            _ => {}
        }
        Ok(())
    }

    pub fn read(input: &mut &[u8]) -> io::Result<Self> {
        let mut rest = *input;
        let template = match varint(&mut rest, 5)? {
            0 => Self::Bool,
            1 => Self::Float(FloatArgumentInfo::read_properties(&mut rest)?),
            2 => Self::Double(DoubleArgumentInfo::read_properties(&mut rest)?),
            3 => Self::Integer(IntegerArgumentInfo::read_properties(&mut rest)?),
            4 => Self::Long(LongArgumentInfo::read_properties(&mut rest)?),
            5 => Self::String(StringArgumentSerializer::read_properties(&mut rest)?),
            6 => {
                let mut flags = [0];
                rest.read_exact(&mut flags)?;
                Self::Entity {
                    single: flags[0] & 1 != 0,
                    players_only: flags[0] & 2 != 0,
                }
            }
            7 => Self::GameProfile,
            14 => Self::ItemStack,
            20 => Self::Message,
            23 => Self::NbtPath,
            27 => Self::Particle,
            39 => Self::IntRange,
            40 => Self::FloatRange,
            42 => Self::GameMode,
            _ => {
                rest = *input;
                Self::Minecraft(ArgumentInfo::read(&mut rest)?)
            }
        };
        *input = rest;
        Ok(template)
    }

    pub fn json_properties(&self) -> Map<String, Value> {
        match self {
            Self::Float(value) => value.json_properties(),
            Self::Double(value) => value.json_properties(),
            Self::Integer(value) => value.json_properties(),
            Self::Long(value) => value.json_properties(),
            Self::String(value) => value.json_properties(),
            Self::Entity {
                single,
                players_only,
            } => Map::from_iter([
                (
                    "amount".into(),
                    json!(if *single { "single" } else { "multiple" }),
                ),
                (
                    "type".into(),
                    json!(if *players_only { "players" } else { "entities" }),
                ),
            ]),
            Self::Minecraft(value) => match value.json_properties() {
                Value::Object(properties) => properties,
                _ => unreachable!("argument properties are an object"),
            },
            _ => Map::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct NodeId(usize);

#[derive(Clone, Debug)]
pub enum NodeKind {
    Root,
    Literal,
    Argument(Arc<ArgumentTemplate>),
    Unknown,
}

#[derive(Clone, Debug)]
pub struct CommandNode {
    pub name: String,
    pub kind: NodeKind,
    pub executable: bool,
    /// Serialized permission check, when the node has a permission provider.
    pub permissions: Option<Value>,
    children: Vec<NodeId>,
    redirect: Option<NodeId>,
}

impl CommandNode {
    pub fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            name: name.into(),
            kind,
            executable: false,
            permissions: None,
            children: Vec::new(),
            redirect: None,
        }
    }
    pub fn children(&self) -> &[NodeId] {
        &self.children
    }
    pub fn redirect(&self) -> Option<NodeId> {
        self.redirect
    }
}

/// Child edges form an acyclic graph. Redirects may point to any node,
/// including the root or a node outside the root's child graph.
pub struct CommandTree {
    nodes: Vec<CommandNode>,
}

impl Default for CommandTree {
    fn default() -> Self {
        Self {
            nodes: vec![CommandNode::new("", NodeKind::Root)],
        }
    }
}

impl CommandTree {
    pub const ROOT: NodeId = NodeId(0);

    pub fn insert(&mut self, node: CommandNode) -> NodeId {
        let id = NodeId(self.nodes.len());
        // Edges belong to their original arena.
        self.nodes.push(CommandNode {
            children: Vec::new(),
            redirect: None,
            ..node
        });
        id
    }

    pub fn node(&self, id: NodeId) -> Option<&CommandNode> {
        self.nodes.get(id.0)
    }

    pub fn add_child(&mut self, parent: NodeId, child: NodeId) -> bool {
        if self.node(parent).is_none()
            || self.node(child).is_none()
            || child == Self::ROOT
            || self.path(child, parent).is_some()
        {
            return false;
        }
        if self.nodes[parent.0]
            .children
            .iter()
            .any(|id| self.nodes[id.0].name == self.nodes[child.0].name)
        {
            return false;
        }
        self.nodes[parent.0].children.push(child);
        true
    }

    pub fn set_redirect(&mut self, node: NodeId, redirect: Option<NodeId>) -> bool {
        if self.node(node).is_none() || redirect.is_some_and(|id| self.node(id).is_none()) {
            return false;
        }
        self.nodes[node.0].redirect = redirect;
        true
    }

    fn path(&self, start: NodeId, target: NodeId) -> Option<Vec<String>> {
        let mut visited = HashSet::from([start]);
        let mut stack = vec![(start, self.nodes[start.0].children.iter())];
        if start == target {
            return Some(Vec::new());
        }
        while let Some((_, children)) = stack.last_mut() {
            if let Some(&child) = children.next() {
                if child == target {
                    return Some(
                        stack
                            .iter()
                            .skip(1)
                            .map(|(id, _)| self.nodes[id.0].name.clone())
                            .chain(std::iter::once(self.nodes[child.0].name.clone()))
                            .collect(),
                    );
                }
                if visited.insert(child) {
                    stack.push((child, self.nodes[child.0].children.iter()));
                }
            } else {
                stack.pop();
            }
        }
        None
    }
}

pub struct ArgumentUtils;

impl ArgumentUtils {
    pub const fn number_flags(has_min: bool, has_max: bool) -> u8 {
        has_min as u8 | ((has_max as u8) << 1)
    }
    pub const fn number_has_min(flags: u8) -> bool {
        flags & 1 != 0
    }
    pub const fn number_has_max(flags: u8) -> bool {
        flags & 2 != 0
    }

    pub fn serialize_node_to_json(tree: &CommandTree, id: NodeId) -> Option<Value> {
        let node = tree.node(id)?;
        let mut output = Map::new();
        let kind = match &node.kind {
            NodeKind::Root => "root",
            NodeKind::Literal => "literal",
            NodeKind::Argument(_) => "argument",
            NodeKind::Unknown => "unknown",
        };
        output.insert("type".into(), json!(kind));
        if let NodeKind::Argument(argument) = &node.kind {
            output.insert("parser".into(), json!(argument.parser_key()));
            let properties = argument.json_properties();
            if !properties.is_empty() {
                output.insert("properties".into(), Value::Object(properties));
            }
        }
        if !node.children.is_empty() {
            let children = node
                .children
                .iter()
                .map(|&child| {
                    (
                        tree.nodes[child.0].name.clone(),
                        Self::serialize_node_to_json(tree, child).expect("child exists"),
                    )
                })
                .collect();
            output.insert("children".into(), Value::Object(children));
        }
        if node.executable {
            output.insert("executable".into(), json!(true));
        }
        if let Some(permissions) = &node.permissions {
            output.insert("permissions".into(), permissions.clone());
        }
        if let Some(path) = node
            .redirect
            .and_then(|target| tree.path(CommandTree::ROOT, target))
            && !path.is_empty()
        {
            output.insert("redirect".into(), json!(path));
        }
        Some(Value::Object(output))
    }

    pub fn find_used_argument_types(tree: &CommandTree, root: NodeId) -> Vec<&ArgumentTemplate> {
        let mut result: Vec<&ArgumentTemplate> = Vec::new();
        let mut visited = HashSet::new();
        let mut seen_arguments = HashSet::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            let Some(node) = tree.node(id) else {
                continue;
            };
            if let NodeKind::Argument(argument) = &node.kind
                && seen_arguments.insert(Arc::as_ptr(argument))
                && (!argument.has_value_equality() || !result.contains(&argument.as_ref()))
            {
                result.push(argument);
            }
            pending.extend(node.redirect);
            pending.extend(node.children.iter().rev().copied());
        }
        result
    }
}
