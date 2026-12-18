//! Entity pickup and release run on the owner. A listener sees both stacks
//! before either inventory or resident state changes.
use super::*;
use crate::player_data::Item;

impl World {
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(in crate::play) fn catch_fish(
        &self,
        view: &View,
        slot: &roster::Slot,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
        offhand: bool,
        item: Item,
    ) -> io::Result<BucketReply> {
        if self.copied() && !self.in_place_java()
            || self.ground.get().is_none()
            || item.id != "minecraft:water_bucket"
            || item.count == 0
        {
            return Ok(BucketReply::Cancel);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        let center = view.center;
        let player = slot.id;
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            let Some(sim) = simulation.get() else {
                return claim.respond(BucketReply::Cancel);
            };
            let Some((pos, index, mob)) = sim.target(chunks, center, entity, eye, reach) else {
                return claim.respond(BucketReply::Cancel);
            };
            let loaded = &chunks[&pos];
            if !live.owns(pos)
                || !sim.gameplay_editable(loaded)
                || !(mob.kind.fish() || mob.kind == Kind::Axolotl)
            {
                return claim.respond(BucketReply::Cancel);
            }
            let filled = Item::filled_fish_bucket(&mob)?;
            let reply = if let Some(handler) = &sim.fish_bucket_events {
                let chunk = loaded.chunk.read().unwrap().clone();
                handler(events::FishBucketEvent {
                    player,
                    entity,
                    mob: events::HitMob {
                        kind: mob.kind.id(),
                        pose: mob.pose,
                        uuid: mob.uuid,
                        health: mob.health,
                    },
                    from_bucket: mob.kind == Kind::Tadpole || mob.fish.from_bucket,
                    name: mob.custom_name.clone(),
                    axolotl: mob.fish.axolotl,
                    age: mob.age,
                    age_locked: mob.age_locked,
                    salmon: mob.fish.salmon,
                    tropical: mob.fish.tropical,
                    puff: mob.fish.puff,
                    hand: u32::from(offhand),
                    item,
                    result: filled.clone(),
                    chunk,
                    owner: live.clone(),
                })
            } else {
                BucketReply::Allow
            };
            let result = match reply {
                BucketReply::Cancel => return claim.respond(BucketReply::Cancel),
                BucketReply::Allow => Some(filled),
                BucketReply::Replace(stack) => stack,
            };
            if result
                .as_ref()
                .is_some_and(|stack| crate::drops::stack_limit(stack, &ground.registry).is_err())
            {
                return claim.respond(BucketReply::Cancel);
            }
            let mut drops = Vec::new();
            if mob.leash.is_some() {
                sim.death_lead(chunks, ground, &mob, &mut drops)?;
            }
            let checkpoint = sim.rewards.read().unwrap();
            let mut removed = false;
            claim.commit(|| {
                let mut state = sim.state.lock().unwrap();
                let Some(group) = state.by_chunk.get_mut(&pos) else {
                    return Ok(BucketReply::Cancel);
                };
                if !group.get(index).is_some_and(|current| {
                    current.id == entity
                        && current.uuid == mob.uuid
                        && current.health > 0.
                        && current.kind == mob.kind
                        && current.leash_holder() == mob.leash_holder()
                }) {
                    return Ok(BucketReply::Cancel);
                }
                Arc::make_mut(group).remove(index);
                removed = true;
                Ok(BucketReply::Replace(result))
            })?;
            if removed && !drops.is_empty() {
                ground.publish(drops);
            }
            drop(checkpoint);
            if removed {
                let sound = match mob.kind {
                    Kind::Axolotl => "minecraft:item.bucket.fill_axolotl",
                    Kind::Tadpole => "minecraft:item.bucket.fill_tadpole",
                    _ => "minecraft:item.bucket.fill_fish",
                };
                sim.play_sound(sound, 6, mob.pose.pos, 1., 1.);
            }
            Ok(())
        })
    }
}

impl Simulation {
    pub(in crate::play::world) fn release_fish(
        &self,
        chunks: &mut Chunks,
        live: &Arc<TickWorld>,
        [x, y, z]: [i32; 3],
        bucket: &Item,
        player: Option<i32>,
        evaporated: bool,
    ) -> io::Result<()> {
        let Some(kind) = bucket.fish_kind() else {
            return Ok(());
        };
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks
            .get(&pos)
            .filter(|c| self.gameplay_editable(c) && live.owns(pos))
        else {
            return Ok(());
        };
        let base = loaded.chunk.read().unwrap().clone();
        let center = [x, y, z].map(|v| f64::from(v) + 0.5);
        if !evaporated {
            let sound = match kind {
                Kind::Axolotl => "minecraft:item.bucket.empty_axolotl",
                Kind::Tadpole => "minecraft:item.bucket.empty_tadpole",
                _ => "minecraft:item.bucket.empty_fish",
            };
            if let Some(id) = self.registry.id("minecraft:sound_event", sound) {
                loaded.effects.sound_at(center, id, 6, 1., 1., player);
            }
        }
        let spawn = self.spawn_center(&base, [x, y, z], kind, true).unwrap_or([
            center[0],
            f64::from(y),
            center[2],
        ]);
        let mut mob = self.spawn(kind, spawn, false)?;
        self.egg_spawn(&mut mob)?;
        mob.spawn_origin = Some(crate::mobs::SpawnOrigin::Bucket);
        bucket.restore_fish(&mut mob);
        if self.approve_creature(&mob, events::CreatureSpawnReason::Bucket, || base) {
            self.play_ambient(&mut mob);
            let _checkpoint = self.rewards.read().unwrap();
            self.state.lock().unwrap().insert(mob);
        }
        if let Some(power) = self.circuit.upgrade()
            && let Some(power) = power.get()
        {
            power.game_event(chunks, center, "minecraft:entity_place", player);
        }
        Ok(())
    }
}
