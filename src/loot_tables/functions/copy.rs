use super::super::{
    codec::{Fields, holder, id, invalid, list, string},
    params::{LootContextArg, LootContextParams},
    table::{LootStack, Session},
    validation::{Validatable, ValidationContext},
};
use super::components::{compound, merge};
use crate::{
    chat::ComponentSerialization,
    command_args::Reader,
    components::{BUILTIN_TYPES, ComponentValueCodec},
    loot_providers::nbt::{NbtProvider, NbtProviders},
    nbt::{Compound, Tag, snbt},
    predicates::NbtPredicate,
    random::RandomSource,
};
use std::io;

#[derive(Clone, Debug)]
pub(super) enum CopyFunction {
    CopyBlockState {
        block: String,
        properties: Vec<String>,
    },
    CopyComponentsFunction {
        source: LootContextArg,
        include: Option<Vec<String>>,
        exclude: Vec<String>,
    },
    CopyCustomDataFunction {
        source: NbtProvider,
        ops: Vec<CopyOperation>,
    },
    CopyNameFunction(LootContextArg),
}

impl CopyFunction {
    pub fn decode(
        name: &str,
        fields: &Fields<'_>,
        codecs: &impl ComponentValueCodec,
    ) -> io::Result<Self> {
        let source = || LootContextArg::from_name(string(fields.required("source")?)?);
        let component_types = |key| {
            fields.optional(key, |v| {
                list(v, |v| {
                    let key = id(string(v)?)?;
                    if codecs.component_type(&key).is_none() {
                        return Err(invalid(format!("unknown data component {key}")));
                    }
                    Ok(key)
                })
            })
        };
        Ok(match name {
            "copy_state" => Self::CopyBlockState {
                block: holder(fields.required("block")?, "minecraft:block", codecs)?,
                properties: list(fields.required("properties")?, |v| {
                    string(v).map(str::to_owned)
                })?,
            },
            "copy_components" => Self::CopyComponentsFunction {
                source: source()?,
                include: component_types("include")?,
                exclude: component_types("exclude")?.unwrap_or_default(),
            },
            "copy_name" => {
                let source = source()?;
                if matches!(source, LootContextArg::Tool) {
                    return Err(invalid("copy_name requires an entity or block entity"));
                }
                Self::CopyNameFunction(source)
            }
            "copy_custom_data" => Self::CopyCustomDataFunction {
                source: NbtProviders::from_json(fields.required("source")?)?,
                ops: list(fields.required("ops")?, |v| {
                    let fields = Fields::new(v)?;
                    let op = match string(fields.required("op")?)? {
                        "replace" => MergeStrategy::Replace,
                        "append" => MergeStrategy::Append,
                        "merge" => MergeStrategy::Merge,
                        other => {
                            return Err(invalid(format!("unknown NBT copy operation {other}")));
                        }
                    };
                    Ok(CopyOperation {
                        source: Path::parse(string(fields.required("source")?)?)?,
                        target: Path::parse(string(fields.required("target")?)?)?,
                        op,
                    })
                })?,
            },
            _ => return Err(invalid(format!("unknown copy function {name}"))),
        })
    }

