use super::{Spawn, boolean, compound, dimension_path, game_type, int, integer, invalid, string};
use crate::canvas_runtime::world::PerWorldDistanceConfig;
use crate::nbt::{Compound, Tag};
use std::io;

/// WorldOptions and the dimension IDs declared by WorldDimensions. The full
/// generator definitions remain available for binding to the runtime registry.
#[derive(Clone, Debug)]
pub struct WorldGenSettings {
    pub data_version: i32,
    pub seed: i64,
    pub generate_structures: bool,
    pub bonus_chest: bool,
    pub dimensions: Vec<String>,
    root: Compound,
}

impl WorldGenSettings {
    pub fn from_nbt(root: Compound) -> io::Result<Self> {
        let data =
            compound(&root, "data")?.ok_or_else(|| invalid("missing world generation data"))?;
        if data.get("seed").is_none() {
            return Err(invalid("missing world seed"));
        }
        let stems =
            compound(data, "dimensions")?.ok_or_else(|| invalid("missing dimension settings"))?;
        let mut dimensions = Vec::with_capacity(stems.len());
        for (key, value) in stems.iter() {
            let id = key.to_string_lossy();
            dimension_path(".", &id)?;
            let Tag::Compound(stem) = value else {
                return Err(invalid("expected dimension settings compound"));
            };
            if !matches!(stem.get("type"), Some(Tag::String(_) | Tag::Compound(_)))
                || compound(stem, "generator")?.is_none()
            {
                return Err(invalid(format!("invalid dimension settings for {id}")));
            }
            dimensions.push(if id.contains(':') {
                id
            } else {
                format!("minecraft:{id}")
            });
        }
        dimensions.sort_unstable();
        if !dimensions.iter().any(|id| id == "minecraft:overworld") {
            return Err(invalid("missing overworld settings"));
        }
        if dimensions.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid("duplicate dimension settings"));
        }
        Ok(Self {
            data_version: int(&root, "DataVersion", -1)?,
            seed: integer(data, "seed", 0)?,
            generate_structures: boolean(data, "generate_structures", true)?,
            bonus_chest: boolean(data, "bonus_chest", false)?,
            dimensions,
            root,
        })
    }

    pub(crate) fn stem(&self, id: &str) -> Option<&Compound> {
        let Tag::Compound(data) = self.root.get("data")? else {
            return None;
        };
        let Tag::Compound(stems) = data.get("dimensions")? else {
            return None;
        };
        match stems
            .get(id)
            .or_else(|| stems.get(id.strip_prefix("minecraft:")?))?
        {
            Tag::Compound(stem) => Some(stem),
            _ => None,
        }
    }

    pub fn as_nbt(&self) -> &Compound {
        &self.root
    }
}

/// Paper writes dimension-local spawn, clock, game type and difficulty data.
/// Canvas adds two optional per-world distance overrides in the same file.
#[derive(Clone, Debug)]
pub struct LevelOverrides {
    pub data_version: i32,
    pub spawn: Spawn,
    pub game_time: i64,
    pub game_type: i32,
    pub initialized: bool,
    pub difficulty: String,
    pub hardcore: bool,
    pub difficulty_locked: bool,
    pub view_distance: Option<i32>,
    pub simulation_distance: Option<i32>,
    root: Compound,
}

impl LevelOverrides {
    pub fn from_nbt(dimension: &str, root: Compound) -> io::Result<Self> {
        let data =
            compound(&root, "data")?.ok_or_else(|| invalid("missing Paper level overrides"))?;
        let spawn = compound(data, "spawn")?.ok_or_else(|| invalid("missing Paper spawn"))?;
        // Paper stores a local position and supplies the containing
        // dimension when attaching the overrides to the root level.
        let mut spawn = Spawn::parse_in(spawn, dimension.to_string())?;
        if spawn.yaw == 180.0 {
            spawn.yaw = -180.0;
        }
        let settings = compound(data, "difficulty_settings")?
            .ok_or_else(|| invalid("missing difficulty settings"))?;
        for (fields, key) in [
            (data, "game_time"),
            (data, "game_type"),
            (data, "initialized"),
            (settings, "hardcore"),
            (settings, "locked"),
        ] {
            if fields.get(key).is_none() {
                return Err(invalid(format!("missing Paper override {key}")));
            }
        }
        let difficulty = string(settings, "difficulty", "")?;
        if !matches!(difficulty.as_str(), "peaceful" | "easy" | "normal" | "hard") {
            return Err(invalid("invalid Paper difficulty"));
        }
        let distances = compound(data, "Canvas.Distance")?.cloned().map_or_else(
            PerWorldDistanceConfig::default,
            PerWorldDistanceConfig::CODEC.decode,
        );
        Ok(Self {
            data_version: int(&root, "DataVersion", -1)?,
            spawn,
            game_time: integer(data, "game_time", 0)?,
            game_type: game_type(data, "game_type")?,
            initialized: boolean(data, "initialized", false)?,
            difficulty,
            hardcore: boolean(settings, "hardcore", false)?,
            difficulty_locked: boolean(settings, "locked", false)?,
            view_distance: distances.view_distance_as_optional(),
            simulation_distance: distances.simulation_distance_as_optional(),
            root,
        })
    }

    pub fn as_nbt(&self) -> &Compound {
        &self.root
    }

    pub fn view_distance_or(&self, server_value: i32) -> i32 {
        self.view_distance
            .filter(|&n| n > 0)
            .unwrap_or(server_value)
    }

    pub fn simulation_distance_or(&self, server_value: i32) -> i32 {
        self.simulation_distance
            .filter(|&n| n > 0)
            .unwrap_or(server_value)
    }
}
