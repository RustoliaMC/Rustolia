//! Player advancement state shared by the entity owner and its connection.
use super::*;
use crate::advancements::{Advancements, Definition, Target};
use crate::nbt::Tag;
use crate::play::paper_events::CriterionRevokeEvents;
use crate::triggers::{TriggerContext, TriggerEvent, TriggerId};
use serde_json::Value;
use std::collections::VecDeque;
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

mod events;
pub(in crate::play) mod gameplay;
mod location;
mod storage;
mod wire;
pub(super) use wire::SEEN;

pub(super) struct Progress {
    tree: Arc<Advancements>,
    pub(in crate::play) live: Arc<LiveProgress>,
    selected: Option<usize>,
    entered_nether: Option<[f64; 3]>,
    structure: Option<location::Start>,
}

pub(in crate::play) struct LiveProgress {
    tree: Arc<Advancements>,
    state: Mutex<State>,
    events: Option<AdvancementEvents>,
    revoke_events: Option<CriterionRevokeEvents>,
}

#[derive(Default)]
struct State {
    obtained: HashMap<usize, Vec<Option<i64>>>,
    completed: HashSet<usize>,
    visible: HashSet<usize>,
    pending: HashSet<usize>,
    layout_changed: bool,
    first: bool,
    reset_client: bool,
    tentative: HashMap<Target, Option<i64>>,
    rewards: VecDeque<(usize, AdvancementDecision)>,
    original: Value,
    source: Option<[u8; 32]>,
    writable: bool,
    dirty: bool,
}

impl Progress {
    fn replace_tree(&mut self, tree: Arc<Advancements>) -> bool {
        if Arc::ptr_eq(&tree, &self.tree) {
            return false;
        }
        let mut previous = self.live.state.lock().unwrap();
        let mut state = State {
            first: true,
            layout_changed: true,
            reset_client: previous.reset_client || !previous.visible.is_empty(),
            original: previous.original.clone(),
            source: previous.source,
            writable: previous.writable,
            dirty: previous.dirty,
            ..State::default()
        };
        let mut remap = HashMap::new();
        for (old_index, node) in self.tree.nodes.iter().enumerate() {
            let Some(&index) = tree.index.get(&node.id) else {
                continue;
            };
            remap.insert(old_index, index);
            let Some(old_times) = previous.obtained.get(&old_index) else {
                continue;
            };
            let definition = &tree.nodes[index];
            let times = definition
                .criteria
                .iter()
                .map(|key| {
                    node.criteria
                        .iter()
                        .position(|old| old == key)
                        .and_then(|at| old_times[at])
                })
                .collect::<Vec<_>>();
            if definition.complete(&times) {
                state.completed.insert(index);
            }
            state.obtained.insert(index, times);
        }
        state.rewards.extend(
            previous
                .rewards
                .drain(..)
                .filter_map(|(index, decision)| Some((*remap.get(&index)?, decision))),
        );
        drop(previous);
        self.selected = self.selected.and_then(|index| remap.get(&index).copied());
        self.live = Arc::new(LiveProgress {
            tree: tree.clone(),
            state: Mutex::new(state),
            events: self.live.events.clone(),
            revoke_events: self.live.revoke_events.clone(),
        });
        self.tree = tree;
        true
    }

    pub(super) fn done(&self, id: &str) -> bool {
        self.tree
            .index
            .get(id)
            .is_some_and(|i| self.live.state.lock().unwrap().completed.contains(i))
    }
    fn granted(&self, target: Target) -> bool {
        self.live.state.lock().unwrap().granted(target)
    }

    fn completed(&self, index: usize) -> bool {
        self.live.state.lock().unwrap().completed.contains(&index)
    }
}

impl State {
    fn granted(&self, (i, at): Target) -> bool {
        self.obtained
            .get(&i)
            .is_some_and(|times| times[at].is_some())
    }

