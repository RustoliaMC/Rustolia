//! Current GameRuleMap saved data with a strict check for the NBT tag
//! shapes emitted by its codec. Retain all unrelated data on round trips.
use super::{GameRules, Rule, Value};
use crate::chunk::DATA_VERSION;
use crate::level::saved::{SavedLevel, data, read_dimension};
use crate::level::{BuiltinDimension, LevelSave, LevelSource};
use crate::nbt::{Compound, Tag};
use std::io::{self, ErrorKind};
use std::path::Path;

const FILE: &str = "game_rules.dat";

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error.to_string())
}

#[derive(Debug, Default, Clone)]
pub struct SavedRules {
    pub values: GameRules,
    root: Compound,
    target: Option<SavedLevel>,
}

impl SavedRules {
    /// Parse current SavedData without granting write access. Missing
    /// enabled keys get their registry defaults, as in GameRules(features, map).
    pub fn from_nbt(root: Compound) -> io::Result<Self> {
        let fields = data(&root)?;
        let mut values = GameRules::default();
        for &rule in Rule::ALL {
            let canonical = fields.get(rule.identifier());
            let short = fields.get(rule.id());
            if canonical.is_some() && short.is_some() {
                return Err(invalid(format!("Duplicate game rule {}", rule.id())));
            }
            let value = match canonical.or(short) {
                None => continue,
                Some(Tag::Byte(v)) => Value::Bool(*v != 0),
                Some(Tag::Int(v)) => Value::Int(*v),
                _ => return Err(invalid(format!("Invalid game rule {}", rule.id()))),
            };
            values.set(rule, value).map_err(invalid)?;
        }
        Ok(Self {
            values,
            root,
            target: None,
        })
    }

    pub fn to_nbt(&self) -> io::Result<Compound> {
        let mut root = self.root.clone();
        root.insert("DataVersion", Tag::Int(DATA_VERSION));
        if root.get("data").is_none() {
            root.insert("data", Tag::Compound(Compound::new()));
        }
        let Some(Tag::Compound(fields)) = root.get_mut("data") else {
            unreachable!("validated game rule map");
        };
        for &rule in Rule::ALL {
            let value = self.values.get(rule);
            if !rule.accepts(value) {
                return Err(invalid(super::InvalidValue(rule)));
            }
            let tag = match value {
                Value::Bool(v) => Tag::Byte(i8::from(v)),
                Value::Int(v) => Tag::Int(v),
            };
            fields.remove(rule.id());
            fields.insert(rule.identifier(), tag);
        }
        Ok(root)
    }

    /// The caller keeps the disposable world's session lock while this
    /// store is live. Imports never modify a copied Java dimension.
    pub fn open_disposable(root: impl AsRef<Path>) -> io::Result<Self> {
        Self::open_with_clock(root.as_ref(), true)
    }

    pub(crate) fn open_with_clock(root: &Path, advance_time: bool) -> io::Result<Self> {
        Self::open_level(root, advance_time, BuiltinDimension::Overworld)
    }

    pub(crate) fn open_level(
        root: &Path,
        advance_time: bool,
        id: BuiltinDimension,
    ) -> io::Result<Self> {
        let mount_root = root;
        let root = SavedLevel::open(root, id)?;
        let mut source = root.read(FILE)?;
        if source.is_none()
            && let Some(world) = root.imported()?
        {
            let level = LevelSave::inspect(&world)?;
            level.metadata.require_current()?;
            if level.source != LevelSource::Primary {
                return Err(invalid("Missing primary level metadata for rule import"));
            }
            let dimension = level.dimensions.iter().find(|d| d.id == id.id());
            source = read_dimension(&world, dimension, id, FILE)?;
        }
        if source.is_none()
            && let Some(mount) = crate::level::MountedJava::lookup(mount_root)?
        {
            source = level_rules(&mount.metadata()?);
        }
        let mut store = match source {
            Some(tag) => Self::from_nbt(tag)?,
            None => Self {
                // Older disposable saves only persisted this rule in clocks.
                values: GameRules {
                    advance_time,
                    ..Default::default()
                },
                ..Self::default()
            },
        };
        store.target = Some(root);
        Ok(store)
    }

    pub fn save(&self) -> io::Result<()> {
        let root = self.target.as_ref().ok_or_else(|| {
            io::Error::new(
                ErrorKind::PermissionDenied,
                "Game rules have no disposable target",
            )
        })?;
        root.write(FILE, &self.to_nbt()?)
    }
}

fn level_rules(level: &crate::level::LevelMetadata) -> Option<Compound> {
    use crate::datafix_fixes_eo::{DataFix, Dynamic, Target, find};
    let data = level.fields();
    let rules = if let Some(Tag::Compound(rules)) = data.get("game_rules") {
        rules.clone()
    } else if let Some(Tag::Compound(legacy)) = data.get("GameRules") {
        let legacy = Dynamic::Compound(
            legacy
                .iter()
                .filter_map(|(key, value)| {
                    let Tag::String(value) = value else {
                        return None;
                    };
                    Some((
                        key.to_string_lossy(),
                        Dynamic::string(value.to_string_lossy()),
                    ))
                })
                .collect(),
        );
        let mut data = Dynamic::compound([("GameRules", legacy)]);
        find("GameRuleRegistryFix")
            .expect("registered rule fix")
            .apply(Target::Level, &mut data);
        data.get("game_rules")?
            .as_map()?
            .iter()
            .filter_map(|(key, value)| {
                let value = match value {
                    Dynamic::Byte(value) => Tag::Byte(*value),
                    Dynamic::Int(value) => Tag::Int(*value),
                    _ => return None,
                };
                Some((key.as_str(), value))
            })
            .collect()
    } else {
        return None;
    };
    Some(
        [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("data", Tag::Compound(rules)),
        ]
        .into_iter()
        .collect(),
    )
}
