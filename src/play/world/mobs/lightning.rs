//! Lightning bolts have no save record. A strike has two active ticks,
//! then one to three further flashes, each following a new random pause.
use super::*;
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::CollisionBox;

#[derive(Clone)]
pub(super) struct Bolt {
    pub(super) source: LightningSource,
    pub(super) cell: Weak<Snapshot>,
    life: i32,
    flashes: i32,
    visual_only: bool,
    pub(super) effect_only: bool,
    random: XoroshiroRandomSource,
}

impl WorldAccess {
    pub(in crate::play::world) fn strike_plugin_bolt(
        &self,
        pos: [f64; 3],
        effect_only: bool,
    ) -> Result<i32, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        if !game::allowed(pos)
            || !self
                .dimension
                .build_range()
                .contains(&(pos[1].floor() as i32))
        {
            return Err(Unavailable);
        }
        let pose = EntityPose {
            pos,
            ..Default::default()
        };
        let key = pose.chunk();
        self.guard_chunk(key, "Cannot strike plugin lightning async")
            .map_err(|_| WrongOwner)?;
        if !TickWorld::is_worker() || !self.live.owns(key) {
            return Err(WrongOwner);
        }
        if !self.live.owns_full_columns(std::iter::once(key)) {
            return Err(Unavailable);
        }
        let owner = self.live.local_data_owner().ok_or(Unavailable)?;
        let store = self
            .chunk_stores
            .lock()
            .unwrap()
            .get(&owner)
            .and_then(Weak::upgrade)
            .ok_or(Unavailable)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied && c.writing.strong_count() == 0)
            .ok_or(Unavailable)?;
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        mobs.get()
            .ok_or(Unavailable)?
            .publish_lightning(&chunks, pos, LightningAction::Command, effect_only)
            .map_err(|_| Unavailable)
    }
}

impl World {
    pub(super) fn summon_lightning(&self, view: &View, pos: [f64; 3]) -> io::Result<i32> {
        let [x, y, z] = pos.map(|v| v.floor() as i32);
        let center = ChunkPos::new(x >> 4, z >> 4);
        if !game::allowed(pos)
            || !self.dimension().build_range().contains(&y)
            || !visible(view.center, center)
        {
            return Err(invalid("lightning outside loaded world"));
        }
        let mobs = self.mobs.clone();
        self.call(view.center, move |chunks| {
            mobs.get()
                .ok_or_else(|| invalid("mob simulation unavailable"))?
                .strike_lightning(chunks, pos, LightningAction::Command)
        })?
    }

    pub(in crate::play) fn lightning_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<LightningSource> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        sim.lightning
            .lock()
            .unwrap()
            .iter()
            .filter(|b| b.cell.strong_count() > 0 && view.visible(b.source.2.chunk()))
            .map(|b| b.source)
            .collect()
    }
}

impl Simulation {
    pub(in crate::play::world) fn strike_lightning(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        action: LightningAction,
    ) -> io::Result<i32> {
        self.publish_lightning(chunks, pos, action, false)
    }

    pub(super) fn publish_lightning(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        action: LightningAction,
        effect_only: bool,
    ) -> io::Result<i32> {
        let pose = EntityPose {
            pos,
            ..Default::default()
        };
        pose.validate()?;
        let key = pose.chunk();
        let Some(live) = self.owner.upgrade().filter(|owner| owner.owns(key)) else {
            return Err(invalid("lightning outside owner"));
        };
        let loaded = chunks
            .get(&key)
            .filter(|c| c.editable && !c.copied)
            .ok_or_else(|| invalid("lightning outside writable terrain"))?;
        let id = self.allocate()?;
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let source = (id, uuid, pose);
        let mut random = reward_random()?;
        random.next_long(); // visual seed
        let bolt = Bolt {
            source,
            cell: Arc::downgrade(&loaded.chunk),
            life: 2,
            flashes: random.next_bounded(3) + 1,
            visual_only: matches!(
                &action,
                LightningAction::Trap | LightningAction::WeatherTrap
            ),
            effect_only,
            random,
        };
        if self.bolt_event(&live, loaded, source, action).is_some() {
            self.lightning.lock().unwrap().push(bolt);
        }
        // Canvas returns the allocated entity even when the spawn is vetoed.
        Ok(id)
    }

