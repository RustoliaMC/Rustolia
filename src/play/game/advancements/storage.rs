use super::*;
use crate::crypto::sha256;
use crate::play::admission::{expiry, format_date};
use crate::player_data::PlayerStore;
use serde_json::{Value, json};

impl Progress {
    pub(in crate::play::game) fn load(
        store: &PlayerStore,
        profile: &Profile,
        data: &crate::player_data::PlayerData,
        settings: &PlaySettings,
    ) -> Option<Self> {
        let tree = settings.advancements.as_ref()?.clone();
        let mut state = State {
            original: json!({}),
            writable: !settings.statistics.disable_advancement_saving,
            first: true,
            layout_changed: true,
            ..State::default()
        };
        if let Err(error) = state.read(&tree, store, profile.id) {
            eprintln!(
                "Preserving unreadable advancements for {}: {error}",
                profile.name
            );
            state.writable = false;
        }
        Some(Self {
            live: Arc::new(LiveProgress {
                tree: tree.clone(),
                state: Mutex::new(state),
                events: settings.advancement_events.clone(),
                revoke_events: settings.paper_events.criterion_revoke.clone(),
            }),
            tree,
            selected: None,
            entered_nether: data.entered_nether(),
            structure: None,
        })
    }

    pub(in crate::play::game) fn save(&self, store: &PlayerStore, uuid: [u8; 16]) {
        let mut state = self.live.state.lock().unwrap();
        if state.writable
            && state.dirty
            && let Err(error) = state.write(&self.tree, store, uuid)
        {
            eprintln!("Failed to save player advancements: {error}");
        }
    }
}

impl State {
    fn read(&mut self, tree: &Advancements, store: &PlayerStore, uuid: [u8; 16]) -> io::Result<()> {
        let Some(bytes) = store.load_advancements(uuid)? else {
            self.dirty = true;
            return Ok(());
        };
        let root: Value = serde_json::from_slice(&bytes)?;
        let (root, upgraded) = crate::level::upgrade_json_in_memory(
            root,
            crate::dataconverter_core::DataKind::Advancements,
        )?;
        let entries = root
            .as_object()
            .ok_or_else(|| invalid("invalid advancement data"))?;
        let mut obtained = HashMap::new();
        let mut completed = HashSet::new();
        for (id, row) in entries {
            let Some(&index) = tree.index.get(id) else {
                continue;
            };
            if !row.is_object() || row.get("done").is_some_and(|flag| !flag.is_boolean()) {
                return Err(invalid("invalid advancement progress"));
            }
            let Some(criteria) = row.get("criteria") else {
                continue;
            };
            let criteria = criteria
                .as_object()
                .ok_or_else(|| invalid("invalid advancement criteria"))?;
            let node = &tree.nodes[index];
            let mut times = vec![None; node.criteria.len()];
            for (i, key) in node.criteria.iter().enumerate() {
                let Some(value) = criteria.get(key) else {
                    continue;
                };
                let time = value
                    .as_str()
                    .and_then(expiry)
                    .ok_or_else(|| invalid("invalid advancement timestamp"))?;
                times[i] = Some(
                    time.duration_since(UNIX_EPOCH)
                        .map_err(io::Error::other)?
                        .as_millis() as i64,
                );
            }
            // The saved 'done' flag is informational. Re-evaluate the current requirements.
            if node.complete(&times) {
                completed.insert(index);
            }
            obtained.insert(index, times);
        }
        self.obtained = obtained;
        self.completed = completed;
        self.original = root;
        self.source = Some(sha256(&bytes));
        if upgraded {
            self.dirty = true;
        }
        Ok(())
    }

