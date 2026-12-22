//! FarmlandBlock.fallOn runs after fall damage. Both kinds of landing use
//! the supporting column, including when only one edge of the body touches it.
use super::{BlockState, Patch, cell};
use crate::play::{EntityChangeBlockEvent, EntityChangeSource, HitMob, PlateEntity, PlateEvent};
use crate::random::RandomSource;
use crate::registry::{CollisionBox, RegistrySnapshot};

pub(in crate::play::world) enum Actor {
    Player(i32, [u8; 16]),
    Mob(i32, HitMob),
}

impl Patch<'_> {
    pub(super) fn allow_trample(&self, pos: [i32; 3], state: &BlockState, actor: Actor) -> bool {
        let key = cell(pos);
        if self.settings.disable_farmland_trampling
            || self.writing.contains(&key)
            || *state.name() != "minecraft:farmland"
            || self.block(pos).as_ref() != Some(state)
        {
            return false;
        }
        let Some(owner) = self.sim.owner.upgrade() else {
            return false;
        };
        if !owner.owns(key) {
            return false;
        }
        let chunk = &self.terrain[&key];
        // Pressure plates and farmland share the physical interaction hook.
        if let Some(physical) = &self.sim.plate_events {
            let entity = match &actor {
                Actor::Player(id, _) => PlateEntity::Player(*id),
                Actor::Mob(id, mob) => PlateEntity::Mob(*id, mob.clone()),
            };
            if !physical(PlateEvent {
                pos,
                chunk: chunk.clone(),
                owner: owner.clone(),
                inside: false,
                entity,
            }) {
                return false;
            }
        }
        self.sim
            .entity_change_block_events
            .as_ref()
            .is_none_or(|change| {
                let source = match actor {
                    Actor::Player(_, uuid) => EntityChangeSource::Player(uuid),
                    Actor::Mob(id, mob) => EntityChangeSource::Mob(id, mob),
                };
                change(EntityChangeBlockEvent {
                    pos,
                    old: state.clone(),
                    new: BlockState::new("minecraft:dirt"),
                    chunk: chunk.clone(),
                    owner,
                    source,
                    default_cancelled: false,
                })
            })
    }
}

pub(in crate::play) fn large_enough(body: CollisionBox) -> bool {
    let width = (body.max[0] - body.min[0]) as f32;
    let height = (body.max[1] - body.min[1]) as f32;
    width * width * height > 0.512f32
}

/// Farmland uses the level's random source independently of mob goals and
/// player combat. Short falls never qualify and 1.5 blocks guarantees dirt.
pub(in crate::play) fn roll(distance: f64) -> bool {
    distance >= 1.5
        || distance > 0.5
            && super::super::reward_random()
                .is_ok_and(|mut random| f64::from(random.next_float()) < distance - 0.5)
}

/// Entity.checkSupportingBlock tests a thin slice just below the feet,
/// retrying at the previous horizontal position when stepping off an edge.
/// Ties favor the greatest block position in Vec3i's Y, Z, X order.
pub(in crate::play) fn support(
    registry: &RegistrySnapshot,
    body: CollisionBox,
    pos: [f64; 3],
    old: [f64; 3],
    block: &dyn Fn(i32, i32, i32) -> Option<u32>,
) -> Option<[i32; 3]> {
    let find = |mut feet: CollisionBox| {
        feet.max[1] = feet.min[1];
        feet.min[1] -= 1e-6;
        let [x0, y0, z0] = feet.min.map(|v| v.floor() as i32 - 1);
        let [x1, y1, z1] = feet.max.map(|v| v.floor() as i32 + 1);
        let mut closest = None;
        let mut best = f64::INFINITY;
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let Some(shapes) = block(x, y, z).and_then(|id| registry.collision_boxes(id))
                    else {
                        continue;
                    };
                    let at = [x, y, z].map(f64::from);
                    if !shapes.iter().any(|s| s.translated(at).intersects(&feet)) {
                        continue;
                    }
                    let distance = pos
                        .into_iter()
                        .zip(at)
                        .map(|(value, base)| (value - (base + 0.5)).powi(2))
                        .sum::<f64>();
                    if distance <= best {
                        closest = Some([x, y, z]);
                        best = distance;
                    }
                }
            }
        }
        closest
    };
    find(body).or_else(|| find(body.translated([old[0] - pos[0], 0., old[2] - pos[2]])))
}
