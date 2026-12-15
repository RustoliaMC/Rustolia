use super::{Reply, World, string, success, team};
use crate::commands::locate::BIOME;
use crate::generation::locate::BiomeSource;
use crate::play::game::Session;
use crate::registry::RegistrySnapshot;
use std::{io, ops::Range, sync::Arc};

// Capture the generator and registry of the dimension where the command
// was executed, even if the player transfers while searching.
struct Query {
    key: String,
    source: Option<BiomeSource>,
    flat: bool,
    origin: [i32; 3],
    height: Range<i32>,
    registry: Arc<RegistrySnapshot>,
    targets: Vec<bool>,
}

impl Query {
    fn prepare(world: &World, key: String, origin: [i32; 3]) -> Result<Self, Reply> {
        let registry = world
            .registry
            .clone()
            .ok_or_else(|| team::failure("Missing biome registry"))?;
        let mut targets = vec![false; registry.entries(BIOME).unwrap_or_default().len()];
        if let Some(tag) = key.strip_prefix('#') {
            let members = registry
                .tag_ids(BIOME, tag)
                .map_err(|error| team::failure(error.to_string()))?
                .ok_or_else(|| {
                    team::argument_error(
                        "argument.resource_tag.not_found",
                        vec![string(tag), string(BIOME)],
                        format!("Can't find tag '{tag}' of type '{BIOME}'"),
                    )
                })?;
            for id in members {
                targets[id as usize] = true;
            }
        } else {
            let id = registry.id(BIOME, &key).ok_or_else(|| {
                team::argument_error(
                    "argument.resource.not_found",
                    vec![string(&key), string(BIOME)],
                    format!("Can't find element '{key}' of type '{BIOME}'"),
                )
            })?;
            targets[id as usize] = true;
        }
        Ok(Self {
            key,
            source: world.biome_source(),
            flat: world.flat(),
            origin,
            height: world.dimension().build_range(),
            registry,
            targets,
        })
    }

    fn run(self, active: impl Fn() -> bool) -> Reply {
        let result = if let Some(source) = self.source {
            source.locate(self.origin, self.height, &self.targets, active)
        } else if self.flat {
            // FixedBiomeSource uses the exact source X/Z and a clamped Y.
            let [x, y, z] = self.origin;
            self.registry
                .id(BIOME, "minecraft:plains")
                .filter(|&id| self.targets[id as usize])
                .map(|id| (id, [x, y.clamp(self.height.start + 1, self.height.end), z]))
        } else {
            // A foreign inline save has no mounted terrain generator.
            None
        };
        if let Some((id, pos)) = result
            && let Some(found) = self.registry.name(BIOME, id)
        {
            return success(&self.key, found, self.origin, pos, true);
        }
        team::argument_error(
            "commands.locate.biome.not_found",
            vec![string(&self.key)],
            format!(
                r#"Could not find a biome of type "{}" within a reasonable distance"#,
                self.key
            ),
        )
    }
}

pub(in crate::play::game::command) fn player(
    session: &mut Session<'_>,
    key: String,
    origin: [i32; 3],
) -> io::Result<()> {
    match Query::prepare(session.world, key, origin) {
        Ok(query) if query.source.is_some() => {
            session.defer_lookup(move |active| query.run(active))
        }
        Ok(query) => session.command_reply(query.run(|| true)),
        Err(reply) => session.command_reply(reply),
    }
}

pub(in crate::play) fn console(world: &World, key: String, origin: [i32; 3]) -> io::Result<String> {
    if world.live.on_tick_owner() {
        return Err(io::Error::other("cannot search for biomes on a tick owner"));
    }
    match Query::prepare(world, key, origin) {
        Ok(query) => query.run(|| true),
        Err(reply) => reply,
    }
    .console()
}
