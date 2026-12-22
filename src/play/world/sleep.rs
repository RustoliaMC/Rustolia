//! LivingEntity changes the head first. AbstractBedBlock.updateShape
//! copies its occupied flag to the foot in the same owner turn.
use super::*;
use crate::chunk::Bed;
use crate::chunk_wire::ChunkIds;
use crate::registry::CollisionBox;

fn key([x, _, z]: [i32; 3]) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

pub(super) fn toggle(
    chunks: &mut Chunks,
    dirty: &Dirty,
    registry: &RegistrySnapshot,
    bed: Bed,
    occupied: bool,
) -> io::Result<bool> {
    let before = Bed {
        occupied: !occupied,
        ..bed
    };
    update_pair(
        chunks,
        dirty,
        registry,
        before,
        Some(Bed { occupied, ..bed }),
    )
}

// Validate both snapshots, including the previous occupancy, before either
// half can be replaced. A broken and subsequently replaced bed must survive
// the previous sleeper's wake.
fn update_pair(
    chunks: &mut Chunks,
    dirty: &Dirty,
    registry: &RegistrySnapshot,
    before: Bed,
    after: Option<Bed>,
) -> io::Result<bool> {
    let [foot, head] = after
        .map(Bed::states)
        .unwrap_or_else(|| std::array::from_fn(|_| BlockState::new("minecraft:air")));
    let mut staged = HashMap::new();
    let mut edits = Vec::with_capacity(2);
    for (pos @ [x, y, z], new) in [(before.head, head), (before.foot, foot)] {
        let Some(loaded) = chunks.get(&key(pos)) else {
            return Ok(false);
        };
        if !loaded.editable {
            return Ok(false);
        }
        let snapshot = staged
            .entry(key(pos))
            .or_insert_with(|| loaded.chunk.read().unwrap().clone());
        if !snapshot.bed_space(pos)
            || !snapshot
                .block(x, y, z)
                .is_some_and(|old| before.matches(pos, old))
            || registry
                .chunk_metadata(&new)
                .is_none_or(|meta| meta.has_block_entity)
        {
            return Ok(false);
        }
        let data = Arc::make_mut(snapshot);
        let old = data
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        edits.push((pos, old, new, data.block_revision()));
    }

    // Neither the checkpoint nor observers should see a one-sided update.
    for (cell, snapshot) in staged {
        let loaded = chunks.get_mut(&cell).unwrap();
        loaded.replace(snapshot);
        dirty.mark(cell, loaded);
    }
    if after.is_none()
        && let Some(sound) = registry.id(
            "minecraft:sound_event",
            "minecraft:block.straw_bed.break_leave",
        )
    {
        chunks[&key(before.head)]
            .effects
            .block_sound(before.head, sound, 1., 1., None);
    }
    let mut publication = watchers::Publication::new(2);
    for (pos, old, new, revision) in edits {
        let loaded = chunks.get_mut(&key(pos)).unwrap();
        publication.push(loaded, pos, &old, &new, false, revision);
    }
    publication.finish();
    Ok(true)
}

#[derive(Clone, Copy)]
enum Edit {
    Occupy(bool),
    BreakStraw { player: i32, profile: [u8; 16] },
    LeaveStraw,
}

impl World {
    pub(in crate::play) fn occupy_bed(
        &self,
        view: &View,
        bed: Bed,
        occupied: bool,
    ) -> io::Result<bool> {
        self.edit_bed(view, bed, Edit::Occupy(occupied))
    }

    pub(in crate::play) fn break_straw_bed(
        &self,
        view: &View,
        slot: &roster::Slot,
        bed: Bed,
    ) -> io::Result<bool> {
        self.edit_bed(
            view,
            bed,
            Edit::BreakStraw {
                player: slot.id,
                profile: slot.profile_id,
            },
        )
    }

    pub(in crate::play) fn leave_straw_bed(&self, view: &View, bed: Bed) -> io::Result<bool> {
        self.edit_bed(view, bed, Edit::LeaveStraw)
    }

