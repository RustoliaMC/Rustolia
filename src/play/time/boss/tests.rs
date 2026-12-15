use super::*;
use crate::level::saved::{data, read_saved, write_saved};
use crate::nbt::Compound;

const FILE: &str = "custom_boss_events.dat";
const PLAYER: Uuid = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn open() -> io::Result<(tempfile::TempDir, BossEvents)> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let events = BossEvents::open_disposable(dir.path())?;
    Ok((dir, events))
}

#[test]
fn packed_defaults_opaque_names_and_offline_assignments() -> io::Result<()> {
    let (dir, fresh) = open()?;
    fresh.save()?;
    let mut root = read_saved(dir.path(), FILE)?.unwrap();
    assert!(data(&root)?.is_empty());
    let name = Tag::String("Race".into());
    let opaque = Tag::Compound(
        [(
            "Name",
            Tag::Compound([("translate", name.clone())].into_iter().collect()),
        )]
        .into_iter()
        .collect(),
    );
    let hidden = Tag::Compound(
        [("Name", name.clone()), ("PlayBossMusic", Tag::Byte(1))]
            .into_iter()
            .collect(),
    );
    root.insert(
        "data",
        Tag::Compound(
            [
                ("test:custom", opaque.clone()),
                ("test:hidden", hidden.clone()),
            ]
            .into_iter()
            .collect(),
        ),
    );
    write_saved(dir.path(), FILE, &root)?;

    let events = BossEvents::open_disposable(dir.path())?;
    assert!(events.add("test:custom", name.clone())?.is_none());
    let old = events.get("test:hidden").unwrap();
    assert!(old.music && !old.visible);
    let created = events.add("race", name.clone())?.unwrap();
    assert!(created.visible);
    assert_eq!(events.set("race", Change::Max(100))?, None);
    events.set("race", Change::Players([PLAYER].into()))?;
    events.save()?;
    let root = read_saved(dir.path(), FILE)?.unwrap();
    let entries = data(&root)?;
    assert_eq!(entries.get("test:custom"), Some(&opaque));
    assert_eq!(entries.get("test:hidden"), Some(&hidden));
    let packed: Compound = [
        ("Name", name),
        ("Visible", Tag::Byte(1)),
        (
            "Players",
            Tag::List(vec![Tag::IntArray(vec![
                0x00010203, 0x04050607, 0x08090a0b, 0x0c0d0e0f,
            ])]),
        ),
    ]
    .into_iter()
    .collect();
    assert_eq!(entries.get("minecraft:race"), Some(&Tag::Compound(packed)));

    let restored = BossEvents::open_disposable(dir.path())?;
    assert_ne!(restored.get("race").unwrap().uuid, created.uuid);
    assert_eq!(restored.get("race").unwrap().players, [PLAYER].into());
    assert!(
        restored
            .set("race", Change::Players(BTreeSet::new()))?
            .is_some()
    );
    restored.save()?;
    assert!(
        BossEvents::open_disposable(dir.path())?
            .get("race")
            .unwrap()
            .players
            .is_empty()
    );
    Ok(())
}

#[test]
fn journal_replays_visibility_and_recovers_lag() -> io::Result<()> {
    let (_dir, events) = open()?;
    let mut cursor = Cursor::default();
    let poll = |cursor: &mut Cursor, player| -> io::Result<Vec<u8>> {
        let mut operations = Vec::new();
        events.sync(cursor, player, |_, body| {
            operations.push(body[16]);
            Ok(())
        })?;
        Ok(operations)
    };
    assert!(poll(&mut cursor, PLAYER)?.is_empty());
    events.add("race", Tag::String("Race".into()))?;
    events.set("race", Change::Players([PLAYER].into()))?;
    events.set("race", Change::Value(150))?;
    events.set("race", Change::Value(151))?;
    events.set("race", Change::Visible(false))?;
    events.set("race", Change::Visible(true))?;
    // Both over-max values have the same clamped progress.
    assert_eq!(poll(&mut cursor, PLAYER)?, [0, 2, 1, 0]);
    assert_eq!(poll(&mut Cursor::default(), PLAYER)?, [0]);
    assert!(poll(&mut Cursor::default(), [0; 16])?.is_empty());
    events.remove("race").unwrap();
    for i in 0..=HISTORY {
        events.add(&i.to_string(), Tag::String("other".into()))?;
    }
    assert_eq!(poll(&mut cursor, PLAYER)?, [1]);
    assert!(poll(&mut cursor, PLAYER)?.is_empty());
    Ok(())
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn boss_autosave_manual_and_shutdown() -> io::Result<()> {
    use crate::config::Autosave;
    use crate::play::LocalServer;
    use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let dir = tempfile::tempdir()?;
    let host = LocalServer::start(dir.path(), 0, registry)?;
    let events = host.time.bosses();
    events.add("race", Tag::String("Race".into()))?;
    let disabled = Autosave {
        autosave_custom_boss_events: false,
        ..Default::default()
    };
    host.autosave(&disabled)?;
    assert!(read_saved(dir.path(), FILE)?.is_none());
    host.save_all(true)?;
    let value = || -> io::Result<Option<i32>> {
        Ok(BossEvents::open_disposable(dir.path())?
            .get("race")
            .map(|b| b.value))
    };
    assert_eq!(value()?, Some(0));
    events.set("race", Change::Value(12))?;
    host.autosave(&Autosave::default())?;
    assert_eq!(value()?, Some(12));
    events.remove("race").unwrap();
    host.autosave(&disabled)?;
    assert_eq!(value()?, Some(12));
    host.shutdown()?;
    assert_eq!(value()?, None);
    Ok(())
}
