//! MapItemSavedData's player decorations are ordered by first insertion.
//! Only the already-projected marker crosses connection boundaries. No world
//! data, roster or socket operations run while holding this lock.
use super::{Arc, BTreeMap, Holder, MapData, Marker, Player, Pose, Session, player_marker};
use std::sync::Mutex;

#[derive(Default)]
pub(in crate::play) struct Carriers(Mutex<BTreeMap<i32, Vec<Decoration>>>);

impl Carriers {
    pub(in crate::play) fn count(&self, id: i32) -> usize {
        self.0.lock().unwrap().get(&id).map_or(0, Vec::len)
    }
}

struct Decoration {
    owner: i32,
    marker: Marker,
    hidden: bool,
}

pub(super) struct Carrier<'a> {
    pub(super) carriers: &'a Arc<Carriers>,
    pub(super) owner: i32,
    pub(super) pose: Pose,
    pub(super) joined: bool,
    pub(super) hidden: bool,
}

impl<'a> Carrier<'a> {
    pub(super) fn new(session: &Session<'a>, player: &Player) -> Self {
        Self {
            carriers: &session.world.carriers,
            owner: session.slot.id,
            pose: player.pose,
            joined: player.confirmed.is_some()
                && !player.waiting
                && session.slot.kick_message().is_none(),
            hidden: hidden(player),
        }
    }
}

fn hidden(player: &Player) -> bool {
    // VanillaItemTagsProvider: MAP_INVISIBILITY_EQUIPMENT is just carved
    // pumpkin. Both hands are excluded. Custom tag overrides aren't loaded.
    player.inventory[36..40]
        .iter()
        .flatten()
        .any(|item| item.id == "minecraft:carved_pumpkin")
}

#[test]
fn map_invisibility_uses_equipment_but_neither_hand() {
    let mut player = Player::default();
    let pumpkin = super::Item::new("carved_pumpkin", 1).unwrap();
    player.inventory[0] = Some(pumpkin.clone());
    player.inventory[40] = Some(pumpkin.clone());
    assert!(!hidden(&player));
    player.inventory[39] = Some(pumpkin);
    assert!(hidden(&player));
}

/// Owned by exactly one connection's holder. Releasing a map and leaving
/// the play loop (including socket errors) both withdraw its decoration.
pub(super) struct Membership {
    carriers: Arc<Carriers>,
    map: i32,
    owner: i32,
}

impl Membership {
    fn remove(&self, maps: &mut BTreeMap<i32, Vec<Decoration>>) {
        if let Some(rows) = maps.get_mut(&self.map) {
            rows.retain(|d| d.owner != self.owner);
            if rows.is_empty() {
                maps.remove(&self.map);
            }
        }
    }
}

impl Drop for Membership {
    fn drop(&mut self) {
        self.remove(&mut self.carriers.0.lock().unwrap());
    }
}

impl Holder {
    pub(super) fn observe(&mut self, id: i32, map: &MapData, carrier: &Carrier<'_>) {
        let membership = self.membership.get_or_insert_with(|| Membership {
            carriers: carrier.carriers.clone(),
            owner: carrier.owner,
            map: id,
        });
        let dimension = self.dimension.map_or(super::OVERWORLD, |d| d.id());
        let local = self
            .carried
            .then(|| player_marker(map, carrier.pose, dimension, self.game_time))
            .flatten();
        let mut maps = membership.carriers.0.lock().unwrap();
        if let Some(icon) = local {
            let rows = maps.entry(id).or_default();
            let next = Decoration {
                owner: carrier.owner,
                marker: icon,
                hidden: !carrier.joined || carrier.hidden,
            };
            if let Some(old) = rows.iter_mut().find(|row| row.owner == carrier.owner) {
                *old = next;
            } else {
                rows.push(next);
            }
        } else {
            membership.remove(&mut maps);
        }
        // Map visibility is independent of chunk distance and ChunkMap's
        // entity pairing switch. The native host has no per-viewer Bukkit
        // canSee/vanish hook. Neither side shares before confirming join.
        let visible = maps
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|row| row.owner == carrier.owner || (carrier.joined && !row.hidden))
            .map(|row| row.marker)
            .chain(
                self.target
                    .and_then(|entry| super::fixed_marker(map, entry, 180., self.game_time)),
            )
            .chain(self.frames.iter().copied());
        if !visible.clone().eq(self.markers.iter().copied()) {
            self.markers.clear();
            self.markers.extend(visible);
            self.dirty_marker = true;
        }
    }
}
