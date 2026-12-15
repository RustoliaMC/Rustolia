//! Block.pushEntitiesUp before the snow formation event.
use super::{Arc, ChunkData, ChunkPos, HashMap, Simulation, ground};
use crate::play::roster::snow_top;

impl Simulation {
    pub(in crate::play::world) fn raise_snow(
        &self,
        ground: &ground::Ground,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        pos @ [x, _, z]: [i32; 3],
        layers: u8,
    ) {
        // All supported bodies extend less than one block from their
        // center. A body can overlap the slab from an adjacent chunk.
        let cells = ((z - 1) >> 4..=(z + 1) >> 4)
            .flat_map(move |cz| ((x - 1) >> 4..=(x + 1) >> 4).map(move |cx| ChunkPos::new(cx, cz)))
            .filter(|key| terrain.contains_key(key));
        // A paired checkpoint must see either both moves or neither. Release
        // the ground lock before taking the mob snapshot lock.
        let _publication = self.rewards.read().unwrap();
        ground.raise_snow(cells.clone(), pos, layers);
        let mut state = self.state.lock().unwrap();
        for cell in cells {
            let Some(group) = state.by_chunk.get_mut(&cell) else {
                continue;
            };
            for index in 0..group.len() {
                let mob = &group[index];
                if let Some(height) = snow_top(pos, layers, mob.body(mob.pose.pos)) {
                    let mob = &mut Arc::make_mut(group)[index];
                    mob.pose.pos[1] = height;
                    // Entity.snapTo updates the head rotation but retains velocity.
                    mob.brain.head_yaw = mob.pose.rotation[0];
                }
            }
        }
    }
}