    fn bolt_event(
        &self,
        live: &Arc<TickWorld>,
        loaded: &Loaded,
        bolt: LightningSource,
        action: LightningAction,
    ) -> Option<f32> {
        let Some(handler) = &self.lightning_events else {
            return Some(8.);
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        handler(LightningEvent {
            bolt,
            action,
            chunk,
            owner: live.clone(),
        })
    }

    pub(in crate::play::world) fn tick_lightning(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let mut local = Vec::new();
        {
            let mut bolts = self.lightning.lock().unwrap();
            if bolts.is_empty() {
                return Ok(());
            }
            bolts.retain(|bolt| {
                let key = bolt.source.2.chunk();
                if bolt.cell.strong_count() == 0 {
                    return false;
                }
                if !live.owns(key) {
                    return true;
                }
                let Some(loaded) = chunks.get(&key) else {
                    return false;
                };
                if !bolt.cell.ptr_eq(&Arc::downgrade(&loaded.chunk)) {
                    return false;
                }
                if live
                    .tick_readiness(key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                {
                    local.push(bolt.clone());
                }
                true
            });
        }
        if local.is_empty() {
            return Ok(());
        }
        for bolt in &mut local {
            let first = bolt.life == 2;
            bolt.life -= 1;
            if bolt.life < 0 {
                if bolt.flashes == 0 || bolt.life >= -bolt.random.next_bounded(10) {
                    continue;
                }
                bolt.flashes -= 1;
                bolt.life = 1;
                bolt.random.next_long();
            }
            if bolt.effect_only {
                continue;
            }
            if bolt.life == 1 {
                farming::lightning(
                    self,
                    chunks,
                    ground,
                    flow,
                    bolt.source,
                    bolt.visual_only,
                    first,
                    &mut bolt.random,
                )?;
                if first
                    && let Some(circuit) = self.circuit.upgrade()
                    && let Some(power) = circuit.get()
                {
                    power.lightning_event(chunks, self, bolt.source);
                }
            }
            if !bolt.visual_only {
                self.lightning_contacts(chunks, ground, bolt.source)?;
            }
        }
        let mut bolts = self.lightning.lock().unwrap();
        for bolt in local {
            if let Some(index) = bolts.iter().position(|b| b.source.0 == bolt.source.0) {
                if bolt.life < 0 && bolt.flashes == 0 {
                    bolts.remove(index);
                } else {
                    bolts[index] = bolt;
                }
            }
        }
        Ok(())
    }

    fn lightning_contacts(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        bolt: LightningSource,
    ) -> io::Result<()> {
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let [x, y, z] = bolt.2.pos;
        let bounds = CollisionBox {
            min: [x - 3., y - 3., z - 3.],
            max: [x + 3., y + 9., z + 3.],
        };
        // Use the pre-hit item/orb set. Newly spilled contents and
        // loot from a casualty participate only on a subsequent pulse.
        ground.lightning(chunks, &live, bounds, |loaded, item| {
            if self.lightning_events.is_none() {
                return true;
            }
            self.bolt_event(
                &live,
                loaded,
                bolt,
                LightningAction::Item(Box::new(item.clone())),
            )
            .is_some()
        });
        self.lightning_cushions(chunks, &live, ground, bounds)?;
        for player in self.players.mob_targets() {
            if player.vulnerable && bounds.intersects_entity(&player.body) {
                self.players.lightning_hit(&live, player.id, bolt);
            }
        }
        let mut victims = Vec::new();
        self.area_targets(chunks, &live, bolt.2.chunk(), |pos, index, mob| {
            if bounds.intersects_entity(&mob.body(mob.pose.pos)) {
                victims.push((pos, index, mob.clone()));
            }
        });
        let mut impacts = Vec::new();
        let mut conversions = Vec::new();
        for (pos, index, mut mob) in victims {
            let loaded = &chunks[&pos];
            let hit = |m: &Mob| HitMob {
                uuid: m.uuid,
                kind: m.kind.id(),
                pose: m.pose,
                health: m.health,
            };
            if mob.kind == Kind::Mooshroom {
                if mob.mooshroom_lightning != Some(bolt.0) {
                    mob.mooshroom_lightning = Some(bolt.0);
                    mob.mooshroom_variant = mob.mooshroom_variant.flip();
                    if !mob.silent {
                        self.play_sound(
                            "minecraft:entity.mooshroom.convert",
                            6,
                            mob.pose.pos,
                            2.,
                            1.,
                        );
                    }
                    let sequence = mob.damage_sequence;
                    impacts.push(Impact {
                        pos,
                        index,
                        mob,
                        sequence,
                    });
                }
                continue;
            }
            if mob.kind == Kind::Pig && self.difficulty() != Difficulty::Peaceful {
                let mut piglin = self.spawn_at(Kind::ZombifiedPiglin, mob.pose, true)?;
                piglin.fall_distance = mob.fall_distance;
                piglin.baby_zombie = mob.baby();
                piglin.hurt_ticks = mob.hurt_ticks;
                piglin.brain.body_yaw = mob.brain.body_yaw;
                piglin.effects = mob.effects.clone();
                let action = LightningAction::PigZap {
                    pig_id: mob.id,
                    pig: hit(&mob),
                    piglin_id: piglin.id,
                    piglin: hit(&piglin),
                };
                if self.bolt_event(&live, loaded, bolt, action).is_some() {
                    let spawn =
                        self.approve_creature(&piglin, CreatureSpawnReason::Lightning, || {
                            loaded.chunk.read().unwrap().clone()
                        });
                    // A spawn veto suppresses the piglin. The pig still
                    // retires once the preceding PigZapEvent was accepted.
                    conversions.push((pos, mob.id, spawn.then_some(piglin)));
                }
                continue;
            }
            if mob.kind == Kind::Villager && self.difficulty() != Difficulty::Peaceful {
                // Villager.thunderHit swaps the villager for a persistent
                // witch that keeps its place, facing and name.
                let mut pose = mob.pose;
                pose.motion = [0.; 3];
                let mut witch = self.spawn_at(Kind::Witch, pose, true)?;
                witch.custom_name.clone_from(&mob.custom_name);
                witch
                    .custom_name_component
                    .clone_from(&mob.custom_name_component);
                witch.name_visible = mob.name_visible;
                witch.no_ai = mob.no_ai;
                witch.brain.body_yaw = mob.brain.body_yaw;
                let spawn = self.approve_creature(&witch, CreatureSpawnReason::Lightning, || {
                    loaded.chunk.read().unwrap().clone()
                });
                // A spawn veto leaves the villager untouched.
                if spawn {
                    conversions.push((pos, mob.id, Some(witch)));
                }
                continue;
            }

            mob.fire_ticks = mob.fire_ticks.saturating_add(1);
            if mob.fire_ticks == 0 {
                let action = LightningAction::Combust(mob.id, hit(&mob));
                mob.fire_ticks = match self.bolt_event(&live, loaded, bolt, action) {
                    Some(seconds) if seconds.is_finite() => (seconds.max(0.) * 20.).floor() as i16,
                    _ => -1,
                };
            }
            let sequence = mob.damage_sequence;
            mob.hurt_lightning();
            if mob.kind == Kind::Creeper {
                self.creeper_power(chunks, &mut mob, bolt)?;
            }
            impacts.push(Impact {
                pos,
                index,
                mob,
                sequence,
            });
        }
        if impacts.is_empty() && conversions.is_empty() {
            return Ok(());
        }
        // The owner retains these cells through both event stages. Publish
        // indexed hits before removals, which could shift a later victim.
        let _guard = self.rewards.read().unwrap();
        self.publish_area_impacts(chunks, ground, impacts, false)?;
        if !conversions.is_empty() {
            let mut state = self.state.lock().unwrap();
            for (key, id, piglin) in conversions {
                let Some(group) = state.by_chunk.get_mut(&key) else {
                    continue;
                };
                let Some(index) = group.iter().position(|m| m.id == id) else {
                    continue;
                };
                if let Some(piglin) = piglin {
                    Arc::make_mut(group)[index] = piglin;
                } else {
                    Arc::make_mut(group).remove(index);
                    if group.is_empty() {
                        state.by_chunk.remove(&key);
                    }
                }
            }
        }
        Ok(())
    }
}
