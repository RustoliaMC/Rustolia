//! Entity interactions are serialized with movement and damage on the target's
//! owner. A second player never shears the same coat or spends dye on it.
use super::*;
use crate::player_data::Item;
use crate::protocol::{Packet, sound};
use crate::random::RandomSource;

mod horse;
mod horse_care;
mod love;
mod mooshroom;
mod offspring;
mod wolf;
pub(in crate::play) use wolf::PetReply;
pub(super) mod ride;

#[derive(Clone, Copy)]
pub(in crate::play) enum AnimalAction {
    Milk,
    Bowl,
    Wax,
    Scrape,
    Brush,
    Ignite(bool),
    Saddle,
    Shear(bool),
    Dye(u8),
    Feed,
    RepairGolem,
    Barter,
    ToggleAgeLock,
    SpawnEgg(Kind),
}

pub(in crate::play) struct AnimalUse<'a> {
    pub entity: i32,
    pub eye: [f64; 3],
    pub reach: f64,
    pub action: AnimalAction,
    pub actor: &'a roster::Slot,
    pub origin: [f64; 3],
    pub offhand: bool,
    pub stack: &'a Item,
}

pub(super) enum Shearer<'a> {
    Player(i32, u32),
    Dispenser([i32; 3], &'a dyn Fn() -> bool),
}

