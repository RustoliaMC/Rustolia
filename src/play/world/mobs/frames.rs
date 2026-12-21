//! EndCityPieces places an item frame with elytra on each ship. Keep
//! removed positions as well as residents, since an unmodified chunk still
//! contains the generation request when its owner is reloaded.
use super::*;
use crate::level::BuiltinDimension;
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::registry::CollisionBox;
use std::collections::BTreeMap;

type Pos = [i32; 3];
pub(super) type Frames = BTreeMap<(Pos, u8), Option<Frame>>;
mod placement;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::play) struct Frame {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pos: Pos,
    pub face: u8,
    pub glow: bool,
    pub ship: bool,
    pub name: Option<String>,
    pub item: Option<Item>,
    pub rotation: u8,
    pub(super) checks: Option<u32>,
    pub(super) java_nbt: store::JavaNbt,
}

impl Frame {
    // A support tick is independent of client metadata and cannot make
    // a queued interaction stale. Only the content and rotation can be
    // edited on an existing frame.
    pub(in crate::play) fn matches(&self, old: &Frame) -> bool {
        self.id == old.id
            && self.uuid == old.uuid
            && self.item == old.item
            && self.rotation == old.rotation
    }

    pub(super) fn map_marker(&self) -> crate::maps::MapFrame {
        crate::maps::MapFrame::new(self.pos, self.face, self.id)
    }

    pub(super) fn change_map(&self, sim: &Simulation, next: Option<&Item>) {
        if let Some(id) = self.item.as_ref().and_then(Item::map_id)
            && Some(id) != next.and_then(Item::map_id)
            && let Some(maps) = &sim.maps
        {
            maps.remove_frame(id, self.map_marker());
        }
    }

    pub(in crate::play) fn kind(&self) -> &'static str {
        if self.glow {
            "minecraft:glow_item_frame"
        } else {
            "minecraft:item_frame"
        }
    }

    pub(super) fn stack(&self) -> io::Result<Item> {
        let mut stack = Item::new(self.kind(), 1)?;
        stack.set_custom_name(self.name.as_deref())?;
        Ok(stack)
    }

    pub(super) fn drops_displayed_item(&self) -> io::Result<bool> {
        let chance = self.drop_chance();
        if chance == 0. || chance == 1. {
            return Ok(chance == 1.);
        }
        farming::precipitation::with_level_random(|random| Ok(random.next_float() < chance))
    }

    pub(super) fn sound(&self, sim: &Simulation, action: &str) {
        let kind = if self.glow {
            "glow_item_frame"
        } else {
            "item_frame"
        };
        sim.play_sound(
            &format!("minecraft:entity.{kind}.{action}"),
            6,
            self.pose().pos,
            1.,
            1.,
        );
    }

    fn direction(&self) -> [f64; 3] {
        match self.face {
            0 => [0., -1., 0.],
            1 => [0., 1., 0.],
            2 => [0., 0., -1.],
            3 => [0., 0., 1.],
            4 => [-1., 0., 0.],
            5 => [1., 0., 0.],
            _ => unreachable!("validated frame direction"),
        }
    }

    pub(in crate::play) fn pose(&self) -> EntityPose {
        let yaw = match self.face {
            0 | 1 | 3 => 0.,
            4 => 90.,
            2 => 180.,
            5 => 270.,
            _ => unreachable!(),
        };
        let d = self.direction();
        EntityPose {
            pos: std::array::from_fn(|i| f64::from(self.pos[i]) + 0.5 - d[i] * 0.46875),
            rotation: [yaw, -90. * d[1] as f32],
            ..Default::default()
        }
    }

    pub(super) fn bounds(&self) -> CollisionBox {
        self.bounding_box(self.item.as_ref().and_then(Item::map_id).is_some())
    }

    fn bounding_box(&self, map: bool) -> CollisionBox {
        let center = self.pose().pos;
        let d = self.direction();
        let half = if map { 0.5 } else { 0.375 };
        let width = |i: usize| if d[i] != 0. { 0.03125 } else { half };
        CollisionBox {
            min: std::array::from_fn(|i| center[i] - width(i)),
            max: std::array::from_fn(|i| center[i] + width(i)),
        }
    }

    pub(super) fn eye_drop(&self) -> [f64; 3] {
        let center = self.pose().pos;
        let d = self.direction();
        // Paper MC-123848 positions a ceiling frame's drop below the block.
        let y = if self.face == 0 {
            -f64::from(0.6_f32)
        } else {
            0.
        };
        [
            center[0] + d[0] * f64::from(0.15_f32),
            center[1] + y,
            center[2] + d[2] * f64::from(0.15_f32),
        ]
    }
}

