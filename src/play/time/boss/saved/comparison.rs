use super::*;
use std::fs;

const TRIAL: &str = "test:race/night";
const FIRST: Uuid = 0x00112233_44556677_8899aabb_ccddeeff_u128.to_be_bytes();
const SECOND: Uuid = 0xffeeddcc_bbaa9988_77665544_33221100_u128.to_be_bytes();

// Compound equality already ignores key order. Only UUIDUtil.CODEC_SET
// permits reordering a list. Keep duplicates and all other fields visible.
fn canonical(root: &Path) -> io::Result<Compound> {
    let mut value = read_saved(root, FILE)?.unwrap();
    let Some(Tag::Compound(entries)) = value.get_mut("data") else {
        panic!("missing events")
    };
    for id in [TRIAL, "minecraft:dawn"] {
        if let Some(Tag::Compound(bar)) = entries.get_mut(id)
            && let Some(Tag::List(players)) = bar.get_mut("Players")
        {
            players.sort_unstable_by(|a, b| match (a, b) {
                (Tag::IntArray(a), Tag::IntArray(b)) => a.cmp(b),
                _ => panic!("invalid UUID list"),
            });
        }
    }
    Ok(value)
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn copied_boss_events_match_packed_saved_data_before_and_after_edits() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let output = std::process::Command::new("./gradlew")
        .args([
            "--offline",
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/bossbar/saved.gradle",
            ":canvas-server:rustoliaBossSaved",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let source = path.join("world");
    crate::play::world::tests::java_world(&source);
    let copy = path.join("copy");
    let inner = crate::level::copy_world(&source, &copy)?;
    let file = Path::new("data/minecraft").join(FILE);
    let original = fs::read(source.join(&file))?;
    let events = BossEvents::open_disposable(&copy)?;
    let trial = events.get(TRIAL).unwrap();
    assert!(trial.visible && trial.music && trial.fog && trial.darken);
    assert_eq!(trial.players, BTreeSet::from([FIRST, SECOND]));
    assert!(trial.view(FIRST).is_some() && trial.view([0; 16]).is_none());
    let dawn = events.get("dawn").unwrap();
    assert_eq!(dawn.players, BTreeSet::from([FIRST]));
    assert!(!dawn.visible && dawn.view(FIRST).is_none());
    assert!(events.get("test:opaque").is_none());
    events.save()?;
    assert_eq!(canonical(&copy)?, canonical(&source)?);

    for change in [
        Change::Players(BTreeSet::new()),
        Change::Value(150),
        Change::Max(60),
        Change::Color(Color::Red),
        Change::Overlay(Overlay::Notched12),
    ] {
        assert!(events.set(TRIAL, change)?.is_some());
    }
    assert!(events.set("dawn", Change::Visible(true))?.is_some());
    assert!(
        events
            .add("fresh", Tag::String("New".into()))?
            .unwrap()
            .visible
    );
    events.save()?;
    assert_eq!(canonical(&copy)?, canonical(&path.join("edited"))?);
    let loaded = BossEvents::open_disposable(&copy)?;
    assert!(loaded.get(TRIAL).unwrap().players.is_empty());
    assert!(loaded.get("dawn").unwrap().view(FIRST).is_some());
    assert_eq!(fs::read(inner.join(&file))?, original);
    assert_eq!(fs::read(source.join(&file))?, original);
    Ok(())
}
