use super::ChestTable;
use crate::nbt::Tag;
use crate::player_data::Item;
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::OnceLock;

#[derive(Default)]
struct Coverage {
    kinds: HashSet<String>,
    books: HashMap<String, HashSet<u8>>,
}

fn check_slots(
    chest: Vec<Option<Item>>,
    mut fields: std::str::Split<'_, char>,
    label: &str,
    coverage: &mut Coverage,
) {
    assert_eq!(chest.len(), 27);
    for (slot, stack) in chest.into_iter().enumerate() {
        let actual = match stack {
            None => "-".to_owned(),
            Some(item) => {
                let mut value = format!("{}={}", item.id, item.count);
                if let Some(name) = item.potion() {
                    assert_eq!(item.components().len(), 1);
                    value.push('@');
                    value.push_str(&name);
                } else if let Some(Tag::Compound(stored)) =
                    item.components().get(crate::enchantments::STORED)
                {
                    assert!(crate::menu::supported(&item));
                    assert_eq!(item.components().len(), 1);
                    assert_eq!(stored.len(), 1);
                    let name = stored.iter().next().unwrap().0.to_string_lossy();
                    let level = item.stored_enchantment(&name);
                    value.push_str(&format!("@{name}={level}"));
                    coverage.books.entry(name).or_default().insert(level);
                } else {
                    assert!(!item.has_components(), "{label} slot {slot}");
                }
                coverage.kinds.insert(item.id);
                value
            }
        };
        assert_eq!(actual, fields.next().unwrap(), "{label} slot {slot}");
    }
    assert_eq!(fields.next(), None, "too many slots for {label}");
}

fn java_trace() -> String {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("treasure.tsv");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/loot/treasure.gradle",
            ":canvas-server:rustoliaTreasure",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(trace).unwrap()
}

fn compare(
    table: ChestTable,
    count: usize,
    seeded: impl Fn(i64) -> io::Result<Vec<Option<Item>>>,
    unseeded: impl Fn(&mut XoroshiroRandomSource) -> io::Result<Vec<Option<Item>>>,
) -> Coverage {
    static TRACE: OnceLock<String> = OnceLock::new();
    let key = table.key();
    let mut rows = TRACE
        .get_or_init(java_trace)
        .lines()
        .filter_map(|row| row.strip_prefix(key)?.strip_prefix('\t'));
    let mut seeds = HashSet::new();
    let mut coverage = Coverage::default();
    for row in rows.by_ref().take(count) {
        let mut fields = row.split('\t');
        let seed = fields.next().unwrap().parse::<i64>().unwrap();
        assert!(seed != 0 && seeds.insert(seed), "unexpected seed {seed}");
        let chest = seeded(seed).unwrap();
        check_slots(chest, fields, &format!("{key} seed {seed}"), &mut coverage);
    }
    assert_eq!(seeds.len(), count);
    for seed in [i64::MIN, i64::MAX, -630_752_490_597_695_719] {
        assert!(seeds.contains(&seed), "missing seed {seed}");
    }

    let mut worlds = HashMap::new();
    for row in rows {
        let mut fields = row.split('\t');
        assert_eq!(fields.next(), Some("0"));
        let seed = fields.next().unwrap().parse::<i64>().unwrap();
        let roll = fields.next().unwrap().parse::<usize>().unwrap();
        let state = [(); 2].map(|_| fields.next().unwrap().parse::<i64>().unwrap() as u64);
        let (random, count) = worlds
            .entry(seed)
            .or_insert_with(|| (XoroshiroRandomSource::for_sequence(seed, Some(key)), 0));
        let label = format!("{key} world {seed} zero-seed roll {roll}");
        assert_eq!(roll, *count, "{label}");
        let chest = unseeded(random).unwrap();
        assert_eq!(random.state().seed, state, "{label} sequence state");
        check_slots(chest, fields, &label, &mut Coverage::default());
        *count += 1;
    }
    assert_eq!(worlds.len(), 8);
    assert!(worlds.values().all(|(_, count)| *count == 3));
    for seed in [0, i64::MIN, i64::MAX, -630_752_490_597_695_719] {
        assert!(worlds.contains_key(&seed), "missing world {seed}");
    }
    coverage
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn buried_treasure_slots_match_canvas() {
    let coverage = compare(
        ChestTable::Buried,
        128,
        super::buried,
        super::buried_with_random,
    );
    assert_eq!(coverage.kinds.len(), 17);
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn simple_dungeon_slots_match_canvas() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let coverage = compare(
        ChestTable::Dungeon,
        8192,
        |seed| super::dungeon(seed, &registry),
        |random| super::dungeon_with_random(random, &registry),
    );
    assert_eq!(coverage.kinds.len(), 26);
    // All on_random_loot enchantments and every eligible level appear
    // in the nonzero seeds alone.
    assert_eq!(coverage.books.len(), 40);
    assert_eq!(
        coverage.books.values().map(HashSet::len).sum::<usize>(),
        119
    );
}
