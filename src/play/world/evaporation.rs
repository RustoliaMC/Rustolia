//! BucketItem.emptyContents fires PlayerBucketEmptyEvent before checking
//! WATER_EVAPORATES. On success the item changes but the terrain never does.
use super::*;
use crate::protocol::{Packet, put_varint};
use crate::random::RandomSource;

type Pos = [i32; 3];

impl events::PlayerEdit {
    pub(super) fn bucket_reply(
        &self,
        handler: Option<&BucketEvents>,
        pos: Pos,
        chunk: &Arc<ChunkData>,
        owner: &Arc<TickWorld>,
        ground: Option<&ground::Ground>,
    ) -> BucketReply {
        let events::Action::Bucket(action) = &self.action else {
            return BucketReply::Cancel;
        };
        let Some(handler) = handler else {
            return if action.initially_cancelled {
                BucketReply::Cancel
            } else {
                BucketReply::Allow
            };
        };
        let reply = handler(BucketEvent {
            player: self.player.clone(),
            uuid: self.uuid,
            initially_cancelled: action.initially_cancelled,
            pos,
            clicked: action.clicked,
            face: action.face,
            hand: action.hand,
            item: action.item.clone(),
            result: action.result.clone(),
            chunk: chunk.clone(),
            owner: owner.clone(),
        });
        if let BucketReply::Replace(Some(item)) = &reply
            && ground.is_none_or(|g| crate::drops::stack_limit(item, &g.registry).is_err())
        {
            return BucketReply::Cancel;
        }
        reply
    }
}

pub(super) fn smoke(id: u32, pos: Pos) -> Packet {
    let mut payload = Vec::with_capacity(56);
    put_varint(&mut payload, id as usize);
    payload.extend([0, 0]); // overrideLimiter, alwaysShow
    for n in pos.map(f64::from) {
        payload.extend(n.to_be_bytes());
    }
    for n in [1f32, 1., 1., 0., 0., 0.] {
        payload.extend(n.to_be_bytes());
    }
    payload.extend([8, 1]); // count, RandomizationType.ALTERNATIVE
    Packet {
        id: PlayerEntities::LEVEL_PARTICLES,
        payload,
    }
}

impl World {
    pub(in crate::play) fn water_evaporates(&self) -> bool {
        self.dimension().water_evaporates()
    }

