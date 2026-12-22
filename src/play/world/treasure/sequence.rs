//! Each zero-seed loot table and villager trade set draws from its own
//! named sequence shared by all region owners.
use crate::chunk::DATA_VERSION;
use crate::commands::random::SeedOptions;
use crate::level::saved::{data, lab_is_copy, read_saved, write_saved};
use crate::loot::gift::Gift;
use crate::loot::treasure::{
    ChestTable, MapLoot, Template, buried_with_random, city_with_random, dungeon_with_random,
    stronghold_with_random,
};
use crate::nbt::{Compound, Tag};
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::RegistrySnapshot;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const FILE: &str = "random_sequences.dat";

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Stream {
    Archaeology(&'static str),
    Barter,
    PandaSneeze,
    Chest(ChestTable),
    Fishing,
    Gift(&'static str),
    Trial(&'static str),
    Trade(&'static str, i32),
}

impl From<ChestTable> for Stream {
    fn from(table: ChestTable) -> Self {
        // Vault rewards and generated trial chests share the same named
        // sequence when neither supplies an explicit seed.
        if table.key() == crate::loot::trial::vault::NORMAL {
            Self::Trial(crate::loot::trial::vault::NORMAL)
        } else {
            Self::Chest(table)
        }
    }
}

impl Stream {
    fn key(self) -> Cow<'static, str> {
        match self {
            Self::Barter => "minecraft:gameplay/piglin_bartering".into(),
            Self::PandaSneeze => "minecraft:gameplay/panda_sneeze".into(),
            Self::Chest(table) => table.key().into(),
            Self::Fishing => "minecraft:gameplay/fishing".into(),
            Self::Gift(name) => {
                format!("minecraft:gameplay/hero_of_the_village/{name}_gift").into()
            }
            Self::Trial(key) | Self::Archaeology(key) => key.into(),
            Self::Trade(crate::trading::WANDERER, 1) => {
                "minecraft:trade_set/wandering_trader/buying".into()
            }
            Self::Trade(crate::trading::WANDERER, 2) => {
                "minecraft:trade_set/wandering_trader/uncommon".into()
            }
            Self::Trade(crate::trading::WANDERER, 3) => {
                "minecraft:trade_set/wandering_trader/common".into()
            }
            Self::Trade(job, level) => {
                // TradeSets.register prefixes the TradeSet resource key.
                let path = job.strip_prefix("minecraft:").unwrap();
                format!("minecraft:trade_set/{path}/level_{level}").into()
            }
        }
    }
}

type Streams = BTreeMap<Stream, Mutex<XoroshiroRandomSource>>;
type States = BTreeMap<Stream, [u64; 2]>;

fn snapshot(streams: &Streams) -> States {
    streams
        .iter()
        .map(|(&table, rng)| (table, rng.lock().unwrap().state().seed))
        .collect()
}

pub(super) struct Sequence {
    pub(super) loot: OnceLock<Arc<crate::loot::LootTables>>,
    pub(super) barrel_rows: std::sync::OnceLock<u8>,
    local: Arc<Shared>,
    primary: OnceLock<Arc<Shared>>,
    pub(super) anonymous: Mutex<XoroshiroRandomSource>,
    pub(super) enchantments: std::sync::OnceLock<crate::enchanting::LootEnchanting>,
    pub(super) template_enchantments:
        std::sync::OnceLock<crate::loot::treasure::TemplateEnchantments>,
    pub(super) maps: std::sync::OnceLock<super::maps::LootMaps>,
}

// Dimensions have independent map and enchanting contexts, but all mounted
// worlds address one server-owned RandomSequences saved-data object.
pub(super) struct Shared {
    root: Option<PathBuf>,
    seed: i64,
    streams: Streams,
    keys: BTreeMap<String, Stream>,
    locating: Mutex<std::collections::BTreeSet<ChestTable>>,
    checkpoint: Mutex<Checkpoint>,
}

impl std::ops::Deref for Sequence {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        self.primary.get().unwrap_or(&self.local)
    }
}

struct Checkpoint {
    document: Option<Compound>,
    pending: Option<Compound>,
    states: States,
}

fn flag(fields: &Compound, key: &str) -> io::Result<bool> {
    match fields.get(key) {
        None => Ok(true),
        Some(Tag::Byte(value)) => Ok(*value != 0),
        _ => Err(invalid("invalid random sequence flag")),
    }
}

fn sequence_key<'a>(sequences: &Compound, key: &'a str) -> io::Result<&'a str> {
    // Identifier.CODEC accepts the default namespace in all three forms.
    let Some(path) = key.strip_prefix("minecraft:") else {
        return Ok(key);
    };
    let mut names = [key, path, &key["minecraft".len()..]]
        .into_iter()
        .filter(|name| sequences.get(name).is_some());
    let name = names.next().unwrap_or(key);
    if names.next().is_some() {
        return Err(invalid("duplicate loot random sequence"));
    }
    Ok(name)
}

