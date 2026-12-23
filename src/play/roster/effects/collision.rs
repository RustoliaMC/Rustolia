//! Ordinary entity pushes are accumulated for the connection's live player.
use super::*;
use crate::mobs::PlayerContact;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Push {
    life: Arc<AtomicU64>,
    epoch: u64,
    velocity: [f64; 3],
}

impl Peer {
    fn collision_contact(
        &self,
        id: i32,
        teams: &crate::play::time::teams::Teams,
    ) -> Option<PlayerContact> {
        let (pose, _) = self.pose?;
        if !self.mob_active
            || self.quitting
            || self.metadata.dead
            || self.mode == GameMode::Spectator
            || self.kick.get().is_some()
        {
            return None;
        }
        let team = teams.by_member(&self.profile.name);
        if team.is_some_and(|team| team.collision == 1) {
            return None;
        }
        Some(PlayerContact {
            id,
            pos: pose.pos,
            body: self.metadata.geometry().body(pose.pos),
            vehicle: self.metadata.vehicle,
            team: team.map(|team| team.name.clone()),
            rule: team.map_or(0, |team| team.collision),
            owned: false,
            impulse: [0.; 3],
        })
    }
}

impl PlayerEntities {
    pub(in crate::play) fn cramming_players(
        &self,
        teams: &crate::play::time::teams::Teams,
    ) -> Vec<PlayerContact> {
        let Some(peers) = self.peers.upgrade() else {
            return Vec::new();
        };
        self.iter(&peers.lock().unwrap())
            .filter_map(|(&id, peer)| peer.collision_contact(id, teams))
            .collect()
    }

    pub(in crate::play) fn entity_pushes(
        &self,
        live: &TickWorld,
        teams: &crate::play::time::teams::Teams,
        resolve: impl FnOnce(&mut [PlayerContact]),
    ) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let mut delivery = HashMap::new();
        let mut contacts: Vec<_> = self
            .iter(&peers.lock().unwrap())
            .filter_map(|(&id, peer)| {
                if !std::ptr::eq(peer.live.as_ptr(), live) {
                    return None;
                }
                let contact = peer.collision_contact(id, teams)?;
                delivery.insert(
                    id,
                    (
                        peer.effects.clone(),
                        peer.hit_epoch.clone(),
                        peer.hit_epoch.load(Ordering::Acquire),
                    ),
                );
                Some(contact)
            })
            .collect();
        for contact in &mut contacts {
            let [x, _, z] = contact.pos.map(|v| v.floor() as i32);
            contact.owned = live.owns(ChunkPos::new(x >> 4, z >> 4));
        }
        resolve(&mut contacts);
        for contact in contacts.into_iter().filter(|c| c.impulse != [0.; 3]) {
            let (inbox, life, epoch) = delivery.remove(&contact.id).unwrap();
            let mut pending = inbox.1.collision.lock().unwrap();
            if life.load(Ordering::Acquire) == epoch {
                if pending.as_ref().is_some_and(|push| push.epoch != epoch) {
                    *pending = None;
                }
                let push = pending.get_or_insert_with(|| Push {
                    life,
                    epoch,
                    velocity: [0.; 3],
                });
                for axis in [0, 2] {
                    push.velocity[axis] += contact.impulse[axis];
                }
            }
        }
    }
}

impl Receiver {
    pub(in crate::play) fn entity_push(&self) -> Option<[f64; 3]> {
        let inbox = self.0.borrow();
        let push = inbox.1.collision.lock().unwrap().take()?;
        (push.life.load(Ordering::Acquire) == push.epoch).then_some(push.velocity)
    }
}

#[test]
fn ordinary_push_delivery_accumulates_and_discards_a_previous_life() -> io::Result<()> {
    use crate::config::EntityCollisionMode;
    use crate::play::{CENTER, World};
    let root = tempfile::tempdir()?;
    let (world, executor) = World::open(root.path(), crate::tick::TickRate::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let roster = Roster::default();
    let reserve = |n| {
        roster
            .reserve(
                &world,
                &Profile {
                    id: [n; 16],
                    name: format!("Player{n}"),
                    properties: Vec::new(),
                },
            )
            .map(|slot| slot.unwrap())
    };
    let slots = [reserve(1)?, reserve(2)?];
    for (slot, x) in slots.iter().zip([40.25, 40.5]) {
        slot.publish(
            Pose {
                pos: [x, 70., 40.5],
                ..Default::default()
            },
            Default::default(),
            (GameMode::Survival, None),
            Default::default(),
            None,
            None,
            None,
        );
        slot.set_mob_active(true);
    }
    let players = roster.entities();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while players.mob_targets().len() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "player pose publication timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let deliver = || {
        let players = players.clone();
        let live = world.live.clone();
        Slot::on_region(&world.live, CENTER, move || {
            players.entity_pushes(&live, &Default::default(), |contacts| {
                crate::mobs::push_players(
                    contacts,
                    &mut HashMap::new(),
                    EntityCollisionMode::Vanilla,
                    false,
                    8,
                    true,
                    |_| true,
                    |_| None,
                );
            })
        })
    };
    deliver()?;
    deliver()?;
    let push = f64::from(0.05f32);
    assert_eq!(slots[0].effects.entity_push(), Some([-push, 0., 0.]));
    assert_eq!(slots[1].effects.entity_push(), Some([push, 0., 0.]));
    deliver()?;
    slots[0].set_mob_active(false);
    slots[0].set_mob_active(true);
    assert_eq!(slots[0].effects.entity_push(), None);
    assert_eq!(slots[1].effects.entity_push(), Some([push * 0.5, 0., 0.]));
    executor.shutdown().unwrap();
    Ok(())
}