    pub(super) fn evaporate_bucket(
        &self,
        view: &View,
        pos: Pos,
        slot: &roster::Slot,
        edit: events::PlayerEdit,
    ) -> io::Result<BucketReply> {
        let center = view.center;
        let live = self.live.clone();
        let id = slot.id;
        let mobs = self.mobs.clone();
        let hook = self.bucket_events.clone();
        if self.ground.get().is_none() || (self.copied() && !self.in_place_java()) {
            return Ok(BucketReply::Cancel);
        }
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let events::Action::Bucket(bucket) = &edit.action else {
                return claim.respond(BucketReply::Cancel);
            };
            let read = |[x, y, z]: Pos, expected: &BlockState| {
                let key = ChunkPos::new(x >> 4, z >> 4);
                let loaded = chunks.get(&key)?;
                if !visible(center, key)
                    || !live.owns(key)
                    || !loaded.editable
                    || (loaded.copied && !ground.in_place_java)
                    || loaded.writing.strong_count() != 0
                {
                    return None;
                }
                let data = loaded.chunk.read().unwrap().clone();
                (data.block(x, y, z) == Some(expected)).then_some((loaded, data))
            };
            let Some((loaded, current)) = read(pos, &edit.expected) else {
                return claim.respond(BucketReply::Cancel);
            };
            let Some(players) = loaded.effects.recipients.get() else {
                return claim.respond(BucketReply::Cancel);
            };
            if read(bucket.clicked, &bucket.clicked_state).is_none()
                || !players
                    .block_user(id, Some(center), bucket.clicked, 1.)
                    .is_some_and(GameMode::may_build)
            {
                return claim.respond(BucketReply::Cancel);
            }
            let reply = edit.bucket_reply(hook.as_ref(), pos, &current, &live, Some(ground));
            if reply == BucketReply::Cancel || !Arc::ptr_eq(&current, &loaded.chunk.read().unwrap())
            {
                return claim.respond(BucketReply::Cancel);
            }
            let sound = ground
                .registry
                .id("minecraft:sound_event", "minecraft:block.fire.extinguish")
                .ok_or_else(|| invalid("missing water evaporation sound"))?;
            let particle = ground
                .registry
                .id("minecraft:particle_type", "minecraft:large_smoke")
                .ok_or_else(|| invalid("missing water evaporation particle"))?;
            let pitch = farming::precipitation::with_level_random(|rng| {
                Ok(2.6 + (rng.next_float() - rng.next_float()) * 0.8)
            })?;
            claim.respond(reply)?;
            loaded.effects.block_sound(pos, sound, 0.5, pitch, Some(id));
            players.broadcast(pos.map(f64::from), 32., smoke(particle, pos));
            if bucket.item.fish_kind().is_some()
                && let Some(sim) = mobs.get()
            {
                sim.release_fish(chunks, &live, pos, &bucket.item, Some(id), true)?;
            }
            Ok(())
        })
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn water_evaporation_uses_bucket_hook_and_skips_waterlogging() -> io::Result<()> {
    use crate::player_data::Item;
    use crate::protocol::sound;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let roster = Roster::default();
    world.effects.attach(roster.entities())?;
    let (view, _) = world.watch(CENTER)?;
    let pos = [42, 64, 40];
    let slab = BlockState::new("minecraft:oak_slab")
        .with_property("type", "bottom")
        .with_property("waterlogged", "false");
    assert!(world.set_block(&view, pos, slab.clone())?);
    let (watch, _) = world.watch(CENTER)?;
    let (tx, rx) = mpsc::channel();
    world.bucket_events = Some(Arc::new(move |event| {
        tx.send((event.owner.owns(CENTER), event.pos, event.hand))
            .unwrap();
        if event.initially_cancelled {
            BucketReply::Cancel
        } else {
            BucketReply::Replace(Some(Item::new("glass_bottle", 1).unwrap()))
        }
    }));
    let join = |n| -> io::Result<_> {
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    name: format!("Pour{n}"),
                    id: [n; 16],
                    properties: vec![],
                },
            )?
            .unwrap();
        slot.stage(
            world.spawn(),
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
        slot.set_mob_active(true);
        Ok(slot)
    };
    let actor = join(1)?;
    let peer = join(2)?;
    // Exercise the Nether branch on a disposable owner's dry slab.
    let pour = |expected, initially_cancelled| {
        world.evaporate_bucket(
            &view,
            pos,
            &actor,
            events::PlayerEdit {
                player: actor.name.clone(),
                uuid: actor.profile_id,
                expected,
                action: events::Action::Bucket(Box::new(events::BucketEdit {
                    cauldron: None,
                    initially_cancelled,
                    clicked: pos,
                    clicked_state: slab.clone(),
                    face: 1,
                    hand: 1,
                    item: Item::new("water_bucket", 1).unwrap(),
                    result: Item::new("bucket", 1).unwrap(),
                    drops: false,
                })),
            },
        )
    };
    assert_eq!(
        pour(BlockState::new("minecraft:air"), false)?,
        BucketReply::Cancel
    );
    assert!(rx.try_recv().is_err());
    assert_eq!(pour(slab.clone(), true)?, BucketReply::Cancel);
    assert_eq!(rx.try_recv().unwrap(), (true, pos, 1));
    assert!(actor.effects.drain(false)?.is_empty());
    assert!(peer.effects.drain(false)?.is_empty());
    assert_eq!(
        pour(slab.clone(), false)?,
        BucketReply::Replace(Some(Item::new("glass_bottle", 1)?))
    );
    assert_eq!(rx.try_recv().unwrap(), (true, pos, 1));
    assert_eq!(watch.block(pos), Some(slab));
    assert_eq!(watch.changes()?.count(), 0);
    let local = actor.effects.drain(false)?;
    let heard = peer.effects.drain(false)?;
    assert_eq!(local.len(), 1);
    assert_eq!(heard.len(), 2);
    assert_eq!(heard[0].id, sound::SOUND);
    let packet = &local[0];
    assert_eq!(packet.id, PlayerEntities::LEVEL_PARTICLES);
    assert_eq!(heard[1], *packet);
    assert!(packet.payload.ends_with(&[8, 1]));
    drop((actor, peer, watch, view));
    executor.shutdown().unwrap();
    Ok(())
}