fn restore(
    document: &Compound,
    seed: i64,
    table: impl Into<Stream>,
) -> io::Result<XoroshiroRandomSource> {
    restore_key(document, seed, &table.into().key())
}

fn restore_key(document: &Compound, seed: i64, key: &str) -> io::Result<XoroshiroRandomSource> {
    let fields = data(document)?;
    let defaults = settings(fields)?;
    let Some(Tag::Compound(sequences)) = fields.get("sequences") else {
        return Err(invalid("missing random sequences"));
    };
    let Some(sequence) = sequences.get(sequence_key(sequences, key)?) else {
        return Ok(initial(seed, key, defaults));
    };
    if let Tag::Compound(entry) = sequence
        && let Some(Tag::LongArray(words)) = entry.get("source")
        && let &[lo, hi] = words.as_slice()
    {
        return Ok(XoroshiroRandomSource::from_pair([lo as u64, hi as u64]));
    }
    Err(invalid("invalid loot random sequence"))
}

fn update(sequences: &mut Compound, table: Stream, pair: [u64; 2]) -> io::Result<()> {
    update_key(sequences, &table.key(), pair)
}

fn update_key(sequences: &mut Compound, id: &str, pair: [u64; 2]) -> io::Result<()> {
    let key = sequence_key(sequences, id)?;
    if sequences.get(key).is_none() {
        sequences.insert(key, Tag::Compound(Compound::new()));
    }
    let Some(Tag::Compound(entry)) = sequences.get_mut(key) else {
        return Err(invalid("invalid loot random sequence"));
    };
    entry.insert(
        "source",
        Tag::LongArray(pair.map(|word| word as i64).into()),
    );
    Ok(())
}

fn settings(fields: &Compound) -> io::Result<SeedOptions> {
    let Some(&Tag::Int(salt)) = fields.get("salt") else {
        return Err(invalid("invalid random sequence salt"));
    };
    Ok(SeedOptions {
        salt,
        world: flag(fields, "include_world_seed")?,
        named: flag(fields, "include_sequence_id")?,
    })
}

fn initial(seed: i64, id: &str, options: SeedOptions) -> XoroshiroRandomSource {
    let base = if options.world { seed } else { 0 };
    XoroshiroRandomSource::for_sequence(base ^ i64::from(options.salt), options.named.then_some(id))
}

impl Checkpoint {
    fn edit(&mut self) -> &mut Compound {
        self.pending
            .get_or_insert_with(|| self.document.clone().unwrap_or_else(fresh))
    }

    fn names(&self, streams: &Streams) -> std::collections::BTreeSet<String> {
        let mut keys = std::collections::BTreeSet::new();
        if let Some(document) = self.pending.as_ref().or(self.document.as_ref())
            && let Ok(fields) = data(document)
            && let Some(Tag::Compound(entries)) = fields.get("sequences")
        {
            for (key, _) in entries.iter() {
                if let Some(name) = crate::commands::stopwatch_id(&key.to_string_lossy()) {
                    keys.insert(name);
                }
            }
        }
        for (&table, random) in streams {
            if self.states[&table] != random.lock().unwrap().state().seed {
                keys.insert(table.key().into_owned());
            }
        }
        keys
    }
}

