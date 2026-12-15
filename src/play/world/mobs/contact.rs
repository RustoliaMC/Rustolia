//! EnderDragon.aiStep tests the new wings before moving the head and neck.
use super::*;
use crate::play::world::Dragon;
use crate::registry::CollisionBox;

fn owned(bounds: CollisionBox, live: &TickWorld) -> Option<CollisionBox> {
    let chunk = |v: f64| v.floor() as i32 >> 4;
    let xs = chunk(bounds.min[0])..=chunk(bounds.max[0]);
    (chunk(bounds.min[2])..=chunk(bounds.max[2]))
        .all(|z| xs.clone().all(|x| live.owns(ChunkPos::new(x, z))))
        .then_some(bounds)
}

impl Simulation {
    pub(in crate::play::world) fn dragon_contacts(&self, dragon: &Dragon, live: &TickWorld) {
        let wing = |index| {
            let bounds = dragon.part_box(index);
            // inflate(4, 2, 4).move(0, -2, 0)
            owned(
                CollisionBox {
                    min: bounds.min.map(|v| v - 4.),
                    max: [bounds.max[0] + 4., bounds.max[1], bounds.max[2] + 4.],
                },
                live,
            )
        };
        let bite = |index| {
            let bounds = dragon.previous_part_box(index);
            owned(
                CollisionBox {
                    min: bounds.min.map(|v| v - 1.),
                    max: bounds.max.map(|v| v + 1.),
                },
                live,
            )
        };
        self.players
            .dragon_contacts(live, dragon, [wing(6), wing(7), bite(0), bite(1)]);
    }
}
