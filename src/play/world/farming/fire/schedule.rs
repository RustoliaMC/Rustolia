//! Fire, frosted ice and dripstone share the owner's SavedTick queue. A same-block
//! state change still draws a delay. The queue retains the first request.
use super::super::*;
use crate::random::RandomSource;
use std::cell::Cell;

enum Request {
    Fire(io::Result<u8>),
    Frost(io::Result<u8>),
    Drip(&'static str, u8),
    RemovedIce,
    RecheckIce,
}

#[derive(Default)]
pub(in crate::play::world::farming) struct Updates {
    pending: Vec<(u64, Pos, Request)>,
    thawed: bool,
    prepared: Option<(u64, u8)>,
}

impl Updates {
    pub(in crate::play::world::farming) fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(in crate::play::world::farming) fn prepared(
        &mut self,
        request: Option<(u64, u8)>,
        thawed: bool,
    ) {
        self.prepared = request;
        self.thawed = thawed;
    }

    pub(in crate::play::world::farming) fn frost(&mut self, pos: Pos, ticks: u8) {
        self.pending
            .push((next_order(), pos, Request::Frost(Ok(ticks))));
    }

    pub(in crate::play::world::farming) fn drip(
        &mut self,
        pos: Pos,
        name: &'static str,
        ticks: u8,
    ) {
        self.pending
            .push((next_order(), pos, Request::Drip(name, ticks)));
    }

    pub(in crate::play::world::farming) fn defer_ice(&mut self, pos: Pos) {
        self.pending.push((next_order(), pos, Request::RecheckIce));
    }

