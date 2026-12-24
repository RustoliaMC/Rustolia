//! Lightning bolts have no save record. A strike has two active ticks,
//! then one to three further flashes, each following a new random pause.
use super::*;
use crate::nbt::{Compound, Tag};
use crate::random::{RandomSource, XoroshiroRandomSource};
use crate::registry::CollisionBox;

#[derive(Clone)]
pub(super) struct Bolt {
    pub(super) source: LightningSource,
    pub(super) cell: Weak<Snapshot>,
    fields: Arc<Mutex<BoltFields>>,
    visual_only: bool,
    pub(super) effect_only: bool,
    random: XoroshiroRandomSource,
}

struct BoltFields {
    life: i32,
    flashes: i32,
    cause: Option<i32>,
    fires: i32,
    struck: HashMap<i32, CriterionEntity>,
    tags: crate::auxiliary::EntityTags,
}

// An unpublished bolt is visible only to its synchronous owner callback.
// The scope also restores the outer transaction after a nested strike.
thread_local! {
    static PENDING: std::cell::RefCell<Option<(Weak<TickWorld>, Bolt)>> =
        const { std::cell::RefCell::new(None) };
}

struct StrikeScope(Option<(Weak<TickWorld>, Bolt)>);

impl Drop for StrikeScope {
    fn drop(&mut self) {
        PENDING.set(self.0.take());
    }
}

fn transfer_lightning_conversion(from: &Mob, to: &mut Mob) {
    let piglin = to.kind == Kind::ZombifiedPiglin;
    from.transfer_single_conversion(to, false, piglin);
    to.pose = from.pose;
    to.invisible_tag = from.invisible_tag;
    to.brain.unaware = from.brain.unaware;
    to.brain.head_yaw = from.brain.head_yaw;
    to.leash = from.leash;
    if piglin {
        to.baby_zombie = from.baby();
    }
}

type Replacement = Option<(i32, [u8; 16])>;

fn rebind_lightning_links(mob: &mut Mob, replacements: &HashMap<i32, Replacement>) {
    let replace = |id: Option<i32>| {
        id.and_then(|id| {
            replacements
                .get(&id)
                .map_or(Some(id), |entry| entry.map(|(id, _)| id))
        })
    };
    let mount = replace(mob.brain.mob_mount);
    if mount != mob.brain.mob_mount {
        mob.brain.mob_mount = mount;
        mob.brain.boarding_cooldown = if mount.is_some() { 0 } else { 60 };
    }
    let front = mob.mob_passenger();
    let rear = mob.camel.rear_mob;
    if front.is_some_and(|id| replacements.contains_key(&id))
        || rear.is_some_and(|id| replacements.contains_key(&id))
    {
        let front = replace(front);
        let rear = replace(rear);
        mob.set_mob_passenger(front.or(rear));
        mob.camel.rear_mob = rear.filter(|_| front.is_some());
    }
    rebind_lightning_leash(&mut mob.leash, replacements);
}

fn rebind_lightning_leash(
    leash: &mut Option<crate::mobs::Leash>,
    replacements: &HashMap<i32, Replacement>,
) {
    if let Some(link) = leash
        && let Some(replacement) = link.holder.and_then(|id| replacements.get(&id))
    {
        if let Some((id, uuid)) = replacement {
            *link = crate::mobs::Leash::new(*uuid, Some(*id));
        } else {
            // Keep the old UUID so normal leash handling retires the link.
            link.holder = None;
        }
    }
}

impl WorldAccess {
    fn plugin_bolt(&self, id: i32, hash: i32) -> Option<(Bolt, bool)> {
        let pending = PENDING.with_borrow(|draft| {
            let (owner, bolt) = draft.as_ref()?;
            (owner.ptr_eq(&Arc::downgrade(&self.live)) && bolt.source.0 == id)
                .then(|| bolt.clone())
        });
        let published = pending.is_none();
        let bolt = pending.or_else(|| {
            let mobs = self.mobs.upgrade()?;
            mobs.get()?.lightning.lock().ok()?.get(&id).cloned()
        })?;
        (bolt.cell.strong_count() > 0 && crate::auxiliary::EventData::key(id, bolt.source.1).1 == hash)
            .then_some((bolt, published))
    }

    pub(super) fn plugin_bolt_tags(
        &self,
        id: i32,
        hash: i32,
        next: Option<&crate::auxiliary::EntityTags>,
    ) -> Option<Result<crate::auxiliary::EntityTags, PluginBlockError>> {
        let (bolt, _) = self.plugin_bolt(id, hash)?;
        let mut fields = bolt.fields.lock().unwrap();
        if let Some(tags) = next {
            if !self.live.owns(bolt.source.2.chunk()) {
                return Some(Err(PluginBlockError::WrongOwner));
            }
            fields.tags.clone_from(tags);
        }
        Some(Ok(fields.tags.clone()))
    }

