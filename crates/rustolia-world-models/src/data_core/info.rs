//! Report providers and serializers for registry, block and protocol data.

use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, io};

use super::{CachedOutput, DataProvider, Identifier, PackOutput, output::save_json, vanilla};

macro_rules! reports {
    ($($ty:ident => $name:literal),+ $(,)?) => {
        $(
            pub struct $ty;
            impl DataProvider for $ty {
                fn name(&self) -> &str { $name }

                fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
                    vanilla::write_files(&vanilla::REPORTS[concat!("vanilla/", $name)], output, cache, |_| true)
                }
            }
        )+
    }
}
reports! {
    BiomeParametersDumpReport => "Biome Parameters",
    BlockListReport => "Block List",
    CommandsReport => "Command Syntax",
    DatapackStructureReport => "Datapack Structure",
    PacketReport => "Packet Report",
    RegistryComponentsReport => "Default Components",
    RegistryDumpReport => "Registry Dump",
    JsonRpcApiSchema => "Json RPC API schema",
}

/// Generate reports from caller-supplied codec values, including nested reports.
pub struct ReportDocuments {
    pub name: String,
    pub documents: BTreeMap<String, Value>,
}

impl DataProvider for ReportDocuments {
    fn name(&self) -> &str {
        &self.name
    }
    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        for (filename, value) in &self.documents {
            super::output::relative(std::path::Path::new(filename))?;
            save_json(cache, &output.file(format!("reports/{filename}"))?, value)?;
        }
        Ok(())
    }
}

pub struct BlockState {
    pub id: u32,
    pub default: bool,
    pub properties: BTreeMap<String, String>,
}

pub struct BlockDefinition {
    pub properties: BTreeMap<String, Vec<String>>,
    pub states: Vec<BlockState>,
}

impl BlockListReport {
    pub fn document(blocks: impl IntoIterator<Item = (Identifier, BlockDefinition)>) -> Value {
        Value::Object(
            blocks
                .into_iter()
                .map(|(id, block)| {
                    let states: Vec<_> = block
                        .states
                        .into_iter()
                        .map(|state| {
                            let mut fields = Map::from_iter([("id".into(), json!(state.id))]);
                            if state.default {
                                fields.insert("default".into(), json!(true));
                            }
                            if !state.properties.is_empty() {
                                fields.insert("properties".into(), json!(state.properties));
                            }
                            Value::Object(fields)
                        })
                        .collect();
                    let mut block_json = json!({"states": states});
                    if !block.properties.is_empty() {
                        block_json["properties"] = json!(block.properties);
                    }
                    (id.to_string(), block_json)
                })
                .collect(),
        )
    }
}

pub struct RegistryProtocolIds {
    pub id: u32,
    pub default: Option<Identifier>,
    pub entries: BTreeMap<Identifier, u32>,
}

impl RegistryDumpReport {
    pub fn document(
        registries: impl IntoIterator<Item = (Identifier, RegistryProtocolIds)>,
    ) -> Value {
        Value::Object(
            registries
                .into_iter()
                .map(|(id, registry)| {
                    let entries: Map<_, _> = registry
                        .entries
                        .into_iter()
                        .map(|(key, id)| (key.to_string(), json!({"protocol_id": id})))
                        .collect();
                    let mut value = json!({"protocol_id": registry.id, "entries": entries});
                    if let Some(key) = registry.default {
                        value["default"] = json!(key.to_string());
                    }
                    (id.to_string(), value)
                })
                .collect(),
        )
    }
}

impl PacketReport {
    pub fn document<'a>(
        packets: impl IntoIterator<Item = (&'a str, &'a str, Identifier, u32)>,
    ) -> Value {
        let mut protocols = Map::new();
        for (protocol, flow, packet, id) in packets {
            let protocol = protocols.entry(protocol).or_insert_with(|| json!({}));
            if protocol.get(flow).is_none() {
                protocol[flow] = json!({});
            }
            protocol[flow][packet.to_string()] = json!({"protocol_id": id});
        }
        Value::Object(protocols)
    }
}

pub enum CommandNodeKind {
    Root,
    Literal,
    Argument {
        parser: Identifier,
        properties: Map<String, Value>,
    },
}

