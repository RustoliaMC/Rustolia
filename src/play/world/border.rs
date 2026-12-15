//! A dimension has one border. Its interpolation clock is level game time,
//! including when a region freezes. The global owner serializes mutations.
//! Each login keeps a cursor so one connection cannot consume another's events.
use super::{Mutex, Save, VecDeque};
use crate::level::BuiltinDimension;
use crate::level::{
    BorderState, WorldBorder,
    saved::{self, SavedLevel},
};
use crate::nbt::{Compound, Tag};
use crate::play::GameRuleAccess;
use crate::protocol::{Packet, put_varint};
use crate::scheduler::TickWorld;
use std::{
    io,
    sync::{Arc, OnceLock, RwLock, Weak},
};

mod events;
use events::Transition;
pub use events::{BorderEdit, BorderEvent, BorderEvents};

struct Binding {
    owner: Weak<TickWorld>,
    clock: GameRuleAccess,
    dimension: BuiltinDimension,
    events: Option<BorderEvents>,
}

const FILE: &str = "world_border.dat";
const HISTORY: usize = 128;

pub(in crate::play) struct Live {
    pub limit: i32,
    binding: OnceLock<Binding>,
    journal: RwLock<Journal>,
    disk: Mutex<Disk>,
}

struct Journal {
    border: WorldBorder,
    revision: u64,
    updates: VecDeque<(u64, Packet)>,
    transition: Option<Transition>,
}

struct Disk {
    level: SavedLevel,
    previous: Option<Compound>,
    revision: u64,
    moving: bool,
}

fn changed(before: BorderState, after: BorderState) -> Option<Packet> {
    let id = if before.center_x != after.center_x || before.center_z != after.center_z {
        90
    } else if (before.size, before.lerp_time, before.lerp_target)
        != (after.size, after.lerp_time, after.lerp_target)
    {
        if after.lerp_time > 0 { 91 } else { 92 }
    } else if before.warning_time != after.warning_time {
        93
    } else if before.warning_blocks != after.warning_blocks {
        94
    } else {
        // Damage settings only affect server simulation.
        return None;
    };
    Some(update(id, after))
}

/// CraftPlayer also sends the lerp packet when switching to a static border.
pub(in crate::play) fn update(id: u32, state: BorderState) -> Packet {
    let mut payload = Vec::new();
    match id {
        90 => {
            payload.extend(state.center_x.to_be_bytes());
            payload.extend(state.center_z.to_be_bytes());
        }
        91 => {
            payload.extend(state.size.to_be_bytes());
            payload.extend(state.lerp_target.to_be_bytes());
            let mut n = state.lerp_time as u64;
            while n >= 128 {
                payload.push(n as u8 | 128);
                n >>= 7;
            }
            payload.push(n as u8);
        }
        92 => payload.extend(state.lerp_target.to_be_bytes()),
        93 => put_varint(&mut payload, state.warning_time as u32 as usize),
        94 => put_varint(&mut payload, state.warning_blocks as u32 as usize),
        _ => unreachable!(),
    }
    Packet { id, payload }
}

impl Live {
    pub(super) fn open(save: &Save, limit: i32) -> io::Result<Self> {
        let level = SavedLevel::open(save.root(), save.dimension())?;
        let previous = level.read(FILE)?;
        let border = match &previous {
            Some(root) => {
                let now = match root.get("Rustolia.GameTime") {
                    Some(Tag::Long(now)) => *now,
                    _ => save.border.initial_game_time(),
                };
                WorldBorder::from_nbt(root, now)?
            }
            None => save.border,
        };
        let moving = border.at(border.initial_game_time()).lerp_time > 0;
        Ok(Self {
            limit: limit.clamp(1, 29_999_984),
            binding: OnceLock::new(),
            journal: RwLock::new(Journal {
                border,
                revision: 0,
                updates: VecDeque::new(),
                transition: Transition::new(
                    border.initial_game_time(),
                    border.at(border.initial_game_time()),
                ),
            }),
            disk: Mutex::new(Disk {
                level,
                previous,
                revision: 0,
                moving,
            }),
        })
    }

    pub fn at(&self, tick: i64) -> BorderState {
        self.journal.read().unwrap().border.at(tick)
    }

