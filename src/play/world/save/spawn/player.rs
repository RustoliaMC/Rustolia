//! ServerPlayer.fudgeSpawnLocation chooses a column separately for each new
//! login and each respawn without a usable personal spawn point.
use super::*;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::registry::CollisionBox;
use crate::ticket::FULL_CHUNK_LEVEL;
use std::collections::HashSet;

const SEARCH: i32 = 5;
const ATTEMPTS: usize = 500;

// Reuse immutable owner snapshots within the search. Loading and generation
// run on the connection thread. Keep a bounded number of ticketed windows
// even with a very large respawn_radius.
#[derive(Default)]
struct Windows(Vec<PortalSnapshot>);

impl Windows {
    fn load(&mut self, world: &World, x: i32, z: i32, radius: i32) -> io::Result<&PortalSnapshot> {
        let columns = |axis: i32| ((axis - radius - 2) >> 4)..=((axis + radius + 2) >> 4);
        let area: Vec<_> = columns(z)
            .flat_map(|cz| columns(x).map(move |cx| (ChunkPos::new(cx, cz), FULL_CHUNK_LEVEL)))
            .collect();
        if let Some(i) = self
            .0
            .iter()
            .position(|view| area.iter().all(|&(key, _)| view.chunk(key).is_some()))
        {
            return Ok(&self.0[i]);
        }
        if self.0.len() == 8 {
            self.0.remove(0);
        }
        let view = world.portal_columns(ChunkPos::new(x >> 4, z >> 4), area)?;
        self.0.push(view);
        Ok(self.0.last().unwrap())
    }
}

fn centered([x, y, z]: [i32; 3]) -> [f64; 3] {
    [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]
}

fn clear_at(
    world: &World,
    view: &PortalSnapshot,
    registry: &RegistrySnapshot,
    pos @ [x, y, z]: [i32; 3],
) -> bool {
    let body = CollisionBox::standing(centered(pos));
    for u in x - 1..=x + 1 {
        for v in z - 1..=z + 1 {
            let Some(chunk) = view.chunk(ChunkPos::new(u >> 4, v >> 4)) else {
                return false;
            };
            for h in (y - 1).max(-64)..=(y + 2).min(319) {
                let Some(state) = chunk.block(u, h, v) else {
                    return false;
                };
                let Some(meta) = registry.chunk_metadata(state) else {
                    return false;
                };
                // noCollision(null, playerDimensions, true) includes liquids.
                // The centered player's feet and head occupy one column.
                if (x == u && z == v && (y..=y + 1).contains(&h) && meta.has_fluid)
                    || *state.name() == "minecraft:moving_piston"
                    || meta
                        .collision
                        .iter()
                        .any(|b| body.intersects(&b.translated([u, h, v].map(f64::from))))
                {
                    return false;
                }
            }
        }
    }
    let center = ChunkPos::new(x >> 4, z >> 4);
    let mut hulls = Vec::new();
    world.hull_obstacles(center, body, &mut hulls);
    hulls.is_empty()
        && !world.mob_snapshot(center).iter().any(|group| {
            group.iter().any(|mob| {
                mob.kind == crate::mobs::Kind::Shulker
                    && mob.health > 0.
                    && body.intersects(&mob.body(mob.pose.pos))
            })
        })
}

fn random_axis(
    random: &mut impl RandomSource,
    spawn: f64,
    radius: f64,
    [min, max]: [f64; 2],
    center: f64,
) -> i32 {
    let low = (min + 1.).max(spawn - radius);
    let width = (max - 1.).min(spawn + radius) - low;
    let selected = if width < 0. {
        center
    } else {
        width * random.next_double() + low
    };
    selected.floor() as i32
}

impl World {
    pub(in crate::play) fn player_spawn(&self, registry: &RegistrySnapshot) -> io::Result<Pose> {
        let shared = self.spawn();
        if self.builtin_dimension() != Some(level::BuiltinDimension::Overworld) || self.save.generator().is_none()
        {
            // Legacy lab worlds and partial Java copies have no generator.
            return Ok(shared);
        }
        let Some(time) = self.time.as_ref() else {
            return Ok(shared);
        };
        let mut windows = Windows::default();
        if *self.default_mode.lock().unwrap() != GameMode::Adventure {
            let mut random =
                LegacyRandomSource::new(getrandom::u64().map_err(io::Error::other)? as i64);
            let mut searched = HashSet::new();
            for _ in 0..ATTEMPTS {
                let radius = f64::from(time.rules().respawn_radius.max(0));
                let border = self.border_at(time.game_time());
                let [ew, ns] = border.edges(self.border.limit);
                let x = random_axis(&mut random, shared.pos[0], radius, ew, border.center_x);
                let z = random_axis(&mut random, shared.pos[2], radius, ns, border.center_z);
                if !searched.insert((x, z)) {
                    continue;
                }
                let view = windows.load(self, x, z, SEARCH)?;
                // Luminol tries the selected cell first, then scans NW to SE.
                let neighbors = (-SEARCH..=SEARCH)
                    .flat_map(|dz| (-SEARCH..=SEARCH).map(move |dx| (x + dx, z + dz)));
                for (u, v) in std::iter::once((x, z)).chain(neighbors) {
                    let Some(chunk) = view.chunk(ChunkPos::new(u >> 4, v >> 4)) else {
                        continue;
                    };
                    let Some(y) = spawn_column(chunk, registry, u, v)? else {
                        continue;
                    };
                    let pos = [u, y, v];
                    if crate::play::game::allowed(centered(pos))
                        && clear_at(self, view, registry, pos)
                    {
                        return Ok(Pose {
                            pos: centered(pos),
                            ..shared
                        });
                    }
                }
            }
        }
        // Adventure worlds and exhausted searches use the shared column.
        let [x, mut y, z] = shared.pos.map(|n| n.floor() as i32);
        let view = windows.load(self, x, z, 0)?;
        while y < 319 && !clear_at(self, view, registry, [x, y, z]) {
            y += 1;
        }
        while y > -63 && clear_at(self, view, registry, [x, y - 1, z]) {
            y -= 1;
        }
        Ok(Pose {
            pos: centered([x, y, z]),
            ..shared
        })
    }
}