fn mutable_data(document: &mut Compound) -> io::Result<&mut Compound> {
    let Some(Tag::Compound(fields)) = document.get_mut("data") else {
        return Err(invalid("invalid random sequence data"));
    };
    Ok(fields)
}

fn entries(fields: &mut Compound) -> io::Result<&mut Compound> {
    let Some(Tag::Compound(entries)) = fields.get_mut("sequences") else {
        return Err(invalid("missing random sequences"));
    };
    Ok(entries)
}

impl Sequence {
    pub(super) fn names(&self) -> Vec<String> {
        self.checkpoint
            .lock()
            .unwrap()
            .names(&self.streams)
            .into_iter()
            .collect()
    }

    // Lock order for stream edits is checkpoint, reservation set, stream.
    // Structure searches may run plugin callbacks with a roll in progress.
    pub(super) fn draw(&self, id: &str, min: i32, max: i32) -> io::Result<i32> {
        self.by_key(id, |rng| Ok(rng.next_int_inclusive(min, max)))
    }

    // Entity and block loot tables use the same saved sequence as /random.
    // Roll against a private copy, advancing only on a representable result.
    pub(super) fn by_key<T>(
        &self,
        id: &str,
        roll: impl FnOnce(&mut XoroshiroRandomSource) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.root.is_none() {
            return Err(invalid("cannot edit a copied world's random sequences"));
        }
        if let Some(&table) = self.keys.get(id) {
            let locating = self.locating.lock().unwrap();
            if matches!(table,Stream::Chest(t) if locating.contains(&t)) {
                return Err(invalid("loot map sequence unavailable"));
            }
            return self.with_random(table, roll);
        }
        let mut checkpoint = self.checkpoint.lock().unwrap();
        let document = checkpoint.edit();
        let mut random = restore_key(document, self.seed, id)?;
        let value = roll(&mut random)?;
        update_key(entries(mutable_data(document)?)?, id, random.state().seed)?;
        Ok(value)
    }

    pub(super) fn reset(
        &self,
        seed: i64,
        id: Option<&str>,
        options: Option<SeedOptions>,
    ) -> io::Result<i32> {
        if self.root.is_none() {
            return Err(invalid("cannot edit a copied world's random sequences"));
        }
        let mut checkpoint = self.checkpoint.lock().unwrap();
        let locating = self.locating.lock().unwrap();
        if let Some(id) = id {
            let table = self.keys.get(id).copied();
            if matches!(table,Some(Stream::Chest(t)) if locating.contains(&t)) {
                return Err(invalid("loot map sequence unavailable"));
            }
            let fields = mutable_data(checkpoint.edit())?;
            let random = initial(seed, id, options.unwrap_or(settings(fields)?));
            let pair = random.state().seed;
            update_key(entries(fields)?, id, pair)?;
            if let Some(table) = table {
                *self.streams[&table].lock().unwrap() = random;
                checkpoint.states.insert(table, pair);
            }
            return Ok(1);
        }
        if !locating.is_empty() {
            return Err(invalid("loot map sequence unavailable"));
        }
        let count = checkpoint.names(&self.streams).len() as i32;
        let fields = mutable_data(checkpoint.edit())?;
        if let Some(opt) = options {
            fields.insert("salt", Tag::Int(opt.salt));
            fields.insert("include_world_seed", Tag::Byte(opt.world as i8));
            fields.insert("include_sequence_id", Tag::Byte(opt.named as i8));
        }
        let defaults = settings(fields)?;
        fields.insert("sequences", Tag::Compound(Compound::new()));
        for (&table, stream) in &self.streams {
            let random = initial(self.seed, &table.key(), defaults);
            checkpoint.states.insert(table, random.state().seed);
            *stream.lock().unwrap() = random;
        }
        Ok(count)
    }
}

