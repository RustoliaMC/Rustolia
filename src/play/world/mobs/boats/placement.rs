//! Recheck the ray target and dispatch both BoatItem events on the
//! destination owner. No chunk lock is held during a listener.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::player_data::Item;
use crate::targeting::Hit;

impl World {
    pub(in crate::play) fn player_boat(
        &self,
        view: &View,
        slot: &roster::Slot,
        item: &Item,
        hit: Hit,
        eye: roster::Pose,
        hand: u32,
    ) -> io::Result<Option<i32>> {
        let Some(registry) = self.registry.clone() else {
            return Ok(None);
        };
        let pose = crate::auxiliary::EntityPose {
            pos: hit.location,
            rotation: [eye.rotation[0], 0.],
            ..Default::default()
        };
        let [x, y, z] = hit.pos;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let owner = self.live.clone();
        let block_owner = owner.clone();
        let mounted = self.in_place_java();
        let (uuid, entity_id) = (slot.profile_id, slot.id);
        let interact = self.block_interact_events.clone();
        let place = self.boat_place_events.clone();
        let held = interact.as_ref().map(|_| item.clone());
        self.place_boat(
            view,
            item,
            pose,
            slot,
            eye.pos,
            move |chunks| {
                let Some(loaded) = chunks.get(&key) else {
                    return false;
                };
                if !block_owner.owns(key) || !loaded.editable || (loaded.copied && !mounted) {
                    return false;
                }
                let chunk = loaded.chunk.read().unwrap().clone();
                if chunk
                    .block(x, y, z)
                    .and_then(|state| registry.block_id(state))
                    != Some(hit.state)
                {
                    return false;
                }
                let Some(interact) = interact else {
                    return true;
                };
                let click = crate::play::BlockClick {
                    pos: hit.pos,
                    face: hit.face as usize,
                    hand,
                    item: held,
                    spectator: false,
                    on_cooldown: false,
                    usable: false,
                    item_only: false,
                    hit: std::array::from_fn(|i| hit.location[i] - f64::from(hit.pos[i])),
                };
                // BoatItem tests isCancelled(), which is the block-use decision.
                !interact(crate::play::BlockInteractEvent {
                    uuid,
                    entity_id,
                    click,
                    chunk,
                    owner: block_owner,
                })
                .deny_block
            },
            move |boat, chunks| {
                let Some(place) = place else {
                    return true;
                };
                let Some(loaded) = chunks.get(&key) else {
                    return false;
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                let heading = ((eye.rotation[0] / 90. + 0.5).floor() as i32 & 3) as usize;
                place(crate::play::BoatPlaceEvent {
                    entity: boat.id,
                    uuid: boat.uuid,
                    kind: boat.kind,
                    pose: boat.pose,
                    player: uuid,
                    hand,
                    face: [3, 4, 2, 5][heading],
                    pos: hit.pos,
                    chunk,
                    owner,
                })
            },
        )
    }
}
