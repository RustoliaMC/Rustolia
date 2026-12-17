//! Datapack function compilation and game-loop function execution.

use super::permissions::LevelBasedPermissionSet;
use crate::{
    command_exec::{
        core::{CommandResultCallback, FunctionInstantiationException},
        execution::{ExecutionContext, QueueOutcome},
        functions::{CommandFunction, FunctionCompiler},
        tasks::ExecutionSource,
    },
    packs::{ResourceId, resources::ResourceManager},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{self, Read},
    sync::Arc,
};

pub const TICK_FUNCTION_TAG: &str = "minecraft:tick";
pub const LOAD_FUNCTION_TAG: &str = "minecraft:load";

type Function<S> = Arc<CommandFunction<S>>;

pub struct ServerFunctionLibrary<S> {
    functions: BTreeMap<ResourceId, Function<S>>,
    tags: BTreeMap<ResourceId, Vec<Function<S>>>,
}

impl<S> Default for ServerFunctionLibrary<S> {
    fn default() -> Self {
        Self {
            functions: BTreeMap::new(),
            tags: BTreeMap::new(),
        }
    }
}

impl<S> ServerFunctionLibrary<S> {
    pub const TYPE_KEY: &str = "minecraft:function";

    pub fn function(&self, id: &ResourceId) -> Option<&Function<S>> {
        self.functions.get(id)
    }
    pub fn functions(&self) -> &BTreeMap<ResourceId, Function<S>> {
        &self.functions
    }
    pub fn tag(&self, id: &ResourceId) -> &[Function<S>] {
        self.tags.get(id).map_or(&[], Vec::as_slice)
    }
    pub fn tag_names(&self) -> impl Iterator<Item = &ResourceId> {
        self.tags.keys()
    }
}

#[derive(Debug)]
pub struct ReloadDiagnostic {
    pub id: ResourceId,
    pub pack: Option<String>,
    pub message: String,
}

#[derive(Deserialize)]
struct TagFile {
    values: Vec<TagValue>,
    #[serde(default)]
    replace: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TagValue {
    Required(String),
    Entry {
        id: String,
        #[serde(default = "default_required")]
        required: bool,
    },
}

fn default_required() -> bool {
    true
}

struct TagEntry {
    id: ResourceId,
    tag: bool,
    required: bool,
    pack: String,
}

impl TagFile {
    fn into_entries(self, pack: &str) -> io::Result<Vec<TagEntry>> {
        self.values
            .into_iter()
            .map(|value| {
                let (name, required) = match value {
                    TagValue::Required(name) => (name, true),
                    TagValue::Entry { id, required } => (id, required),
                };
                let tag = name.starts_with('#');
                let id = name.strip_prefix('#').unwrap_or(&name).parse()?;
                Ok(TagEntry {
                    id,
                    tag,
                    required,
                    pack: pack.into(),
                })
            })
            .collect()
    }
}

fn file_id(file: &ResourceId, prefix: &str, suffix: &str) -> Option<ResourceId> {
    ResourceId::new(
        file.namespace(),
        file.path().strip_prefix(prefix)?.strip_suffix(suffix)?,
    )
    .ok()
}

impl<S: ExecutionSource> ServerFunctionLibrary<S> {
    pub(crate) fn from_datapacks(
        overlay: &crate::datapack::DataPackOverlay,
        compiler: &impl FunctionCompiler<S>,
        source: &S,
    ) -> Self {
        let mut library = Self::default();
        for id in overlay.function_ids() {
            let name = id.to_string();
            let Some(lines) = overlay.function_lines(&name) else {
                continue;
            };
            match CommandFunction::from_lines(&name, compiler, source, lines) {
                Ok(function) => {
                    library.functions.insert(
                        name.parse().expect("validated function ID"),
                        Arc::new(function),
                    );
                }
                Err(error) => eprintln!("Ignoring function {name}: {error}"),
            }
        }
        for key in overlay.tag_keys() {
            let Some(path) = key.path().strip_prefix("function/") else {
                continue;
            };
            let name = format!("{}:{path}", key.namespace());
            match overlay.resolve_tag_with("function", &name, |id| {
                id.to_string()
                    .parse::<ResourceId>()
                    .is_ok_and(|id| library.functions.contains_key(&id))
            }) {
                Ok(Some(values)) => {
                    let functions = values
                        .iter()
                        .filter_map(|id| {
                            library
                                .functions
                                .get(&id.to_string().parse::<ResourceId>().ok()?)
                                .cloned()
                        })
                        .collect();
                    library
                        .tags
                        .insert(name.parse().expect("validated function tag"), functions);
                }
                Ok(None) => {}
                Err(error) => eprintln!("Ignoring function tag #{name}: {error}"),
            }
        }
        library
    }