    pub fn plugin_lightning_fields(
        &self,
        id: i32,
        hash: i32,
        edit: Option<Compound>,
    ) -> Result<Compound, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};

        let (bolt, published) = self.plugin_bolt(id, hash).ok_or(Unavailable)?;
        if !self.live.owns(bolt.source.2.chunk()) {
            return Err(WrongOwner);
        }
        let mut fields = bolt.fields.lock().unwrap();
        if let Some(edit) = edit {
            if edit.len() != 1 {
                return Err(Unavailable);
            }
            if let Some(&Tag::Int(life)) = edit.get("Life") {
                fields.life = life;
            } else if let Some(&Tag::Int(flashes)) = edit.get("Flashes") {
                fields.flashes = flashes;
            } else if let Some(&Tag::Int(cause)) = edit.get("Cause") {
                if cause != 0 {
                    let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
                    mobs.get()
                        .ok_or(Unavailable)?
                        .players
                        .plugin_player_uuid(cause)
                        .ok_or(Unavailable)?;
                }
                fields.cause = (cause != 0).then_some(cause);
            } else {
                return Err(Unavailable);
            }
        }
        Ok([
            ("Life", Tag::Int(fields.life)),
            ("Flashes", Tag::Int(fields.flashes)),
            ("Cause", Tag::Int(fields.cause.unwrap_or_default())),
            ("Published", Tag::Int(i32::from(published))),
        ]
        .into_iter()
        .collect())
    }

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
            .values()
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
        self.publish_lightning_with_cause(chunks, pos, action, effect_only, None)
    }

    pub(super) fn publish_lightning_with_cause(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        action: LightningAction,
        effect_only: bool,
        cause: Option<(i32, [u8; 16])>,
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
            fields: Arc::new(Mutex::new(BoltFields {
                life: 2,
                flashes: random.next_bounded(3) + 1,
                cause: cause.map(|(id, _)| id),
                fires: 0,
                struck: HashMap::new(),
                tags: Default::default(),
            })),
            visual_only: matches!(
                &action,
                LightningAction::Trap | LightningAction::WeatherTrap
            ),
            effect_only,
            random,
        };
        let accepted = {
            let _scope = StrikeScope(PENDING.replace(Some((Arc::downgrade(&live), bolt.clone()))));
            self.bolt_event(&live, loaded, source, action).is_some()
        };
        if accepted {
            let mut bolts = self.lightning.lock().unwrap();
            bolts.prune(|b| b.cell.strong_count() == 0);
            bolts.insert(id, key, bolt);
        }
        // Canvas returns the allocated entity even when the spawn is vetoed.
        Ok(id)
    }

    pub(in crate::play::world::mobs) fn bolt_event(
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
            bolts.retain_active(chunks, live, |key, bolt| {
                if !bolt.cell.ptr_eq(&Arc::downgrade(&chunks[&key].chunk)) {
                    return false;
                }
                local.push(bolt.clone());
                true
            });
        }
        if local.is_empty() {
            return Ok(());
        }
        for bolt in &mut local {
            // The indexed bolt and this tick's copy share their mutable fields.
            // Release the lock before any block or entity callbacks.
            let (first, life) = {
                let mut fields = bolt.fields.lock().unwrap();
                let first = fields.life == 2;
                fields.life = fields.life.wrapping_sub(1);
                if fields.life < 0 {
                    if fields.flashes == 0 || fields.life >= -bolt.random.next_bounded(10) {
                        continue;
                    }
                    fields.flashes = fields.flashes.wrapping_sub(1);
                    fields.life = 1;
                    bolt.random.next_long();
                }
                (first, fields.life)
            };
            if bolt.effect_only {
                continue;
            }
            if life == 1 {
                let fires = farming::lightning(
                    self,
                    chunks,
                    ground,
                    flow,
                    bolt.source,
                    bolt.visual_only,
                    first,
                    &mut bolt.random,
                )?;
                bolt.fields.lock().unwrap().fires += fires;
                if first
                    && let Some(circuit) = self.circuit.upgrade()
                    && let Some(power) = circuit.get()
                {
                    power.lightning_event(chunks, self, bolt.source);
                }
            }
            if !bolt.visual_only {
                let struck = self.lightning_contacts(chunks, ground, flow, bolt.source)?;
                let mut fields = bolt.fields.lock().unwrap();
                if let Some(uuid) = fields
                    .cause
                    .and_then(|id| self.players.plugin_player_uuid(id))
                    && !struck.is_empty()
                {
                    self.players
                        .credit_gameplay(uuid, || OwnerEvent::ChanneledLightning {
                            victims: struck.values().cloned().collect(),
                        });
                }
                fields.struck.extend(struck);
            }
        }
        for bolt in &local {
            let fields = bolt.fields.lock().unwrap();
            if fields.life < 0 && fields.flashes == 0 && !bolt.effect_only {
                self.lightning_criterion(chunks, live, bolt.source, &fields);
            }
        }
        let mut bolts = self.lightning.lock().unwrap();
        for bolt in local {
            let id = bolt.source.0;
            if bolts.get(&id).is_some() {
                let expired = {
                    let fields = bolt.fields.lock().unwrap();
                    fields.life < 0 && fields.flashes == 0
                };
                if expired {
                    bolts.remove(&id);
                } else {
                    bolts.insert(id, bolt.source.2.chunk(), bolt);
                }
            }
        }
        Ok(())
    }

    fn lightning_criterion(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        bolt: LightningSource,
        fields: &BoltFields,
    ) {
        let mut bystanders = Vec::new();
        let [x, y, z] = bolt.2.pos;
        let bounds = CollisionBox {
            min: [x - 15., y - 15., z - 15.],
            max: [x + 15., y + 21., z + 15.],
        };
        self.area_targets_in(chunks, live, bolt.2.chunk(), 2, |_, _, mob| {
            if !fields.struck.contains_key(&mob.id)
                && bounds.intersects_entity(&mob.body(mob.pose.pos))
            {
                bystanders.push(CriterionEntity::mob(mob));
            }
        });
        let players = self.players.mob_targets();
        for player in &players {
            if !fields.struck.contains_key(&player.id)
                && bounds.intersects_entity(&player.body)
                && let Some(snapshot) = self
                    .players
                    .plugin_player_uuid(player.id)
                    .and_then(|uuid| self.players.loot_player(uuid))
            {
                bystanders.push(CriterionEntity::Player(Arc::new(snapshot)));
            }
        }
        for player in players {
            let distance: f64 = player
                .pos
                .into_iter()
                .zip(bolt.2.pos)
                .map(|(a, b)| (a - b).powi(2))
                .sum();
            if (distance < 256. * 256. || fields.cause == Some(player.id))
                && let Some(uuid) = self.players.plugin_player_uuid(player.id)
            {
                self.players
                    .credit_gameplay(uuid, || OwnerEvent::LightningStrike {
                        pos: bolt.2.pos,
                        fires: fields.fires,
                        victims: fields.struck.values().cloned().collect(),
                        bystanders: bystanders.clone(),
                    });
            }
        }
    }

    fn lightning_contacts(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        bolt: LightningSource,
    ) -> io::Result<HashMap<i32, CriterionEntity>> {
        let mut struck = HashMap::new();
        let Some(live) = self.owner.upgrade() else {
            return Ok(struck);
        };
        let [x, y, z] = bolt.2.pos;
        let bounds = CollisionBox {
            min: [x - 3., y - 3., z - 3.],
            max: [x + 3., y + 9., z + 3.],
        };
        let center = bolt.2.chunk();
        let vehicles = self
            .projectile_vehicles(chunks, &live, center)
            .into_iter()
            .filter(|boat| bounds.intersects_entity(&boat.body()))
            .collect::<Vec<_>>();
        let crystals = self
            .projectile_crystals(chunks, &live, center)
            .into_iter()
            .filter(|crystal| bounds.intersects_entity(&crystal.bounds()))
            .collect::<Vec<_>>();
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
                if let Some(snapshot) = self
                    .players
                    .plugin_player_uuid(player.id)
                    .and_then(|uuid| self.players.loot_player(uuid))
                {
                    struck.insert(player.id, CriterionEntity::Player(Arc::new(snapshot)));
                }
                self.players.lightning_hit(&live, player.id, bolt);
            }
        }
        let mut victims = Vec::new();
        self.area_targets(chunks, &live, center, |pos, index, mob| {
            if bounds.intersects_entity(&mob.body(mob.pose.pos)) {
                victims.push((pos, index, mob.clone()));
            }
        });
        let mut impacts = Vec::new();
        let mut conversions = Vec::new();
        for (pos, index, mut mob) in victims {
            struck.insert(mob.id, CriterionEntity::mob(&mob));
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
                transfer_lightning_conversion(&mob, &mut piglin);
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
                    conversions.push((pos, (mob.id, mob.uuid), spawn.then_some(piglin)));
                }
                continue;
            }
            if mob.kind == Kind::Villager && self.difficulty() != Difficulty::Peaceful {
                let mut witch = self.spawn_at(Kind::Witch, mob.pose, false)?;
                transfer_lightning_conversion(&mob, &mut witch);
                let action = LightningAction::VillagerZap {
                    villager_id: mob.id,
                    villager: hit(&mob),
                    witch_id: witch.id,
                    witch: hit(&witch),
                };
                if self.bolt_event(&live, loaded, bolt, action).is_some() {
                    farming::precipitation::with_level_random(|random| {
                        witch.spawn_traits(random);
                        Ok(())
                    })?;
                    witch.persistent = true;
                    self.release_lightning_pois(chunks, &live, &mut mob);
                    let loaded = &chunks[&pos];
                    let transform = self.conversion_events.as_ref().is_none_or(|event| {
                        let chunk = loaded.chunk.read().unwrap().clone();
                        event(crate::play::ConversionEvent {
                            stage: crate::play::ConversionStage::Transform,
                            reason: crate::play::ConversionReason::Lightning,
                            original_id: mob.id,
                            original: hit(&mob),
                            converted_id: witch.id,
                            converted: hit(&witch),
                            chunk,
                            owner: live.clone(),
                        })
                    });
                    if transform {
                        let spawn =
                            self.approve_creature(&witch, CreatureSpawnReason::Lightning, || {
                                loaded.chunk.read().unwrap().clone()
                            });
                        conversions.push((pos, (mob.id, mob.uuid), spawn.then_some(witch)));
                        continue;
                    }
                }
            }

            let loaded = &chunks[&pos];
            mob.fire_ticks = mob.fire_ticks.saturating_add(1);
            if mob.fire_ticks == 0 {
                let action = LightningAction::Combust(mob.id, hit(&mob));
                mob.fire_ticks = match self.bolt_event(&live, loaded, bolt, action) {
                    Some(seconds) if seconds.is_finite() => (seconds.max(0.) * 20.).floor() as i16,
                    _ => -1,
                };
            }
            let sequence = mob.damage_sequence;
            mob.hurt_lightning(&self.registry);
            if mob.health > 0.
                && let Some(copper) = &mut mob.copper
            {
                copper.struck_by_lightning(bolt.0);
            }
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
        // Publish indexed mob hits before conversions can shift a later victim.
        if !impacts.is_empty() {
            let _guard = self.rewards.read().unwrap();
            self.publish_area_impacts(chunks, ground, impacts)?;
        }
        if !conversions.is_empty() {
            self.publish_lightning_conversions(chunks, &live, conversions);
        }
        for boat in vehicles {
            let current = self
                .boats
                .lock()
                .unwrap()
                .get(&boat.pose.chunk())
                .and_then(|group| {
                    group
                        .iter()
                        .find(|b| b.id == boat.id && b.uuid == boat.uuid)
                        .cloned()
                });
            if let Some(current) = current {
                let _guard = self.rewards.read().unwrap();
                self.hit_direct_vehicle(
                    chunks,
                    &live,
                    ground,
                    current,
                    5.,
                    -1,
                    [0; 16],
                    Some(bolt),
                )?;
            }
        }
        for crystal in crystals {
            let prime = {
                let _guard = self.rewards.read().unwrap();
                self.hit_direct_crystal(chunks, &live, crystal, 5., -1, Some(bolt))
            };
            if let Some(prime) = prime {
                let result = farming::blast::crystal(
                    self,
                    chunks,
                    ground,
                    flow,
                    crystal.pose.pos,
                    &crystal,
                    -1,
                    prime,
                );
                self.dragon_crystal_destroyed(crystal.id, crystal.pose.pos, -1);
                result?;
            }
        }
        Ok(struck)
    }

    fn release_lightning_pois(&self, chunks: &mut Chunks, live: &TickWorld, mob: &mut Mob) {
        let clear = |mob: &mut Mob| {
            let v = &mut mob.villager;
            [
                (v.home.take(), Some("minecraft:home")),
                (v.job.take(), Some(v.profession)),
                (v.potential_job.take(), None),
                (v.meeting.take(), Some("minecraft:meeting")),
            ]
        };
        let pois = clear(mob);
        {
            let mut state = self.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&mob.pose.chunk())
                && let Some(current) = Arc::make_mut(group)
                    .iter_mut()
                    .find(|m| m.id == mob.id && m.uuid == mob.uuid)
            {
                clear(current);
            }
        }
        // Saved Java tickets can overlap the live memory reservation. Drop
        // the saved ticket on its owner before leaving a stale claim behind.
        for (pos, expected) in pois {
            let Some(pos @ [x, y, z]) = pos else {
                continue;
            };
            let key = ChunkPos::new(x >> 4, z >> 4);
            let release = move |chunks: &mut Chunks| {
                let Some(loaded) = chunks.get_mut(&key).filter(|l| l.editable && !l.copied) else {
                    return;
                };
                let site = loaded
                    .chunk
                    .read()
                    .unwrap()
                    .block(x, y, z)
                    .and_then(crate::auxiliary::PoiType::for_block);
                if let Some(kind) = site.filter(|kind| match expected {
                    Some(id) => kind.id == id,
                    None => {
                        kind.max_tickets != 0
                            && !matches!(kind.id, "minecraft:home" | "minecraft:meeting")
                    }
                }) && let Some(claim) = loaded
                    .village_claims
                    .iter_mut()
                    .find(|c| c.pos == pos && c.kind == kind)
                {
                    claim.count -= 1;
                    loaded.village_claims.retain(|c| c.count > 0);
                }
            };
            if live.owns(key) {
                release(chunks);
            } else if let Some(world) = self.gateway_world.get().and_then(Weak::upgrade) {
                let data_key = world.data_key.clone();
                let _ = live.queue_task_with_data(
                    key,
                    crate::queue::QueueKind::Chunk,
                    crate::queue::Priority::Normal,
                    move |mut data| release(&mut data.get_or_create(&data_key).lock()),
                );
            }
        }
    }

    fn publish_lightning_conversions(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mut conversions: Vec<(ChunkPos, (i32, [u8; 16]), Option<Mob>)>,
    ) {
        let _publication = self.rewards.write().unwrap();
        let mut converted = HashMap::<ChunkPos, Vec<Mob>>::new();
        let mut replacements = HashMap::new();
        let mut player_seats = Vec::new();
        {
            let state = self.state.lock().unwrap();
            conversions.retain_mut(|(key, identity, replacement)| {
                let Some(current) = state.by_chunk.get(key).and_then(|group| {
                    group
                        .iter()
                        .find(|mob| (mob.id, mob.uuid) == *identity && mob.health > 0.)
                }) else {
                    return false;
                };
                replacements.insert(
                    identity.0,
                    replacement.as_ref().map(|mob| (mob.id, mob.uuid)),
                );
                if let Some(mut mob) = replacement.take() {
                    let left_handed = mob.gear.left;
                    transfer_lightning_conversion(current, &mut mob);
                    if mob.kind == Kind::Witch {
                        mob.gear.left = left_handed;
                    }
                    if let Some(rider) = current
                        .front_rider()
                        .filter(|_| current.mob_passenger().is_none())
                    {
                        let seat =
                            Arc::new(crate::mobs::Seat::new(mob.id, rider.player, rider.uuid));
                        mob.brain.rider = Arc::downgrade(&seat);
                        player_seats.push((rider, seat, mob.kind));
                    }
                    mob.brain.previous_rider_id = None;
                    converted.entry(*key).or_default().push(mob);
                }
                true
            });
        }
        self.rebind_conversion_vehicles(&mut converted);
        {
            let mut boats = self.boats.lock().unwrap();
            for (_, group) in boats
                .iter_mut()
                .filter(|(key, _)| chunks.contains_key(*key) && live.owns(**key))
            {
                for boat in group {
                    let seats = {
                        let mut riders = boat.mob_seats().map(|(id, _)| *id);
                        [riders.next(), riders.next()]
                    };
                    for id in seats.into_iter().flatten() {
                        if replacements.get(&id) == Some(&None) {
                            boat.remove_mob_seat(id);
                        }
                    }
                    rebind_lightning_leash(&mut boat.leash, &replacements);
                }
            }
        }
        let mut state = self.state.lock().unwrap();
        for (key, (original, _), _) in conversions {
            let group = Arc::make_mut(state.by_chunk.get_mut(&key).unwrap());
            let index = group.iter().position(|mob| mob.id == original).unwrap();
            let replacement = replacements[&original].and_then(|(id, _)| {
                let entries = converted.get_mut(&key)?;
                let index = entries.iter().position(|mob| mob.id == id)?;
                Some(entries.swap_remove(index))
            });
            if let Some(mob) = replacement {
                group[index] = mob;
            } else {
                group.remove(index);
            }
            if group.is_empty() {
                state.by_chunk.remove(&key);
            }
        }
        for (key, group) in &mut state.by_chunk {
            if chunks.contains_key(key)
                && live.owns(*key)
                && group.iter().any(|mob| {
                    [
                        mob.brain.mob_mount,
                        mob.mob_passenger(),
                        mob.camel.rear_mob,
                        mob.leash_holder(),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|id| replacements.contains_key(&id))
                })
            {
                for mob in Arc::make_mut(group) {
                    rebind_lightning_links(mob, &replacements);
                }
            }
        }
        for (rider, seat, kind) in player_seats {
            *rider.conversion.lock().unwrap() = Some((seat, kind));
        }
    }
}

