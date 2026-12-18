//! BeeGrowCropGoal checks the two blocks under the bee. Pitcher crops
//! belong to BEE_GROWABLES but have no matching branch in this goal.
use super::*;
use crate::protocol::{Packet, pack_position};

fn grow(state: &BlockState) -> Option<(BlockState, bool)> {
    let name = state.name().to_string_lossy();
    let max = match name.as_str() {
        "minecraft:wheat"
        | "minecraft:carrots"
        | "minecraft:potatoes"
        | "minecraft:melon_stem"
        | "minecraft:pumpkin_stem" => 7,
        "minecraft:beetroots" | "minecraft:sweet_berry_bush" => 3,
        "minecraft:torchflower_crop" => 2,
        "minecraft:cave_vines" | "minecraft:cave_vines_plant" => {
            return state
                .property("berries")
                .is_some_and(|p| *p == "false")
                .then(|| (state.clone().with_property("berries", "true"), true));
        }
        _ => return None,
    };
    let age = state
        .property("age")?
        .to_string_lossy()
        .parse::<u8>()
        .ok()?;
    if age >= max {
        return None;
    }
    let next = if name == "minecraft:torchflower_crop" && age == 1 {
        BlockState::new("minecraft:torchflower")
    } else {
        state.clone().with_property("age", (age + 1).to_string())
    };
    Some((next, false))
}

impl Simulation {
    pub(super) fn grow_crops(&self, chunks: &mut Chunks, bee: &Mob) -> io::Result<()> {
        let [x, y, z] = bee.pose.pos.map(|n| n.floor() as i32);
        let key = bee.pose.chunk();
        let Some(loaded) = chunks.get_mut(&key).filter(|c| writable(self, c)) else {
            return Ok(());
        };
        for dy in 1..=2 {
            let pos = [x, y - dy, z];
            let mut data = loaded.chunk.read().unwrap().clone();
            let Some(old) = data.block(x, y - dy, z).cloned() else {
                continue;
            };
            let Some((new, vines)) = self.hive_state(&old).as_ref().and_then(grow) else {
                continue;
            };
            // Cave vines performBonemeal writes before the event. The
            // callback sees the berries even when it vetoes the particles.
            if vines {
                Arc::make_mut(&mut data)
                    .set_block(x, y - dy, z, new.clone())
                    .map_err(io::Error::other)?;
                loaded.replace(data.clone());
                self.dirty.mark(key, loaded);
                loaded.broadcast(pos, &old, &new, false);
            }
            let before = if vines { &new } else { &old };
            if !self.approve_bee_change(bee, pos, before, &new, &data) {
                continue;
            }
            if !vines {
                Arc::make_mut(&mut data)
                    .set_block(x, y - dy, z, new.clone())
                    .map_err(io::Error::other)?;
            }
            {
                let _checkpoint = self.rewards.read().unwrap();
                let mut state = self.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    return Ok(());
                };
                let Some(actor) = Arc::make_mut(group)
                    .iter_mut()
                    .find(|m| m.id == bee.id && m.uuid == bee.uuid && m.health > 0.)
                else {
                    return Ok(());
                };
                actor.bee.crops += 1;
                if !vines {
                    loaded.replace(data);
                    self.dirty.mark(key, loaded);
                }
            }
            let mut payload = 2011i32.to_be_bytes().to_vec();
            payload.extend(pack_position(pos).to_be_bytes());
            payload.extend(15i32.to_be_bytes());
            payload.push(0);
            self.players
                .broadcast(pos.map(f64::from), 64., Packet { id: 47, payload });
            if !vines {
                loaded.publish(pos, &old, &new)
            }
        }
        Ok(())
    }
}