    pub(in crate::play::world::farming) fn notify(
        &mut self,
        pos: Pos,
        old: &BlockState,
        new: &BlockState,
    ) {
        let prepared = self.prepared.take();
        if std::mem::take(&mut self.thawed) || old == new {
            return;
        }
        if *new.name() == "minecraft:fire" {
            // Already captured by onPlace during a live spread. External
            // edits instead draw at publication and report errors at flush.
            if let Some((order, delay)) = prepared {
                self.pending.push((order, pos, Request::Fire(Ok(delay))));
            } else {
                self.pending
                    .push((next_order(), pos, Request::Fire(level_delay())));
            }
        }
        if *new.name() == thaw::ICE {
            let ticks = precipitation::with_level_random(|rng| Ok(thaw::initial(rng)));
            self.pending
                .push((next_order(), pos, Request::Frost(ticks)));
        } else if *old.name() == thaw::ICE {
            self.pending.push((next_order(), pos, Request::RemovedIce));
        }
    }
}

fn next_order() -> u64 {
    // The owner flushes before migration. Keep the original request
    // order across chunks, regardless of map iteration.
    thread_local! {
        static NEXT: Cell<u64> = const { Cell::new(0) };
    }
    NEXT.with(|next| next.replace(next.get().wrapping_add(1)))
}

pub(super) fn reserve() -> io::Result<(u64, u8)> {
    Ok((next_order(), level_delay()?))
}

pub(in crate::play::world::farming) fn delay(random: &mut impl RandomSource) -> u8 {
    // Paper's default environment.fire-tick-delay plus level.getRandom().
    30 + random.next_bounded(10) as u8
}

fn level_delay() -> io::Result<u8> {
    precipitation::with_level_random(|random| Ok(delay(random)))
}

// FireBlock.tick draws its next delay before checking the spread rule.
// Append the SavedTick only after the farming patch publishes its chunks.
pub(super) fn reschedule(chunks: &mut Chunks, pos: Pos) -> io::Result<()> {
    let loaded = chunks
        .get_mut(&cell(pos))
        .ok_or_else(|| invalid("missing scheduled fire chunk"))?;
    let (order, ticks) = reserve()?;
    loaded
        .farm
        .timers
        .pending
        .push((order, pos, Request::Fire(Ok(ticks))));
    Ok(())
}

pub(in crate::play::world::farming) fn flush(
    chunks: &mut Chunks,
    power: &circuit::Simulation,
) -> io::Result<Vec<Pos>> {
    let mut pending = Vec::new();
    chunks.visit_pending(|loaded| {
        pending.append(&mut loaded.farm.timers.pending);
    });
    pending.sort_unstable_by_key(|request| request.0);
    let mut checks = Vec::new();
    for (order, pos, request) in pending {
        let (name, ticks) = match request {
            Request::Fire(delay) => ("minecraft:fire", power.environment.fire_delay(delay?)),
            Request::Frost(delay) => (thaw::ICE, i32::from(delay?)),
            Request::Drip(name, ticks) => (name, i32::from(ticks)),
            Request::RemovedIce => {
                checks.extend(thaw::adjacent(pos));
                continue;
            }
            Request::RecheckIce => {
                let loaded = chunks.get_mut(&cell(pos)).unwrap();
                if loaded.writing.strong_count() != 0 {
                    loaded.farm.timers.pending.push((order, pos, request));
                } else {
                    checks.push(pos);
                }
                continue;
            }
        };
        // The source is already published, even when its committing player
        // still holds the write token. Stale requests expire at dispatch.
        chunks
            .get_mut(&cell(pos))
            .unwrap()
            .schedule_block(pos, name, ticks, 0, power)?;
    }
    Ok(checks)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn fire_age_draws_once_before_publication_and_cardinal_rain_extinguishes() -> io::Result<()> {
    use crate::random::LegacyRandomSource;

    crops::with_owner(Default::default(), |patch| {
        let pos = [47, 70, 40];
        let bare = BlockState::new("minecraft:fire");
        patch.set(offset(pos, 0), BlockState::new("minecraft:stone"))?;
        patch.set(pos, bare.clone())?;
        patch.batch = Default::default();
        let mut random = LegacyRandomSource::new(3);
        let aged = precipitation::with_level_random(|worker| {
            let mut mirror = precipitation::WorkerRandom::from_state(worker.state()).unwrap();
            let expected = delay(&mut mirror);
            // A diagonal shower misses this block. Seed 3 advances its age.
            fire::spread::tick::<true>(patch, pos, &bare, &mut random, 2, false, |_, p| {
                p == [48, 70, 41]
            })?;
            let edit = &patch.batch.edits[0];
            assert!(*edit.new.property("age").unwrap() == "1");
            assert_eq!(edit.fire_delay.unwrap().1, expected);
            assert_eq!(worker.state(), mirror.state());
            let mut queue = Updates::default();
            queue.prepared(edit.fire_delay, false);
            queue.notify(pos, &edit.old, &edit.new);
            let (order, at, Request::Fire(ticks)) = queue.pending.pop().unwrap() else {
                panic!("expected a fire delay")
            };
            assert_eq!(at, pos);
            assert_eq!((order, ticks?), edit.fire_delay.unwrap());
            assert_eq!(worker.state(), mirror.state());
            Ok(edit.new.clone())
        })?;

        // The same shower one cell nearer now reaches the east side.
        random.set_seed(4096);
        fire::spread::tick::<true>(patch, pos, &aged, &mut random, 2, false, |_, p| {
            p == [48, 70, 40]
        })?;
        assert_eq!(patch.block(pos), Some(BlockState::new("minecraft:air")));
        Ok(())
    })
}

#[test]
fn configured_fire_delay_reaches_the_owner_queue_without_truncation() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join("paper-world.yml"),
        "environment: {fire-tick-delay: 300, max-block-ticks: 0}\n",
    )?;
    let (mut world, executor) = World::configured(dir.path(), &PlaySettings::default())?;
    world.registry = Some(Arc::new(crate::registry::terrain_registry(&[])));
    world.install_circuit(false, 1024, None);
    let (_view, _) = world.watch(CENTER)?;
    let power = world.circuit.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let pos = [42, 64, 40];
        reschedule(chunks, pos)?;
        flush(chunks, power.get().unwrap())?;
        let data = chunks[&CENTER].chunk.read().unwrap();
        let ticks = data.block_ticks().map_err(io::Error::other)?;
        let [Tag::Compound(saved)] = ticks else {
            panic!("expected one scheduled fire tick");
        };
        assert!(matches!(saved.get("t"), Some(Tag::Int(300..=309))));
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