    fn edit_bed(&self, view: &View, bed: Bed, change: Edit) -> io::Result<bool> {
        let Some(registry) = &self.registry else {
            return Ok(false);
        };
        let keys = [key(bed.head), key(bed.foot)];
        let releasing = matches!(change, Edit::Occupy(false) | Edit::LeaveStraw);
        if (matches!(change, Edit::LeaveStraw)
            && self.dimension() != crate::level::BuiltinDimension::Overworld)
            || (!matches!(change, Edit::Occupy(_)) && !bed.straw())
            || !Arc::ptr_eq(&self.live, &view.window.live)
            || !keys.iter().all(|&k| visible(view.center, k))
        {
            return Ok(false);
        }
        // On wake, wait for file transactions on the connection thread
        // before dispatching. A stream of edits must not starve disconnect.
        // Use the same lock order as double chests and checkpoints.
        let mut files = keys.map(stripe);
        files.sort_unstable();
        let _first = releasing.then(|| self.files[files[0]].lock().unwrap());
        let _second =
            (releasing && files[0] != files[1]).then(|| self.files[files[1]].lock().unwrap());
        let center = view.center;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let registry = registry.clone();
            let dirty = self.dirty.clone();
            let power = self.circuit.clone();
            let items = self.ground.clone();
            let liquid = self.liquid.clone();
            let protection = self.spawn_protection.clone();
            let result = self.call(view.center, move |chunks| -> io::Result<_> {
                if keys
                    .iter()
                    .any(|k| chunks.get(k).is_some_and(|c| c.writing.strong_count() != 0))
                {
                    return Ok(None);
                }
                let changed = match change {
                    Edit::Occupy(occupied) => toggle(chunks, &dirty, &registry, bed, occupied)?,
                    Edit::BreakStraw { player, profile } => {
                        if protection.is_some_and(|p| {
                            p.applies(bed.head, profile) || p.applies(bed.foot, profile)
                        }) || chunks
                            .get(&keys[0])
                            .and_then(|c| c.effects.recipients.get())
                            .and_then(|p| p.block_user(player, Some(center), bed.head, 1.))
                            .is_none()
                        {
                            return Ok(Some(false));
                        }
                        update_pair(chunks, &dirty, &registry, bed, None)?
                    }
                    Edit::LeaveStraw => {
                        // LivingEntity.stopSleeping clears OCCUPIED before
                        // AbstractBedBlock.onStopSleeping destroys the straw.
                        toggle(chunks, &dirty, &registry, bed, false)?
                            && update_pair(
                                chunks,
                                &dirty,
                                &registry,
                                Bed {
                                    occupied: false,
                                    ..bed
                                },
                                None,
                            )?
                    }
                };
                if changed && let (Some(power), Some(ground)) = (power.get(), items.get()) {
                    if matches!(change, Edit::Occupy(_)) {
                        chunks
                            .get_mut(&key(bed.head))
                            .unwrap()
                            .captured_shapes(vec![bed.head, bed.foot]);
                        power.flush_container_changes(chunks, ground)?;
                    } else {
                        for (pos, old) in [bed.foot, bed.head].into_iter().zip(bed.states()) {
                            let Some(id) = registry.block_id(&old) else {
                                continue;
                            };
                            for result in [
                                liquid
                                    .get()
                                    .map_or(Ok(()), |flow| flow.notify(chunks, ground, pos)),
                                power.notify(chunks, ground, pos, Some(id)),
                                power.support_loss(chunks, ground, pos, id),
                            ] {
                                if let Err(err) = result {
                                    eprintln!("Straw bed support update at {pos:?} failed: {err}");
                                }
                            }
                        }
                    }
                }
                Ok(Some(changed))
            });
            // A saturated owner queue rejects requests before enqueueing.
            // Only retry delivery. Never repeat a failed mutation or a
            // notification callback that may already have published.
            let result = match result {
                Ok(action) => action?,
                Err(_) if releasing && !self.live.is_stopped() && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(error) => return Err(error),
            };
            if let Some(changed) = result {
                return Ok(changed);
            }
            // Entry can fail while the bed is reserved. During disconnect
            // retain the view and retry release from the connection thread.
            // The owner must remain free to finish the in-flight write.
            if !releasing {
                return Ok(false);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "bed release blocked by chunk writer",
                ));
            }
        }
    }

    /// ServerPlayer.getBedResult tests Monster bounds against an AABB
    /// centered on the bottom of the head block. The caller handles
    /// creative mode and the Canvas sleepIgnoresNearbyMobs setting.
    pub(in crate::play) fn monsters_near_bed(&self, head: [i32; 3], player: [u8; 16]) -> bool {
        let [x, y, z] = head.map(f64::from);
        let bounds = CollisionBox {
            min: [x + 0.5 - 8., y - 5., z + 0.5 - 8.],
            max: [x + 0.5 + 8., y + 5., z + 0.5 + 8.],
        };
        let now = self.time.as_ref().map_or(0, |clock| clock.game_time());
        let universal = self
            .time
            .as_ref()
            .is_some_and(|clock| clock.rules().universal_anger);
        self.mob_snapshot(key(head)).iter().any(|group| {
            group
                .iter()
                .any(|mob| prevents_rest(mob, &bounds, player, now, universal))
        })
    }
}