    /// Compile against the supplied permission-scoped source, then publish the functions and tags together.
    pub fn reload(
        &mut self,
        resources: &dyn ResourceManager,
        compiler: &impl FunctionCompiler<S>,
        compilation_source: &S,
    ) -> io::Result<Vec<ReloadDiagnostic>> {
        let mut diagnostics = Vec::new();
        let mut functions = BTreeMap::new();
        let resources_to_compile =
            resources.list_resources("function", &|id| id.path().ends_with(".mcfunction"))?;
        for (file, resource) in resources_to_compile {
            let Some(id) = file_id(&file, "function/", ".mcfunction") else {
                continue;
            };
            let result = (|| {
                let mut bytes = Vec::new();
                resource.open()?.read_to_end(&mut bytes)?;
                Ok::<_, super::core::ServiceError>(CommandFunction::from_text(
                    id.to_string(),
                    compiler,
                    compilation_source,
                    &String::from_utf8_lossy(&bytes),
                )?)
            })();
            match result {
                Ok(function) => {
                    functions.insert(id, Arc::new(function));
                }
                Err(error) => diagnostics.push(ReloadDiagnostic {
                    id,
                    pack: Some(resource.source_pack_id().to_owned()),
                    message: error.to_string(),
                }),
            }
        }

        let mut definitions = BTreeMap::<ResourceId, Vec<TagEntry>>::new();
        for (file, stack) in
            resources.list_resource_stacks("tags/function", &|id| id.path().ends_with(".json"))?
        {
            let Some(id) = file_id(&file, "tags/function/", ".json") else {
                continue;
            };
            let definition = definitions.entry(id.clone()).or_default();
            for resource in stack {
                let pack = resource.source_pack_id();
                let result = (|| {
                    let tag: TagFile = serde_json::from_reader(resource.open()?)?;
                    let replace = tag.replace;
                    Ok::<_, super::core::ServiceError>((replace, tag.into_entries(pack)?))
                })();
                match result {
                    Ok((replace, entries)) => {
                        if replace {
                            definition.clear();
                        }
                        definition.extend(entries);
                    }
                    Err(error) => diagnostics.push(ReloadDiagnostic {
                        id: id.clone(),
                        pack: Some(pack.to_owned()),
                        message: error.to_string(),
                    }),
                }
            }
        }

        let mut tags = BTreeMap::new();
        for id in ordered_tags(&definitions) {
            let mut values = Vec::new();
            let mut seen = HashSet::new();
            let mut valid = true;
            for entry in &definitions[&id] {
                let resolved: Option<&[Function<S>]> = if entry.tag {
                    tags.get(&entry.id).map(Vec::as_slice)
                } else {
                    functions.get(&entry.id).map(std::slice::from_ref)
                };
                if let Some(resolved) = resolved {
                    values.extend(
                        resolved
                            .iter()
                            .filter(|value| seen.insert(value.id().to_owned()))
                            .cloned(),
                    );
                } else if entry.required {
                    diagnostics.push(ReloadDiagnostic {
                        id: id.clone(),
                        pack: Some(entry.pack.clone()),
                        message: format!(
                            "missing reference {}{}",
                            if entry.tag { "#" } else { "" },
                            entry.id
                        ),
                    });
                    valid = false;
                }
            }
            if valid {
                tags.insert(id, values);
            }
        }
        self.functions = functions;
        self.tags = tags;
        Ok(diagnostics)
    }
}

fn reaches(
    edges: &BTreeMap<ResourceId, Vec<ResourceId>>,
    from: &ResourceId,
    target: &ResourceId,
) -> bool {
    let mut pending = vec![from];
    let mut visited = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if id == target {
            return true;
        }
        if visited.insert(id) {
            pending.extend(edges.get(id).into_iter().flatten());
        }
    }
    false
}