    // Keep empty progress in memory for revocations until the next save.
    fn record(&mut self, node: &Definition, (i, at): Target, awarded: Option<i64>) -> bool {
        let progress = self
            .obtained
            .entry(i)
            .or_insert_with(|| vec![None; node.criteria.len()]);
        progress[at] = awarded;
        self.dirty = true;
        self.pending.insert(i);
        let now_done = node.complete(progress);
        let changed = if now_done {
            self.completed.insert(i)
        } else {
            self.completed.remove(&i)
        };
        self.layout_changed |= changed;
        changed && now_done
    }
}

impl LiveProgress {
    pub(in crate::play) fn snapshot(&self, key: &str) -> Option<(bool, Vec<Option<i64>>)> {
        let &index = self.tree.index.get(key)?;
        let state = self.state.lock().unwrap();
        let mut times = state
            .obtained
            .get(&index)
            .cloned()
            .unwrap_or_else(|| vec![None; self.tree.nodes[index].criteria.len()]);
        for (at, time) in times.iter_mut().enumerate() {
            if let Some(&tentative) = state.tentative.get(&(index, at)) {
                *time = tentative;
            }
        }
        Some((self.tree.nodes[index].complete(&times), times))
    }

    pub(in crate::play) fn plugin_change(
        &self,
        id: i32,
        key: &str,
        criterion: &str,
        grant: bool,
    ) -> bool {
        let Some(&index) = self.tree.index.get(key) else {
            return false;
        };
        let Some(at) = self.tree.nodes[index]
            .criteria
            .iter()
            .position(|name| name == criterion)
        else {
            return false;
        };
        let Some(done) = self.change(id, (index, at), grant) else {
            return false;
        };
        if let Some(decision) = done {
            self.state
                .lock()
                .unwrap()
                .rewards
                .push_back((index, decision));
        }
        true
    }

    // All edits run on the entity owner. A listener may inspect progress or
    // change another criterion while a proposal is being decided.
    fn change(&self, id: i32, target: Target, grant: bool) -> Option<Option<AdvancementDecision>> {
        let node = &self.tree.nodes[target.0];
        self.tree.get(&node.id)?;
        let mut state = self.state.lock().unwrap();
        if state.granted(target) == grant || state.tentative.contains_key(&target) {
            return None;
        }
        let awarded = grant.then(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64
        });
        if self.listens_to_change(grant) {
            state.tentative.insert(target, awarded);
            drop(state);
            let reservation = CriterionReservation(self, Some(target));
            let criterion = &node.criteria[target.1];
            let allowed = if grant {
                !matches!(
                    self.event(id, &node.id, Some(criterion)),
                    AdvancementDecision::Cancel
                )
            } else {
                self.revoke_events.as_ref().unwrap()(id, &node.id, criterion)
            };
            if !allowed {
                return None;
            }
            state = reservation.finish();
        }
        let done = state.record(node, target, awarded);
        drop(state);
        Some(done.then(|| self.event(id, &node.id, None)))
    }

    fn listens_to_change(&self, grant: bool) -> bool {
        if grant {
            self.events.is_some()
        } else {
            self.revoke_events.is_some()
        }
    }

    fn event(&self, id: i32, key: &str, criterion: Option<&str>) -> AdvancementDecision {
        self.events
            .as_ref()
            .map_or(AdvancementDecision::Default, |event| {
                event(id, key, criterion)
            })
    }
}

struct CriterionReservation<'a>(&'a LiveProgress, Option<Target>);

impl<'a> CriterionReservation<'a> {
    fn finish(mut self) -> std::sync::MutexGuard<'a, State> {
        let mut state = self.0.state.lock().unwrap();
        state.tentative.remove(&self.1.take().unwrap());
        state
    }
}

impl Drop for CriterionReservation<'_> {
    fn drop(&mut self) {
        if let Some(target) = self.1 {
            self.0.state.lock().unwrap().tentative.remove(&target);
        }
    }
}

