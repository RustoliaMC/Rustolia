//! Command registration and snapshot lookups for the host. Command sources are
//! supplied by the JVM adapter, which retains ownership of command objects.

use std::collections::BTreeMap;

use rustolia::{
    bukkit_api_systems::command::{Command, CommandMap, SimpleCommandMap},
    paper_api_plugin_cmd::command as api,
    paper_api_registry::{RegistryKey, TypedKey},
    paper_registry_commands::{
        catalog,
        commands::{BuildContext, CommandError, CommandHandle, PaperCommands},
    },
    registry::RegistrySnapshot,
};

/// The host's Paper tree and its Bukkit forwarding map. The JVM thread owns
/// this registrar and can take the Brigadier API dispatcher after registration.
pub struct CommandBridge {
    pub paper: PaperCommands,
    pub bukkit: SimpleCommandMap,
    pub brigadier: api::CommandDispatcher,
}

impl CommandBridge {
    pub fn new(context: BuildContext) -> Self {
        let mut paper = PaperCommands::new();
        paper.set_dispatcher(context);
        Self {
            paper,
            bukkit: SimpleCommandMap::new(),
            brigadier: api::CommandDispatcher::default(),
        }
    }

    /// The Bukkit map chooses the actual labels. Publish each new label into
    /// Paper's tree using the same JVM command-object handle.
    pub fn register_bukkit(
        &mut self,
        namespace: &str,
        command: Command,
        handle: CommandHandle,
    ) -> Result<bool, CommandError> {
        let label = command
            .name()
            .trim_matches(|ch| ch <= '\u{20}')
            .to_lowercase();
        let namespace = namespace.trim_matches(|ch| ch <= '\u{20}').to_lowercase();
        let labels =
            std::iter::once(label.as_str()).chain(command.aliases().iter().map(String::as_str));
        let mut validator = PaperCommands::new();
        validator.set_dispatcher(self.paper.build_context()?);
        for label in labels {
            validator.put_bukkit(label, handle)?;
            validator.put_bukkit(&format!("{namespace}:{label}"), handle)?;
        }

        let previous: BTreeMap<_, _> = self
            .bukkit
            .known_commands()
            .map(|(key, command)| (key.to_owned(), std::ptr::from_ref(command)))
            .collect();
        let primary = self.bukkit.register(&namespace, command);
        for (key, command) in self.bukkit.known_commands() {
            if previous.get(key).copied() != Some(std::ptr::from_ref(command)) {
                self.paper.put_bukkit(key, handle)?;
            }
        }
        Ok(primary)
    }
}

pub fn runtime_registry_id<T>(
    snapshot: &RegistrySnapshot,
    registry_key: &RegistryKey<T>,
    entry: &TypedKey<T>,
) -> Option<u32> {
    if entry.registry_key() != registry_key {
        return None;
    }
    let id = catalog::by_api_key(&registry_key.key().to_string())?;
    snapshot.id(id.entry().game_key, &entry.key().to_string())
}

pub fn live_registry_id(registry: &str, key: &str) -> Option<u32> {
    let registry = RegistryKey::<()>::new(registry.parse().ok()?);
    let entry = registry.parse_key(key).ok()?;
    runtime_registry_id(&crate::plugins::live_access()?.registry, &registry, &entry)
}