fn ordered_tags(definitions: &BTreeMap<ResourceId, Vec<TagEntry>>) -> Vec<ResourceId> {
    let mut edges = BTreeMap::<ResourceId, Vec<ResourceId>>::new();
    for required in [true, false] {
        for (id, entries) in definitions {
            for entry in entries
                .iter()
                .filter(|entry| entry.tag && entry.required == required)
            {
                if definitions.contains_key(&entry.id) && !reaches(&edges, &entry.id, id) {
                    edges.entry(id.clone()).or_default().push(entry.id.clone());
                }
            }
        }
    }

    let mut visited = BTreeSet::new();
    let mut result = Vec::new();
    for id in definitions.keys() {
        let mut pending = vec![(id, false)];
        while let Some((id, expanded)) = pending.pop() {
            if expanded {
                result.push(id.clone());
            } else if visited.insert(id) {
                pending.push((id, true));
                pending.extend(
                    edges
                        .get(id)
                        .into_iter()
                        .flatten()
                        .rev()
                        .map(|dependency| (dependency, false)),
                );
            }
        }
    }
    result
}

pub struct ServerFunctionManager<S> {
    library: Arc<ServerFunctionLibrary<S>>,
    ticking: Vec<Function<S>>,
    post_reload: bool,
}

impl<S> ServerFunctionManager<S> {
    pub const GAME_LOOP_PERMISSIONS: LevelBasedPermissionSet = LevelBasedPermissionSet::GAMEMASTER;
    pub const GAME_LOOP_SUPPRESS_OUTPUT: bool = true;

    pub fn new(library: Arc<ServerFunctionLibrary<S>>) -> Self {
        let ticking = library.tag(&TICK_FUNCTION_TAG.parse().unwrap()).to_vec();
        Self {
            library,
            ticking,
            post_reload: true,
        }
    }
    pub fn replace_library(&mut self, library: Arc<ServerFunctionLibrary<S>>) {
        *self = Self::new(library);
    }
    pub fn library(&self) -> &ServerFunctionLibrary<S> {
        &self.library
    }
}

impl<S: ExecutionSource> ServerFunctionManager<S> {
    pub fn tick(
        &mut self,
        runs_normally: bool,
        compiler: &impl FunctionCompiler<S>,
        mut make_sender: impl FnMut(LevelBasedPermissionSet, bool) -> (S, ExecutionContext<S>),
    ) {
        if !runs_normally {
            return;
        }
        let load = LOAD_FUNCTION_TAG.parse().unwrap();
        let loading = if std::mem::take(&mut self.post_reload) {
            self.library.tag(&load)
        } else {
            &[]
        };
        for function in loading.iter().chain(&self.ticking) {
            let (sender, mut context) =
                make_sender(Self::GAME_LOOP_PERMISSIONS, Self::GAME_LOOP_SUPPRESS_OUTPUT);
            let _ = Self::execute(function, compiler, sender, &mut context);
        }
    }

    pub fn execute(
        function: &CommandFunction<S>,
        compiler: &impl FunctionCompiler<S>,
        sender: S,
        context: &mut ExecutionContext<S>,
    ) -> Result<QueueOutcome, FunctionInstantiationException> {
        Self::execute_with_arguments(function, compiler, sender, context, None)
    }

    pub(crate) fn execute_with_arguments(
        function: &CommandFunction<S>,
        compiler: &impl FunctionCompiler<S>,
        sender: S,
        context: &mut ExecutionContext<S>,
        arguments: Option<&crate::nbt::Compound>,
    ) -> Result<QueueOutcome, FunctionInstantiationException> {
        let instantiated = function.instantiate(arguments, compiler)?;
        context.queue_initial_function_call(instantiated, sender, CommandResultCallback::EMPTY);
        Ok(context.run_command_queue())
    }
}