pub struct CommandNode {
    pub kind: CommandNodeKind,
    pub children: BTreeMap<String, CommandNode>,
    pub executable: bool,
    pub permissions: Option<Value>,
    pub redirect: Vec<String>,
}

impl CommandsReport {
    pub fn document(node: &CommandNode) -> Value {
        let mut document = match &node.kind {
            CommandNodeKind::Root => json!({"type": "root"}),
            CommandNodeKind::Literal => json!({"type": "literal"}),
            CommandNodeKind::Argument { parser, properties } => {
                let mut value = json!({"type": "argument", "parser": parser.to_string()});
                if !properties.is_empty() {
                    value["properties"] = json!(properties);
                }
                value
            }
        };
        if !node.children.is_empty() {
            document["children"] = Value::Object(
                node.children
                    .iter()
                    .map(|(name, node)| (name.clone(), Self::document(node)))
                    .collect(),
            );
        }
        if node.executable {
            document["executable"] = json!(true);
        }
        if let Some(permissions) = &node.permissions {
            document["permissions"] = permissions.clone();
        }
        if !node.redirect.is_empty() {
            document["redirect"] = json!(node.redirect);
        }
        document
    }
}

impl BiomeParametersDumpReport {
    pub fn from_presets(
        presets: impl IntoIterator<Item = (Identifier, Vec<(Identifier, Value)>)>,
    ) -> ReportDocuments {
        let documents = presets
            .into_iter()
            .map(|(preset, biomes)| {
                let biomes: Vec<_> = biomes.into_iter().map(|(biome, parameters)| {
                    json!({"biome": biome.to_string(), "parameters": parameters})
                }).collect();
                (
                    format!(
                        "biome_parameters/{}/{}.json",
                        preset.namespace(),
                        preset.path()
                    ),
                    json!({"biomes": biomes}),
                )
            })
            .collect();
        ReportDocuments {
            name: Self.name().into(),
            documents,
        }
    }
}

impl RegistryComponentsReport {
    pub fn from_components(
        entries: impl IntoIterator<Item = (Identifier, Identifier, Map<String, Value>)>,
    ) -> ReportDocuments {
        let documents = entries
            .into_iter()
            .filter(|(_, _, components)| !components.is_empty())
            .map(|(registry, id, components)| {
                (
                    format!(
                        "{}/components/{}/{}.json",
                        id.namespace(),
                        registry.path(),
                        id.path()
                    ),
                    json!({"components": components}),
                )
            })
            .collect();
        ReportDocuments {
            name: Self.name().into(),
            documents,
        }
    }
}

impl DatapackStructureReport {
    pub fn document(
        builtin: impl IntoIterator<Item = Identifier>,
        world_or_dimension: impl IntoIterator<Item = Identifier>,
        reloadable: impl IntoIterator<Item = Identifier>,
    ) -> io::Result<Value> {
        let mut registries = Map::new();
        let mut insert = |id: Identifier, elements, stable| {
            if registries
                .insert(
                    id.to_string(),
                    json!({"elements": elements, "tags": true, "stable": stable}),
                )
                .is_some()
            {
                return Err(super::invalid(format!("duplicate registry {id}")));
            }
            Ok(())
        };
        for registry in builtin {
            insert(registry, false, true)?;
        }
        for registry in world_or_dimension {
            insert(registry, true, false)?;
        }
        for registry in reloadable {
            insert(registry, true, true)?;
        }
        Ok(json!({"registries": registries, "others": {
            "function": {"format": "mcfunction", "elements": true, "tags": true, "stable": true},
            "structure": {"format": "structure", "elements": true, "tags": false, "stable": true}
        }}))
    }
}

pub(crate) fn register(pack: &mut super::PackGenerator<'_>) -> io::Result<()> {
    pack.add_provider(BiomeParametersDumpReport)?;
    pack.add_provider(RegistryComponentsReport)?;
    pack.add_provider(BlockListReport)?;
    pack.add_provider(CommandsReport)?;
    pack.add_provider(RegistryDumpReport)?;
    pack.add_provider(PacketReport)?;
    pack.add_provider(DatapackStructureReport)?;
    pack.add_provider(JsonRpcApiSchema)
}