    pub fn snapshot(&self, revision: &mut u64, tick: i64) -> BorderState {
        let journal = self.journal.read().unwrap();
        *revision = journal.revision;
        journal.border.at(tick)
    }

    pub fn initial(&self, revision: &mut u64, tick: i64) -> Vec<u8> {
        self.snapshot(revision, tick).initialize_body(self.limit)
    }

    pub fn updates(&self, cursor: &mut u64, tick: i64) -> Vec<Packet> {
        let journal = self.journal.read().unwrap();
        let before = *cursor;
        if before == journal.revision {
            return Vec::new();
        }
        *cursor = journal.revision;
        if before > journal.revision
            || journal
                .updates
                .front()
                .is_some_and(|(n, _)| *n > before.saturating_add(1))
        {
            return vec![Packet {
                id: 44,
                payload: journal.border.at(tick).initialize_body(self.limit),
            }];
        }
        journal
            .updates
            .iter()
            .filter(|(n, _)| *n > before)
            .map(|(_, p)| Packet {
                id: p.id,
                payload: p.payload.clone(),
            })
            .collect()
    }

    pub fn edit<R>(&self, tick: i64, apply: impl FnOnce(&mut BorderState) -> R) -> R {
        let mut journal = self.journal.write().unwrap();
        let before = journal.border.at(tick);
        let mut after = before;
        let reply = apply(&mut after);
        if before != after {
            let revision = journal.revision.wrapping_add(1);
            let update = changed(before, after);
            // Center and warning updates retain the exact interpolation
            // anchor. Repeated changes must not round the moving size.
            if (before.size, before.lerp_target, before.lerp_time)
                != (after.size, after.lerp_target, after.lerp_time)
            {
                journal.transition = Transition::new(tick, after);
            }
            journal.border = journal.border.edited(before, after, tick);
            journal.revision = revision;
            if let Some(packet) = update {
                if journal.updates.len() == HISTORY {
                    journal.updates.pop_front();
                }
                journal.updates.push_back((revision, packet));
            }
        }
        reply
    }

    pub fn save(&self, tick: i64) -> io::Result<()> {
        let mut disk = self.disk.lock().unwrap();
        let (state, revision) = {
            let journal = self.journal.read().unwrap();
            if disk.revision == journal.revision && !disk.moving {
                return Ok(());
            }
            (journal.border.at(tick), journal.revision)
        };
        let mut next = disk.previous.clone().unwrap_or_default();
        let mut data = match &disk.previous {
            Some(root) => saved::data(root)?.clone(),
            None => Compound::new(),
        };
        state.write(&mut data);
        next.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
        next.insert("data", Tag::Compound(data));
        next.insert("Rustolia.GameTime", Tag::Long(tick));
        disk.level.write(FILE, &next)?;
        disk.revision = revision;
        disk.moving = state.lerp_time > 0;
        disk.previous = Some(next);
        Ok(())
    }
}

impl super::World {
    /// WorldBorder.getCollisionShape is the complement of the rounded
    /// interior. Emit only the faces in the sweep, and let an entity that
    /// is already outside come back through its intersecting face.
    pub(in crate::play) fn border_obstacles(
        &self,
        origin: [f64; 3],
        query: crate::registry::CollisionBox,
        out: &mut Vec<crate::registry::CollisionBox>,
    ) {
        use crate::registry::CollisionBox;
        let edges = self
            .border_at(self.time.as_ref().map_or(0, |t| t.game_time()))
            .edges(self.border.limit);
        let extent = (query.max[0] - query.min[0])
            .max(query.max[2] - query.min[2])
            .max(1.);
        if [0, 2]
            .into_iter()
            .zip(edges)
            .any(|(i, [min, max])| origin[i] < min - extent || origin[i] >= max + extent)
        {
            return;
        }
        for (axis, [min, max]) in [0, 2].into_iter().zip(edges) {
            if query.min[axis] < min.floor() {
                let mut wall = CollisionBox {
                    min: [-1e9; 3],
                    max: [1e9; 3],
                };
                wall.max[axis] = min.floor();
                out.push(wall);
            }
            if query.max[axis] > max.ceil() {
                let mut wall = CollisionBox {
                    min: [-1e9; 3],
                    max: [1e9; 3],
                };
                wall.min[axis] = max.ceil();
                out.push(wall);
            }
        }
    }
}