fn fresh() -> Compound {
    let mut fields = Compound::new();
    fields.insert("salt", Tag::Int(0));
    fields.insert("sequences", Tag::Compound(Compound::new()));
    let mut root = Compound::new();
    root.insert("DataVersion", Tag::Int(DATA_VERSION));
    root.insert("data", Tag::Compound(fields));
    root
}

impl Sequence {
    pub(super) fn load(root: &Path, seed: i64, copied: bool) -> io::Result<Self> {
        let (root, document) = if copied {
            (None, None)
        } else {
            if lab_is_copy(root)? {
                return Err(invalid("cannot edit a copied world's random sequences"));
            }
            let root = root.canonicalize()?;
            let document = read_saved(&root, FILE)?;
            (Some(root), document)
        };
        let stream = |table: Stream| match &document {
            Some(document) => restore(document, seed, table),
            None => Ok(XoroshiroRandomSource::for_sequence(
                seed,
                Some(&table.key()),
            )),
        };
        let trades = crate::mobs::Villager::JOBS
            .into_iter()
            .filter(|job| !matches!(*job, "minecraft:none" | "minecraft:nitwit"))
            .flat_map(|job| (1..=5).map(move |level| Stream::Trade(job, level)));
        let streams = ChestTable::all()
            .filter(|table| table.key() != crate::loot::trial::vault::NORMAL)
            .map(Stream::Chest)
            .chain([Stream::Barter, Stream::Fishing, Stream::PandaSneeze])
            .chain(crate::loot::archaeology::TABLES.map(Stream::Archaeology))
            .chain(Gift::all().map(|gift| Stream::Gift(gift.0)))
            .chain([Stream::Trial(super::OMINOUS_ITEMS)])
            .chain(super::TRIAL_EQUIPMENT.map(Stream::Trial))
            .chain(
                [false, true]
                    .map(|ominous| Stream::Trial(crate::loot::trial::vault::table(ominous))),
            )
            .chain(
                crate::loot::trial::SPAWNER_TABLES
                    .into_iter()
                    .map(Stream::Trial),
            )
            .chain(trades)
            .chain((1..=3).map(|group| Stream::Trade(crate::trading::WANDERER, group)))
            .map(|table| Ok((table, Mutex::new(stream(table)?))))
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        let checkpoint = Checkpoint {
            pending: None,
            document,
            states: snapshot(&streams),
        };
        let keys = streams
            .keys()
            .map(|&table| (table.key().into_owned(), table))
            .collect();
        Ok(Self {
            local: Arc::new(Shared {
                root,
                seed,
                streams,
                keys,
                locating: Mutex::default(),
                checkpoint: Mutex::new(checkpoint),
            }),
            anonymous: Mutex::new(super::super::reward_random()?),
            primary: OnceLock::new(),
            enchantments: std::sync::OnceLock::new(),
            loot: OnceLock::new(),
            barrel_rows: std::sync::OnceLock::new(),
            template_enchantments: std::sync::OnceLock::new(),
            maps: std::sync::OnceLock::new(),
        })
    }

    pub(super) fn template(
        &self,
        table: Template,
        pos: [i32; 3],
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        self.with_maps(table, pos, |maps| {
            table.roll(
                random,
                registry,
                self.template_enchantments.get(),
                self.enchantments.get(),
                self.barrel_rows.get().copied().unwrap_or(3),
                maps,
            )
        })
    }