#[test]
fn lightning_converts_motion_effects_and_both_sides_of_passenger_links() -> io::Result<()> {
    use crate::effects::{Details, Kind as Effect};
    use crate::play::CENTER;

    let root = tempfile::tempdir()?;
    let settings = PlaySettings {
        boat_damage_events: Some(Arc::new(|_| None)),
        ..PlaySettings::default()
    };
    let (world, executor, _) = super::live_loot_tests::world(root.path(), &[], settings)?;
    let (_view, _) = world.watch(CENTER)?;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let pose = EntityPose {
            pos: [40.5, 94., 40.5],
            rotation: [30., -20.],
            motion: [0.125, -0.25, 0.5],
            grounded: true,
        };
        let key = pose.chunk();
        let mut pig = sim.spawn_at(Kind::Pig, pose, false)?;
        let mut villager = sim.spawn_at(Kind::Villager, pose, false)?;
        let pig_id = pig.id;
        let villager_id = villager.id;
        let mut ridden_pig = sim.spawn_at(Kind::Pig, pose, false)?;
        let player = Arc::new(crate::mobs::Seat::new(ridden_pig.id, 123, [5; 16]));
        ridden_pig.brain.rider = Arc::downgrade(&player);
        let mut boat = Boat::new(sim.allocate()?, [3; 16], "minecraft:oak_boat", pose);
        boat.link_java_rider(&mut pig, 0);
        let boat_id = boat.id;
        pig.link_java_rider(&mut villager, 0);
        villager.leash = Some(crate::mobs::Leash::new(pig.uuid, Some(pig_id)));
        pig.age = -100;
        pig.saddle = Some(crate::player_data::Item::new("minecraft:saddle", 1)?);
        pig.can_pick_up = true;
        villager.can_pick_up = true;
        for mob in [&mut pig, &mut villager] {
            mob.effects.give(
                Effect::Speed,
                Details {
                    duration: 97,
                    amplifier: 0,
                    ambient: false,
                    visible: true,
                    icon: true,
                },
            )?;
            mob.effects.restore_absorption(3.)?;
            mob.custom_name = Some("Storm".into());
            mob.name_visible = true;
            mob.no_ai = true;
            mob.brain.unaware = true;
            mob.invisible_tag = true;
            mob.fall_distance = 3.5;
            mob.hurt_ticks = 4;
        }
        {
            let mut state = sim.state.lock().unwrap();
            state.insert(pig);
            state.insert(villager);
            state.insert(ridden_pig);
            sim.boats.lock().unwrap().entry(key).or_default().push(boat);
        }
        sim.lightning_contacts(
            chunks,
            ground.get().unwrap(),
            None,
            (sim.allocate()?, [4; 16], pose),
        )?;

        let state = sim.state.lock().unwrap();
        let group = &state.by_chunk[&key];
        assert_eq!(group.len(), 3);
        let successor = player.conversion.lock().unwrap();
        let (seat, kind) = successor.as_ref().unwrap();
        let ridden = group.iter().find(|mob| mob.id == seat.entity).unwrap();
        assert_eq!(*kind, Kind::ZombifiedPiglin);
        assert!(ridden.carries_player(seat));
        assert_eq!(seat.player, player.player);
        let piglin = group
            .iter()
            .find(|mob| mob.brain.cart == Some(boat_id))
            .unwrap();
        let witch = group.iter().find(|mob| mob.kind == Kind::Witch).unwrap();
        assert_ne!(piglin.id, pig_id);
        assert_ne!(witch.id, villager_id);
        assert_eq!(piglin.brain.cart, Some(boat_id));
        assert_eq!(piglin.mob_passenger(), Some(witch.id));
        assert_eq!(witch.brain.mob_mount, Some(piglin.id));
        assert_eq!(witch.leash.unwrap().uuid, piglin.uuid);
        assert_eq!(witch.leash_holder(), Some(piglin.id));
        let boats = sim.boats.lock().unwrap();
        assert_eq!(boats[&key][0].mob_seats().next().unwrap().0, piglin.id);
        assert!(piglin.baby() && piglin.saddle.is_none() && piglin.can_pick_up);
        assert!(!witch.can_pick_up);
        assert_eq!(piglin.main_hand().unwrap().id, "minecraft:golden_sword");
        for mob in [piglin, witch] {
            assert_eq!(mob.pose, pose);
            assert_eq!(mob.effects.level(Effect::Speed), 1);
            assert_eq!(mob.effects.absorption(), 3.);
            assert_eq!(mob.custom_name.as_deref(), Some("Storm"));
            assert_eq!((mob.fall_distance, mob.hurt_ticks), (3.5, 4));
            assert!(
                mob.persistent
                    && mob.no_ai
                    && mob.brain.unaware
                    && mob.name_visible
                    && mob.invisible_tag
            );
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn villager_lightning_respects_zap_transform_and_spawn_vetoes() -> io::Result<()> {
    use crate::play::{CENTER, ConversionReason, ConversionStage};

    let calls = Arc::new(Mutex::new(Vec::new()));
    let zap_calls = calls.clone();
    let transform_calls = calls.clone();
    let spawn_calls = calls.clone();
    let settings = PlaySettings {
        lightning_events: Some(Arc::new(move |event| match event.action {
            LightningAction::VillagerZap {
                villager, witch, ..
            } => {
                assert_eq!(witch.kind, "minecraft:witch");
                zap_calls.lock().unwrap().push("zap");
                (villager.pose.pos[1] != 94.).then_some(0.)
            }
            LightningAction::Combust(_, _) => {
                zap_calls.lock().unwrap().push("combust");
                Some(3.)
            }
            _ => Some(0.),
        })),
        conversion_events: Some(Arc::new(move |event| {
            assert_eq!(event.reason, ConversionReason::Lightning);
            assert_eq!(event.stage, ConversionStage::Transform);
            assert_eq!(event.original.kind, "minecraft:villager");
            assert_eq!(event.converted.kind, "minecraft:witch");
            transform_calls.lock().unwrap().push("transform");
            event.original.pose.pos[1] != 114.
        })),
        creature_spawn_events: Some(Arc::new(move |event| {
            assert_eq!(event.reason, CreatureSpawnReason::Lightning);
            assert_eq!(event.kind, "minecraft:witch");
            spawn_calls.lock().unwrap().push("spawn");
            event.pose.pos[1] != 134.
        })),
        ..PlaySettings::default()
    };
    let root = tempfile::tempdir()?;
    let (world, executor, _) = super::live_loot_tests::world(root.path(), &[], settings)?;
    let (view, _) = world.watch(CENTER)?;
    let poi = [41, 92, 40];
    let registry = world.registry.as_ref().unwrap();
    let composter = registry
        .block_state(registry.default_block_state("minecraft:composter").unwrap())
        .unwrap()
        .pairs()
        .fold(
            crate::chunk::BlockState::new("minecraft:composter"),
            |state, (key, value)| state.with_property(key, value),
        );
    world.set_block(&view, poi, composter)?;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        for (y, stages, outcome) in [
            (94., &["zap", "combust"][..], Some(Kind::Villager)),
            (
                114.,
                &["zap", "transform", "combust"][..],
                Some(Kind::Villager),
            ),
            (134., &["zap", "transform", "spawn"][..], None),
            (154., &["zap", "transform", "spawn"][..], Some(Kind::Witch)),
        ] {
            let pose = EntityPose {
                pos: [40.5, y, 40.5],
                ..Default::default()
            };
            let mut mob = sim.spawn_at(Kind::Villager, pose, false)?;
            let health = mob.health;
            mob.villager.job = Some(poi);
            mob.villager.profession = "minecraft:farmer";
            chunks.get_mut(&CENTER).unwrap().village_claims = vec![Claim {
                pos: poi,
                kind: crate::auxiliary::PoiType::get("minecraft:farmer").unwrap(),
                count: 1,
            }];
            mob.fire_ticks = -1;
            sim.state.lock().unwrap().insert(mob);
            sim.lightning_contacts(
                chunks,
                ground.get().unwrap(),
                None,
                (sim.allocate()?, [4; 16], pose),
            )?;
            assert_eq!(chunks[&CENTER].village_claims.len(), usize::from(y == 94.));
            assert_eq!(&*calls.lock().unwrap(), stages);
            calls.lock().unwrap().clear();
            let state = sim.state.lock().unwrap();
            let mob = state
                .by_chunk
                .get(&CENTER)
                .into_iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.pose == pose);
            assert_eq!(mob.map(|mob| mob.kind), outcome);
            if let Some(mob) = mob {
                if mob.kind == Kind::Villager {
                    assert_eq!(mob.health, health - 5.);
                    assert_eq!(mob.fire_ticks, 60);
                    assert_eq!(mob.villager.job.is_some(), y == 94.);
                } else {
                    assert!(mob.persistent);
                }
            }
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn lightning_hurts_vehicles_and_primes_crystals_with_independent_vetoes() -> io::Result<()> {
    use crate::play::{CENTER, LightningVehicleAction};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let prime_count = Arc::new(AtomicUsize::new(0));
    let primes = prime_count.clone();
    let combust_count = Arc::new(AtomicUsize::new(0));
    let combusts = combust_count.clone();
    let settings = PlaySettings {
        lightning_events: Some(Arc::new(move |event| match event.action {
            LightningAction::Vehicle {
                vehicle, action, ..
            } => match action {
                LightningVehicleAction::Combust => Some(2.),
                LightningVehicleAction::Damage(amount) => {
                    assert_eq!(amount, 5.);
                    assert_ne!(vehicle.uuid, [9; 16]);
                    (vehicle.uuid != [2; 16]).then_some(amount)
                }
                LightningVehicleAction::Destroy(amount) => {
                    assert_eq!(amount, 50.);
                    (vehicle.uuid != [3; 16]).then_some(0.)
                }
            },
            LightningAction::Crystal {
                uuid,
                damage: Some(damage),
                ..
            } => {
                assert_eq!(damage, 5.);
                (uuid != [5; 16]).then_some(0.)
            }
            LightningAction::Crystal {
                uuid, damage: None, ..
            } => {
                assert_eq!(uuid, [4; 16]);
                combusts.fetch_add(1, Ordering::Relaxed);
                Some(2.)
            }
            _ => Some(0.),
        })),
        crystal_prime_events: Some(Arc::new(move |event| {
            primes.fetch_add(1, Ordering::Relaxed);
            (event.uuid != [6; 16]).then_some((6., false))
        })),
        ..PlaySettings::default()
    };
    let root = tempfile::tempdir()?;
    let (world, executor, _) = super::live_loot_tests::world(root.path(), &[], settings)?;
    let (_view, _) = world.watch(CENTER)?;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let pose = |x, y| EntityPose {
            pos: [x, y, 40.5],
            ..Default::default()
        };
        let boat_pos = pose(40.5, 94.);
        let boats = [
            (1, boat_pos, "minecraft:oak_boat"),
            (2, boat_pos, "minecraft:oak_boat"),
            (3, boat_pos, "minecraft:minecart"),
            (8, pose(46.5, 94.), "minecraft:oak_boat"),
            (9, boat_pos, "minecraft:oak_boat"),
        ];
        for (tag, pose, kind) in boats {
            let mut boat = Boat::new(sim.allocate()?, [tag; 16], kind, pose);
            boat.fire_ticks = -1;
            boat.invulnerable = tag == 9;
            sim.boats
                .lock()
                .unwrap()
                .entry(CENTER)
                .or_default()
                .push(boat);
        }
        sim.lightning_contacts(
            chunks,
            ground.get().unwrap(),
            None,
            (sim.allocate()?, [0; 16], boat_pos),
        )?;
        {
            let all = sim.boats.lock().unwrap();
            let boats = &all[&CENTER];
            assert_eq!(boats.len(), 4);
            for (tag, damage, fire) in [(2, 0., 40), (3, 40., 40), (8, 0., -1), (9, 0., 40)] {
                let boat = boats.iter().find(|boat| boat.uuid == [tag; 16]).unwrap();
                assert_eq!((boat.damage, boat.fire_ticks), (damage, fire));
            }
        }

        for tag in 4..=7u8 {
            let strike = pose(40.5, 114. + f64::from(tag - 4) * 20.);
            // The center is outside the strike. The crystal's AABB overlaps it.
            let crystal = Crystal {
                id: sim.allocate()?,
                uuid: [tag; 16],
                pose: pose(44., strike.pos[1]),
                showing_base: false,
                beam: None,
                invulnerable: tag == 7,
                fire_ticks: if tag == 4 { -1 } else { 0 },
            };
            sim.placed_crystals.lock().unwrap().publish(crystal);
            let mut cow = sim.spawn_at(Kind::Cow, pose(46., strike.pos[1]), false)?;
            cow.no_ai = true;
            let cow_id = cow.id;
            sim.state.lock().unwrap().insert(cow);
            sim.lightning_contacts(
                chunks,
                ground.get().unwrap(),
                None,
                (sim.allocate()?, [0; 16], strike),
            )?;
            assert_eq!(
                sim.all_crystals().iter().any(|c| c.id == crystal.id),
                tag != 4
            );
            let state = sim.state.lock().unwrap();
            let cow = state
                .by_chunk
                .get(&CENTER)
                .into_iter()
                .flat_map(|mobs| mobs.iter())
                .find(|mob| mob.id == cow_id);
            assert_eq!(cow.is_none_or(|cow| cow.health < 10.), tag == 4);
        }
        assert_eq!(prime_count.load(Ordering::Relaxed), 2);
        assert_eq!(combust_count.load(Ordering::Relaxed), 1);
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn pig_lightning_conversion_keeps_custom_name_and_visibility() -> io::Result<()> {
    let mut pig = Mob::new(1, Kind::Pig, EntityPose::default(), false)?;
    pig.custom_name = Some("Thunder".into());
    pig.name_visible = true;
    let mut piglin = Mob::new(2, Kind::ZombifiedPiglin, pig.pose, true)?;
    transfer_lightning_conversion(&pig, &mut piglin);
    assert_eq!(piglin.custom_name, pig.custom_name);
    assert!(piglin.name_visible);
    Ok(())
}

#[test]
fn live_lightning_credits_channeler_and_nearby_bystanders() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let (world, executor, roster) =
        super::live_loot_tests::world(root.path(), &[], PlaySettings::default())?;
    let (_view, _) = world.watch(CENTER)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                id: [19; 16],
                name: "ChannelingTest".into(),
                properties: vec![],
            },
        )?
        .unwrap();
    slot.move_to(CENTER)?;
    let observer = [40.5, 100., 40.5];
    slot.stage(
        roster::Pose {
            pos: observer,
            ..Default::default()
        },
        Default::default(),
        crate::properties::GameMode::Creative,
        Default::default(),
    );
    slot.set_mob_active(true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while slot
        .tracked_pose(slot.id)
        .is_none_or(|(pose, _)| pose.pos != observer)
    {
        assert!(
            std::time::Instant::now() < deadline,
            "player pose publication timed out"
        );
        world.call(CENTER, |_| ())?;
    }
    let player = (slot.id, slot.profile_id);
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = ground.get().unwrap();
        let strike = [40.5, 88., 40.5];
        for (kind, pos) in [(Kind::Villager, strike), (Kind::Cow, [45.5, 88., 40.5])] {
            let mob = sim.spawn_at(
                kind,
                EntityPose {
                    pos,
                    ..Default::default()
                },
                false,
            )?;
            sim.state.lock().unwrap().insert(mob);
        }
        let id = sim.publish_lightning_with_cause(
            chunks,
            strike,
            LightningAction::Command,
            false,
            Some(player),
        )?;
        {
            let bolts = sim.lightning.lock().unwrap();
            let mut fields = bolts.get(&id).unwrap().fields.lock().unwrap();
            fields.life = 1;
            fields.flashes = 0;
        }
        sim.tick_lightning(chunks, &live, ground, None)?;
        sim.tick_lightning(chunks, &live, ground, None)?;
        Ok(())
    })??;
    let events = slot.take_gameplay_criteria();
    let [
        (_, OwnerEvent::ChanneledLightning { victims }),
        (
            _,
            OwnerEvent::LightningStrike {
                fires, bystanders, ..
            },
        ),
    ] = events.as_slice()
    else {
        panic!("expected channeling and lightning-strike credit");
    };
    assert!(
        victims.iter().any(
            |victim| matches!(victim, CriterionEntity::Mob(mob) if mob.kind == Kind::Villager)
        )
    );
    assert!(
        bystanders
            .iter()
            .any(|actor| matches!(actor, CriterionEntity::Mob(mob) if mob.kind == Kind::Cow))
    );
    assert_eq!(*fires, 0);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