impl Simulation {
    // The comparator has already read this cell on its owner. Frame
    // bounds stay inside the cell, and each side can hold at most one.
    pub(in crate::play::world) fn frame_output(&self, pos: Pos, face: usize) -> Option<u8> {
        let frames = self.frames.lock().unwrap();
        let frame = frames.get(&(pos, face as u8))?.as_ref()?;
        Some(if frame.item.is_some() {
            frame.rotation % 8 + 1
        } else {
            0
        })
    }

    pub(in crate::play::world) fn frame_plan(
        &self,
        prepared: &[save::Prepared],
    ) -> io::Result<Vec<Frame>> {
        if self.dimension != BuiltinDimension::End {
            return Ok(Vec::new());
        }
        let mut plan = Vec::new();
        for entry in prepared
            .iter()
            .filter(|c| c.editable && (!self.in_place_java || c.generated))
        {
            for (pos, face) in entry.data.ship_frames()? {
                if self.frames.lock().unwrap().contains_key(&(pos, face)) {
                    continue;
                }
                let mut uuid = [0; 16];
                getrandom::fill(&mut uuid).map_err(io::Error::other)?;
                uuid[6] = (uuid[6] & 15) | 64;
                uuid[8] = (uuid[8] & 63) | 128;
                let item = Item::new("minecraft:elytra", 1)?;
                crate::menu::metadata(&self.registry, &item)?;
                plan.push(Frame {
                    id: self.allocate()?,
                    uuid,
                    pos,
                    face,
                    glow: false,
                    ship: true,
                    name: None,
                    item: Some(item),
                    rotation: 0,
                    checks: None,
                    java_nbt: Default::default(),
                });
            }
        }
        Ok(plan)
    }

    pub(in crate::play::world) fn activate_frames(&self, plan: Vec<Frame>, chunks: &Chunks) {
        if plan.is_empty() {
            return;
        }
        let mut frames = self.frames.lock().unwrap();
        for frame in plan {
            if !chunks.contains_key(&frame.pose().chunk()) {
                frames.entry((frame.pos, frame.face)).or_insert(Some(frame));
            }
        }
    }
}

pub(in crate::play) enum FrameAction {
    Hit(f32),
    Use(Option<Item>, u32),
}

#[derive(Clone, Copy)]
pub(in crate::play) enum FrameResult {
    Denied,
    Cancelled,
    Handled,
    Placed,
}

impl World {
    // The connection has loaded the map off the owner thread. Recheck the
    // live frame under the same lock used to remove a marker so a delayed
    // viewer update cannot resurrect a broken or emptied frame.
    pub(in crate::play) fn tick_map_frame(&self, frame: &Frame, map: i32, target: bool) {
        let (Some(sim), Some(store)) = (self.mobs.get(), &self.maps) else {
            return;
        };
        let slots = self
            .map_settings
            .cursor_limit
            .saturating_sub(self.carriers.count(map) + usize::from(target));
        let frames = sim.frames.lock().unwrap();
        if let Some(Some(current)) = frames.get(&(frame.pos, frame.face))
            && current.id == frame.id
            && current.item.as_ref().and_then(Item::map_id) == Some(map)
        {
            store.tick_frame(map, current.map_marker(), slots);
        }
    }

