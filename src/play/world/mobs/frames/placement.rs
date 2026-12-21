//! HangingEntityItem.useOn and the periodic BlockAttachedEntity support
//! check. Multiple faces of the same air cell can hold distinct frames.
use super::*;

fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

impl Frame {
    pub(super) fn backing(&self) -> Pos {
        crate::redstone::offset(self.pos, usize::from(self.face ^ 1))
    }

    fn survives(&self, chunks: &Chunks, live: &TickWorld, sim: &Simulation) -> Option<bool> {
        if self.fixed() {
            return Some(true);
        }
        let read = |pos @ [x, y, z]: Pos| {
            let at = key(pos);
            if !live.owns(at) {
                return None;
            }
            let loaded = chunks.get(&at)?;
            if !sim.gameplay_editable(loaded) || loaded.writing.strong_count() != 0 {
                return None;
            }
            let data = loaded.chunk.read().unwrap();
            data.block(x, y, z).cloned()
        };
        let mount = read(self.backing())?;
        if !sim.registry.chunk_metadata(&mount)?.legacy_solid
            && !(self.face >= 2
                && (*mount.name() == "minecraft:repeater"
                    || *mount.name() == "minecraft:comparator"))
        {
            return Some(false);
        }
        let state = read(self.pos)?;
        // ItemFrame.getPopBox never includes the extra width of a map.
        let bounds = self.bounding_box(false);
        let base = self.pos.map(f64::from);
        Some(
            !sim.registry
                .chunk_metadata(&state)?
                .collision
                .iter()
                .any(|shape| {
                    (0..3).all(|i| {
                        shape.max[i] + base[i] > bounds.min[i] + 1e-7
                            && shape.min[i] + base[i] < bounds.max[i] - 1e-7
                    })
                }),
        )
    }

    pub(in crate::play::world::mobs) fn remove(&self, frames: &mut Frames) {
        let key = (self.pos, self.face);
        if self.ship {
            frames.insert(key, None);
        } else {
            frames.remove(&key);
        }
    }
}

impl World {
    pub(in crate::play) fn place_frame(
        &self,
        view: &View,
        actor: &roster::Slot,
        pos: Pos,
        face: u8,
        item: Item,
        hand: u32,
    ) -> io::Result<FrameResult> {
        let at = key(pos);
        if self.copied() && !self.in_place_java()
            || face > 5
            || !visible(view.center, at)
            || !self.dimension().build_range().contains(&pos[1])
            || self
                .spawn_protection
                .as_ref()
                .is_some_and(|guard| guard.applies(pos, actor.profile_id))
        {
            return Ok(FrameResult::Denied);
        }
        let simulation = self.mobs.clone();
        let Some(sim) = simulation.get() else {
            return Ok(FrameResult::Denied);
        };
        let border = self.border_at(sim.clock.game_time());
        if (f64::from(pos[0]) - border.center_x).abs() >= border.size * 0.5
            || (f64::from(pos[2]) - border.center_z).abs() >= border.size * 0.5
        {
            return Ok(FrameResult::Denied);
        }
        let glow = item.id == "minecraft:glow_item_frame";
        if !glow && item.id != "minecraft:item_frame" {
            return Ok(FrameResult::Denied);
        }
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let mut frame = Frame {
            id: sim.allocate()?,
            uuid,
            pos,
            face,
            item: None,
            name: item.custom_name(),
            rotation: 0,
            checks: None,
            java_nbt: Default::default(),
            ship: false,
            glow,
        };
        let hook = self.item_frame_events.clone();
        let owner = self.live.clone();
        let (player, uuid) = (actor.id, actor.profile_id);
        self.ground_call(view, Some(actor), move |_, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(FrameResult::Denied);
            };
            if frame.survives(chunks, &owner, sim) != Some(true)
                || sim
                    .paintings
                    .lock()
                    .unwrap()
                    .values()
                    .any(|p| p.face == frame.face && p.bounds().intersects(&frame.bounds()))
                || sim
                    .frames
                    .lock()
                    .unwrap()
                    .get(&(pos, face))
                    .is_some_and(Option::is_some)
            {
                return claim.respond(FrameResult::Denied);
            }
            if let Some(event) = hook {
                let support = key(frame.backing());
                let support_chunk =
                    (support != at).then(|| chunks[&support].chunk.read().unwrap().clone());
                let chunk = chunks[&at].chunk.read().unwrap().clone();
                if event(crate::play::ItemFrameEvent {
                    action: crate::play::ItemFrameAction::Place,
                    player,
                    uuid,
                    entity: frame.id,
                    frame_uuid: frame.uuid,
                    pos,
                    face,
                    glow,
                    rotation: 0,
                    item: Some(item),
                    hand,
                    damage: 0.,
                    chunk,
                    support_chunk,
                    owner: owner.clone(),
                })
                .is_none()
                {
                    return claim.respond(FrameResult::Cancelled);
                }
            }
            let mut placed = false;
            claim.commit(|| {
                let _publication = sim.rewards.read().unwrap();
                let mut frames = sim.frames.lock().unwrap();
                let k = (pos, face);
                if frames.get(&k).is_some_and(Option::is_some) {
                    return Ok(FrameResult::Denied);
                }
                frame.ship = frames.contains_key(&k);
                frames.insert(k, Some(frame.clone()));
                placed = true;
                Ok(FrameResult::Placed)
            })?;
            if placed {
                frame.sound(sim, "place");
                if let Some(circuit) = sim.circuit.upgrade()
                    && let Some(power) = circuit.get()
                {
                    power.game_event(
                        chunks,
                        frame.pose().pos,
                        "minecraft:entity_place",
                        Some(player),
                    );
                }
            }
            Ok(())
        })
    }
}

impl Simulation {
    pub(in crate::play::world) fn tick_frames(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        if self.frames.lock().unwrap().is_empty() {
            return Ok(());
        }
        let active = decorations::active_chunks(self, chunks, live);
        let candidates = {
            let mut frames = self.frames.lock().unwrap();
            let mut candidates = Vec::new();
            for cell in active {
                let start = ([cell.x * 16, i32::MIN, i32::MIN], 0);
                let end = ([(cell.x + 1) * 16, i32::MIN, i32::MIN], 0);
                for frame in frames.range_mut(start..end).filter_map(|(_, f)| f.as_mut()) {
                    if frame.pos[2] >> 4 == cell.z
                        && self.hanging_check(frame.id, &mut frame.checks)
                    {
                        candidates.push(frame.clone());
                    }
                }
            }
            candidates
        };
        for frame in candidates {
            if frame.survives(chunks, live, self) != Some(false) {
                continue;
            }
            self.decoration_support_loss(chunks, ground, decorations::Attached::Frame(frame))?;
        }
        Ok(())
    }
}
