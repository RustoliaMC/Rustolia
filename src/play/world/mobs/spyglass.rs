//! PlayerPredicate.lookingAt selects the nearest entity on the view ray
//! before testing line of sight from the player's eyes to that entity's eyes.
use super::*;
use crate::registry::CollisionBox;
use crate::targeting::{clear_path, clip_entity};

type Point = [f64; 3];

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn any_group<T>(
    groups: &Mutex<HashMap<ChunkPos, T>>,
    keys: &[ChunkPos],
    test: impl FnMut(&T) -> bool,
) -> bool {
    let groups = groups.lock().unwrap();
    keys.iter().filter_map(|key| groups.get(key)).any(test)
}

impl World {
    pub(in crate::play) fn spyglass_target(
        &self,
        view: TrackingView<'_>,
        from: Point,
        end: Point,
        players: impl FnOnce() -> Vec<CollisionBox>,
    ) -> Option<&'static str> {
        let sim = self.mobs.get()?;
        // Limit even very large send distances to columns along this ray.
        // The adjacent columns account for bodies crossing a chunk edge.
        let columns = |a: f64, b: f64| {
            ((a.min(b).floor() as i32 >> 4) - 1)..=((a.max(b).floor() as i32 >> 4) + 1)
        };
        let keys: Vec<_> = columns(from[0], end[0])
            .flat_map(|x| columns(from[2], end[2]).map(move |z| ChunkPos::new(x, z)))
            .filter(|&key| view.visible(key))
            .collect();
        let groups: Vec<_> = {
            let state = sim.state.lock().unwrap();
            keys.iter()
                .filter_map(|key| state.by_chunk.get(key).cloned())
                .collect()
        };
        let mut nearest = f64::INFINITY;
        let mut target = None;
        let mut visit = |body, candidate| {
            if let Some(hit) = clip_entity(from, end, body) {
                let d = distance(from, hit);
                if d < nearest {
                    nearest = d;
                    target = candidate;
                }
            }
        };
        for group in groups {
            for mob in group.iter() {
                let id = mob.kind.id();
                let subject =
                    matches!(id, "minecraft:parrot" | "minecraft:ghast").then(|| (id, mob.eyes()));
                visit(mob.body(mob.pose.pos), subject);
            }
        }
        if let Some(dragon) = self.dragon().filter(|d| view.visible(d.pose.chunk())) {
            let [x, y, z] = dragon.pose.pos;
            let body = CollisionBox {
                min: [x - 8., y, z - 8.],
                max: [x + 8., y + 8., z + 8.],
            };
            visit(
                body,
                Some(("minecraft:ender_dragon", [x, y + f64::from(6.8f32), z])),
            );
            for i in 0..8 {
                visit(dragon.part_box(i), None);
            }
        }
        let (id, eyes) = target?;
        let nearer =
            |body| clip_entity(from, end, body).is_some_and(|hit| distance(from, hit) < nearest);
        if players().into_iter().any(nearer)
            || any_group(&sim.stands, &keys, |g| g.iter().any(|e| nearer(e.body())))
            || any_group(&sim.boats, &keys, |g| g.iter().any(|e| nearer(e.body())))
            || any_group(&sim.shots, &keys, |g| {
                g.iter().any(|e| nearer(e.shot.body()))
            })
            || any_group(&sim.falls, &keys, |g| g.iter().any(|e| nearer(e.body())))
            || any_group(&sim.tnt, &keys, |g| g.iter().any(|e| nearer(e.body())))
            || self
                .ground
                .get()
                .is_some_and(|ground| ground.obscures_view(&keys, nearer))
            || sim.all_crystals().iter().any(|e| nearer(e.bounds()))
            || self.item_frames(view).iter().any(|e| nearer(e.bounds()))
            || self.paintings(view).iter().any(|e| nearer(e.bounds()))
            || distance(from, eyes) > 128. * 128.
        {
            return None;
        }
        // Read published snapshots only. An unseen or unloaded column must
        // neither load from disk nor count as an unobstructed view.
        let mut columns = HashMap::new();
        clear_path(&sim.registry, from, eyes, |[x, y, z]| {
            let key = ChunkPos::new(x >> 4, z >> 4);
            if !view.visible(key) {
                return None;
            }
            let column = columns
                .entry(key)
                .or_insert_with(|| {
                    let snapshot = self.index.lock().unwrap().get(&key)?.upgrade()?;
                    Some(snapshot.read().unwrap().clone())
                })
                .as_ref()?;
            sim.registry.block_id(column.block(x, y, z)?)
        })?
        .then_some(id)
    }
}
