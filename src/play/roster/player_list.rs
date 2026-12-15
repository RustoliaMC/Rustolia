//! Canvas player list latency updates, driven by the global owner. Only the
//! receiver's connection writes to its socket. Share the default latency
//! packet and filter customized views against the same membership snapshot.
use super::*;
use std::collections::HashMap;

struct Member {
    visibility: Option<Arc<visibility::Visibility>>,
    uuid: [u8; 16],
    latency: i32,
    updates: mpsc::SyncSender<Arc<[u8]>>,
}

struct Cycle {
    interval: i32,
    // Allocate only populated buckets, even for a long configured period.
    buckets: HashMap<i32, Vec<i32>>,
}

impl Cycle {
    fn index(&self, uuid: [u8; 16]) -> i32 {
        let hash = uuid
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0, |hash, bytes| hash ^ i32::from_be_bytes(*bytes));
        hash.rem_euclid(self.interval)
    }
}

#[derive(Default)]
pub(super) struct PlayerList {
    cycle: Option<Cycle>,
    cursor: i32,
    order: Vec<i32>,
    players: HashMap<i32, Member>,
}

impl PlayerList {
    fn new(alternative: bool, interval: i32) -> io::Result<Self> {
        if interval <= 0 {
            return Err(invalid("player-info-send-interval must be positive"));
        }
        Ok(Self {
            cycle: alternative.then(|| Cycle {
                interval,
                buckets: HashMap::new(),
            }),
            ..Self::default()
        })
    }

    pub(super) fn add(
        &mut self,
        id: i32,
        uuid: [u8; 16],
        latency: i32,
        updates: mpsc::SyncSender<Arc<[u8]>>,
    ) {
        self.order.push(id);
        self.players.insert(
            id,
            Member {
                visibility: None,
                uuid,
                latency,
                updates,
            },
        );
        if let Some(cycle) = &mut self.cycle {
            cycle.buckets.entry(cycle.index(uuid)).or_default().push(id);
        }
    }

    pub(super) fn add_visible(
        &mut self,
        visibility: Arc<visibility::Visibility>,
        id: i32,
        uuid: [u8; 16],
        latency: i32,
        updates: mpsc::SyncSender<Arc<[u8]>>,
    ) {
        self.add(id, uuid, latency, updates);
        self.players.get_mut(&id).unwrap().visibility = Some(visibility);
    }

    pub(super) fn remove(&mut self, id: i32) {
        let Some(player) = self.players.remove(&id) else {
            return;
        };
        self.order.retain(|&target| target != id);
        if let Some(cycle) = &mut self.cycle {
            let index = cycle.index(player.uuid);
            let bucket = cycle.buckets.get_mut(&index).unwrap();
            let pos = bucket.iter().position(|&target| target == id).unwrap();
            bucket.swap_remove(pos);
            if bucket.is_empty() {
                cycle.buckets.remove(&index);
            }
        }
    }

    fn tick(&mut self, mut deliver: impl FnMut(i32, &Member, &Arc<[u8]>)) {
        let bucket = if let Some(cycle) = &self.cycle {
            let current = self.cursor;
            self.cursor = (self.cursor + 1) % cycle.interval;
            let Some(ids) = cycle.buckets.get(&current) else {
                return;
            };
            Some(ids)
        } else {
            self.cursor += 1;
            // PlayerList.tick uses ++counter > 600 on the default path.
            if self.cursor <= 600 {
                return;
            }
            self.cursor = 0;
            None
        };
        if self.order.is_empty() {
            return;
        }
        let defaults_hidden = self
            .players
            .values()
            .any(|m| m.visibility.as_ref().is_some_and(|s| s.hidden()));
        let encode = |viewer: Option<&visibility::Visibility>| -> Arc<[u8]> {
            let mut data = Vec::with_capacity(4 + 19 * self.order.len());
            data.push(1 << 4);
            let mut ids = Vec::new();
            let targets = if let Some(viewer) = viewer {
                ids.extend(self.order.iter().copied().filter(|id| {
                    self.players[id]
                        .visibility
                        .as_ref()
                        .is_none_or(|s| viewer.sees(*id, s))
                }));
                &ids
            } else {
                &self.order
            };
            put_varint(&mut data, targets.len());
            for id in targets {
                let member = &self.players[id];
                data.extend(member.uuid);
                put_varint(&mut data, member.latency as u32 as usize);
            }
            data.into()
        };
        let mut common = None;
        let mut send = |id| {
            let member = &self.players[&id];
            if let Some(viewer) = member.visibility.as_deref()
                && (defaults_hidden || viewer.customized())
            {
                deliver(id, member, &encode(Some(viewer)));
            } else {
                deliver(id, member, common.get_or_insert_with(|| encode(None)));
            }
        };
        if let Some(ids) = bucket {
            for &id in ids.iter().rev() {
                send(id);
            }
        } else {
            for &id in &self.order {
                send(id);
            }
        }
    }
}