impl Simulation {
    pub(super) fn sheep_wool<'a>(
        chunks: &Chunks,
        mob: &Mob,
        owner: &'a Arc<TickWorld>,
    ) -> crate::play::SheepWool<'a> {
        crate::play::SheepWool {
            id: mob.id,
            mob: mob.contact_actor(),
            color: mob.wool_color,
            sheared: mob.sheared,
            baby: mob.baby(),
            chunk: chunks[&mob.pose.chunk()].chunk.read().unwrap().clone(),
            owner,
        }
    }

    pub(super) fn regain(&self, chunks: &Chunks, mob: &mut Mob, amount: f64, reason: &'static str) {
        let mut amount = amount;
        if let Some(hook) = &self.regain_events {
            let key = mob.pose.chunk();
            let Some(owner) = self.owner.upgrade().filter(|owner| owner.owns(key)) else {
                return;
            };
            let Some(cell) = chunks.get(&key) else { return };
            let chunk = cell.chunk.read().unwrap().clone();
            let Some(value) = hook(events::MobRegainEvent {
                entity: mob.id,
                mob: events::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                amount,
                reason,
                player_created: mob.kind == Kind::IronGolem && mob.golem.player_created,
                chunk,
                owner,
            }) else {
                return;
            };
            if !value.is_finite() {
                return;
            }
            amount = value;
        }
        mob.health = ((f64::from(mob.health) + amount) as f32).clamp(0., mob.max_health());
    }

    // SpawnEggItem.spawnOffspringFromSpawnEgg calls getBreedOffspring
    // with the same mob as both parents. No breeding cooldown, hearts,
    // experience, finalizeSpawn, random yaw or ambient sound.
    fn egg_offspring(&self, parent: &mut Mob, chunk: &ChunkData) -> io::Result<Mob> {
        let mut rng = parent.brain.rng();
        let child = self.offspring(parent, parent, chunk, &mut rng)?;
        parent.brain.random = rng.state().seed;
        Ok(child)
    }

    pub(super) fn interaction_sound(&self, cue: &str, origin: [f64; 3], except: Option<i32>) {
        let Some(id) = self.registry.id("minecraft:sound_event", cue) else {
            return;
        };
        let seed = self.sound_seed.lock().unwrap().next_long();
        self.players.broadcast_except(
            origin,
            16.,
            Packet {
                id: sound::SOUND,
                payload: sound::packet(id, 7, origin, 1., 1., seed),
            },
            except,
        );
    }

    pub(super) fn ready_to_shear(mob: &Mob) -> bool {
        mob.health > 0.
            && match mob.kind {
                Kind::Sheep | Kind::Mooshroom => !mob.sheared && !mob.baby(),
                Kind::Bogged | Kind::SnowGolem => !mob.sheared,
                Kind::CopperGolem => mob.saddle.is_some(),
                Kind::SulfurCube => !mob.baby() && !mob.sulfur_primed() && mob.mouth.is_some(),
                _ => false,
            }
    }

    pub(super) fn shear(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mob: &mut Mob,
        shearer: Shearer<'_>,
        tool: Item,
    ) -> io::Result<Option<Vec<crate::drops::GroundItem>>> {
        let mut pos = mob.pose.pos;
        let (stacks, cue) = if mob.kind == Kind::CopperGolem {
            pos[1] += 1.5;
            (
                mob.saddle.iter().cloned().collect(),
                "minecraft:entity.copper_golem.shear",
            )
        } else if mob.kind == Kind::SulfurCube {
            pos[1] += mob.dimensions()[1];
            (
                mob.mouth.as_deref().cloned().into_iter().collect(),
                "minecraft:entity.sulfur_cube.eject",
            )
        } else if mob.kind == Kind::Bogged {
            // Bogged.spawnShearedMushrooms drops both rolls at head height.
            let mut random = reward_random()?;
            let mut drops = Vec::with_capacity(2);
            for _ in 0..2 {
                let mushroom = if random.next_bounded(2) == 0 {
                    "minecraft:brown_mushroom"
                } else {
                    "minecraft:red_mushroom"
                };
                drops.push(Item::new(mushroom, 1)?);
            }
            pos[1] += mob.dimensions()[1];
            (drops, "minecraft:entity.bogged.shear")
        } else if mob.kind == Kind::SnowGolem {
            pos[1] = mob.eyes()[1];
            (
                self.reward(
                    chunks,
                    "minecraft:shearing/snow_golem",
                    LiveReward::Shearing(mob, &tool),
                )?,
                "minecraft:entity.snow_golem.shear",
            )
        } else if mob.kind == Kind::Mooshroom {
            pos[1] += mob.dimensions()[1];
            (
                self.reward(
                    chunks,
                    "minecraft:shearing/mooshroom",
                    LiveReward::Shearing(mob, &tool),
                )?,
                "minecraft:entity.mooshroom.shear",
            )
        } else {
            pos[1] += 1.;
            (
                self.reward(
                    chunks,
                    "minecraft:shearing/sheep",
                    LiveReward::Shearing(mob, &tool),
                )?,
                "minecraft:entity.sheep.shear",
            )
        };
        let stacks = if let Some(hook) = &self.shear_entity_events {
            let key = mob.pose.chunk();
            let Some(owner) = self.owner.upgrade().filter(|owner| owner.owns(key)) else {
                return Ok(None);
            };
            let chunk = chunks[&key].chunk.read().unwrap().clone();
            let (player, hand, dispenser) = match shearer {
                Shearer::Player(id, hand) => (id, hand, None),
                Shearer::Dispenser(pos, _) => (-1, 0, Some((pos, self.registry.clone()))),
            };
            let Some(approved) = hook(events::ShearEntityEvent {
                dispenser,
                player,
                hand,
                tool,
                entity: mob.id,
                mob: events::HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                },
                wool_color: if mob.kind == Kind::Sheep {
                    mob.wool_color
                } else {
                    0
                },
                drops: stacks,
                chunk,
                owner,
            }) else {
                return Ok(None);
            };
            if approved
                .iter()
                .any(|item| crate::drops::stack_limit(item, &self.registry).is_err())
            {
                return Ok(None);
            }
            approved
        } else {
            stacks
        };
        let mut drops = ground.prepare(chunks, ground::Source::Mob(pos), stacks)?;
        if matches!(shearer, Shearer::Player(..)) {
            self.interaction_sound(cue, mob.pose.pos, None);
        }
        drops.retain(|item| self.carrier_event(chunks, mob, item, true, 0));
        if let Shearer::Dispenser(_, current) = shearer {
            if !current() {
                return Ok(None);
            }
            self.sound_at(
                cue,
                4,
                mob.pose.pos,
                1.,
                1.,
                self.sound_seed.lock().unwrap().next_long(),
            );
        }
        if mob.kind == Kind::Sheep {
            let mut rng = mob.brain.rng();
            for item in &mut drops {
                item.scatter_wool(&mut rng);
            }
            mob.brain.random = rng.state().seed;
        }
        if mob.kind == Kind::CopperGolem {
            mob.saddle = None;
            mob.saddle_drop = false;
        } else if mob.kind == Kind::SulfurCube {
            let rules = super::sulfur::CubeItems::load(&self.registry)?;
            mob.mouth = None;
            mob.sulfur_cube.as_mut().unwrap().pickup_timer = 100;
            rules.refresh(&self.registry, mob);
        } else if mob.kind == Kind::Mooshroom {
            mob.kind = Kind::Cow;
            if let Some(extra) = &mut mob.extra_nbt {
                let extra = Arc::make_mut(extra);
                extra.remove("stew_effects");
                extra.remove("Paper.SpawnReason");
            }
        } else {
            mob.sheared = true;
        }
        Ok(Some(drops))
    }
}

impl World {
    pub(in crate::play) fn persist_zombie_horse(
        &self,
        view: &View,
        entity: i32,
        eye: [f64; 3],
        reach: f64,
    ) -> io::Result<()> {
        let simulation = self.mobs.clone();
        let center = view.center;
        self.call(center, move |chunks| {
            if let Some(sim) = simulation.get()
                && let Some((pos, index, mob)) = sim.target(chunks, center, entity, eye, reach)
                && matches!(mob.kind, Kind::ZombieHorse | Kind::CamelHusk)
                && !mob.persistent
                && sim.gameplay_editable(&chunks[&pos])
            {
                let mut state = sim.state.lock().unwrap();
                if let Some(group) = state.by_chunk.get_mut(&pos) {
                    Arc::make_mut(group)[index].persistent = true;
                }
            }
        })
    }

