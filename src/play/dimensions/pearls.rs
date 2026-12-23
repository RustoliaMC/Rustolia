//! Canvas stores suspended pearls by owner in server SavedData. Rust also
//! checkpoints each dimension's motion state beside other projectiles.
use super::*;
use crate::canvas_runtime::util::migration::{
    CanvasFileMigration, FILE_MIGRATION, LegacyPearlsCleanup, MigrationHost, MigrationLogLevel,
    PearlsMigration, WorldMigrationContext,
};
use crate::level::{self, saved};
use crate::nbt::{Compound, Tag};
use crate::play::operators::{format_uuid, parse_uuid};
use std::collections::{BTreeMap, HashMap, HashSet};

const FILE: &str = "pearls.dat";
type Uuid = [u8; 16];

pub(super) struct Pearls {
    prior: Option<Compound>,
    // Keep custom dimensions and plugin fields intact when a player has
    // pearls in more than one world.
    unmounted: BTreeMap<Uuid, Vec<Tag>>,
    originals: HashMap<Uuid, Compound>,
    fields: Compound,
}

fn key(fields: &Compound, name: &str) -> io::Result<String> {
    match fields.get(name) {
        Some(Tag::String(value)) => Ok(value.to_string_lossy()),
        _ => Err(invalid("missing Canvas pearl string")),
    }
}

struct StartupMigration;

impl MigrationHost for StartupMigration {
    fn log(&mut self, level: MigrationLogLevel, message: &str) {
        let level = match level {
            MigrationLogLevel::Info => "INFO",
            MigrationLogLevel::Warn => "WARN",
        };
        eprintln!("[{level}] {message}");
    }

    fn migration_delay_disabled(&self) -> bool {
        std::env::var("paper.disableMigrationDelay")
            .is_ok_and(|value| value.eq_ignore_ascii_case("true"))
    }
}

impl Pearls {
    pub(super) fn open(levels: &[Mounted]) -> io::Result<Option<Self>> {
        let primary = &levels[0];
        if primary.world.staged_copy() {
            return Ok(None);
        }
        Self::open_saved(levels, &FILE_MIGRATION).map(Some)
    }

    fn open_saved(levels: &[Mounted], migration: &CanvasFileMigration) -> io::Result<Self> {
        let primary = &levels[0];
        let root = &primary.directory;
        let prior = saved::read_saved_in(root, "canvas", FILE)?;
        if prior
            .as_ref()
            .is_some_and(PearlsMigration::is_modern_pearls_tag)
        {
            let mut state = Self::restore(levels, prior.as_ref())?;
            state.prior = prior;
            return Ok(state);
        }

        let context = primary
            .settings
            .config_root
            .as_ref()
            .filter(|_| prior.is_none())
            .map(|server| WorldMigrationContext::new(root, server))
            .transpose()?;
        let (mut document, cleanup) = if let Some(tag) = prior.clone() {
            (tag, LegacyPearlsCleanup::Keep)
        } else if let Some(context) = &context {
            match level::read_gzip(context.old_pearls_path()) {
                Ok(tag) => (tag, LegacyPearlsCleanup::DeleteAfterWrite(context)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Self::restore(levels, None);
                }
                Err(e) => return Err(e),
            }
        } else {
            return Self::restore(levels, None);
        };

        migration.import_pearls(&mut StartupMigration, || {
            PearlsMigration::migrate_pearls_tag(&mut document);
            let mut state = Self::restore(levels, Some(&document))?;
            PearlsMigration::write_then_cleanup(cleanup, || {
                Self::replace(root, prior.as_ref(), &document)
            })?;
            state.prior = Some(document);
            Ok(state)
        })
    }