    pub(in crate::play) fn item_frames<'a>(&self, area: impl Into<TrackingView<'a>>) -> Vec<Frame> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let min = [(view.center.x - view.radius) * 16, i32::MIN, i32::MIN];
        let end = [(view.center.x + view.radius + 1) * 16, i32::MIN, i32::MIN];
        sim.frames
            .lock()
            .unwrap()
            .range((min, 0)..(end, 0))
            .filter_map(|(_, frame)| frame.as_ref())
            .filter(|frame| view.visible(frame.pose().chunk()))
            .cloned()
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::play) fn use_frame(
        &self,
        view: &View,
        slot: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        creative: bool,
        action: FrameAction,
    ) -> io::Result<Option<FrameResult>> {
        let Some(frame) = self
            .item_frames(view.center)
            .into_iter()
            .find(|f| f.id == entity)
        else {
            return Ok(None);
        };
        let denied = Some(FrameResult::Denied);
        let fixed = frame.fixed();
        if fixed && !(creative && matches!(action, FrameAction::Hit(_)))
            || self.copied() && !self.in_place_java()
            || !roster::combat::reachable(eye, &frame.bounds(), reach)
            || matches!(action, FrameAction::Hit(_))
                && self
                    .spawn_protection
                    .as_ref()
                    .is_some_and(|g| g.applies(frame.pos, slot.profile_id))
        {
            return Ok(denied);
        }
        // Resolve a cold map before entering the region. The Arc prevents
        // eviction during a concurrent save until placement commits.
        let _held_map = match (&action, &self.maps) {
            (FrameAction::Use(Some(item), _), Some(store)) if frame.item.is_none() => {
                item.map_id().map(|id| store.get(id)).transpose()?.flatten()
            }
            _ => None,
        };
        let key = frame.pose().chunk();
        let carriers = self.carriers.clone();
        let owner = self.live.clone();
        let residents = self.mobs.clone();
        let hook = self.item_frame_events.clone();
        let circuit = self.circuit.clone();
        let (player, uuid) = (slot.id, slot.profile_id);
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = residents.get() else {
                return claim.respond(denied);
            };
            if !owner.owns(key)
                || chunks
                    .get(&key)
                    .is_none_or(|c| !sim.gameplay_editable(c) || c.writing.strong_count() != 0)
            {
                return claim.respond(denied);
            }
            use crate::play::ItemFrameAction as Event;
            let k = (frame.pos, frame.face);
            if !sim
                .frames
                .lock()
                .unwrap()
                .get(&k)
                .and_then(Option::as_ref)
                .is_some_and(|current| current.matches(&frame))
            {
                return claim.respond(denied);
            }
            let (event, mut proposed, hand, damage) = match &action {
                FrameAction::Hit(amount) if *amount >= 0. && amount.is_finite() => {
                    let action = if fixed || frame.item.is_none() {
                        Event::Break
                    } else {
                        Event::Remove
                    };
                    (action, frame.item.clone(), 0, *amount)
                }
                FrameAction::Use(_, hand) if frame.item.is_some() => {
                    (Event::Rotate, frame.item.clone(), *hand, 0.)
                }
                FrameAction::Use(Some(item), hand) if item.count > 0 => {
                    if let Some(id) = item.map_id()
                        && let Some(maps) = &sim.maps
                        && !maps.allows_frame(id, carriers.count(id))
                    {
                        return claim.respond(denied);
                    }
                    (Event::Add, Some(item.clone()), *hand, 0.)
                }
                _ => return claim.respond(denied),
            };
            if let Some(hook) = hook {
                let chunk = chunks[&key].chunk.read().unwrap().clone();
                let [x, _, z] = frame.backing();
                let support = ChunkPos::new(x >> 4, z >> 4);
                let support_chunk = if support != key && owner.owns(support) {
                    chunks
                        .get(&support)
                        .map(|c| c.chunk.read().unwrap().clone())
                } else {
                    None
                };
                let Some(edited) = hook(crate::play::ItemFrameEvent {
                    action: event,
                    player,
                    uuid,
                    entity: frame.id,
                    frame_uuid: frame.uuid,
                    pos: frame.pos,
                    face: frame.face,
                    glow: frame.glow,
                    rotation: frame.rotation,
                    item: proposed,
                    hand,
                    damage,
                    chunk,
                    support_chunk,
                    owner: owner.clone(),
                }) else {
                    return claim.respond(denied);
                };
                proposed = edited;
            }
            if let Some(item) = proposed.as_mut() {
                if item.count == 0 {
                    return claim.respond(denied);
                }
                item.count = 1;
                if crate::menu::metadata(&sim.registry, item).is_err() {
                    return claim.respond(denied);
                }
            }
            let mut next = frame.clone();
            let broken = event == Event::Break;
            let mut result = FrameResult::Handled;
            let mut drops = Vec::new();
            let sound = match action {
                FrameAction::Hit(_) => {
                    next.item = None;
                    if !creative && sim.clock.rules().entity_drops {
                        let stack = if broken {
                            Some(frame.stack()?)
                        } else if proposed.is_some() && frame.drops_displayed_item()? {
                            proposed
                        } else {
                            None
                        };
                        if let Some(stack) = stack {
                            drops = ground.prepare(
                                chunks,
                                ground::Source::Mob(frame.eye_drop()),
                                vec![stack],
                            )?;
                        }
                    }
                    if broken { "break" } else { "remove_item" }
                }
                FrameAction::Use(..) if frame.item.is_some() => {
                    next.rotation = (next.rotation + 1) % 8;
                    next.item = proposed;
                    "rotate_item"
                }
                FrameAction::Use(..) => {
                    next.item = proposed;
                    result = FrameResult::Placed;
                    "add_item"
                }
            };
            let proposed_placed = next.item.is_some();
            let mut changed = false;
            claim.commit(|| {
                let _publication = sim.rewards.read().unwrap();
                let mut frames = sim.frames.lock().unwrap();
                let Some(Some(current)) = frames.get(&k) else {
                    return Ok(denied);
                };
                if !current.matches(&frame) {
                    return Ok(denied);
                }
                next.checks = current.checks;
                frame.change_map(sim, next.item.as_ref());
                if broken {
                    frame.remove(&mut frames);
                } else {
                    frames.insert(k, Some(next));
                }
                drop(frames);
                if !drops.is_empty() {
                    ground.publish(drops);
                }
                changed = true;
                Ok(Some(result))
            })?;
            // Release the player claim and frame lock before the circuit
            // can sample this frame or a neighboring inventory.
            if changed {
                if sound != "add_item" || proposed_placed {
                    frame.sound(sim, sound);
                }
                if let Some(power) = circuit.get() {
                    if broken {
                        power.game_event(
                            chunks,
                            frame.pose().pos,
                            "minecraft:entity_die",
                            Some(player),
                        );
                    }
                    power.game_event(
                        chunks,
                        frame.pose().pos,
                        "minecraft:block_change",
                        Some(player),
                    );
                    if let Err(error) = power.frame_changed(chunks, ground, frame.pos) {
                        eprintln!(
                            "Item frame comparator update failed at {:?}: {error}",
                            frame.pos
                        );
                    }
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{CENTER, Profile};
    use decorations::tests::{summon, with_world};

    fn with_player(
        test: impl FnOnce(&World, &View, &roster::Slot) -> io::Result<()>,
    ) -> io::Result<()> {
        with_world(
            &tempfile::tempdir()?,
            &PlaySettings::default(),
            |world, view, roster| {
                let slot = roster
                    .reserve(
                        world,
                        &Profile {
                            name: "Visitor".into(),
                            id: [9; 16],
                            properties: vec![],
                        },
                    )?
                    .unwrap();
                slot.move_to(CENTER)?;
                test(world, view, &slot)
            },
        )
    }

    #[test]
    fn fixed_frames_deny_survival_hits_rotation_and_insertion() -> io::Result<()> {
        with_player(|world, view, slot| {
            for kind in ["item_frame", "glow_item_frame"] {
                for contents in ["", r#",Item:{id:"diamond"}"#] {
                    let id = summon(
                        world,
                        view,
                        &format!(
                            "/summon {kind} ~ ~ ~ {{Facing:3b,Fixed:1b,ItemRotation:2b{contents}}}"
                        ),
                    )?;
                    let before = world.item_frames(CENTER).pop().unwrap();
                    let act = |creative, action| {
                        world.use_frame(view, slot, id, before.pose().pos, 3., creative, action)
                    };
                    for action in [
                        FrameAction::Hit(1.),
                        FrameAction::Use(Some(Item::new("stone", 1)?), 0),
                    ] {
                        assert!(matches!(act(false, action)?, Some(FrameResult::Denied)));
                    }
                    assert_eq!(world.item_frames(CENTER), [before.clone()]);
                    assert!(matches!(
                        act(true, FrameAction::Hit(1.))?,
                        Some(FrameResult::Handled)
                    ));
                    assert!(world.item_frames(CENTER).is_empty());
                    assert!(world.drops(CENTER, 0).items.is_empty());
                }
            }
            Ok(())
        })
    }

    #[test]
    fn survival_pop_respects_item_drop_chance_and_still_empties_frame() -> io::Result<()> {
        with_player(|world, view, slot| {
            for (kind, chance) in [("item_frame", 0), ("glow_item_frame", 1)] {
                let id = summon(
                    world,
                    view,
                    &format!(
                        r#"/summon {kind} ~{chance} ~ ~ {{Facing:3b,ItemDropChance:{chance}f,Item:{{id:"diamond"}}}}"#
                    ),
                )?;
                let hit = world.use_frame(
                    view,
                    slot,
                    id,
                    [40.5, 94.5, 40.5],
                    3.,
                    false,
                    FrameAction::Hit(1.),
                )?;
                assert!(matches!(hit, Some(FrameResult::Handled)));
                assert!(
                    world
                        .item_frames(CENTER)
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap()
                        .item
                        .is_none()
                );
                let drops = world.drops(CENTER, 0);
                assert_eq!(drops.items.len(), chance);
                assert!(
                    drops
                        .items
                        .values()
                        .all(|d| d.item().unwrap().id == "minecraft:diamond")
                );
            }
            Ok(())
        })
    }
}