    fn with_maps<T>(
        &self,
        table: Template,
        pos: [i32; 3],
        roll: impl FnOnce(MapLoot<'_>) -> io::Result<T>,
    ) -> io::Result<T> {
        let maps = self.maps.get();
        let biome = if ChestTable::Template(table).key()
            == "minecraft:chests/abandoned_camp_common_chest"
        {
            maps.map(|maps| maps.biome(pos)).transpose()?
        } else {
            None
        };
        roll(MapLoot {
            biome: biome.as_deref(),
            locate: &mut |reward| maps.map_or(Ok(None), |maps| maps.roll(pos, reward)),
        })
    }

    /// LootTable.getRandomItems stops before LootTable.fill shuffles and
    /// splits stacks. In particular /loot must not consume any shuffle draws.
    pub(super) fn command_items(
        &self,
        table: ChestTable,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Item>> {
        self.for_chest(table, |rng| self.items(table, pos, registry, rng))
    }

    pub(super) fn items(
        &self,
        table: ChestTable,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
        rng: &mut impl RandomSource,
    ) -> io::Result<Vec<Item>> {
        use crate::loot::treasure::*;
        match table {
            ChestTable::Template(t) => self.with_maps(t, pos, |maps| {
                t.items(
                    rng,
                    registry,
                    self.template_enchantments.get(),
                    self.enchantments.get(),
                    maps,
                )
            }),
            ChestTable::JungleDispenser => jungle_dispenser_items(rng),
            ChestTable::Buried => buried_items(rng),
            ChestTable::Dungeon => dungeon_items(rng, registry),
            ChestTable::EndCity => city_items(rng, registry, self.enchantments.get()),
            _ => stronghold_items(table, rng, registry, self.enchantments.get()),
        }
    }

    pub(super) fn roll_at(
        &self,
        table: ChestTable,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        if let ChestTable::Template(template) = table
            && template.has_map()
            && self.maps.get().is_some()
        {
            return self.for_chest(table, |rng| self.template(template, pos, rng, registry));
        }
        self.roll(table, registry)
    }

    pub(super) fn for_chest<T>(
        &self,
        table: ChestTable,
        roll: impl FnOnce(&mut XoroshiroRandomSource) -> io::Result<T>,
    ) -> io::Result<T> {
        if let ChestTable::Template(template) = table
            && template.has_map()
            && self.maps.get().is_some()
        {
            // A zero-seed map chest consumes a named sequence. Reserve that
            // stream only, releasing both locks before StructuresLocateEvent.
            // Another owner cannot advance it under the pending roll.
            if self.root.is_none() || !self.locating.lock().unwrap().insert(table) {
                return Err(invalid("loot map sequence unavailable"));
            }
            let stream = &self.streams[&Stream::Chest(table)];
            let mut attempt = stream.lock().unwrap().clone();
            let result = roll(&mut attempt);
            if result.is_ok() {
                *stream.lock().unwrap() = attempt;
            }
            self.locating.lock().unwrap().remove(&table);
            return result;
        }
        self.with_random(table, roll)
    }

    fn roll(
        &self,
        table: ChestTable,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Option<Item>>> {
        self.with_random(table, |random| match table {
            ChestTable::Template(table) => table.roll(
                random,
                registry,
                self.template_enchantments.get(),
                self.enchantments.get(),
                self.barrel_rows.get().copied().unwrap_or(3),
                MapLoot {
                    biome: None,
                    locate: &mut |_| Ok(None),
                },
            ),
            ChestTable::Buried => buried_with_random(random),
            ChestTable::Dungeon => dungeon_with_random(random, registry),
            ChestTable::JungleDispenser => crate::loot::treasure::jungle_dispenser(random),
            ChestTable::EndCity => city_with_random(random, registry, self.enchantments.get()),
            ChestTable::StrongholdCorridor
            | ChestTable::StrongholdCrossing
            | ChestTable::StrongholdLibrary => {
                stronghold_with_random(table, random, registry, self.enchantments.get())
            }
        })
    }

    pub(super) fn panda_sneeze(&self) -> io::Result<bool> {
        self.with_random(Stream::PandaSneeze, |rng| Ok(rng.next_bounded(700) == 0))
    }

    pub(super) fn piglin_barter(&self, registry: &RegistrySnapshot) -> io::Result<Vec<Item>> {
        self.with_random(Stream::Barter, |rng| {
            crate::loot::piglin_barter(rng, registry)
        })
    }

    pub(super) fn fish(&self, context: crate::loot::fishing::Context<'_>) -> io::Result<Vec<Item>> {
        self.with_random(Stream::Fishing, |random| {
            crate::loot::fishing::roll(random, context)
        })
    }

    pub(super) fn archaeology(
        &self,
        table: &'static str,
        registry: &RegistrySnapshot,
    ) -> io::Result<Item> {
        self.with_random(Stream::Archaeology(table), |rng| {
            crate::loot::archaeology::roll(rng, table, registry)
        })
    }

    pub(super) fn gift(&self, gift: Gift, registry: &RegistrySnapshot) -> io::Result<Vec<Item>> {
        self.with_random(Stream::Gift(gift.0), |random| gift.roll(random, registry))
    }

    pub(super) fn trial<T>(
        &self,
        key: &'static str,
        draw: impl FnOnce(&mut XoroshiroRandomSource) -> io::Result<T>,
    ) -> io::Result<T> {
        self.with_random(Stream::Trial(key), draw)
    }

    fn with_random<T>(
        &self,
        table: impl Into<Stream>,
        roll: impl FnOnce(&mut XoroshiroRandomSource) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.root.is_none() {
            return Err(invalid("cannot roll copied world loot"));
        }
        let mut stream = self.streams[&table.into()].lock().unwrap();
        let mut attempt = stream.clone();
        let items = roll(&mut attempt)?;
        *stream = attempt;
        Ok(items)
    }

    pub(super) fn share(&self, primary: &Self) {
        self.primary
            .set(primary.local.clone())
            .unwrap_or_else(|_| unreachable!("dimension already mounted"));
    }

    pub(super) fn save(&self) -> io::Result<()> {
        if self.primary.get().is_some() {
            return Ok(());
        }
        let Some(root) = self.root.as_deref() else {
            return Ok(());
        };
        // Serialize saves, releasing the region-facing locks before any I/O.
        // Rolls during publication leave a different pair for the next save.
        let mut checkpoint = self.checkpoint.lock().unwrap();
        let states = snapshot(&self.streams);
        if checkpoint.pending.is_none() && states == checkpoint.states {
            return Ok(());
        }
        if lab_is_copy(root)? {
            return Err(invalid("cannot edit a copied world's random sequences"));
        }
        let current = read_saved(root, FILE)?;
        if current != checkpoint.document {
            return Err(invalid("random sequences changed outside the server"));
        }
        let mut document = checkpoint.pending.clone().or(current).unwrap_or_else(fresh);
        let Some(Tag::Compound(fields)) = document.get_mut("data") else {
            return Err(invalid("invalid random sequence data"));
        };
        let Some(Tag::Compound(sequences)) = fields.get_mut("sequences") else {
            return Err(invalid("missing random sequences"));
        };
        for (&table, &pair) in &states {
            // A missing stream is only materialized once its RNG advances.
            if pair != checkpoint.states[&table] {
                update(sequences, table, pair)?;
            }
        }
        write_saved(root, FILE, &document)?;
        checkpoint.document = Some(document);
        checkpoint.pending = None;
        checkpoint.states = states;
        Ok(())
    }
}

#[test]
fn treasure_sequence_resumes_after_restart_and_skips_copied_worlds() -> io::Result<()> {
    use ChestTable::{Buried, Dungeon};
    use std::fs;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let seed = -630_752_490_597_695_719;
    fs::write(root.join("rustolia.terrain"), crate::generation::MARKER)?;
    let stream = Sequence::load(root, seed, false)?;
    let failed: io::Result<()> = stream.with_random(Dungeon, |random| {
        random.next_long();
        Err(invalid("failed roll"))
    });
    assert!(failed.is_err());
    stream.save()?;
    assert!(read_saved(root, FILE)?.is_none());

    let mut document = fresh();
    document.insert("test:extra", Tag::Long(77));
    let Some(Tag::Compound(fields)) = document.get_mut("data") else {
        unreachable!()
    };
    let mut other = Compound::new();
    other.insert("source", Tag::LongArray(vec![-10, 20]));
    let mut sequences = Compound::new();
    sequences.insert("test:other", Tag::Compound(other));
    fields.insert("sequences", Tag::Compound(sequences));
    write_saved(root, FILE, &document)?;

    let mut buried = XoroshiroRandomSource::for_sequence(seed, Some(Buried.key()));
    let mut dungeon = XoroshiroRandomSource::for_sequence(seed, Some(Dungeon.key()));
    for (i, table) in [Buried, Dungeon, Buried, Dungeon].into_iter().enumerate() {
        let stream = Sequence::load(root, seed, false)?;
        match table {
            Buried => assert_eq!(
                stream.with_random(Buried, buried_with_random)?,
                buried_with_random(&mut buried)?
            ),
            Dungeon => assert_eq!(
                stream.with_random(Dungeon, |random| Ok(random.next_long()))?,
                dungeon.next_long()
            ),
            _ => unreachable!("unexpected restart fixture: {table:?}"),
        }
        stream.save()?;
        let mut saved = read_saved(root, FILE)?.unwrap();
        assert_eq!(restore(&saved, seed, Buried)?.state(), buried.state());
        assert_eq!(restore(&saved, seed, Dungeon)?.state(), dungeon.state());
        let Some(Tag::Compound(fields)) = saved.get_mut("data") else {
            unreachable!()
        };
        let Some(Tag::Compound(sequences)) = fields.get_mut("sequences") else {
            unreachable!()
        };
        assert!(sequences.remove(Buried.key()).is_some());
        assert_eq!(sequences.remove(Dungeon.key()).is_some(), i > 0);
        assert_eq!(saved, document);
    }

    fs::write(root.join("rustolia.copy"), crate::level::COPY_MARKER)?;
    let path = root.join("data/minecraft").join(FILE);
    fs::write(&path, b"opaque copied data")?;
    let copied = Sequence::load(root, seed, true)?;
    for table in [Buried, Dungeon] {
        assert!(copied.with_random(table, |_| Ok(())).is_err());
    }
    copied.save()?;
    assert_eq!(fs::read(path)?, b"opaque copied data");
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn treasure_rolls_preserve_sequence_aliases_and_entry_fields() -> io::Result<()> {
    use ChestTable::{Buried, Dungeon};
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::write(root.join("rustolia.terrain"), crate::generation::MARKER)?;
    let mut document = fresh();
    let Some(Tag::Compound(fields)) = document.get_mut("data") else {
        unreachable!()
    };
    fields.insert("salt", Tag::Int(-7));
    fields.insert("include_world_seed", Tag::Byte(0));
    let Some(Tag::Compound(sequences)) = fields.get_mut("sequences") else {
        unreachable!()
    };
    let mut entry = Compound::new();
    entry.insert("source", Tag::LongArray(vec![1, 2]));
    entry.insert("test:extra", Tag::Int(42));
    let alias = ":chests/simple_dungeon";
    sequences.insert(alias, Tag::Compound(entry));
    write_saved(root, FILE, &document)?;

    let mut buried = XoroshiroRandomSource::for_sequence(-7, Some(Buried.key()));
    let mut dungeon = XoroshiroRandomSource::from_pair([1, 2]);
    for _ in 0..2 {
        let stream = Sequence::load(root, 18, false)?;
        assert_eq!(
            stream.roll(Dungeon, &registry)?,
            dungeon_with_random(&mut dungeon, &registry)?
        );
        assert_eq!(
            stream.roll(Buried, &registry)?,
            buried_with_random(&mut buried)?
        );
        stream.save()?;
        let saved = read_saved(root, FILE)?.unwrap();
        let Some(Tag::Compound(sequences)) = data(&saved)?.get("sequences") else {
            unreachable!()
        };
        assert_eq!(sequences.len(), 2);
        let Some(Tag::Compound(entry)) = sequences.get(alias) else {
            unreachable!()
        };
        assert_eq!(entry.get("test:extra"), Some(&Tag::Int(42)));
        assert_eq!(restore(&saved, 18, Dungeon)?.state(), dungeon.state());
        assert_eq!(restore(&saved, 18, Buried)?.state(), buried.state());
    }
    Ok(())
}
