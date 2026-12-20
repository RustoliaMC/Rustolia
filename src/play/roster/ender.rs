//! The network menu and owner-side plugin calls share one per-login store.
//! Never hold this lock while invoking a plugin, writing a packet or saving.
use super::*;
use crate::config::PurpurContainers;
use crate::menu::EnderRows;
use crate::player_data::{Item, PlayerData};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnderSnapshot {
    pub slots: Vec<Option<Item>>,
    pub position: Option<[i32; 3]>,
    pub revision: u64,
}

struct Storage {
    slots: Vec<Option<Item>>,
    visible: usize,
    stored: usize,
    position: Option<[i32; 3]>,
    revision: u64,
    sealed: bool,
}

impl Storage {
    fn layout(&self, rows: EnderRows, registry: &RegistrySnapshot) -> Option<(usize, usize)> {
        let visible = usize::from(rows.visible) * 9;
        let stored = usize::from(rows.stored) * 9;
        if self.sealed || visible > stored || stored > self.slots.len() {
            return None;
        }
        self.slots[..visible]
            .iter()
            .flatten()
            .all(|item| crate::menu::supported_with_registry(item, registry))
            .then_some((visible, stored))
    }

    fn snapshot(&self) -> EnderSnapshot {
        EnderSnapshot {
            slots: self.slots[..self.visible].to_vec(),
            position: self.position,
            revision: self.revision,
        }
    }

    fn update(&mut self, revision: u64, slots: &[Option<Item>]) -> Option<u64> {
        if self.sealed || self.revision != revision || self.visible != slots.len() {
            return None;
        }
        if self.slots[..self.visible] != *slots {
            self.slots[..self.visible].clone_from_slice(slots);
            self.revision = self.revision.wrapping_add(1);
        }
        Some(self.revision)
    }
}

#[derive(Clone)]
pub(in crate::play) struct EnderChest(Arc<Mutex<Storage>>);

impl Default for EnderChest {
    fn default() -> Self {
        Self::new(vec![None; 27])
    }
}

impl EnderChest {
    fn new(slots: Vec<Option<Item>>) -> Self {
        Self(Arc::new(Mutex::new(Storage {
            visible: slots.len(),
            stored: slots.len(),
            slots,
            position: None,
            revision: 0,
            sealed: false,
        })))
    }

    pub(in crate::play) fn load(data: &PlayerData, config: &PurpurContainers) -> io::Result<Self> {
        // Permissions first affect the Java storage length on menu open.
        let mut slots = Vec::from(data.ender_items()?);
        if !config.ender_chest_six_rows {
            slots.truncate(27);
        }
        Ok(Self::new(slots))
    }

    pub(in crate::play) fn save(&self, data: &mut PlayerData) -> io::Result<()> {
        let slots = {
            let state = self.0.lock().unwrap();
            if data.is_imported() {
                // A copied profile may retain additional rows from a server
                // with a different layout. Never retire its inaccessible rows.
                let mut saved = data.ender_items()?;
                saved[..state.slots.len()].clone_from_slice(&state.slots);
                saved.to_vec()
            } else {
                state.slots[..state.stored].to_vec()
            }
        };
        data.set_ender_items(&slots)
    }

    /// Resolve the candidate without changing the active viewer, visible
    /// prefix or persistence policy. Re-read after the cancellable callback
    /// so edits made by an open listener are included in the first packet.
    pub(in crate::play) fn preview(
        &self,
        rows: EnderRows,
        registry: &RegistrySnapshot,
    ) -> Option<Vec<Option<Item>>> {
        let state = self.0.lock().ok()?;
        let (visible, _) = state.layout(rows, registry)?;
        Some(state.slots[..visible].to_vec())
    }

    pub(in crate::play) fn open(
        &self,
        rows: EnderRows,
        pos: [i32; 3],
        registry: &RegistrySnapshot,
    ) -> Option<EnderSnapshot> {
        let mut state = self.0.lock().ok()?;
        let (visible, stored) = state.layout(rows, registry)?;
        state.visible = visible;
        state.stored = stored;
        state.position = Some(pos);
        state.revision = state.revision.wrapping_add(1);
        Some(state.snapshot())
    }

    pub(in crate::play) fn close(&self) {
        let mut state = self.0.lock().unwrap();
        if state.position.take().is_some() {
            state.revision = state.revision.wrapping_add(1);
        }
    }

    pub(in crate::play) fn seal(&self) {
        self.0.lock().unwrap().sealed = true;
    }

    pub(in crate::play) fn changed(&self, revision: u64) -> Option<EnderSnapshot> {
        let state = self.0.lock().unwrap();
        (state.revision != revision).then(|| state.snapshot())
    }