    pub(in crate::play) fn mount_animal(
        &self,
        view: &View,
        seat: &Arc<crate::mobs::Seat>,
        eye: [f64; 3],
        reach: f64,
        hand: Option<&Item>,
    ) -> io::Result<Option<crate::mobs::Mount>> {
        let events = ride::Hook::new(self, seat);
        let player = seat.player;
        let simulation = self.mobs.clone();
        let center = view.center;
        let entity = seat.entity;
        let rider = Arc::downgrade(seat);
        let item = hand.map(|stack| stack.id.clone());
        self.call(center, move |chunks| {
            let sim = simulation.get()?;
            let (pos, index, mut mob) = sim.target(chunks, center, entity, eye, reach)?;
            mob.promote_rider();
            let rear = mob.passenger().is_some();
            if !sim.gameplay_editable(&chunks[&pos])
                || (mob.kind == Kind::SkeletonHorse && !mob.horse.tamed)
                || !(mob.kind.horse_family()
                    || (mob.kind.nautilus() && mob.horse.tamed)
                    || (mob.kind == Kind::HappyGhast && mob.horse.armor.is_some())
                    || matches!(mob.kind, Kind::Strider | Kind::Pig) && mob.saddle.is_some())
                || (rear
                    && match mob.kind {
                        Kind::Camel | Kind::CamelHusk => mob.camel.rear.strong_count() > 0,
                        Kind::HappyGhast => mob.ghast_seats().count() >= 4,
                        _ => true,
                    })
                || mob.brain.mob_mount.is_some()
                || mob.mob_passenger().is_some()
                || mob.brain.cart.is_some()
                || mob.kind != Kind::HappyGhast
                    && item.as_ref().is_some_and(|id| {
                        if mob.kind.nautilus() {
                            mob.nautilus_food(id)
                        } else {
                            mob.kind.is_food(id)
                        }
                    })
            {
                return None;
            }
            if mob.kind.horse_family() && !mob.horse.tamed && item.is_some() {
                sim.make_mad(&mut mob);
                let mut state = sim.state.lock().unwrap();
                Arc::make_mut(state.by_chunk.get_mut(&pos)?)[index] = mob;
                return Some(crate::mobs::Mount::Veto);
            }
            if mob.baby() {
                return None;
            }
            if mob.kind == Kind::TraderLlama && sim.trader_guarded(&mob) {
                return Some(crate::mobs::Mount::Veto);
            }
            if let Some(hook) = events
                && !hook.fire(chunks, &mob, true, true)
            {
                return Some(crate::mobs::Mount::Veto);
            }
            let mount = crate::mobs::Mount::Attached(mob.kind, mob.pose);
            if (mob.kind.horse_family() || mob.kind.nautilus()) && !rear {
                mob.horse.eating = false;
                mob.horse.eat_ticks = 0;
                mob.horse.standing = false;
                mob.horse.stand_ticks = 0;
                mob.horse.jump_pending = 0.;
                mob.brain.path.clear();
                mob.brain.target = None;
            }
            if mob.kind == Kind::HappyGhast {
                if !mob.board_ghast(rider) {
                    return None;
                }
                if !rear && !mob.silent {
                    sim.interaction_sound(
                        "minecraft:entity.happy_ghast.harness_goggles_down",
                        mob.pose.pos,
                        None,
                    );
                }
            } else if rear {
                mob.camel.rear = rider;
            } else {
                mob.brain.rider = rider;
            }
            let mut state = sim.state.lock().unwrap();
            let at = mob.pose.pos;
            Arc::make_mut(state.by_chunk.get_mut(&pos)?)[index] = mob;
            drop(state);
            sim.vehicle_event(chunks, at, "minecraft:entity_mount", player);
            Some(mount)
        })
    }