fn prevents_rest(
    mob: &crate::mobs::Mob,
    bounds: &CollisionBox,
    player: [u8; 16],
    now: i64,
    universal: bool,
) -> bool {
    if !mob.kind.monster() || !bounds.intersects_entity(&mob.body(mob.pose.pos)) {
        return false;
    }
    if mob.kind == crate::mobs::Kind::ZombifiedPiglin {
        let mind = &mob.brain.piglin;
        return mind.anger_end > now && mind.angry_at.map_or(universal, |id| id == player);
    }
    true
}

#[test]
fn rest_requires_a_monster_intersecting_the_search_with_its_live_body() -> io::Result<()> {
    use crate::mobs::{Kind, Mob};
    let bounds = CollisionBox {
        min: [-8., -5., -8.],
        max: [8., 5., 8.],
    };
    for kind in [
        Kind::Phantom(0),
        Kind::Ghast,
        Kind::Hoglin,
        Kind::Slime(1),
        Kind::MagmaCube(1),
    ] {
        let mob = Mob::new(1, kind, Default::default(), false)?;
        assert!(kind.hostile());
        assert!(!prevents_rest(&mob, &bounds, [1; 16], 0, false));
    }
    let mut zombie = Mob::new(2, Kind::Zombie, Default::default(), false)?;
    zombie.pose.pos[0] = 8.27;
    assert!(prevents_rest(&zombie, &bounds, [1; 16], 0, false));
    zombie.baby_zombie = true;
    assert!(!prevents_rest(&zombie, &bounds, [1; 16], 0, false));
    Ok(())
}

