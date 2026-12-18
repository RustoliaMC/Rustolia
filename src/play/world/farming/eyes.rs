//! EnderEyeItem.useOn captures the frame and all nine End portal blocks
//! in a single player transaction. No chunk acquisition from a tick owner.
use super::actions::Decision;
use super::*;

const FRAME: &str = "minecraft:end_portal_frame";
const PORTAL: &str = "minecraft:end_portal";

fn facing(state: &BlockState) -> String {
    state
        .property("facing")
        .map_or_else(|| "north".into(), |v| v.to_string_lossy())
}

// The normal horizontal EndPortalFrameBlock pattern has unconstrained
// corners. The clicked frame fixes one axis of the center and leaves three
// candidates along the other, in BlockPos.betweenClosed order.
fn completed(patch: &Patch<'_>, [x, y, z]: Pos, direction: &str) -> Option<Pos> {
    (-1..=1).find_map(|along| {
        let (cx, cz) = match direction {
            "north" => (x + along, z - 2),
            "south" => (x + along, z + 2),
            "east" => (x + 2, z + along),
            "west" => (x - 2, z + along),
            _ => return None,
        };
        for d in -1..=1 {
            for (px, pz, face) in [
                (cx + d, cz - 2, "south"),
                (cx + d, cz + 2, "north"),
                (cx - 2, cz + d, "east"),
                (cx + 2, cz + d, "west"),
            ] {
                let state = patch.terrain.get(&cell([px, y, pz]))?.block(px, y, pz)?;
                if *state.name() != FRAME
                    || !state.property("eye").is_some_and(|eye| *eye == "true")
                    || facing(state) != face
                {
                    return None;
                }
            }
        }
        Some([cx, y, cz])
    })
}

impl Patch<'_> {
    fn end_interior(&mut self, [x, y, z]: Pos, allowed: impl Fn(Pos) -> bool) -> io::Result<bool> {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let pos = [x + dx, y, z + dz];
                let Some(old) = self.block(pos) else {
                    return Ok(false);
                };
                let key = cell(pos);
                if !allowed(pos) || self.writing.contains(&key) {
                    return Ok(false);
                }
                if *old.name() == PORTAL {
                    continue;
                }
                // Never orphan a container or discard an unsupported opaque
                // block entity. Refuse the eye too if the interior cannot commit.
                if !self.terrain[&key].bed_space(pos)
                    || self
                        .registry
                        .chunk_metadata(&old)
                        .is_none_or(|m| m.has_block_entity)
                    || destination::end::destroy(self, pos, &old).is_err()
                    || !self.set_inner(pos, BlockState::new(PORTAL), true)?
                {
                    return Ok(false);
                }
                let data = Arc::make_mut(self.terrain.get_mut(&key).unwrap());
                if !data.set_end_portal(pos)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

impl World {
    pub(in crate::play) fn fill_end_frame(
        &self,
        view: &View,
        actor: &roster::Slot,
        expected: BlockState,
        place: BlockPlacement,
    ) -> io::Result<bool> {
        let pos @ [x, y, z] = place.against;
        let center = view.center;
        if (self.copied() && !self.in_place_java())
            || !visible(center, cell(pos))
            || *expected.name() != FRAME
            || expected.property("eye").is_some_and(|v| *v == "true")
            || place.item.id != "minecraft:ender_eye"
            || place.item.count == 0
        {
            return Ok(false);
        }
        let mut columns = Vec::new();
        for cx in ((x - 4) >> 4)..=((x + 4) >> 4) {
            for cz in ((z - 4) >> 4)..=((z + 4) >> 4) {
                columns.push(ChunkPos::new(cx, cz));
            }
        }
        let owner = self.live.clone();
        let protection = self.spawn_protection.clone();
        let player = actor.name.clone();
        let uuid = actor.profile_id;
        let entity = actor.entity_handle();
        let single = self.events.clone();
        let multi = self.block_multi_place_events.clone();
        self.apply_player_patch(center, columns.clone(), false, move |patch, chunks| {
            let deny = || Ok(Decision::Return(false));
            let allowed = |at| protection.as_ref().is_none_or(|p| !p.applies(at, uuid));
            // An absent neighbor cannot be interpreted as an incomplete ring.
            if entity.is_retired()
                || entity.attached_chunk().is_none_or(|c| !owner.owns(c))
                || columns.iter().any(|key| {
                    !visible(center, *key)
                        || !owner.owns(*key)
                        || !patch.terrain.contains_key(key)
                        || patch.writing.contains(key)
                })
                || !allowed(pos)
                || patch.block(pos).as_ref() != Some(&expected)
                || !patch.terrain[&cell(pos)].bed_space(pos)
            {
                return deny();
            }
            let face = facing(&expected);
            let new = BlockState::new(FRAME)
                .with_property("facing", face.as_str())
                .with_property("eye", "true");
            let before = patch.terrain[&cell(pos)].clone();
            if let Some(change) = &patch.sim.entity_change_block_events
                && !change(crate::play::EntityChangeBlockEvent {
                    source: crate::play::EntityChangeSource::Player(uuid),
                    default_cancelled: false,
                    pos,
                    old: expected.clone(),
                    new: new.clone(),
                    chunk: before.clone(),
                    owner: owner.clone(),
                })
            {
                return deny();
            }
            if !patch.set(pos, new.clone())? {
                return deny();
            }
            let portal = completed(patch, [x, y, z], &face);
            if let Some(at) = portal
                && !patch.end_interior(at, allowed)?
            {
                return deny();
            }
            // The push and level events precede ItemStack.useOn's captured
            // placement hook. Its veto still discards all blocks and drops.
            let players = &patch.sim.players;
            players.raise_end_frame(pos);
            effects::level(players, pos, 1503, 0);
            if let Some(at) = portal {
                for (at, event, data) in patch.batch.events.drain(..) {
                    effects::level(players, at, event, data);
                }
                players.end_portal_sound(at, patch.sim.clock.rules().global_sound_events);
            }
            if patch.batch.edits.len() == 1 {
                if let Some(handler) = single
                    && !handler(BlockEvent {
                        player,
                        uuid,
                        pos,
                        old: expected,
                        new,
                        place: Some(place),
                        chunk: before,
                        owner,
                    })
                {
                    return deny();
                }
            } else if let Some(handler) = multi {
                let mut snapshots = HashMap::new();
                let blocks = patch
                    .batch
                    .edits
                    .iter()
                    .map(|edit| {
                        let key = cell(edit.pos);
                        snapshots
                            .entry(key)
                            .or_insert_with(|| chunks[&key].chunk.read().unwrap().clone());
                        (edit.pos, edit.old.clone(), edit.new.clone())
                    })
                    .collect();
                if !handler(crate::play::BlockMultiPlaceEvent {
                    player,
                    uuid,
                    place,
                    blocks,
                    chunks: snapshots,
                    owner,
                }) {
                    return deny();
                }
            }
            Ok(Decision::Publish(true))
        })
    }
}
