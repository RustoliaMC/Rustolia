//! CustomBossEvents.TYPE is global SavedData. Its data compound is the
//! identifier map itself, with CustomBossEvent.Packed values.
use super::*;
use crate::chunk::DATA_VERSION;
use crate::level::saved::{data, lab_is_copy, read_saved, write_saved};
use crate::level::{LevelSave, LevelSource};
use crate::nbt::Compound;
use std::path::{Path, PathBuf};

const FILE: &str = "custom_boss_events.dat";

pub(super) struct Source {
    directory: PathBuf,
    template: Compound,
    pub(super) reserved: BTreeSet<String>,
}

fn unpack(id: &str, tag: &Tag, uuid: Uuid) -> Option<BossBar> {
    let Tag::Compound(fields) = tag else {
        return None;
    };
    // Leave extensions and unrecognized components untouched. Never forward
    // arbitrary saved text events to a client.
    let mut bar = BossBar {
        id: id.into(),
        uuid,
        name: label(fields.get("Name")?).ok()?,
        // Packed defaults to hidden even though new ServerBossEvents are visible.
        visible: false,
        value: 0,
        max: 100,
        color: Color::White,
        overlay: Overlay::Progress,
        darken: false,
        music: false,
        fog: false,
        players: BTreeSet::new(),
    };
    for (key, value) in fields.iter() {
        match (key.to_string_lossy().as_str(), value) {
            ("Name", _) => {}
            ("Visible", Tag::Byte(b @ (0 | 1))) => bar.visible = *b != 0,
            ("Value", Tag::Int(n)) => bar.value = *n,
            ("Max", Tag::Int(n)) if *n > 0 => bar.max = *n,
            ("Color", Tag::String(color)) => {
                bar.color = Color::from_name(&color.to_string_lossy())?
            }
            ("Overlay", Tag::String(overlay)) => {
                bar.overlay = Overlay::from_name(&overlay.to_string_lossy())?
            }
            ("DarkenScreen", Tag::Byte(b @ (0 | 1))) => bar.darken = *b != 0,
            ("PlayBossMusic", Tag::Byte(b @ (0 | 1))) => bar.music = *b != 0,
            ("CreateWorldFog", Tag::Byte(b @ (0 | 1))) => bar.fog = *b != 0,
            ("Players", Tag::List(players)) => {
                for player in players {
                    let Tag::IntArray(words) = player else {
                        return None;
                    };
                    let words: [i32; 4] = words.as_slice().try_into().ok()?;
                    bar.players
                        .insert(words.map(i32::to_be_bytes).as_flattened().try_into().ok()?);
                }
            }
            _ => return None,
        }
    }
    Some(bar)
}

fn pack(bar: &BossBar) -> Tag {
    let mut fields = Compound::new();
    fields.insert("Name", bar.name.clone());
    for (key, flag) in [
        ("Visible", bar.visible),
        ("DarkenScreen", bar.darken),
        ("PlayBossMusic", bar.music),
        ("CreateWorldFog", bar.fog),
    ] {
        if flag {
            fields.insert(key, Tag::Byte(1));
        }
    }
    if bar.value != 0 {
        fields.insert("Value", Tag::Int(bar.value));
    }
    if bar.max != 100 {
        fields.insert("Max", Tag::Int(bar.max));
    }
    if bar.color != Color::White {
        fields.insert("Color", Tag::String(bar.color.name().into()));
    }
    if bar.overlay != Overlay::Progress {
        fields.insert("Overlay", Tag::String(bar.overlay.name().into()));
    }
    if !bar.players.is_empty() {
        let players = bar
            .players
            .iter()
            .map(|player| {
                Tag::IntArray(
                    player
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(i32::from_be_bytes)
                        .collect(),
                )
            })
            .collect();
        fields.insert("Players", Tag::List(players));
    }
    Tag::Compound(fields)
}

impl BossEvents {
    /// The host holds the disposable world's session lock. A copied world
    /// supplies the initial global data only. Writes target the outer save.
    pub fn open_disposable(root: &Path) -> io::Result<Self> {
        let copy = lab_is_copy(root)?;
        let directory = root.canonicalize()?;
        let mut saved = read_saved(&directory, FILE)?;
        if saved.is_none() && copy {
            let world = directory.join("world");
            let level = LevelSave::inspect(&world)?;
            level.metadata.require_current()?;
            if level.source != LevelSource::Primary {
                return Err(invalid(
                    "missing primary level metadata for boss event import",
                ));
            }
            saved = read_saved(&world, FILE)?;
        }
        // SavedDataStorage.computeIfAbsent creates a dirty initial value.
        let mut state = State {
            dirty: saved.is_none(),
            ..State::default()
        };
        let mut reserved = BTreeSet::new();
        let mut template = saved.unwrap_or_else(|| {
            [
                ("DataVersion", Tag::Int(DATA_VERSION)),
                ("data", Tag::Compound(Compound::new())),
            ]
            .into_iter()
            .collect()
        });
        let mut opaque = Compound::new();
        for (key, tag) in data(&template)?.iter() {
            let id =
                identifier(&key.to_string_lossy()).ok_or_else(|| invalid("invalid boss bar id"))?;
            if reserved.contains(&id) || state.bars.contains_key(&id) {
                return Err(invalid("duplicate boss bar id"));
            }
            if let Some(bar) = unpack(&id, tag, uuid()?) {
                // CustomBossEvent.load calls setValue and setMax, both of
                // which mark the containing SavedData dirty on load.
                state.dirty = true;
                state.bars.insert(id, Arc::new(bar));
            } else {
                reserved.insert(id);
                opaque.insert(key.clone(), tag.clone());
            }
        }
        template.insert("data", Tag::Compound(opaque));
        Ok(Self {
            source: Source {
                directory,
                template,
                reserved,
            },
            state: Mutex::new(state),
            revision: AtomicU64::new(0),
            saving: Mutex::new(()),
        })
    }

    pub fn save(&self) -> io::Result<()> {
        let _saving = self.saving.lock().unwrap();
        let (revision, bars) = {
            let state = self.state.lock().unwrap();
            if !state.dirty {
                return Ok(());
            }
            (
                self.revision.load(Ordering::Relaxed),
                state.bars.values().cloned().collect::<Vec<_>>(),
            )
        };
        let mut root = self.source.template.clone();
        let Some(Tag::Compound(entries)) = root.get_mut("data") else {
            unreachable!("validated saved data")
        };
        for bar in bars {
            entries.insert(bar.id.as_str(), pack(&bar));
        }
        write_saved(&self.source.directory, FILE, &root)?;
        let mut state = self.state.lock().unwrap();
        if self.revision.load(Ordering::Relaxed) == revision {
            state.dirty = false;
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod comparison;
