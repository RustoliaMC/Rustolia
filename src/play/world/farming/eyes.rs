//! EnderEyeItem.useOn captures the frame and all nine End portal blocks
//! in a single player transaction. No chunk acquisition from a tick owner.
use super::actions::Decision;
use super::blast::containers;
use super::*;
use crate::play::{BlockDestroyEvent, BlockDestroyReply};
use crate::random::RandomSource;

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
    fn end_destroy_event(
        &self,
        pos: Pos,
        old: &BlockState,
        id: u32,
        random: &mut impl RandomSource,
    ) -> io::Result<Option<BlockDestroyReply>> {
        let experience = self
            .sim
            .loot
            .as_ref()
            .and_then(|tables| tables.destruction_experience(self.registry, old, random))
            .unwrap_or(0);
        let Some(handler) = &self.sim.block_destroy_events else {
            return Ok(Some(BlockDestroyReply {
                effect: Some(id),
                experience,
                drops: true,
            }));
        };
        let Some(owner) = self.sim.owner.upgrade() else {
            return Ok(None);
        };
        let replacement = if let Some(fluids) = &self.sim.fluids
            && let Some(state) = fluids.state(id)
        {
            liquid::state(self.registry, fluids.block(state)?)?
        } else {
            BlockState::new("minecraft:air")
        };
        Ok(handler(BlockDestroyEvent {
            pos,
            old: old.clone(),
            new: replacement,
            experience,
            drops: true,
            chunk: self.terrain[&cell(pos)].clone(),
            owner,
        }))
    }

    fn end_interior(
        &mut self,
        chunks: &Chunks,
        [x, y, z]: Pos,
        allowed: impl Fn(Pos) -> bool,
    ) -> io::Result<bool> {
        let mut random = reward_random()?;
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
                let Some(id) = self.registry.block_id(&old) else {
                    return Ok(false);
                };
                let Some(meta) = self.registry.block_metadata(id) else {
                    return Ok(false);
                };
                let data = &self.terrain[&key];
                if data.data_version() != crate::chunk::DATA_VERSION {
                    return Ok(false);
                }
                let reply = if meta.is_air {
                    BlockDestroyReply {
                        effect: None,
                        experience: 0,
                        drops: false,
                    }
                } else {
                    let Some(reply) = self.end_destroy_event(pos, &old, id, &mut random)? else {
                        return Ok(false);
                    };
                    reply
                };
                let drops = reply.drops && self.sim.clock.rules().block_drops;
                let portal = BlockState::new(PORTAL);
                let empty = data.bed_space(pos);
                if meta.has_block_entity
                    && !empty
                    && containers::supported(&old, self.ground.barrel_rows)
                {
                    if let Some(pair) = crate::chunk::ChestPair::from_half(pos, &old)
                        && pair.partner(pos).is_none_or(|other| !allowed(other))
                    {
                        return Ok(false);
                    }
                    // Full yield supplies an empty tool without an explosion radius.
                    let Some(removal) = containers::destroy(
                        self,
                        chunks,
                        pos,
                        &old,
                        portal,
                        drops.then_some((&mut random, 1.)),
                    )?
                    else {
                        return Ok(false);
                    };
                    self.drops.extend(
                        removal
                            .loot
                            .into_iter()
                            .map(|(item, _)| (ground::Source::Block(pos), item)),
                    );
                    if let Some(effect) = removal.effect {
                        self.batch.portal_removals.push((pos, effect));
                    }
                } else {
                    if !meta.has_block_entity && !empty {
                        return Ok(false);
                    }
                    if drops {
                        let items = self
                            .sim
                            .loot
                            .as_ref()
                            .and_then(|tables| {
                                tables.exploded(self.registry, &old, &mut random, 1.)
                            })
                            .ok_or_else(|| invalid("missing End portal block loot"))?;
                        self.drops.extend(
                            items
                                .into_iter()
                                .map(|item| (ground::Source::Block(pos), item)),
                        );
                    }
                    let data = Arc::make_mut(self.terrain.get_mut(&key).unwrap());
                    data.place_structure_block(pos, portal.clone(), None)?;
                    if !meta.is_air {
                        self.batch.notify_neighbors.push(self.batch.edits.len());
                    }
                    self.batch.edits.push(Edit {
                        pos,
                        old,
                        new: portal,
                        revision: data.block_revision(),
                        fire_delay: None,
                        thawed: false,
                    });
                }
                if let Some(effect) = reply.effect.filter(|&id| {
                    self.registry.block_state(id).is_some_and(|state| {
                        !matches!(
                            state.name.as_str(),
                            "minecraft:fire" | "minecraft:soul_fire"
                        )
                    })
                }) {
                    self.batch.events.push((pos, 2001, effect));
                }
                if drops && reply.experience > 0 {
                    self.batch.experience.push((
                        pos.map(|v| f64::from(v) + 0.5),
                        reply.experience,
                        crate::experience::OrbOrigin::BlockBreak(None),
                    ));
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
                && !patch.end_interior(chunks, at, allowed)?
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

#[test]
fn completed_end_portal_replaces_chest_and_preserves_inventory_drops() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir()?;
    let veto = AtomicBool::new(true);
    let settings = PlaySettings {
        block_destroy_events: Some(Arc::new(move |event| {
            assert_eq!(event.pos, [40, 75, 40]);
            assert_eq!(*event.old.name(), "minecraft:chest");
            (!veto.swap(false, Ordering::SeqCst)).then_some(crate::play::BlockDestroyReply {
                effect: None,
                experience: 0,
                drops: event.drops,
            })
        })),
        ..Default::default()
    };
    let (world, executor, _, storage_registry) = dispense::tests::world(dir.path(), settings)?;
    world.time.as_ref().unwrap().edit_rules(
        &world,
        -1,
        vec![(Rule::BlockDrops, Value::Bool(false))],
        false,
    )?;
    let center = [40, 75, 40];
    let key = cell(center);
    let (_view, _) = world.watch(key)?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(key, move |chunks| -> io::Result<()> {
        let mut registry = crate::registry::terrain_registry(&[FRAME, PORTAL, "minecraft:chest"]);
        registry.test_items(&[("minecraft:stone", 64, 0)]);
        let portal = registry.default_block_state(PORTAL).unwrap();
        registry.test_block_entity(portal);
        let chest = registry.default_block_state("minecraft:chest").unwrap();
        registry.test_block_entity(chest);
        for (name, value) in [
            ("facing", "north"),
            ("type", "single"),
            ("waterlogged", "false"),
        ] {
            registry.test_block_property(chest, name, value);
        }
        let chest = BlockState::new("minecraft:chest")
            .with_property("facing", "north")
            .with_property("type", "single")
            .with_property("waterlogged", "false");
        let mut slots = vec![None; crate::chunk::CHEST_SLOTS];
        slots[0] = Some(Item::new("stone", 12)?);
        let [x, y, z] = center;
        let clicked = [x, y, z + 2];
        {
            let mut chunk = chunks[&key].chunk.write().unwrap();
            let data = Arc::make_mut(&mut chunk);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    data.set_block(x + dx, y, z + dz, BlockState::new("minecraft:air"))
                        .map_err(io::Error::other)?;
                }
                for (px, pz, facing) in [
                    (x + dx, z - 2, "south"),
                    (x + dx, z + 2, "north"),
                    (x - 2, z + dx, "east"),
                    (x + 2, z + dx, "west"),
                ] {
                    data.set_block(
                        px,
                        y,
                        pz,
                        BlockState::new(FRAME)
                            .with_property("facing", facing)
                            .with_property("eye", "true"),
                    )
                    .map_err(io::Error::other)?;
                }
            }
            data.set_block(x, y, z, chest.clone())
                .map_err(io::Error::other)?;
            assert!(data.set_chest(x, y, z, &slots, &storage_registry)?);
        }
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        let mut cancelled = Patch::new(sim, chunks, ground);
        cancelled.registry = &registry;
        assert!(!cancelled.end_interior(chunks, center, |_| true)?);
        assert!(cancelled.batch.items.is_empty());
        assert_eq!(
            chunks[&key]
                .chunk
                .read()
                .unwrap()
                .chest(x, y, z, &storage_registry)?,
            slots
        );

        let mut patch = Patch::new(sim, chunks, ground);
        patch.registry = &registry;
        assert_eq!(completed(&patch, clicked, "north"), Some(center));
        assert!(patch.end_interior(chunks, center, |_| true)?);
        let data = &patch.terrain[&key];
        for dx in -1..=1 {
            for dz in -1..=1 {
                let pos = [x + dx, y, z + dz];
                assert_eq!(patch.block(pos), Some(BlockState::new(PORTAL)));
                assert!(data.tile_record(pos, PORTAL).is_ok());
            }
        }
        assert_eq!(patch.batch.notify_neighbors.len(), 1);
        assert_eq!(
            patch.batch.edits[patch.batch.notify_neighbors[0]].pos,
            center
        );
        assert_eq!(
            patch
                .batch
                .items
                .iter()
                .filter_map(GroundItem::item)
                .map(|item| {
                    assert_eq!(item.id, "minecraft:stone");
                    usize::from(item.count)
                })
                .sum::<usize>(),
            12,
        );
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