    pub(in crate::play) fn command_snapshot(&self) -> EnderSnapshot {
        self.0.lock().unwrap().snapshot()
    }

    /// A plugin can also edit the chest on the owner. Check its revision
    /// and the command deadline before publishing the staged slot changes.
    pub(in crate::play) fn command_commit(
        &self,
        proposal: EnderSnapshot,
        accept: impl FnOnce() -> bool,
    ) -> bool {
        let mut state = self.0.lock().unwrap();
        if state.sealed
            || state.revision != proposal.revision
            || state.visible != proposal.slots.len()
            || !accept()
        {
            return false;
        }
        state.update(proposal.revision, &proposal.slots).is_some()
    }

    pub(in crate::play) fn commit(&self, revision: u64, visible: &[Option<Item>]) -> Option<u64> {
        self.0.lock().unwrap().update(revision, visible)
    }
}

pub(super) struct Access {
    world: Weak<TickWorld>,
    registry: Arc<RegistrySnapshot>,
    chest: EnderChest,
}

impl Access {
    pub(super) fn rebind(&self, world: &World) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            world: Arc::downgrade(&world.live),
            registry: world.registry.clone()?,
            chest: self.chest.clone(),
        }))
    }
}

impl Slot {
    pub(in crate::play) fn attach_ender(&self, world: &World, chest: &EnderChest) {
        let Some(registry) = world.registry.clone() else {
            return;
        };
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            peer.ender = Some(Arc::new(Access {
                world: Arc::downgrade(&world.live),
                registry,
                chest: chest.clone(),
            }));
        }
    }
}