    pub(in crate::play) fn boost_animal(
        &self,
        view: &View,
        seat: &Arc<crate::mobs::Seat>,
        origin: [f64; 3],
    ) -> io::Result<bool> {
        let simulation = self.mobs.clone();
        let center = view.center;
        let rider = Arc::downgrade(seat);
        let entity = seat.entity;
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return false;
            };
            let Some((pos, index, mut mob)) = sim.target(chunks, center, entity, origin, 6.) else {
                return false;
            };
            if !mob.brain.rider.ptr_eq(&rider) || mob.passenger().is_none() || !mob.boost() {
                return false;
            }
            let mut state = sim.state.lock().unwrap();
            Arc::make_mut(state.by_chunk.get_mut(&pos).unwrap())[index] = mob;
            true
        })
    }

    pub(in crate::play) fn use_animal(
        &self,
        view: &View,
        request: AnimalUse<'_>,
    ) -> io::Result<Option<(BucketReply, bool)>> {
        let read_only_copy = self.copied() && !self.in_place_java();
        let egg_name = if let AnimalAction::SpawnEgg(kind) = request.action {
            if read_only_copy
                || !kind.farm_animal()
                || request.stack.id.strip_suffix("_spawn_egg") != Some(kind.id())
            {
                return Ok(None);
            }
            let Ok(name) = request.stack.spawn_egg_name() else {
                return Ok(None);
            };
            name
        } else {
            None
        };
        if matches!(request.action, AnimalAction::Saddle)
            && (read_only_copy
                || request.stack.id != "minecraft:saddle"
                || request.stack.count != 1
                || request.stack.has_components())
        {
            return Ok(None);
        }
        let center = view.center;
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        let actor_id = request.actor.id;
        let actor = Some(actor_id);
        let shears = matches!(request.action, AnimalAction::Shear(_))
            .then(|| (request.actor.id, request.stack.clone()));
        let uuid = request.actor.profile_id;
        if matches!(request.action, AnimalAction::RepairGolem)
            && (read_only_copy
                || request.stack.id != "minecraft:iron_ingot"
                || request.stack.count == 0)
        {
            return Ok(None);
        }
        let barter = matches!(request.action, AnimalAction::Barter)
            .then(|| request.stack.clone())
            .filter(|s| !read_only_copy && s.count > 0 && s.id == "minecraft:gold_ingot");
        if matches!(request.action, AnimalAction::Brush)
            && (read_only_copy || request.stack.id != "minecraft:brush" || request.stack.count != 1)
        {
            return Ok(None);
        }
        let brush = matches!(request.action, AnimalAction::Brush).then(|| request.stack.clone());
        if request.stack.count == 0 {
            return Ok(None);
        }
        if matches!(request.action, AnimalAction::ToggleAgeLock)
            && request.stack.id != "minecraft:golden_dandelion"
        {
            return Ok(None);
        }
        let age_lock_item =
            matches!(request.action, AnimalAction::ToggleAgeLock).then(|| request.stack.clone());
        let owner = self.live.clone();
        let flower = matches!(
            request.action,
            AnimalAction::Feed | AnimalAction::ToggleAgeLock
        )
        .then(|| crate::entity_animals_variants::cow::flower_effect(&request.stack.id))
        .flatten();
        let tool = match request.action {
            AnimalAction::Wax if request.stack.id == "minecraft:honeycomb" => true,
            AnimalAction::Scrape if request.stack.count == 1 => {
                simulation.get().is_some_and(|sim| {
                    sim.registry
                        .id("minecraft:item", &request.stack.id)
                        .is_some_and(|id| sim.axes.contains(&id))
                })
            }
            AnimalAction::Bowl if request.stack.id != "minecraft:bowl" => return Ok(None),
            AnimalAction::Milk if request.stack.id != "minecraft:bucket" => return Ok(None),
            _ => false,
        };
        let food = matches!(request.action, AnimalAction::Feed).then(|| request.stack.id.clone());
        // The structure locator may inspect ungenerated terrain. Run the
        // search on the connection and check reach again on the owner.
        let treasure = if food.as_deref().is_some_and(|id| Kind::Dolphin.is_food(id)) {
            self.dolphin_treasure(center, request.entity, request.eye, request.reach)?
        } else {
            None
        };
        let love = love::Hook::capture(self, &request);
        // Only plugin callbacks need a snapshot of the player's hand.
        let bucket = self
            .bucket_events
            .as_ref()
            .filter(|_| matches!(request.action, AnimalAction::Milk))
            .map(|handler| {
                (
                    handler.clone(),
                    self.live.clone(),
                    request.actor.name.clone(),
                    request.stack.clone(),
                )
            });
        let protection = self.spawn_protection.clone();
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return Ok(None);
            };
            let Some((pos, index, mut mob)) =
                sim.target(chunks, center, request.entity, request.eye, request.reach)
            else {
                return Ok(None);
            };
            let editable = sim.gameplay_editable(&chunks[&pos]);
            let mut guard = None;
            let mut predicted = true;
            let mut result = BucketReply::Allow;
            let mut child = None;
            if mob.in_shell()
                && !matches!(
                    request.action,
                    AnimalAction::Brush | AnimalAction::SpawnEgg(_)
                )
            {
                return Ok(None);
            }
            match (mob.kind, request.action) {
                (Kind::CopperGolem, AnimalAction::Wax | AnimalAction::Scrape)
                    if tool && editable =>
                {
                    let Some(event) =
                        copper::treat(&mut mob, matches!(request.action, AnimalAction::Wax))
                    else {
                        return Ok(None);
                    };
                    chunks[&pos]
                        .effects
                        .level_event(mob.pose.pos.map(|v| v.floor() as i32), event);
                    if event == 3003 {
                        sim.play_sound("minecraft:item.honeycomb.wax_on", 4, mob.pose.pos, 1., 1.);
                    } else {
                        sim.play_sound("minecraft:item.axe.scrape", 6, mob.pose.pos, 1., 1.);
                    }
                    predicted = false;
                }
                (Kind::Mooshroom, AnimalAction::Bowl) if !mob.baby() && editable => {
                    let (item, cue) = mooshroom::milk_bowl(&mut mob)?;
                    sim.play_sound(cue, 6, mob.pose.pos, 1., 1.);
                    result = BucketReply::Replace(Some(item));
                }
                (Kind::Mooshroom, _)
                    if !mob.baby()
                        && editable
                        && flower.is_some()
                        && mob.mooshroom_variant
                            == crate::entity_animals_variants::cow::MushroomVariant::Brown =>
                {
                    if !mooshroom::feed(sim, &mut mob, flower.unwrap())? {
                        return Ok(None);
                    }
                }
                (Kind::Armadillo, AnimalAction::Brush) if !mob.baby() && editable => {
                    let ground = ground
                        .get()
                        .ok_or_else(|| invalid("missing ground store"))?;
                    // EntityDropItemEvent may suppress the scute. The brush
                    // use, sound and durability loss still succeed.
                    let tool = brush.as_ref().expect("brush interaction has a tool");
                    let player = sim.players.loot_player(uuid).unwrap_or_else(|| {
                        let mut equipment = std::array::from_fn(|_| None);
                        equipment[usize::from(request.offhand)] = Some(tool.clone());
                        crate::mobs::LootPlayer {
                            id: actor_id,
                            pos: request.origin,
                            equipment,
                            luck: 0.,
                        }
                    });
                    let stacks = sim.reward(
                        chunks,
                        "minecraft:brush/armadillo",
                        LiveReward::Brush {
                            mob: &mob,
                            tool,
                            player: Some(&player),
                        },
                    )?;
                    let mut drops =
                        ground.prepare(chunks, ground::Source::Mob(mob.pose.pos), stacks)?;
                    drops.retain(|item| sim.carrier_event(chunks, &mob, item, true, 0));
                    guard = Some(sim.rewards.read().unwrap());
                    ground.publish(drops);
                    if !mob.silent {
                        sim.play_sound("minecraft:entity.armadillo.brush", 6, mob.pose.pos, 1., 1.);
                    }
                }
                (Kind::Piglin, AnimalAction::Barter) if editable => {
                    let Some(stack) = barter else { return Ok(None) };
                    if !mob.admire_ingot(stack) {
                        return Ok(None);
                    }
                }
                // Mob checks the egg before normal interactions. As this
                // targets an entity, sneaking and block protection do not
                // affect it. Both adults and young animals can be targeted.
                (kind, AnimalAction::SpawnEgg(egg))
                    if kind == egg && !matches!(kind, Kind::Frog | Kind::CamelHusk) && editable =>
                {
                    let chunk = chunks[&pos].chunk.read().unwrap().clone();
                    let mut baby = match sim.egg_offspring(&mut mob, &chunk) {
                        Ok(baby) => baby,
                        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                            return Ok(None);
                        }
                        Err(error) => return Err(error),
                    };
                    if egg_name.is_some() {
                        baby.apply_custom_name(egg_name);
                    }
                    baby.spawn_origin = Some(crate::mobs::SpawnOrigin::SpawnerEgg);
                    // Unlike EntityType.spawn, spawnOffspringFromSpawnEgg
                    // consumes the egg even when insertion was vetoed.
                    if sim.approve_creature(&baby, events::CreatureSpawnReason::SpawnerEgg, || {
                        chunks[&pos].chunk.read().unwrap().clone()
                    }) {
                        child = Some(baby);
                    }
                    predicted = false;
                }
                // AgeableMob.mobInteract returns SUCCESS, predicting the swing.
                // None of the supported farm species is tagged cannot_be_age_locked.
                (_, AnimalAction::ToggleAgeLock) => {
                    if !mob.can_toggle_age_lock() {
                        return Ok(None);
                    }
                    if let (Some(hook), Some(item)) = (&sim.age_lock, &age_lock_item) {
                        let chunk = chunks[&pos].chunk.read().unwrap().clone();
                        let event = crate::play::AgeLock {
                            player: actor_id,
                            entity: mob.id,
                            mob: mob.contact_actor(),
                            age: mob.age,
                            proposed: !mob.age_locked,
                            offhand: request.offhand,
                            item,
                            owner: &owner,
                            chunk,
                        };
                        if !hook(event) {
                            return Ok(Some((BucketReply::Cancel, false)));
                        }
                    }
                    let locked = mob.toggle_age_lock().expect("age lock eligibility checked");
                    let sound = if locked {
                        "minecraft:item.golden_dandelion.use"
                    } else {
                        "minecraft:item.golden_dandelion.unuse"
                    };
                    // Level.playSound(null, blockPosition(), ..., PLAYERS)
                    // includes the user and uses the center of the block.
                    sim.interaction_sound(sound, mob.pose.pos.map(|n| n.floor() + 0.5), None);
                }
                // Bee.mobInteract consumes the two harmful flowers without
                // entering love mode, including on a baby.
                (Kind::Bee, AnimalAction::Feed)
                    if matches!(
                        food.as_deref(),
                        Some("minecraft:open_eyeblossom" | "minecraft:wither_rose")
                    ) =>
                {
                    use crate::effects::{Details, Kind as Effect};
                    let (kind, duration) = if food.as_deref() == Some("minecraft:wither_rose") {
                        (Effect::Wither, 40)
                    } else {
                        (Effect::Poison, 25)
                    };
                    mob.effects.give(
                        kind,
                        Details {
                            duration,
                            amplifier: 0,
                            ambient: false,
                            visible: true,
                            icon: true,
                        },
                    )?;
                }
                // Mounted horses fall through to Animal.mobInteract.
                (kind, AnimalAction::Feed)
                    if kind.horse_family()
                        && (kind != Kind::SkeletonHorse || mob.horse.tamed)
                        && (kind.camel() || mob.passenger().is_none()) =>
                {
                    predicted = false;
                    if !food
                        .as_deref()
                        .is_some_and(|id| sim.feed_horse(chunks, &mut mob, id, love, uuid))
                    {
                        return Ok(None);
                    }
                }
                (kind, AnimalAction::Feed) if kind.nautilus() => {
                    if !food.as_deref().is_some_and(|id| mob.nautilus_food(id)) {
                        return Ok(None);
                    }
                    if !mob.baby() && !mob.horse.tamed {
                        predicted = false;
                        sim.try_tame_pet(chunks, &mut mob, uuid);
                    } else if !mob.baby() && mob.health < mob.max_health() {
                        sim.regain(chunks, &mut mob, 2., "EATING");
                    } else {
                        predicted = mob.baby();
                        if !love::feed(love, chunks, &mut mob, uuid) {
                            return Ok(None);
                        }
                    }
                    sim.voice(&mut mob, "eat");
                }
                (Kind::Dolphin, AnimalAction::Feed)
                    if food.as_deref().is_some_and(|id| mob.kind.is_food(id)) =>
                {
                    predicted = true;
                    sim.play_sound("minecraft:entity.dolphin.eat", 6, mob.pose.pos, 1., 1.);
                    if mob.baby() && !mob.age_locked {
                        let seconds = ((mob.age.wrapping_neg() / 20) as f32 * 0.1) as i32;
                        mob.age_up(seconds, true);
                    } else {
                        let dolphin = mob.dolphin.as_mut().unwrap();
                        if !dolphin.got_fish {
                            dolphin.got_fish = true;
                            dolphin.treasure = treasure;
                            if treasure.is_some() {
                                dolphin.treasure_sequence =
                                    dolphin.treasure_sequence.wrapping_add(1);
                            }
                        }
                    }
                }
                (Kind::Tadpole, AnimalAction::Feed)
                    if !mob.age_locked
                        && food.as_deref().is_some_and(|id| mob.kind.is_food(id)) =>
                {
                    predicted = true;
                    let left = (24_000 - mob.age) / 20;
                    mob.age += ((left as f32 * 0.1) as i32) * 20;
                }
                (_, AnimalAction::Feed)
                    if food.as_deref().is_some_and(|id| mob.kind.is_food(id)) =>
                {
                    // Adult feeding returns SUCCESS_SERVER and queues event 18.
                    // A baby predicts its swing locally, even on its last feed.
                    predicted = mob.baby();
                    if !love::feed(love, chunks, &mut mob, uuid) {
                        return Ok(None);
                    }
                    if let Some(goat) = &mob.goat {
                        let pitch = crate::play::world::farming::precipitation::with_level_random(
                            |random| Ok(0.8 + (1.2 - 0.8) * random.next_float()),
                        )?;
                        let sound = if goat.screaming {
                            "minecraft:entity.goat.screaming.eat"
                        } else {
                            "minecraft:entity.goat.eat"
                        };
                        sim.play_sound(sound, 6, mob.pose.pos, 1., pitch);
                    } else if matches!(
                        mob.kind,
                        Kind::Pig | Kind::Strider | Kind::Hoglin | Kind::Armadillo
                    ) {
                        sim.voice(&mut mob, "eat");
                    } else if mob.kind == Kind::Frog {
                        sim.play_sound("minecraft:entity.frog.eat", 6, mob.pose.pos, 2., 1.);
                    }
                }
                (Kind::Creeper, AnimalAction::Ignite(charge)) if editable => {
                    // Creeper.mobInteract succeeds (including tool use) even
                    // if CreeperIgniteEvent leaves the flag unchanged.
                    sim.ignite_creeper(chunks, &mut mob, actor_id, charge)?;
                }
                (Kind::IronGolem, AnimalAction::RepairGolem) if editable => {
                    // IronGolem.mobInteract calls heal even at full health, and
                    // only consumes the ingot when the final health differs.
                    let before = mob.health;
                    sim.regain(chunks, &mut mob, 25., "CUSTOM");
                    if mob.health == before {
                        return Ok(None);
                    }
                    let mut random = mob.brain.rng();
                    let pitch = 1. + (random.next_float() - random.next_float()) * 0.2;
                    mob.brain.random = random.state().seed;
                    sim.play_sound(
                        "minecraft:entity.iron_golem.repair",
                        6,
                        mob.pose.pos,
                        1.,
                        pitch,
                    );
                }
                (Kind::Cow | Kind::Goat | Kind::Mooshroom, AnimalAction::Milk) if !mob.baby() => {
                    let block = mob.pose.pos.map(|n| n.floor() as i32);
                    let initially_cancelled = protection.is_some_and(|p| p.applies(block, uuid));
                    let reply = if let Some((handler, owner, player, item)) = bucket {
                        let chunk = chunks[&pos].chunk.read().unwrap().clone();
                        handler(BucketEvent {
                            player,
                            uuid,
                            initially_cancelled,
                            pos: block,
                            clicked: block,
                            face: BucketEvent::SELF_FACE,
                            hand: request.offhand.into(),
                            item,
                            result: Item::new("minecraft:milk_bucket", 1)?,
                            chunk,
                            owner,
                        })
                    } else if initially_cancelled {
                        BucketReply::Cancel
                    } else {
                        BucketReply::Allow
                    };
                    if reply == BucketReply::Cancel
                        || matches!(&reply, BucketReply::Replace(Some(item))
                        if crate::drops::stack_limit(item, &sim.registry).is_err())
                    {
                        return Ok(Some((BucketReply::Cancel, true)));
                    }
                    let sound = match &mob.goat {
                        Some(g) if g.screaming => "minecraft:entity.goat.screaming.milk",
                        Some(_) => "minecraft:entity.goat.milk",
                        None => "minecraft:entity.cow.milk",
                    };
                    sim.interaction_sound(sound, request.origin, actor);
                    return Ok(Some((reply, true)));
                }
                (Kind::Pig | Kind::Strider, AnimalAction::Saddle)
                    if !mob.baby() && mob.saddle.is_none() && editable =>
                {
                    mob.saddle = Some(Item::new("minecraft:saddle", 1)?);
                    mob.saddle_drop = true;
                    sim.saddle_sound(&mut mob, true);
                }
                (Kind::Pig | Kind::Strider, AnimalAction::Shear(false))
                    if mob.saddle.is_some() && mob.passenger().is_none() && editable =>
                {
                    guard = Some(sim.rewards.read().unwrap());
                    let ground = ground
                        .get()
                        .ok_or_else(|| invalid("missing ground store"))?;
                    // Mob.shearItem uses the average passenger attachment.
                    let mut at = mob.pose.pos;
                    at[1] += mob.kind.seat_height();
                    let drops = ground.prepare(
                        chunks,
                        ground::Source::Mob(at),
                        vec![mob.saddle.take().unwrap()],
                    )?;
                    ground.publish(drops);
                    mob.brain.controlled = false;
                    mob.brain.rider = Default::default();
                    sim.saddle_sound(&mut mob, false);
                }
                (
                    Kind::Sheep
                    | Kind::Bogged
                    | Kind::SnowGolem
                    | Kind::Mooshroom
                    | Kind::CopperGolem,
                    AnimalAction::Shear(_),
                ) if if mob.kind == Kind::CopperGolem {
                    editable && Simulation::ready_to_shear(&mob)
                } else {
                    !mob.sheared && !mob.baby()
                } =>
                {
                    predicted = mob.kind == Kind::SnowGolem;
                    // As with death drops, keep a checkpoint from saving both
                    // the old coat and its new items.
                    guard = Some(sim.rewards.read().unwrap());
                    let Some((player, tool)) = shears else {
                        return Ok(None);
                    };
                    let ground = ground
                        .get()
                        .ok_or_else(|| invalid("missing ground store"))?;
                    let Some(drops) = sim.shear(
                        chunks,
                        ground,
                        &mut mob,
                        Shearer::Player(player, request.offhand.into()),
                        tool,
                    )?
                    else {
                        return Ok(None);
                    };
                    ground.publish(drops);
                }
                (Kind::Sheep, AnimalAction::Dye(color))
                    if !mob.sheared && color < 16 && mob.wool_color != color =>
                {
                    sim.interaction_sound("minecraft:item.dye.use", mob.pose.pos, actor);
                    let color = if let Some(dye) = &sim.sheep_dye {
                        let Some(owner) = sim.owner.upgrade() else {
                            return Ok(None);
                        };
                        let Some(color) = dye(Simulation::sheep_wool(chunks, &mob, &owner), actor_id, color)
                            .filter(|&color| color < 16)
                        else {
                            return Ok(Some((BucketReply::Cancel, false)));
                        };
                        color
                    } else {
                        color
                    };
                    mob.wool_color = color;
                }
                _ => return Ok(None),
            }
            let mut state = sim.state.lock().unwrap();
            let group = Arc::make_mut(state.by_chunk.get_mut(&pos).unwrap());
            let source = mob.pose.pos;
            let shear = matches!(request.action, AnimalAction::Shear(_));
            let interact = matches!(
                request.action,
                AnimalAction::SpawnEgg(_) | AnimalAction::Brush
            ) || (mob.kind.camel() && matches!(request.action, AnimalAction::Feed));
            group[index] = mob;
            if let Some(child) = child {
                group.push(child);
            }
            drop(state);
            drop(guard);
            if (interact || shear)
                && let Some(circuit) = sim.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                let event = if shear {
                    "minecraft:shear"
                } else {
                    "minecraft:entity_interact"
                };
                power.game_event(chunks, source, event, actor);
            }
            Ok(Some((result, predicted)))
        })?
    }
}