impl Player {
    fn advance_typed(
        &mut self,
        session: &mut Session<'_>,
        id: TriggerId,
        matches: impl FnOnce(&Self, &Advancements, &TriggerContext<'_>) -> Vec<Target>,
    ) -> io::Result<()> {
        self.refresh_datapack_advancements(session);
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        if session.triggers_disabled()
            || !progress
                .tree
                .listeners(id)
                .any(|target| !progress.completed(target.0) && !progress.granted(target))
        {
            return Ok(());
        }
        let targets = command::execute::with_criterion_context(self, session, |context| {
            matches(self, &progress.tree, context)
        })?;
        self.trigger_advancements(session, targets)
    }

    pub(in crate::play::game) fn advance_trigger(
        &mut self,
        session: &mut Session<'_>,
        event: TriggerEvent<'_>,
    ) -> io::Result<()> {
        self.advance_typed(session, event.id(), |_, tree, context| {
            tree.matching_criteria(context, &event).collect()
        })
    }

    pub(super) fn change_advancement(
        &mut self,
        session: &mut Session<'_>,
        id: &str,
        criterion: Option<&str>,
        grant: bool,
    ) -> io::Result<bool> {
        let Some(progress) = &self.advancements else {
            return Ok(false);
        };
        let Some(&i) = progress.tree.index.get(id) else {
            return Ok(false);
        };
        let node = &progress.tree.nodes[i];
        if let Some(key) = criterion {
            let Some(at) = node.criteria.iter().position(|name| name == key) else {
                return Ok(false);
            };
            return self.change_criterion(session, (i, at), grant);
        }
        if grant && progress.completed(i) {
            return Ok(false);
        }
        let mut changed = false;
        for at in 0..node.criteria.len() {
            changed |= self.change_criterion(session, (i, at), grant)?;
        }
        Ok(changed)
    }

    fn change_criterion(
        &mut self,
        session: &mut Session<'_>,
        target: Target,
        grant: bool,
    ) -> io::Result<bool> {
        let Some(progress) = &self.advancements else {
            return Ok(false);
        };
        if progress.granted(target) == grant {
            return Ok(false);
        }
        let live = progress.live.clone();
        let id = session.slot.id;
        let edit = if live.listens_to_change(grant) {
            if session.player_details {
                session.slot.refresh_details(self.details());
            }
            session
                .slot
                .on_owner(&session.world.live, move || live.change(id, target, grant))?
        } else {
            live.change(id, target, grant)
        };
        let Some(completion) = edit else {
            return Ok(false);
        };
        if let Some(decision) = completion {
            let tree = self.advancements.as_ref().unwrap().tree.clone();
            self.complete_advancement(session, &tree.nodes[target.0], decision)?;
        }
        Ok(true)
    }

    fn complete_advancement(
        &mut self,
        session: &mut Session<'_>,
        node: &Definition,
        decision: AdvancementDecision,
    ) -> io::Result<()> {
        let (announce, customized) = match decision {
            AdvancementDecision::Default => (node.announcement.is_some(), None),
            AdvancementDecision::Cancel => (false, None),
            AdvancementDecision::Message(bytes) => (true, Some(bytes)),
        };
        if node.experience != 0 {
            if let Some(level) = self.experience.award(node.experience) {
                self.level_up_sound(session, level)?;
            }
            session
                .conn
                .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        }
        if !node.recipes.is_empty() {
            self.award_recipes(session, node.recipes.iter().map(String::as_str))?;
        }
        for table in &node.loot {
            let items = session.world.roll_datapack_loot(table).unwrap_or_else(|| {
                session.world.roll_named_loot(
                    &crate::commands::loot::Table::Named(table.clone()),
                    self.pose.pos.map(|coordinate| coordinate.floor() as i32),
                    false,
                )
            });
            match items {
                Ok(items) => {
                    for item in items {
                        let count = u32::from(item.count);
                        self.apply_give(session, Some(item), count, None)?;
                    }
                }
                Err(error) => eprintln!("Advancement {} loot {table}: {error}", node.id),
            }
        }
        if let Some(id) = &node.function {
            let call = crate::commands::FunctionCall {
                id: id.clone(),
                tag: false,
                arguments: crate::commands::FunctionArguments::None,
            };
            if let Err(error) =
                self.run_datapack_function(session, call, &mut command::functions::Run::default())
            {
                eprintln!("Advancement {} reward function {id}: {error}", node.id);
            }
        }
        if announce && node.hidden.is_some() && session.level_time.rules().show_advancement_messages
        {
            let mut body = if let Some(bytes) = customized {
                bytes
            } else if let Some(kind) = &node.announcement {
                let name = &session.slot.name;
                let (player, _) =
                    command::team::player_label(name, session.time.teams().by_member(name));
                let text = command::team::translation(
                    &format!("chat.type.advancement.{kind}"),
                    vec![player, node.name.clone()],
                );
                crate::nbt::write_network(&Tag::Compound(text)).map_err(io::Error::other)?
            } else {
                return Ok(());
            };
            body.push(0);
            session.slot.announce_advancement(body);
        }
        Ok(())
    }

    fn trigger_advancements(
        &mut self,
        session: &mut Session<'_>,
        targets: impl IntoIterator<Item = Target>,
    ) -> io::Result<()> {
        for target in targets {
            if self
                .advancements
                .as_ref()
                .is_some_and(|progress| !progress.completed(target.0))
            {
                self.change_criterion(session, target, true)?;
            }
        }
        Ok(())
    }

    pub(super) fn advance_recipe(
        &mut self,
        session: &mut Session<'_>,
        key: &str,
    ) -> io::Result<()> {
        self.refresh_datapack_advancements(session);
        if self.advancements.is_none() || session.triggers_disabled() {
            return Ok(());
        }
        self.advance_trigger(session, TriggerEvent::RecipeUnlocked { recipe: key })?;
        let progress = self.advancements.as_ref().unwrap();
        let tree = progress.tree.clone();
        if let Some(targets) = tree.recipes.get(key) {
            self.trigger_advancements(session, targets.iter().copied())?;
        }
        Ok(())
    }

    pub(super) fn advance_inventory(
        &mut self,
        session: &mut Session<'_>,
        index: usize,
        occupied: usize,
    ) -> io::Result<()> {
        self.refresh_datapack_advancements(session);
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        let tree = progress.tree.clone();
        let registry = session.registry;
        self.advance_typed(
            session,
            TriggerId::InventoryChanged,
            |player, tree, context| {
                let inventory = &player.inventory;
                let prototypes = inventory.each_ref().map(|item| {
                    item.as_ref()
                        .map(|item| crate::loot::LootTables::item_components(registry, &item.id))
                });
                let components = std::array::from_fn::<_, 41, _>(|slot| {
                    let (item, prototype) = (&inventory[slot], &prototypes[slot]);
                    item.as_ref()
                        .zip(prototype.as_ref())
                        .map(|(item, prototype)| {
                            crate::components::SavedComponents::new(item.components(), prototype)
                        })
                });
                let views: [_; 41] = std::array::from_fn(|slot| {
                    inventory[slot]
                        .as_ref()
                        .zip(components[slot].as_ref())
                        .map_or_else(
                            || crate::predicates::item::ItemView::empty(),
                            |(item, components)| crate::predicates::item::ItemView {
                                id: &item.id,
                                count: i32::from(item.count),
                                components,
                            },
                        )
                });
                let event = TriggerEvent::InventoryChanged {
                    change: crate::triggers::items::InventoryChange::new(&views, views[index]),
                };
                tree.matching_criteria(context, &event).collect()
            },
        )?;
        if let Some(item) = &self.inventory[index]
            && let Some(targets) = tree.items.get(&item.id)
        {
            self.trigger_advancements(
                session,
                targets
                    .iter()
                    .filter_map(|&(target, min)| (occupied >= min).then_some(target)),
            )?;
        }
        for (target, min, groups) in &tree.inventory {
            if occupied >= *min
                && groups.iter().all(|set| {
                    self.inventory
                        .iter()
                        .flatten()
                        .any(|item| set.contains(&item.id))
                })
            {
                self.trigger_advancements(session, [*target])?;
            }
        }
        Ok(())
    }

    pub(super) fn advance_tick(
        &mut self,
        session: &mut Session<'_>,
        tick: bool,
        water: bool,
    ) -> io::Result<()> {
        self.refresh_datapack_advancements(session);
        let Some(progress) = &self.advancements else {
            return Ok(());
        };
        let tree = progress.tree.clone();
        if tick {
            self.advance_trigger(session, TriggerEvent::Tick)?;
            self.trigger_advancements(session, tree.tick.iter().copied())?;
        }
        if water {
            self.trigger_advancements(session, tree.water.iter().copied())?;
        }
        Ok(())
    }
}

#[test]
fn cancelled_advancement_grant_discards_tentative_progress() {
    use std::sync::{OnceLock, Weak};
    let observed: Arc<OnceLock<Weak<LiveProgress>>> = Arc::default();
    let listener = observed.clone();
    let live = Arc::new(LiveProgress {
        tree: Arc::new(Advancements::single_test_definition()),
        state: Mutex::default(),
        events: Some(Arc::new(move |_, key, criterion| {
            let live = listener.get().unwrap().upgrade().unwrap();
            let (done, times) = live.snapshot(key).unwrap();
            assert!(done);
            assert!(times[0].is_some());
            assert!(!live.plugin_change(1, key, "criterion", true));
            assert_eq!(criterion, Some("criterion"));
            AdvancementDecision::Cancel
        })),
        revoke_events: None,
    });
    observed.set(Arc::downgrade(&live)).unwrap();
    assert!(!live.plugin_change(1, "test:advancement", "criterion", true));
    assert_eq!(live.snapshot("test:advancement"), Some((false, vec![None])));
    let state = live.state.lock().unwrap();
    assert!(state.pending.is_empty());
    assert!(state.rewards.is_empty());
    assert!(!state.dirty);
}

#[test]
fn criterion_revoke_veto_restores_progress_for_command_and_plugin_paths() -> io::Result<()> {
    use std::sync::{OnceLock, Weak};

    let observed: Arc<OnceLock<Weak<LiveProgress>>> = Arc::default();
    let listener = observed.clone();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let revoke_events: CriterionRevokeEvents = Arc::new(move |id, key, criterion| {
        assert!(crate::scheduler::TickWorld::is_worker());
        assert_eq!(criterion, "criterion");
        let live = listener.get().unwrap().upgrade().unwrap();
        assert_eq!(live.snapshot(key), Some((false, vec![None])));
        assert!(!live.plugin_change(id, key, criterion, true));
        assert!(!live.plugin_change(id, key, criterion, false));
        calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 2
    });
    let settings = PlaySettings {
        advancements: Some(Arc::new(Advancements::single_test_definition())),
        paper_events: crate::play::PaperEvents {
            criterion_revoke: Some(revoke_events),
            ..Default::default()
        },
        ..Default::default()
    };
    containers::with_menu_session(&settings, |player, session| {
        let root = tempfile::tempdir()?;
        std::fs::write(root.path().join("rustolia.copy"), crate::level::COPY_MARKER)?;
        let profile = Profile {
            name: "Progress".into(),
            id: [1; 16],
            properties: Vec::new(),
        };
        let store = crate::player_data::PlayerStore::open_disposable(root.path())?;
        let data = crate::player_data::PlayerData::new_creative(
            &profile.name,
            profile.id,
            Default::default(),
        )?;
        let progress = Progress::load(&store, &profile, &data, &settings).unwrap();
        let key = "test:advancement";
        let live = progress.live.clone();
        observed.set(Arc::downgrade(&live)).unwrap();
        {
            let mut state = live.state.lock().unwrap();
            state.record(&progress.tree.nodes[0], (0, 0), Some(1234));
            state.dirty = false;
            state.layout_changed = false;
            state.pending.clear();
        }
        player.advancements = Some(progress);
        assert!(!player.change_advancement(session, key, None, false)?);
        assert_eq!(live.snapshot(key), Some((true, vec![Some(1234)])));
        let id = session.slot.id;
        let plugin = live.clone();
        assert!(!session.slot.on_owner(&session.world.live, move || {
            plugin.plugin_change(id, key, "criterion", false)
        })?);
        assert_eq!(live.snapshot(key), Some((true, vec![Some(1234)])));
        {
            let state = live.state.lock().unwrap();
            assert!(state.tentative.is_empty() && state.pending.is_empty() && state.rewards.is_empty());
            assert!(!state.dirty && !state.layout_changed);
        }
        assert!(player.change_advancement(session, key, Some("criterion"), false)?);
        assert_eq!(live.snapshot(key), Some((false, vec![None])));
        let state = live.state.lock().unwrap();
        assert!(state.tentative.is_empty() && state.pending.contains(&0));
        assert!(state.dirty && state.layout_changed);
        Ok(())
    })
}

#[test]
fn datapack_advancements_progress_survives_a_reindexed_reload() {
    let tree = Arc::new(Advancements::single_test_definition());
    let mut state = State::default();
    state.record(&tree.nodes[0], (0, 0), Some(1234));
    let mut progress = Progress {
        live: Arc::new(LiveProgress {
            tree: tree.clone(),
            state: Mutex::new(state),
            events: None,
            revoke_events: None,
        }),
        tree: tree.clone(),
        selected: Some(0),
        entered_nether: None,
        structure: None,
    };
    let mut overlay = (*tree).clone();
    let mut inserted = overlay.nodes[0].clone();
    inserted.id = "test:new".into();
    overlay.nodes.insert(0, inserted);
    overlay.index.insert("test:new".into(), 0);
    overlay.index.insert("test:advancement".into(), 1);
    assert!(progress.replace_tree(Arc::new(overlay)));
    assert_eq!(progress.selected, Some(1));
    assert_eq!(
        progress.live.snapshot("test:advancement"),
        Some((true, vec![Some(1234)]))
    );
    assert_eq!(
        progress.live.snapshot("test:new"),
        Some((false, vec![None]))
    );
    let state = progress.live.state.lock().unwrap();
    assert!(state.rewards.is_empty());
    assert!(state.first);
    assert!(state.layout_changed);
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn live_inventory_trigger_checks_player_location_and_stack() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let pack = root.path().join("datapacks/criteria");
    let definitions = pack.join("data/test/advancement");
    std::fs::create_dir_all(&definitions)?;
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"Criterion fixtures","min_format":[121,0],"max_format":[121,1]}}"#,
    )?;
    for (name, dimension, entity_type) in [
        ("matches", "minecraft:overworld", "minecraft:player"),
        (
            "other_dimension",
            "minecraft:the_nether",
            "minecraft:player",
        ),
        ("other_type", "minecraft:overworld", "minecraft:cow"),
    ] {
        let definition = serde_json::json!({
            "criteria": {"gain": {"trigger": "minecraft:inventory_changed", "conditions": {
                "items": [{"items": "minecraft:stick", "count": {"min": 2}}],
                "player": {"type": "minecraft:all_of", "terms": [
                    {"type": "minecraft:entity_properties", "entity": "this",
                        "predicate": {"minecraft:entity_type": entity_type}},
                    {"type": "minecraft:location_check", "predicate": {"dimension": dimension}}
                ]}
            }}}
        });
        std::fs::write(
            definitions.join(format!("{name}.json")),
            serde_json::to_vec(&definition)?,
        )?;
    }
    let packs = crate::datapack::DataPackOverlay::discover(root.path(), &[], &[])?;
    assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
    super::containers::with_menu_session(&PlaySettings::default(), |player, session| {
        let tree =
            Arc::new(Advancements::default().with_datapacks(&packs.overlay, session.registry));
        assert_eq!(tree.definitions().count(), 3);
        let live = Arc::new(LiveProgress {
            tree: tree.clone(),
            state: Default::default(),
            events: None,
            revoke_events: None,
        });
        player.advancements = Some(Progress {
            tree,
            live: live.clone(),
            selected: None,
            entered_nether: None,
            structure: None,
        });
        player.inventory[0] = Some(Item::new("stick", 1)?);
        player.advance_inventory(session, 0, 1)?;
        assert_eq!(live.snapshot("test:matches"), Some((false, vec![None])));
        player.inventory[0] = Some(Item::new("stick", 2)?);
        player.advance_inventory(session, 0, 1)?;
        assert!(live.snapshot("test:matches").unwrap().0);
        assert_eq!(
            live.snapshot("test:other_dimension"),
            Some((false, vec![None]))
        );
        assert_eq!(live.snapshot("test:other_type"), Some((false, vec![None])));
        Ok(())
    })
}