impl PlayerEntities {
    fn owned_ender(&self, id: i32) -> Option<Arc<Access>> {
        let (entity, access) = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            (peer.entity.clone(), peer.ender.clone()?)
        };
        (!entity.is_retired() && access.world.upgrade()?.owns(entity.chunk())).then_some(access)
    }

    /// Only the current player owner can inspect the visible prefix.
    pub fn ender_chest(&self, id: i32) -> Option<EnderSnapshot> {
        let access = self.owned_ender(id)?;
        let state = access.chest.0.lock().ok()?;
        (!state.sealed).then(|| state.snapshot())
    }

    /// Read the visible prefix of an active login from any thread.
    pub fn ender_chest_snapshot(&self, id: i32) -> Option<EnderSnapshot> {
        let access = {
            let peers = self.peers.upgrade()?;
            let peers = peers.lock().ok()?;
            let peer = self.peer(&peers, id)?;
            if peer.entity.is_retired() {
                return None;
            }
            peer.ender.clone()?
        };
        let state = access.chest.0.lock().ok()?;
        (!state.sealed).then(|| state.snapshot())
    }

    /// Apply one full visible edit atomically. Rejected edits leave every
    /// slot untouched, including any rows outside the current permission.
    pub fn update_ender_chest(&self, id: i32, revision: u64, slots: &[Option<Item>]) -> bool {
        let Some(access) = self.owned_ender(id) else {
            return false;
        };
        if slots.len() > 54
            || slots
                .iter()
                .flatten()
                .any(|item| crate::drops::stack_limit(item, &access.registry).is_err())
        {
            return false;
        }
        access.chest.commit(revision, slots).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn off_owner_snapshot_reads_visible_slots_of_active_login() {
        let dir = tempfile::tempdir().unwrap();
        let (mut world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        world.registry = Some(Arc::new(
            RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap(),
        ));
        let roster = Roster::default();
        let profile = Profile {
            name: "Chest".into(),
            id: [4; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile).unwrap().unwrap();
        let mut slots = vec![None; 27];
        slots[0] = Some(Item::new("diamond", 3).unwrap());
        slots[9] = Some(Item::new("diamond", 4).unwrap());
        let chest = EnderChest::new(slots);
        chest.0.lock().unwrap().visible = 9;
        slot.attach_ender(&world, &chest);
        let id = slot.id;
        let players = roster.entities();

        let snapshot = players.ender_chest_snapshot(id).unwrap();
        assert_eq!(snapshot.slots.len(), 9);
        assert_eq!(snapshot.slots[0], Some(Item::new("diamond", 3).unwrap()));
        assert!(players.ender_chest(id).is_none());
        assert!(!players.update_ender_chest(id, snapshot.revision, &[const { None }; 9]));
        assert_eq!(players.ender_chest_snapshot(id), Some(snapshot));

        chest.seal();
        assert!(players.ender_chest_snapshot(id).is_none());
        drop(slot);
        assert!(players.ender_chest_snapshot(id).is_none());
        executor.shutdown().unwrap();
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn owner_edits_reject_stale_hidden_invalid_and_retired_requests() {
        let dir = tempfile::tempdir().unwrap();
        let (mut world, executor) = World::open(dir.path(), TickRate::new(200.).unwrap()).unwrap();
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap());
        world.registry = Some(registry.clone());
        let roster = Roster::default();
        let profile = Profile {
            name: "Chest".into(),
            id: [4; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile).unwrap().unwrap();
        let chest = EnderChest::default();
        slot.attach_ender(&world, &chest);
        let snapshot = chest
            .open(
                EnderRows {
                    visible: 1,
                    stored: 3,
                },
                [42, 64, 40],
                &registry,
            )
            .unwrap();
        let id = slot.id;
        let players = roster.entities();
        assert!(players.ender_chest(id).is_none());
        assert!(!players.update_ender_chest(id, snapshot.revision, &snapshot.slots));
        let owner = players.clone();
        slot.on_owner(&world.live, move || {
            let mut view = owner.ender_chest(id).unwrap();
            assert_eq!(view, snapshot);
            let mut extra = view.slots.clone();
            extra.push(Some(Item::new("diamond", 1).unwrap()));
            assert!(!owner.update_ender_chest(id, view.revision, &extra));
            view.slots[1] = Some(Item::new("diamond", 1).unwrap());
            view.slots[4] = Some(Item::new("iron_pickaxe", 2).unwrap());
            assert!(!owner.update_ender_chest(id, view.revision, &view.slots));
            assert_eq!(owner.ender_chest(id).unwrap(), snapshot);
            view.slots[4] = None;
            assert!(owner.update_ender_chest(id, view.revision, &view.slots));
            assert!(!owner.update_ender_chest(id, snapshot.revision, &snapshot.slots));
            assert_eq!(owner.ender_chest(id).unwrap().slots, view.slots);
        })
        .unwrap();
        chest.seal();
        slot.on_owner(&world.live, move || {
            assert!(players.ender_chest(id).is_none());
        })
        .unwrap();
        drop(slot);
        executor.shutdown().unwrap();
    }

    #[test]
    fn hidden_rows_survive_permission_changes_and_follow_storage_policy_on_reload() {
        for persist in [true, false] {
            let mut config = PurpurContainers {
                ender_chest_six_rows: true,
                ender_chest_permission_rows: true,
                ender_chest_persist_hidden_rows: persist,
                ..Default::default()
            };
            assert_eq!(EnderRows::try_resolve(&config, |_| None), None);
            let mut player =
                PlayerData::new_creative("Player", [3; 16], Pose::default().into()).unwrap();
            let mut stacks = player.ender_items().unwrap();
            stacks[53] = Some(Item::new("diamond", 11).unwrap());
            player.set_ender_items(&stacks).unwrap();
            let chest = EnderChest::load(&player, &config).unwrap();
            chest.save(&mut player).unwrap();
            assert_eq!(player.ender_items().unwrap(), stacks);

            let rows = EnderRows::resolve(&config, |key| key.ends_with(".one"));
            {
                let mut state = chest.0.lock().unwrap();
                state.visible = usize::from(rows.visible) * 9;
                state.stored = usize::from(rows.stored) * 9;
            }
            let mut menu = vec![None; usize::from(rows.visible) * 9];
            menu[8] = Some(Item::new("iron_ingot", 4).unwrap());
            let revision = chest.commit(0, &menu).unwrap();
            assert!(chest.commit(0, &vec![None; 9]).is_none());
            assert!(chest.commit(revision, &vec![None; 54]).is_none());
            chest.save(&mut player).unwrap();
            let next = EnderChest::load(&player, &config).unwrap();
            assert_eq!(next.0.lock().unwrap().slots[8], menu[8]);
            assert_eq!(next.0.lock().unwrap().slots[53].is_some(), persist);
            assert_eq!(chest.0.lock().unwrap().slots[53], stacks[53]);

            chest.0.lock().unwrap().stored = 54;
            chest.save(&mut player).unwrap();
            assert_eq!(player.ender_items().unwrap()[53], stacks[53]);
            config.ender_chest_six_rows = false;
            let vanilla = EnderChest::load(&player, &config).unwrap();
            assert_eq!(vanilla.0.lock().unwrap().stored, 27);
            assert_eq!(vanilla.0.lock().unwrap().slots.len(), 27);
            vanilla.save(&mut player).unwrap();
            assert!(player.ender_items().unwrap()[53].is_none());
        }
    }
}