    fn restore(levels: &[Mounted], document: Option<&Compound>) -> io::Result<Self> {
        let mut fields = match document.and_then(|doc| doc.get("data")) {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        let mut unmounted = BTreeMap::<Uuid, Vec<Tag>>::new();
        let mut originals = HashMap::new();
        if let Some(map) = fields.remove("Data") {
            let Tag::Compound(groups) = map else {
                return Err(invalid("invalid Canvas pearl map"));
            };
            for (name, group) in groups.iter() {
                let owner = parse_uuid(&name.to_string_lossy())?;
                let Tag::List(list) = group else {
                    return Err(invalid("invalid suspended pearl list"));
                };
                for entry in list {
                    let Tag::Compound(tag) = entry else {
                        return Err(invalid("invalid suspended pearl"));
                    };
                    let level = key(tag, "level")?;
                    let Some(mounted) = levels.iter().find(|l| l.world.dimension().id() == level)
                    else {
                        unmounted.entry(owner).or_default().push(entry.clone());
                        continue;
                    };
                    let uuid = parse_uuid(&key(tag, "uuid")?)?;
                    let Some(Tag::Compound(entity)) = tag.get("data") else {
                        return Err(invalid("missing suspended pearl entity"));
                    };
                    if originals.insert(uuid, tag.clone()).is_some() {
                        return Err(invalid("duplicate suspended pearl"));
                    }
                    mounted.world.import_pearl(owner, uuid, entity)?;
                }
            }
        }
        Ok(Self {
            prior: None,
            unmounted,
            originals,
            fields,
        })
    }

    fn replace(root: &Path, prior: Option<&Compound>, doc: &Compound) -> io::Result<()> {
        saved::replace_saved_in(root, "canvas", FILE, doc, |old| {
            if old != prior {
                return Err(invalid("Canvas pearl data changed outside the server"));
            }
            Ok(())
        })
    }

    pub(super) fn save(&mut self, levels: &[Mounted]) -> io::Result<()> {
        let mut groups = self.unmounted.clone();
        let mut seen = HashSet::new();
        for level in levels {
            for (shot, owner) in level.world.saved_pearls()? {
                if !seen.insert(shot.uuid) {
                    return Err(invalid("duplicate cross-world pearl UUID"));
                }
                let mut tag = self.originals.get(&shot.uuid).cloned().unwrap_or_default();
                let mut entity = match tag.remove("data") {
                    Some(Tag::Compound(data)) => data,
                    _ => Compound::new(),
                };
                for name in ["LeftOwner", "PortalCooldown", "level", "Rustolia.InWater"] {
                    entity.remove(name);
                }
                for (name, value) in shot.save(owner)?.iter() {
                    if !matches!(
                        name.to_string_lossy().as_str(),
                        "level" | "Rustolia.InWater"
                    ) {
                        entity.insert(name.clone(), value.clone());
                    }
                }
                tag.insert("uuid", Tag::String(format_uuid(shot.uuid).into()));
                tag.insert("level", Tag::String(level.world.dimension().id().into()));
                tag.insert("data", Tag::Compound(entity));
                groups.entry(owner).or_default().push(Tag::Compound(tag));
            }
        }
        if groups.is_empty() && self.prior.is_none() {
            return Ok(());
        }
        let mut fields = self.fields.clone();
        if !groups.is_empty() {
            let mut map = Compound::new();
            for (owner, list) in groups {
                map.insert(format_uuid(owner), Tag::List(list));
            }
            fields.insert("Data", Tag::Compound(map));
        }
        let mut next = self.prior.clone().unwrap_or_default();
        next.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
        next.insert("data", Tag::Compound(fields));
        if self.prior.as_ref() != Some(&next) {
            Self::replace(&levels[0].directory, self.prior.as_ref(), &next)?;
            self.prior = Some(next);
        }
        self.originals.retain(|uuid, _| seen.contains(uuid));
        Ok(())
    }
}

#[test]
fn live_pearls_migration_deletes_only_a_successfully_imported_legacy_source() -> io::Result<()> {
    let server = tempfile::tempdir()?;
    let root = server.path().join("world");
    std::fs::create_dir(&root)?;
    let (world, executor) = World::open(&root, TickRate::default())?;
    let mut levels = [Mounted {
        world: Arc::new(world),
        settings: PlaySettings {
            config_root: Some(server.path().to_owned()),
            ..Default::default()
        },
        directory: root.clone(),
    }];
    let context = WorldMigrationContext::new(&root, server.path())?;
    let source = context.old_pearls_path();
    let bad: Compound = [("Data", Tag::Int(1))].into_iter().collect();
    let bytes = crate::nbt::encode_gzip_save(&bad)?;
    std::fs::write(source, &bytes)?;
    let Err(error) = Pearls::open(&levels) else {
        panic!("invalid pearl data was accepted");
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(std::fs::read(source)?, bytes);
    assert!(!context.new_pearls_path().exists());

    let legacy: Compound = [
        ("DataVersion", Tag::Int(crate::chunk::DATA_VERSION)),
        ("source", Tag::String("working directory".into())),
    ]
    .into_iter()
    .collect();
    let bytes = crate::nbt::encode_gzip_save(&legacy)?;
    std::fs::write(source, &bytes)?;
    // Fail the SavedData write after successfully reading and wrapping the source.
    let marker = root.join("rustolia.flat");
    let marker_contents = std::fs::read(&marker)?;
    std::fs::remove_file(&marker)?;
    assert!(Pearls::open(&levels).is_err());
    assert_eq!(std::fs::read(source)?, bytes);
    assert!(!context.new_pearls_path().exists());
    std::fs::write(marker, marker_contents)?;

    let imported = Pearls::open(&levels)?.unwrap();
    assert_eq!(imported.fields.get("source"), legacy.get("source"));
    assert!(!source.try_exists()?);
    let mut expected = legacy.clone();
    PearlsMigration::migrate_pearls_tag(&mut expected);
    assert_eq!(level::read_gzip(context.new_pearls_path())?, expected);

    std::fs::write(source, &bytes)?;
    let destination: Compound = [("source", Tag::String("world data".into()))]
        .into_iter()
        .collect();
    saved::replace_saved_in(&root, "canvas", FILE, &destination, |_| Ok(()))?;
    let imported = Pearls::open(&levels)?.unwrap();
    assert_eq!(imported.fields.get("source"), destination.get("source"));
    let modern = std::fs::read(context.new_pearls_path())?;
    assert!(PearlsMigration::is_modern_pearls_tag(&level::read_gzip(
        context.new_pearls_path()
    )?));
    assert_eq!(Pearls::open(&levels)?.unwrap().fields, imported.fields);
    assert_eq!(std::fs::read(context.new_pearls_path())?, modern);
    assert_eq!(std::fs::read(source)?, bytes);
    levels[0].settings.config_root = Some(context.new_pearls_path().parent().unwrap().to_owned());
    let same = WorldMigrationContext::new(&root, levels[0].settings.config_root.as_ref().unwrap())?;
    assert_eq!(same.old_pearls_path(), same.new_pearls_path());
    saved::replace_saved_in(&root, "canvas", FILE, &destination, |_| Ok(()))?;
    assert_eq!(Pearls::open(&levels)?.unwrap().fields, imported.fields);
    assert_eq!(std::fs::read(same.old_pearls_path())?, modern);
    executor.shutdown().expect("world executor panicked");
    Ok(())
}