    pub fn apply<R: RandomSource>(
        &self,
        stack: &mut LootStack,
        state: &mut Session<'_, '_, R>,
    ) -> io::Result<()> {
        let params = state.params();
        match self {
            Self::CopyBlockState { block, properties } => {
                if let Some(state) = params.block() {
                    let key = "minecraft:block_state";
                    let prototype = params.world.item_components(&stack.id);
                    let mut values = compound(stack.component(&prototype, key));
                    for (property, value) in state.pairs() {
                        if properties.iter().any(|name| name == property)
                            && (state.name == *block
                                || params
                                    .world
                                    .shares_block_property(block, &state.name, property))
                        {
                            values.insert(property, Tag::String(value.into()));
                        }
                    }
                    stack.components.set(key, Tag::Compound(values));
                }
            }
            Self::CopyComponentsFunction {
                source,
                include,
                exclude,
            } => {
                if let Some(components) = match source {
                    LootContextArg::BlockEntity => params
                        .block_entity()
                        .map(|entity| params.world.block_entity_components(entity)),
                    _ => source.components(params),
                } {
                    let mut copy = |key: &str| {
                        if !exclude.iter().any(|id| id == key) {
                            if let Some(value) = components.get(key) {
                                stack.components.set(key, value.clone());
                            }
                        }
                    };
                    if let Some(include) = include {
                        for key in include {
                            copy(key);
                        }
                    } else {
                        for ty in BUILTIN_TYPES {
                            copy(ty.id);
                        }
                    }
                }
            }
            Self::CopyNameFunction(source) => match params.world.copy_name(*source, params) {
                Some(Some(name)) => {
                    stack.components.set(
                        "minecraft:custom_name",
                        ComponentSerialization::to_nbt(&name).map_err(invalid)?,
                    );
                }
                Some(None) => {
                    stack.components.remove("minecraft:custom_name");
                }
                None => {}
            },
            Self::CopyCustomDataFunction { source, ops } => {
                if let Some(source) = source.get::<R>(params) {
                    let key = "minecraft:custom_data";
                    let prototype = params.world.item_components(&stack.id);
                    let mut target = None;
                    for op in ops {
                        let mut values = Vec::new();
                        op.source.collect(&source, &mut values);
                        if !values.is_empty() {
                            let target = target.get_or_insert_with(|| {
                                Tag::Compound(compound(stack.component(&prototype, key)))
                            });
                            op.target.apply(target, op.op, &values);
                        }
                    }
                    if let Some(Tag::Compound(data)) = target {
                        if data.is_empty() {
                            stack.components.remove(key);
                        } else {
                            stack.components.set(key, Tag::Compound(data));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Validatable for CopyFunction {
    fn validate(&self, ctx: &mut ValidationContext<'_>) {
        match self {
            Self::CopyBlockState { .. } => ctx.require(LootContextParams::BlockState),
            Self::CopyComponentsFunction { source, .. } | Self::CopyNameFunction(source) => {
                ctx.require(source.parameter())
            }
            Self::CopyCustomDataFunction { source, .. } => {
                if let Some(key) = source.referenced_context_param() {
                    ctx.field("source", |ctx| ctx.require_id(key));
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct CopyOperation {
    source: Path,
    target: Path,
    op: MergeStrategy,
}

#[derive(Clone, Copy, Debug)]
enum MergeStrategy {
    Replace,
    Append,
    Merge,
}

#[derive(Clone, Debug)]
struct Path(Vec<Node>);

#[derive(Clone, Debug)]
enum Node {
    Key(String, Option<NbtPredicate>),
    Index(i32),
    All,
    MatchElement(NbtPredicate),
    MatchRoot(NbtPredicate),
}

impl Path {
    fn parse(text: &str) -> io::Result<Self> {
        let mut reader = Reader::new(text);
        let mut nodes = Vec::new();
        loop {
            let next = reader
                .peek()
                .ok_or_else(|| invalid("expected NBT path node"))?;
            let node = match next {
                '[' => {
                    reader.read();
                    let node = match reader.peek() {
                        Some(']') => Node::All,
                        Some('{') => Node::MatchElement(pattern(&mut reader)?),
                        _ => Node::Index(reader.read_int().map_err(invalid)?),
                    };
                    reader.expect(']').map_err(invalid)?;
                    node
                }
                '{' if nodes.is_empty() => Node::MatchRoot(pattern(&mut reader)?),
                _ => {
                    let key = if matches!(next, '"' | '\'') {
                        reader.read_quoted().map_err(invalid)?
                    } else {
                        reader
                            .take_while(|ch| {
                                !matches!(ch, ' ' | '"' | '\'' | '[' | ']' | '.' | '{' | '}')
                            })
                            .to_owned()
                    };
                    if key.is_empty() && !matches!(next, '"' | '\'') {
                        return Err(invalid("invalid NBT path key"));
                    }
                    let predicate = (reader.peek() == Some('{'))
                        .then(|| pattern(&mut reader))
                        .transpose()?;
                    Node::Key(key, predicate)
                }
            };
            nodes.push(node);
            if nodes.len() > crate::nbt::MAX_DEPTH {
                return Err(invalid("NBT path exceeds maximum depth"));
            }
            match reader.peek() {
                None | Some(' ') => break,
                Some('[') => {}
                _ => reader.expect('.').map_err(invalid)?,
            }
        }
        Ok(Self(nodes))
    }

    fn collect(&self, root: &Tag, output: &mut Vec<Tag>) {
        collect_nodes(&self.0, root, output);
    }

    fn apply(&self, root: &mut Tag, op: MergeStrategy, sources: &[Tag]) {
        if matches!(op, MergeStrategy::Replace)
            && sources
                .last()
                .is_some_and(|value| too_deep(value, self.0.len()))
        {
            return;
        }
        mutate_nodes(&self.0, root, op, sources);
    }
}

fn too_deep(tag: &Tag, depth: usize) -> bool {
    depth >= crate::nbt::MAX_DEPTH
        || match tag {
            Tag::Compound(fields) => fields.iter().any(|(_, tag)| too_deep(tag, depth + 1)),
            Tag::List(tags) => tags.iter().any(|tag| too_deep(tag, depth + 1)),
            _ => false,
        }
}

fn pattern(reader: &mut Reader<'_>) -> io::Result<NbtPredicate> {
    let start = reader.offset();
    let mut depth = 0;
    let mut quote = None;
    let mut escape = false;
    while let Some(ch) = reader.read() {
        if let Some(delimiter) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == delimiter {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return snbt::compound(&reader.input()[start..reader.offset()])
                        .map(NbtPredicate);
                }
            }
            _ => {}
        }
    }
    Err(invalid("unterminated NBT path compound"))
}

fn index_at(index: i32, len: usize) -> Option<usize> {
    let index = if index < 0 {
        len.checked_sub(index.unsigned_abs() as usize)?
    } else {
        index as usize
    };
    (index < len).then_some(index)
}

fn collect_nodes(nodes: &[Node], tag: &Tag, output: &mut Vec<Tag>) {
    let Some((node, rest)) = nodes.split_first() else {
        output.push(tag.clone());
        return;
    };
    match (node, tag) {
        (Node::Key(key, predicate), Tag::Compound(fields)) => {
            if let Some(tag) = fields
                .get(key)
                .filter(|tag| predicate.as_ref().is_none_or(|p| p.matches(Some(*tag))))
            {
                collect_nodes(rest, tag, output);
            }
        }
        (Node::MatchRoot(predicate), tag) if predicate.matches(Some(tag)) => {
            collect_nodes(rest, tag, output)
        }
        (Node::MatchElement(predicate), Tag::List(tags)) => {
            for tag in tags.iter().filter(|tag| predicate.matches(Some(*tag))) {
                collect_nodes(rest, tag, output);
            }
        }
        (Node::Index(index), Tag::List(tags)) => {
            if let Some(index) = index_at(*index, tags.len()) {
                collect_nodes(rest, &tags[index], output);
            }
        }
        (Node::All, Tag::List(tags)) => {
            for tag in tags {
                collect_nodes(rest, tag, output);
            }
        }
        (Node::Index(_) | Node::All, tag) if rest.is_empty() => match tag {
            Tag::ByteArray(values) => {
                output.extend(selected(values, node).map(|&v| Tag::Byte(v as i8)))
            }
            Tag::IntArray(values) => output.extend(selected(values, node).map(|&v| Tag::Int(v))),
            Tag::LongArray(values) => output.extend(selected(values, node).map(|&v| Tag::Long(v))),
            _ => {}
        },
        _ => {}
    }
}

fn selected<'a, T>(values: &'a [T], node: &Node) -> impl Iterator<Item = &'a T> {
    match node {
        Node::Index(index) => index_at(*index, values.len()).map_or(&[][..], |i| &values[i..=i]),
        _ => values,
    }
    .iter()
}

fn new_target(next: Option<&Node>, op: MergeStrategy, sources: &[Tag]) -> Tag {
    match next {
        Some(Node::Index(_) | Node::All | Node::MatchElement(_)) => Tag::List(Vec::new()),
        Some(_) => Tag::Compound(Compound::new()),
        None => match op {
            MergeStrategy::Append => Tag::List(Vec::new()),
            MergeStrategy::Merge => Tag::Compound(Compound::new()),
            MergeStrategy::Replace => sources.last().cloned().unwrap_or(Tag::End),
        },
    }
}

fn mutate_nodes(nodes: &[Node], tag: &mut Tag, op: MergeStrategy, sources: &[Tag]) {
    let Some((node, rest)) = nodes.split_first() else {
        match (op, tag) {
            (MergeStrategy::Replace, tag) => {
                if let Some(value) = sources.last() {
                    *tag = value.clone();
                }
            }
            (MergeStrategy::Append, Tag::List(tags)) => tags.extend_from_slice(sources),
            (MergeStrategy::Merge, Tag::Compound(tags)) => {
                for source in sources {
                    if let Tag::Compound(source) = source {
                        merge(tags, source);
                    }
                }
            }
            _ => {}
        }
        return;
    };
    match (node, tag) {
        (Node::Key(key, predicate), Tag::Compound(fields)) => {
            if fields.get(key).is_none() {
                if predicate.is_some() && rest.is_empty() && matches!(op, MergeStrategy::Replace) {
                    return;
                }
                let value = predicate.as_ref().map_or_else(
                    || new_target(rest.first(), op, sources),
                    |p| Tag::Compound(p.0.clone()),
                );
                fields.insert(key.as_str(), value);
            }
            if let Some(tag) = fields
                .get_mut(key)
                .filter(|tag| predicate.as_ref().is_none_or(|p| p.matches(Some(*tag))))
            {
                mutate_nodes(rest, tag, op, sources);
            }
        }
        (Node::MatchRoot(predicate), tag) if !rest.is_empty() && predicate.matches(Some(tag)) => {
            mutate_nodes(rest, tag, op, sources)
        }
        (Node::Index(index), Tag::List(tags)) => {
            if let Some(index) = index_at(*index, tags.len()) {
                mutate_nodes(rest, &mut tags[index], op, sources);
            }
        }
        (Node::All, Tag::List(tags)) => {
            if tags.is_empty() {
                tags.push(new_target(rest.first(), op, sources));
            }
            for tag in tags {
                mutate_nodes(rest, tag, op, sources);
            }
        }
        (Node::MatchElement(predicate), Tag::List(tags)) => {
            let mut matched = false;
            for tag in tags.iter_mut().filter(|tag| predicate.matches(Some(*tag))) {
                matched = true;
                mutate_nodes(rest, tag, op, sources);
            }
            if !matched
                && (!rest.is_empty() || !matches!(op, MergeStrategy::Replace) || tags.is_empty())
            {
                let mut tag = Tag::Compound(predicate.0.clone());
                mutate_nodes(rest, &mut tag, op, sources);
                tags.push(tag);
            }
        }
        (Node::Index(_) | Node::All, tag)
            if rest.is_empty() && matches!(op, MergeStrategy::Replace) =>
        {
            match (tag, sources.last()) {
                (Tag::ByteArray(tags), Some(Tag::Byte(value))) => {
                    replace_array(tags, node, *value as u8)
                }
                (Tag::IntArray(tags), Some(Tag::Int(value))) => replace_array(tags, node, *value),
                (Tag::LongArray(tags), Some(Tag::Long(value))) => replace_array(tags, node, *value),
                _ => {}
            }
        }
        _ => {}
    }
}

fn replace_array<T: Copy>(array: &mut Vec<T>, node: &Node, value: T) {
    match node {
        Node::Index(index) => {
            if let Some(index) = index_at(*index, array.len()) {
                array[index] = value;
            }
        }
        Node::All => {
            if array.is_empty() {
                array.push(value);
            } else {
                array.fill(value);
            }
        }
        _ => {}
    }
}