    fn write(
        &mut self,
        tree: &Advancements,
        store: &PlayerStore,
        uuid: [u8; 16],
    ) -> io::Result<()> {
        let mut root = self.original.clone();
        root["DataVersion"] = crate::chunk::DATA_VERSION.into();
        // Retain unknown advancements, extension fields and unrecognized criteria.
        for (&index, times) in &self.obtained {
            let node = &tree.nodes[index];
            let row = &mut root[&node.id];
            row["done"] = self.completed.contains(&index).into();
            for (key, time) in node.criteria.iter().zip(times) {
                if let Some(ms) = time {
                    row["criteria"][key] = format_date((*ms / 1000) as u64).into();
                } else if let Some(values) = row["criteria"].as_object_mut() {
                    values.remove(key);
                }
            }
            if row["criteria"]
                .as_object()
                .is_none_or(|values| values.is_empty())
            {
                let fields = row.as_object_mut().unwrap();
                fields.remove("criteria");
                fields.remove("done");
                if fields.is_empty() {
                    root.as_object_mut().unwrap().remove(&node.id);
                }
            }
        }
        let bytes = serde_json::to_vec(&root)?;
        store.save_advancements(uuid, &mut self.source, &bytes)?;
        self.dirty = false;
        Ok(())
    }
}

#[test]
fn older_advancements_are_rewritten_on_the_next_save() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.copy"), crate::level::COPY_MARKER)?;
    let store = PlayerStore::open_disposable(dir.path())?;
    let current_id = "minecraft:adventure/use_lodestone";
    let mut tree = Advancements::single_test_definition();
    tree.nodes[0].id = current_id.into();
    tree.index = HashMap::from([(current_id.into(), 0)]);
    let settings = PlaySettings {
        advancements: Some(Arc::new(tree)),
        ..PlaySettings::default()
    };
    let row = json!({
        "done": true,
        "criteria": {"criterion": "2025-01-02 03:04:05 +0000"},
        "plugin": false,
    });
    let partial = json!({"done": false, "criteria": {}});
    for (uuid, version, id) in [
        ([1; 16], 4903, current_id),
        ([2; 16], 4310, "minecraft:nether/use_lodestone"),
    ] {
        let profile = Profile {
            name: "Progress".into(),
            id: uuid,
            properties: Vec::new(),
        };
        let data = crate::player_data::PlayerData::new_creative(
            &profile.name,
            profile.id,
            Default::default(),
        )?;
        let bytes = serde_json::to_vec(&json!({
            "DataVersion": version, id: row, "test:partial": partial,
        }))?;
        store.save_advancements(profile.id, &mut None, &bytes)?;

        let progress = Progress::load(&store, &profile, &data, &settings).unwrap();
        assert!(progress.done(current_id));
        {
            let state = progress.live.state.lock().unwrap();
            assert!(state.dirty);
            assert!(state.writable);
            assert_eq!(state.source, Some(sha256(&bytes)));
            assert_eq!(state.original["DataVersion"], crate::chunk::DATA_VERSION);
        }
        assert_eq!(store.load_advancements(profile.id)?.unwrap(), bytes);

        progress.save(&store, profile.id);
        let saved: Value = serde_json::from_slice(&store.load_advancements(profile.id)?.unwrap())?;
        assert_eq!(
            saved,
            json!({
                "DataVersion": crate::chunk::DATA_VERSION, current_id: row, "test:partial": partial,
            })
        );
        assert!(!progress.live.state.lock().unwrap().dirty);
    }
    Ok(())
}

#[test]
fn future_advancements_are_preserved_on_save() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("rustolia.copy"), crate::level::COPY_MARKER)?;
    let store = PlayerStore::open_disposable(dir.path())?;
    let profile = Profile {
        name: "FutureProgress".into(),
        id: [1; 16],
        properties: Vec::new(),
    };
    let data = crate::player_data::PlayerData::new_creative(
        &profile.name,
        profile.id,
        Default::default(),
    )?;
    let settings = PlaySettings {
        advancements: Some(Arc::new(Advancements::single_test_definition())),
        ..PlaySettings::default()
    };
    let bytes = serde_json::to_vec(&json!({
        "DataVersion": crate::chunk::DATA_VERSION + 1,
        "test:advancement": {"done": false},
    }))?;
    store.save_advancements(profile.id, &mut None, &bytes)?;

    let progress = Progress::load(&store, &profile, &data, &settings).unwrap();
    {
        let mut state = progress.live.state.lock().unwrap();
        assert!(!state.writable);
        state.dirty = true;
    }
    progress.save(&store, profile.id);
    assert_eq!(store.load_advancements(profile.id)?.unwrap(), bytes);
    Ok(())
}