impl Roster {
    pub(in crate::play) fn start(world: &World, settings: &PlaySettings) -> io::Result<Self> {
        let list = Arc::new(Mutex::new(PlayerList::new(
            settings.alternative_player_list_tick,
            settings.player_info_send_interval,
        )?));
        let weak = Arc::downgrade(&list);
        world
            .live
            .schedule_global(1, Some(1), move |_, _| {
                if let Some(list) = weak.upgrade() {
                    list.lock().unwrap().tick(|_, member, packet| {
                        // A stalled socket must never block simulation or accumulate
                        // an unbounded history of old latency measurements.
                        let _ = member.updates.try_send(packet.clone());
                    });
                }
            })
            .map_err(io::Error::other)?;
        let roster = Self {
            list,
            operators: settings.operators.clone(),
            verified: settings.verifier.is_some(),
            controls: settings.controls.clone(),
            ..Default::default()
        };
        world
            .effects
            .attach(roster.entities_for(world.dimension()))?;
        Ok(roster)
    }
}

impl Slot {
    pub(in crate::play) fn set_latency(&self, millis: i32) {
        // The region owner adds the member only when its first pose is
        // published. Preserve configuration and early play measurements.
        if let Some(peer) = self.roster.peers.lock().unwrap().get_mut(&self.id) {
            if let Some(info) = peer.connection.as_mut() {
                Arc::make_mut(info).latency = millis;
            }
            if peer.pose.is_none() {
                peer.initial_latency = millis;
                return;
            }
        }
        if let Some(member) = self.roster.list.lock().unwrap().players.get_mut(&self.id) {
            member.latency = millis;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: [[u8; 16]; 4] = [
        0xffffffffffffffff0000000000000002_u128.to_be_bytes(),
        i128::MIN.to_be_bytes(),
        9_u128.to_be_bytes(),
        16_u128.to_be_bytes(),
    ];

    fn add(list: &mut PlayerList, id: i32) {
        list.add(id, IDS[id as usize], 0, mpsc::sync_channel(1).0);
    }

    #[test]
    fn sparse_buckets_use_signed_uuid_hash_and_release_empty_entries() {
        assert!(PlayerList::new(false, 0).is_err());
        assert!(PlayerList::new(true, -1).is_err());
        let mut list = PlayerList::new(true, i32::MAX).unwrap();
        add(&mut list, 1);
        let cycle = list.cycle.as_ref().unwrap();
        assert_eq!(cycle.index(IDS[1]), i32::MAX - 1);
        assert_eq!(cycle.buckets.len(), 1);
        list.remove(1);
        list.remove(1);
        assert!(list.cycle.unwrap().buckets.is_empty());
    }

    #[test]
    fn targets_share_a_frame_and_the_default_ignores_the_configured_interval() {
        let mut list = PlayerList::new(false, 2).unwrap();
        for id in 0..4 {
            add(&mut list, id);
        }
        for _ in 0..600 {
            list.tick(|_, _, _| panic!("sent early"));
        }
        let mut frames = Vec::new();
        list.tick(|_, _, frame| frames.push(frame.clone()));
        assert_eq!(frames.len(), 4);
        assert!(frames.iter().all(|frame| Arc::ptr_eq(frame, &frames[0])));
        assert_eq!(frames[0][..2], [16, 4]);
        assert_eq!(frames[0].len(), 2 + 4 * 17);
    }

    #[test]
    #[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
    fn canvas_player_list_timing_recipients_and_latency_frames() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("list.bin");
        let status = std::process::Command::new("./gradlew")
            .args([
                "--quiet",
                "--no-configuration-cache",
                "-I",
                "parity/playerlist/trace.gradle",
                ":canvas-server:rustoliaPlayerListTrace",
            ])
            .arg(format!("-PrustoliaTrace={}", file.display()))
            .status()
            .unwrap();
        assert!(status.success());
        let trace = std::fs::read(file).unwrap();
        let mut input = trace.as_slice();
        fn int(input: &mut &[u8]) -> i32 {
            i32::from_be_bytes(input.split_off(..4).unwrap().try_into().unwrap())
        }
        let mut packets = 0;
        for (alternative, ticks) in [(false, 1203), (true, 49)] {
            let mut list = PlayerList::new(alternative, 7).unwrap();
            for id in 0..4 {
                add(&mut list, id);
            }
            for tick in 1..=ticks {
                match tick {
                    11 => list.remove(0),
                    617 => list.remove(2),
                    25 | 30 | 35 if alternative => list.remove((tick - 20) / 5),
                    40 => add(&mut list, 0),
                    _ => {}
                }
                for (id, member) in &mut list.players {
                    member.latency = tick + 128 * id;
                }
                let n = int(&mut input);
                let mut count = 0;
                list.tick(|id, _, packet| {
                    assert_eq!(id, int(&mut input), "recipient at tick {tick}");
                    let size = int(&mut input) as usize;
                    let frame = input.split_off(..size).unwrap();
                    assert_eq!(frame[0], 71);
                    assert_eq!(&frame[1..], packet.as_ref(), "packet at tick {tick}");
                    count += 1;
                });
                assert_eq!(n, count, "deliveries at tick {tick}");
                packets += count;
            }
        }
        assert!(input.is_empty());
        assert_eq!(packets, 22);
    }
}