#[test]
fn zombified_piglin_blocks_only_the_target_of_active_anger() -> io::Result<()> {
    use crate::mobs::{Kind, Mob};
    let mut mob = Mob::new(1, Kind::ZombifiedPiglin, Default::default(), false)?;
    let bounds = mob.body(mob.pose.pos);
    mob.brain.piglin.anger_end = 12;
    assert!(!prevents_rest(&mob, &bounds, [1; 16], 11, false));
    assert!(prevents_rest(&mob, &bounds, [1; 16], 11, true));
    mob.brain.piglin.angry_at = Some([1; 16]);
    assert!(prevents_rest(&mob, &bounds, [1; 16], 11, false));
    assert!(!prevents_rest(&mob, &bounds, [2; 16], 11, true));
    assert!(!prevents_rest(&mob, &bounds, [1; 16], 12, true));
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn bed_occupancy_respects_writers_across_a_chunk_seam() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let (view, _) = world.watch(CENTER)?;
    let (peer, _) = world.watch(CENTER)?;
    let bed = Bed::placement("minecraft:red_bed", [47, 64, 40], -90.).unwrap();
    assert_eq!(bed.head, [48, 64, 40]);
    let positions = [bed.foot, bed.head];
    world.call(CENTER, move |chunks| {
        for (p @ [x, y, z], state) in positions.into_iter().zip(bed.states()) {
            let mut snapshot = chunks[&key(p)].chunk.write().unwrap();
            Arc::make_mut(&mut snapshot)
                .set_block(x, y, z, state)
                .unwrap();
        }
    })?;
    let reserve = |pos| {
        world.call(CENTER, move |chunks| {
            chunks.get_mut(&key(pos)).unwrap().begin_write()
        })
    };
    let token = reserve(bed.foot)?;
    assert!(!world.occupy_bed(&view, bed, true)?);
    assert_eq!(view.changes()?.count(), 0);
    drop(token);
    assert!(world.occupy_bed(&view, bed, true)?);
    assert!(!world.occupy_bed(&peer, bed, true)?);
    let checkpoint = |occupied| -> io::Result<()> {
        world.save_chunks()?;
        let mut file = crate::storage::RegionFile::open(dir.path(), super::save::REGION)?;
        let expected = Bed { occupied, ..bed };
        for pos @ [x, y, z] in positions {
            let stored = file.read_chunk(key(pos))?.unwrap();
            assert!(expected.matches(pos, stored.block(x, y, z).unwrap()));
        }
        Ok(())
    };
    checkpoint(true)?;
    // Loading a second window over a saved sleeper must not clear either flag.
    let (overlap, _) = world.watch(key(bed.head))?;
    assert!(!world.occupy_bed(&overlap, bed, true)?);
    let token = reserve(bed.head)?;
    let released = std::thread::scope(|scope| {
        let other = &world;
        let wake = scope.spawn(move || other.occupy_bed(&peer, bed, false));
        // An unrelated request must still be serviced while release waits.
        world.call(CENTER, |_| ())?;
        for pos in positions {
            assert!(
                Bed::from_half(pos, &view.block(pos).unwrap())
                    .unwrap()
                    .occupied
            );
        }
        drop(token);
        wake.join().unwrap()
    })?;
    assert!(released);
    let updates: Vec<_> = view
        .changes()?
        .map(|c| (c.pos, Bed::from_half(c.pos, &c.state).unwrap().occupied))
        .collect();
    assert_eq!(
        updates,
        [
            (bed.head, true),
            (bed.foot, true),
            (bed.head, false),
            (bed.foot, false),
        ]
    );
    for pos in positions {
        assert!(world.dirty.pending(key(pos)).is_some());
        assert!(bed.matches(pos, &view.block(pos).unwrap()));
    }
    checkpoint(false)?;
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn in_place_java_bed_preserves_nbt_and_respects_editability_and_writers() -> io::Result<()> {
    use crate::level::MountedJava;
    use crate::nbt::{self, Tag};
    use crate::storage::{Compression, RegionChunk, RegionFile, replace_inline};

    let root = tempfile::tempdir()?;
    let region = super::tests::java_world(root.path());
    let bed = Bed::placement("minecraft:red_bed", [-7, 64, 8], -90.).unwrap();
    let center = key(bed.foot);
    let mut data = RegionFile::open(&region, center.into())?
        .read_chunk(center)?
        .unwrap();
    for ([x, y, z], state) in [bed.foot, bed.head].into_iter().zip(bed.states()) {
        data.set_block(x, y, z, state).map_err(io::Error::other)?;
    }
    data.set_block(-5, 64, 8, BlockState::new("minecraft:ender_chest"))
        .map_err(io::Error::other)?;
    assert!(data.set_ender_chest(-5, 64, 8)?);
    let mut fields = data.into_nbt();
    fields.insert("foreign_chunk", Tag::Long(19));
    let Some(Tag::List(records)) = fields.get_mut("block_entities") else {
        panic!("missing block entity list");
    };
    let [Tag::Compound(chest)] = records.as_mut_slice() else {
        panic!("missing ender chest record");
    };
    chest.insert("foreign_block_entity", Tag::Int(26));
    replace_inline(
        &region,
        RegionChunk {
            chunk: center,
            timestamp: 125,
            compression: Compression::Gzip,
            bytes: &nbt::write_file(&fields).map_err(io::Error::other)?,
        },
    )?;

    let mount = MountedJava::primary(root.path())?;
    let (mut world, executor) = World::open_java(mount, &PlaySettings::default())?;
    assert!(world.in_place_java());
    assert!(world.copied());
    world.registry = Some(Arc::new(RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?));
    let (view, _) = world.watch(center)?;

    let editable = |value| {
        world.call(center, move |chunks| {
            chunks.get_mut(&center).unwrap().editable = value;
        })
    };
    editable(false)?;
    assert!(!world.occupy_bed(&view, bed, true)?);
    editable(true)?;
    let token = world.call(center, move |chunks| {
        chunks.get_mut(&center).unwrap().begin_write()
    })?;
    assert!(!world.occupy_bed(&view, bed, true)?);
    assert_eq!(view.changes()?.count(), 0);
    drop(token);

    assert!(world.occupy_bed(&view, bed, true)?);
    world.save_chunks()?;
    let saved = RegionFile::open(&region, center.into())?
        .read_chunk(center)?
        .unwrap();
    for pos @ [x, y, z] in [bed.foot, bed.head] {
        assert!(
            Bed::from_half(pos, saved.block(x, y, z).unwrap())
                .unwrap()
                .occupied
        );
    }
    let saved = saved.into_nbt();
    assert_eq!(saved.get("foreign_chunk"), fields.get("foreign_chunk"));
    assert_eq!(saved.get("block_entities"), fields.get("block_entities"));

    assert!(world.occupy_bed(&view, bed, false)?);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