#[test]
fn sheep_dye_veto_and_override_use_the_selected_sheep_and_player() -> io::Result<()> {
    let (send, receive) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        paper_events: crate::play::PaperEvents {
            sheep_dye: Some(Arc::new(move |event, player, color| {
                send.send((event.id, event.mob.uuid, event.color, player, color)).unwrap();
                match color {
                    14 => None,
                    11 => Some(10),
                    _ => panic!("unexpected dye"),
                }
            })),
            ..Default::default()
        },
        ..Default::default()
    };
    super::grazing::with_wool_world(&settings, |world, view, roster| {
        let slot = roster.reserve(world, &Profile {
            id: [9; 16],
            name: "SheepDyeTest".into(),
            properties: Vec::new(),
        })?.unwrap();
        let pose = [40.5, 64., 40.5];
        let simulation = world.mobs.clone();
        let (entity, uuid) = world.call(CENTER, move |_| -> io::Result<_> {
            let sim = simulation.get().unwrap();
            let mut sheep = sim.spawn(Kind::Sheep, pose, false)?;
            sheep.wool_color = 0;
            let identity = (sheep.id, sheep.uuid);
            sim.state.lock().unwrap().insert(sheep);
            Ok(identity)
        })??;
        for (dye, color, reply, coat) in [
            ("red_dye", 14, BucketReply::Cancel, 0),
            ("blue_dye", 11, BucketReply::Allow, 10),
        ] {
            let stack = Item::new(dye, 2)?;
            let result = world.use_animal(view, AnimalUse {
                entity,
                eye: [40.5, 65.5, 41.5],
                reach: 3.,
                action: AnimalAction::Dye(color),
                actor: &slot,
                origin: [40.5, 64., 41.5],
                offhand: false,
                stack: &stack,
            })?;
            assert_eq!(result.map(|(reply, _)| reply), Some(reply));
            assert_eq!(receive.try_recv().unwrap(), (entity, uuid, 0, slot.id, color));
            assert_eq!(world.mob_snapshot(CENTER)[0][0].wool_color, coat);
        }
        Ok(())
    })
}

