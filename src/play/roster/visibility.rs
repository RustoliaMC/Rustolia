//! A player's default visibility is independent of whether a viewer lists
//! them in the tab overlay. Only an actual hide unpairs the entity.
use super::*;
use crate::nbt::{Limits, Tag, read_network_prefix};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Default, PartialEq)]
pub(in crate::play) struct Display {
    pub name: Option<Arc<[u8]>>,
    pub order: i32,
}

#[derive(Default)]
pub(in crate::play) struct Visibility {
    hidden: AtomicBool,
    inverted: Mutex<HashSet<i32>>,
    // A mob's network id can be reused after unload. Visibility follows
    // the UUID, including when the same mob changes dimensions.
    hidden_mobs: Mutex<Arc<HashSet<[u8; 16]>>>,
    // Effective pairings, independent of the tab list and plugin defaults.
    tracked: Mutex<HashSet<(i32, [u8; 16])>>,
    unlisted: Mutex<HashSet<[u8; 16]>>,
    display: Mutex<Display>,
    header: Mutex<Option<Vec<u8>>>,
}

impl Visibility {
    pub(super) fn hidden(&self) -> bool {
        self.hidden.load(Ordering::Acquire)
    }
    pub(super) fn customized(&self) -> bool {
        !self.inverted.lock().unwrap().is_empty()
    }
    pub(super) fn sees(&self, id: i32, target: &Self) -> bool {
        std::ptr::eq(self, target) || target.hidden() == self.inverted.lock().unwrap().contains(&id)
    }
    pub(in crate::play) fn hidden_mobs(&self) -> Arc<HashSet<[u8; 16]>> {
        self.hidden_mobs.lock().unwrap().clone()
    }

    pub(super) fn forget(&self, id: i32) {
        self.inverted.lock().unwrap().remove(&id);
    }
    pub(in crate::play) fn track(&self, id: i32, uuid: [u8; 16]) {
        self.tracked.lock().unwrap().insert((id, uuid));
    }
    pub(in crate::play) fn untrack(&self, id: i32, uuid: [u8; 16]) {
        self.tracked.lock().unwrap().remove(&(id, uuid));
    }
    pub(in crate::play) fn reset_tracking(&self) {
        self.tracked.lock().unwrap().clear();
    }
    pub(in crate::play) fn listed(&self, uuid: [u8; 16]) -> bool {
        !self.unlisted.lock().unwrap().contains(&uuid)
    }
    pub(in crate::play) fn display(&self) -> Display {
        self.display.lock().unwrap().clone()
    }
    pub(in crate::play) fn take_header(&self) -> Option<Vec<u8>> {
        self.header.lock().unwrap().take()
    }
}

fn components(mut data: &[u8], count: usize) -> bool {
    if data.len() > 1024 * 1024 {
        return false;
    }
    for _ in 0..count {
        let Ok((Tag::Compound(_) | Tag::String(_) | Tag::List(_), len)) =
            read_network_prefix(data, Limits::default())
        else {
            return false;
        };
        data = &data[len..];
    }
    data.is_empty()
}

impl PlayerEntities {
    pub fn tracks(&self, viewer: i32, id: i32, uuid: [u8; 16]) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        peers.get(&viewer).is_some_and(|peer| {
            !peer.quitting
                && peer
                    .visibility
                    .tracked
                    .lock()
                    .unwrap()
                    .contains(&(id, uuid))
        })
    }

    fn presentation_for(&self, id: i32) -> Option<Arc<Visibility>> {
        self.peers
            .upgrade()?
            .lock()
            .unwrap()
            .get(&id)
            .map(|p| p.visibility.clone())
    }
    pub fn set_mob_visibility(&self, viewer: i32, target: [u8; 16], visible: bool) -> bool {
        let Some(state) = self.presentation_for(viewer) else {
            return false;
        };
        let mut hidden = state.hidden_mobs.lock().unwrap();
        if visible {
            Arc::make_mut(&mut hidden).remove(&target);
        } else {
            Arc::make_mut(&mut hidden).insert(target);
        }
        true
    }

    pub fn visible_by_default(&self, target: i32) -> bool {
        self.presentation_for(target)
            .is_some_and(|target| !target.hidden())
    }
    pub fn set_visible_by_default(&self, target: i32, visible: bool) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        let Some(peer) = peers.get(&target) else {
            return false;
        };
        if peer.visibility.hidden.swap(!visible, Ordering::AcqRel) == visible {
            for viewer in peers.values() {
                viewer.visibility.forget(target)
            }
        }
        true
    }
    pub fn set_visibility_inverted(&self, viewer: i32, target: i32, inverted: bool) -> bool {
        if viewer == target {
            return false;
        }
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        if !peers.contains_key(&target) {
            return false;
        }
        let Some(viewer) = peers.get(&viewer) else {
            return false;
        };
        let mut set = viewer.visibility.inverted.lock().unwrap();
        if inverted {
            set.insert(target)
        } else {
            set.remove(&target)
        }
    }
    pub fn can_see(&self, viewer: i32, target: i32) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        let (Some(v), Some(t)) = (peers.get(&viewer), peers.get(&target)) else {
            return false;
        };
        v.visibility.sees(target, &t.visibility)
    }
    pub fn set_listed(&self, viewer: i32, target: i32, listed: bool) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        let (Some(v), Some(t)) = (peers.get(&viewer), peers.get(&target)) else {
            return false;
        };
        if !v.visibility.sees(target, &t.visibility) {
            return false;
        }
        let mut set = v.visibility.unlisted.lock().unwrap();
        if listed {
            set.remove(&t.profile.id)
        } else {
            set.insert(t.profile.id)
        }
    }
    pub fn is_listed(&self, viewer: i32, target: i32) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        let (Some(v), Some(t)) = (peers.get(&viewer), peers.get(&target)) else {
            return false;
        };
        v.visibility.listed(t.profile.id)
    }
    pub fn set_list_name(&self, id: i32, component: Option<Vec<u8>>) -> bool {
        let Some(target) = self.presentation_for(id) else {
            return false;
        };
        if component.as_ref().is_some_and(|data| !components(data, 1)) {
            return false;
        }
        target.display.lock().unwrap().name = component.map(Arc::from);
        true
    }
    pub fn set_list_order(&self, id: i32, order: i32) -> bool {
        let Some(target) = self.presentation_for(id) else {
            return false;
        };
        if order < 0 {
            return false;
        }
        target.display.lock().unwrap().order = order;
        true
    }
    pub fn set_list_header(&self, id: i32, payload: Vec<u8>) -> bool {
        let Some(target) = self.presentation_for(id) else {
            return false;
        };
        if !components(&payload, 2) {
            return false;
        }
        *target.header.lock().unwrap() = Some(payload);
        true
    }
}

impl Roster {
    pub(in crate::play) fn visible_profiles(&self, viewer: i32) -> Vec<Profile> {
        let peers = self.peers.lock().unwrap();
        let Some(v) = peers.get(&viewer) else {
            return vec![];
        };
        peers
            .iter()
            .filter(|(id, t)| {
                **id == viewer
                    || (t.pose.is_some() && !t.quitting && v.visibility.sees(**id, &t.visibility))
            })
            .map(|(_, p)| p.profile.clone())
            .collect()
    }
}

impl Slot {
    pub(in crate::play) fn sees_sender(&self, uuid: [u8; 16]) -> bool {
        self.roster
            .peers
            .lock()
            .unwrap()
            .iter()
            .any(|(&id, p)| p.profile.id == uuid && self.visibility.sees(id, &p.visibility))
    }
}