#[test]
fn copper_golem_reclaims_carried_stack_and_shears_antenna_through_world_actions() -> io::Result<()>
{
    let root = tempfile::tempdir()?;
    let (world, executor, roster) =
        super::live_loot_tests::world(root.path(), &[], PlaySettings::default())?;
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    let slot = roster
        .reserve(
            &world,
            &Profile {
                id: [23; 16],
                name: "CopperInteraction".into(),
                properties: vec![],
            },
        )?
        .unwrap();
    let sim = world.mobs.clone();
    let entity = world.call(CENTER, move |_| -> io::Result<_> {
        let sim = sim.get().unwrap();
        let mut copper = sim.spawn_at(
            Kind::CopperGolem,
            EntityPose {
                pos: [40.5, 78., 40.5],
                ..Default::default()
            },
            true,
        )?;
        copper.copper.as_mut().unwrap().held = Some(Item::new("stone", 4)?);
        copper.saddle = Some(Item::new("poppy", 1)?);
        let id = copper.id;
        sim.state.lock().unwrap().insert(copper);
        Ok(id)
    })??;
    let target = [42.5, 78., 40.5];
    let eye = [42.5, 79.62, 40.5];
    assert!(world.reclaim_copper_stack(&view, entity, eye, 3., target)?);
    assert!(!world.reclaim_copper_stack(&view, entity, eye, 3., target)?);
    let shears = Item::new("shears", 1)?;
    assert!(
        world
            .use_animal(
                &view,
                AnimalUse {
                    entity,
                    eye,
                    reach: 3.,
                    action: AnimalAction::Shear(false),
                    actor: &slot,
                    origin: target,
                    offhand: false,
                    stack: &shears,
                }
            )?
            .is_some()
    );
    let snapshot = world.mob_snapshot(CENTER);
    let copper = snapshot
        .iter()
        .flat_map(|group| group.iter())
        .find(|mob| mob.id == entity)
        .unwrap();
    assert!(copper.copper.as_ref().unwrap().held.is_none());
    assert!(copper.saddle.is_none());
    let snapshot = world.drops(CENTER, 0);
    let stone = snapshot
        .items
        .values()
        .find(|drop| drop.item().is_some_and(|item| item.id == "minecraft:stone"))
        .unwrap();
    assert_eq!(stone.item().unwrap().count, 4);
    assert!(stone.motion()[0] > 0.);
    assert!(
        snapshot
            .items
            .values()
            .any(|drop| drop.item().is_some_and(|item| item.id == "minecraft:poppy"))
    );
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
