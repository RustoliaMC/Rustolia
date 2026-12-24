use super::*;
use crate::auxiliary::{EntityTags, EventData};
use crate::experience::OrbOrigin;
pub(super) use crate::play::game::advancements::gameplay::Source as CriterionSource;
use crate::play::game::advancements::gameplay::{
    Damage as CriterionDamage, Entity as CriterionEntity, OwnerEvent,
};
use crate::play::roster::PlayerEntities;

struct AdvancementHit<'a> {
    players: &'a PlayerEntities,
    source: CriterionSource,
}

impl<'a> AdvancementHit<'a> {
    fn player(
        sim: &'a mobs::Simulation,
        credit: [u8; 16],
        cause: &'static str,
        projectile: Option<CriterionEntity>,
    ) -> Option<Self> {
        let player = sim.players.loot_player(credit)?;
        Some(Self {
            players: &sim.players,
            source: CriterionSource {
                cause,
                attacker: Some(CriterionEntity::Player(Arc::new(player))),
                direct: projectile.is_none(),
                projectile,
            },
        })
    }
}

fn criterion_dragon(dragon: Dragon) -> CriterionEntity {
    CriterionEntity::identity(dragon.id, "minecraft:ender_dragon", dragon.pose.pos)
}
use std::cell::RefCell;
use std::sync::atomic::AtomicUsize;

pub(super) type PhaseHook = Arc<dyn Fn(Dragon, i32, &mut EntityTags) -> Option<i32> + Send + Sync>;

type Handle = Arc<Mutex<Option<Actor>>>;
const DRAGON_RECOVERY_TICKS: usize = 1_200;

thread_local! {
    // Entity queries made by a listener see the current phase without
    // reacquiring the actor lock held by the transition.
    static PHASE_SNAPSHOT: RefCell<Option<(Weak<Runtime>, Dragon, ChunkPos, EntityTags)>> = const { RefCell::new(None) };
}

struct PhaseSnapshot(Option<(Weak<Runtime>, Dragon, ChunkPos, EntityTags)>);

impl Drop for PhaseSnapshot {
    fn drop(&mut self) {
        PHASE_SNAPSHOT.replace(self.0.take());
    }
}

#[derive(Default)]
pub(in crate::play::world) struct Runtime {
    pub(super) actor: Handle,
    independent: Mutex<std::collections::BTreeMap<i32, Handle>>,
    pub(super) ritual: ritual::Ritual,
    viewers: AtomicUsize,
    missing_dragon_ticks: AtomicUsize,
    phase_events: std::sync::OnceLock<PhaseHook>,
    fireball_events: std::sync::OnceLock<crate::play::DragonFireballEvents>,
}

pub(in crate::play) struct DragonTicket {
    _window: Arc<Window>,
    runtime: Arc<Runtime>,
}

impl Drop for DragonTicket {
    fn drop(&mut self) {
        self.runtime.viewers.fetch_sub(1, Ordering::Release);
    }
}

impl World {
    pub(in crate::play) fn install_dragon_phase_events(
        &self,
        events: Option<crate::play::paper_events::DragonPhaseEvents>,
    ) {
        if let Some(events) = events {
            let owner = Arc::downgrade(&self.live);
            let runtime = Arc::downgrade(&self.dragon);
            let index = self.index.clone();
            let _ = self
                .dragon
                .phase_events
                .set(Arc::new(move |dragon, proposed, tags| {
                    let Some(owner) = owner.upgrade() else {
                        return Some(proposed);
                    };
                    // The arena actor is ticked from the fight's center even
                    // when its body lies across a scheduler boundary.
                    let Some(key) = [dragon.pose.chunk(), CENTER]
                        .into_iter()
                        .find(|&key| owner.owns(key))
                    else {
                        return Some(proposed);
                    };
                    let Some(published) = index.lock().unwrap().get(&key).and_then(Weak::upgrade)
                    else {
                        return Some(proposed);
                    };
                    let chunk = published.read().unwrap().clone();
                    let _snapshot = PhaseSnapshot(PHASE_SNAPSHOT.replace(Some((
                        runtime.clone(), dragon, key, tags.clone(),
                    ))));
                    let result = events(crate::play::DragonPhaseChange {
                        id: dragon.id,
                        dragon: crate::play::HitMob {
                            uuid: dragon.uuid,
                            kind: "minecraft:ender_dragon",
                            pose: dragon.pose,
                            health: dragon.health,
                        },
                        previous: dragon.phase,
                        proposed,
                        owner,
                        chunk,
                    });
                    PHASE_SNAPSHOT.with_borrow(|snapshot| {
                        tags.clone_from(&snapshot.as_ref().unwrap().3);
                    });
                    result
                }));
        }
    }

    pub(in crate::play) fn install_dragon_fireball_events(
        &self,
        events: Option<crate::play::DragonFireballEvents>,
    ) {
        if let Some(events) = events {
            let _ = self.dragon.fireball_events.set(events);
        }
    }

    pub(in crate::play::world) fn dragon_waypoint(
        &self,
    ) -> Option<(Dragon, crate::protocol::waypoint::Icon)> {
        let guard = self.dragon.actor.lock().unwrap();
        let actor = guard
            .as_ref()
            .filter(|a| a.body.health > 0. && a.waypoint.revision != 0)?;
        Some((actor.body, actor.waypoint.clone()))
    }

    pub(in crate::play::world) fn edit_dragon_waypoint(
        &self,
        target: crate::commands::data::Candidate,
        edit: crate::commands::view::IconEdit,
    ) -> io::Result<bool> {
        let Some((key, handle)) = self.dragon.locate(target.id) else {
            return Ok(false);
        };
        self.call(key, move |_| {
            let mut guard = handle.lock().unwrap();
            let Some(actor) = guard.as_mut().filter(|a| {
                a.body.id == target.id && a.body.uuid == target.uuid && a.body.health > 0.
            }) else {
                return false;
            };
            actor.waypoint.apply(&edit);
            true
        })
    }

    pub(in crate::play) fn dragon(&self) -> Option<Dragon> {
        self.dragon.active_dragon()
    }

    pub(in crate::play) fn dragons(&self) -> Vec<Dragon> {
        self.dragon.bodies()
    }

    pub(in crate::play) fn fight_dragon(&self) -> Option<Dragon> {
        self.dragon.actor.lock().unwrap().as_ref().map(|a| a.body)
    }

    pub(in crate::play) fn refresh_dragon_ticket(
        &self,
        ticket: &mut Option<DragonTicket>,
        feet: Point,
    ) -> io::Result<()> {
        if self.dimension() != BuiltinDimension::End
            || (self.copied() && !self.in_place_java())
            || !feet.into_iter().all(f64::is_finite)
            || distance(feet, [0., 128., 0.]) > 192. * 192.
        {
            *ticket = None;
            return Ok(());
        }
        if self.dragon.ritual.pending() {
            self.drive_ritual()?;
        }
        let watching = ticket
            .as_ref()
            .is_some_and(|t| Arc::ptr_eq(&t.runtime, &self.dragon));
        if watching && (self.fight_dragon().is_some() || self.dragon.ritual.active()) {
            return Ok(());
        }
        if !watching {
            *ticket = None;
        }
        let mut guard = self.dragon_fight.lock().unwrap();
        let Some(fight) = guard.as_mut().filter(|f| {
            (!f.killed || self.dragon.ritual.active()) && !f.needs_scan && f.location.is_some()
        }) else {
            *ticket = None;
            return Ok(());
        };
        let new_window = if watching {
            None
        } else {
            if fight.external_uuid().is_some() && self.in_place_java() {
                // Publish the Java entity regions before treating the reference as missing.
                let (Some(ground), Some(sim)) = (self.ground.get(), self.mobs.get()) else {
                    return Ok(());
                };
                ground.activate_java_entities(sim)?;
            }
            Some(self.window(CENTER, None)?)
        };
        if !fight.killed && self.fight_dragon().is_none() {
            if let Some(uuid) = fight.external_uuid() {
                self.recover_dragon(fight, uuid)?;
            } else {
                self.load_fight_dragon(fight)?;
            }
        }
        if let Some(window) = new_window {
            self.dragon.viewers.fetch_add(1, Ordering::Release);
            *ticket = Some(DragonTicket {
                _window: window,
                runtime: self.dragon.clone(),
            });
        }
        Ok(())
    }

    fn recover_dragon(&self, fight: &mut Fight, expected: [u8; 16]) -> io::Result<()> {
        let expired =
            self.dragon.missing_dragon_ticks.load(Ordering::Relaxed) >= DRAGON_RECOVERY_TICKS;
        if let Some(id) = self.dragon.recovery_candidate(expected, expired) {
            let route = Route::load(self)?;
            if self.dragon.adopt(id, route, fight.previously_killed, |actor| {
                if actor.body.uuid != expected {
                    // A Java survivor still belongs to the entity region.
                    fight.write_dragon(self, Some(actor.record()?), actor.java)?;
                }
                Ok(())
            })? {
                self.dragon.missing_dragon_ticks.store(0, Ordering::Relaxed);
            }
        } else if expired {
            self.load_fight_dragon(fight)?;
            self.dragon.missing_dragon_ticks.store(0, Ordering::Relaxed);
        }
        Ok(())
    }

    fn load_fight_dragon(&self, fight: &mut Fight) -> io::Result<()> {
        let actor = Actor::load(self, fight)?;
        fight.write(self, Some(actor.record()?))?;
        *self.dragon.actor.lock().unwrap() = Some(actor);
        Ok(())
    }

    pub(in crate::play::world) fn save_dragon(&self) -> io::Result<()> {
        let mut guard = self.dragon_fight.lock().unwrap();
        if let Some(fight) = guard
            .as_mut()
            .filter(|f| f.killed && self.dragon.ritual.active())
        {
            return fight.write(self, None);
        }
        if let Some(fight) = guard.as_mut().filter(|f| !f.killed) {
            let snapshot = self
                .dragon
                .actor
                .lock()
                .unwrap()
                .as_ref()
                .map(Actor::record)
                .transpose()?;
            if snapshot.is_some() {
                fight.write(self, snapshot)?;
            }
        }
        Ok(())
    }

    pub(in crate::play::world) fn animate_dragon(
        &self,
        target: crate::commands::data::Candidate,
        action: crate::commands::view::Animation,
    ) -> io::Result<bool> {
        use crate::commands::view::Animation;
        let Some((key, handle)) = self.dragon.locate(target.id) else {
            return Ok(false);
        };
        self.call(key, move |_| {
            let mut guard = handle.lock().unwrap();
            let Some(actor) = guard.as_mut().filter(|a| {
                a.body.id == target.id && a.body.uuid == target.uuid && a.body.health > 0.
            }) else {
                return false;
            };
            let dragon = &mut actor.body;
            match action {
                Animation::Rotate(turn) => {
                    dragon.pose.rotation = turn.rotation(dragon.pose.pos, dragon.pose.rotation)
                }
                Animation::Swing(swing) => {
                    dragon
                        .command_swing
                        .start(dragon.ticks, swing, swing.duration)
                }
            }
            true
        })
    }

    pub(in crate::play::world) fn command_dragon(
        &self,
        target: crate::commands::data::Candidate,
        source: Arc<crate::play::game::command::mailbox::harm::Hit>,
    ) -> io::Result<Option<bool>> {
        let Some((key, handle)) = self.dragon.locate(target.id) else {
            return Ok(None);
        };
        let fight = Arc::ptr_eq(&handle, &self.dragon.actor);
        let registry = self
            .registry
            .as_ref()
            .ok_or_else(|| crate::protocol::invalid("missing dragon registry"))?;
        let always_hurts = crate::armor::tags::DamageTags::new(registry, source.kind)
            .has("minecraft:always_hurts_ender_dragons");
        let residents = self.mobs.clone();
        let result = self.call(key, move |_| {
            let mut guard = handle.lock().unwrap();
            let dragon = guard.as_mut().filter(|a| {
                a.body.id == target.id && a.body.uuid == target.uuid && a.body.health > 0.
            })?;
            if source.kill {
                // The command skips the normal death sequence and XP pulses.
                dragon.body.health = 0.;
                dragon.body.death_ticks = 200;
                return Some((true, true));
            }
            if dragon.body.phase == 9 || source.amount * 0.25 + source.amount.min(1.) < 0.01 {
                return Some((false, false));
            }
            let player = source.cause_player();
            if player.is_some() || always_hurts {
                let credit = player.map(|t| t.actor.uuid);
                let projectile = source
                    .direct
                    .as_ref()
                    .filter(|direct| {
                        source
                            .cause
                            .as_ref()
                            .is_none_or(|cause| cause.actor.uuid != direct.actor.uuid)
                    })
                    .map(|direct| {
                        let actor = direct.actor;
                        CriterionEntity::identity(actor.id, actor.kind, actor.pos)
                    });
                let advancement = residents.get().zip(credit).and_then(|(sim, credit)| {
                    AdvancementHit::player(sim, credit, source.kind, projectile)
                });
                dragon.hurt(
                    target.id,
                    source.amount,
                    player.map_or(0, |t| t.actor.id),
                    credit,
                    advancement,
                );
            }
            Some((true, false))
        })?;
        if matches!(result, Some((_, true))) {
            if fight {
                self.finish_end_fight()?;
            } else {
                self.dragon.independent.lock().unwrap().remove(&target.id);
            }
        }
        Ok(result.map(|(accepted, _)| accepted))
    }

    pub(in crate::play) fn hit_dragon(
        &self,
        id: i32,
        damage: f32,
        attacker: i32,
        validate: impl FnOnce(&Dragon) -> bool + Send + 'static,
    ) -> io::Result<Option<(Dragon, Option<f32>)>> {
        if !damage.is_finite() || damage < 0. {
            return Ok(None);
        }
        let Some((key, handle)) = self.dragon.locate(id) else {
            return Ok(None);
        };
        let residents = self.mobs.clone();
        let owner = self.live.clone();
        self.call(key, move |_| {
            let sim = residents.get()?;
            let credit = sim.players.shot_player(attacker, &owner)?;
            let before = handle.lock().unwrap().as_ref()?.body;
            if !(before.id..=before.id + 8).contains(&id)
                || before.health <= 0.
                || !validate(&before)
            {
                return None;
            }
            let mut guard = handle.lock().unwrap();
            let actor = guard.as_mut().filter(|a| a.body.uuid == before.uuid)?;
            let advancement = AdvancementHit::player(sim, credit, "minecraft:player_attack", None);
            let applied = actor.hurt(id, damage, attacker, Some(credit), advancement);
            Some((actor.body, applied))
        })
    }

    /// The connection thread can acquire the distant gateway and commit
    /// terrain. Ticking remains at 200 until this publication is accepted.
    pub(in crate::play) fn finish_end_fight(&self) -> io::Result<()> {
        let mut guard = self.dragon_fight.lock().unwrap();
        let Some(fight) = guard.as_mut().filter(|f| !f.killed) else {
            return Ok(());
        };
        let (Some(pos), Some(body)) = (
            fight.location,
            self.fight_dragon()
                .filter(|d| d.health == 0. && d.death_ticks == 200),
        ) else {
            return Ok(());
        };
        let Some(doc) = fight.document.as_ref() else {
            return Ok(());
        };
        let uuid = match doc.get(ENTITY) {
            Some(Tag::Compound(record)) => Some(EntityRecord::read(record)?.uuid),
            _ => fight.external_uuid(),
        };
        if uuid != Some(body.uuid) {
            return Ok(());
        }
        self.save_final_pose(fight)?;
        if !self.activate_podium(
            pos,
            fight.gateways.last().copied(),
            !fight.previously_killed,
        )? {
            return Ok(());
        }
        let mut complete = fight.clone();
        complete.gateways.pop();
        complete.previously_killed = true;
        complete.killed = true;
        complete.write(self, None)?;
        *fight = complete;
        *self.dragon.actor.lock().unwrap() = None;
        self.dragon.ritual.arm(pos, None);
        Ok(())
    }

    fn save_final_pose(&self, fight: &mut Fight) -> io::Result<()> {
        let snapshot = self
            .dragon
            .actor
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .record()?;
        fight.write(self, Some(snapshot))
    }
}

impl Runtime {
    pub(super) fn phase_hook(&self) -> Option<PhaseHook> {
        self.phase_events.get().cloned()
    }

    pub(in crate::play::world) fn insert(&self, mut actor: Actor) {
        actor.phase_events = self.phase_hook();
        self.independent
            .lock()
            .unwrap()
            .insert(actor.body.id, Arc::new(Mutex::new(Some(actor))));
    }

    fn recovery_candidate(&self, expected: [u8; 16], expired: bool) -> Option<i32> {
        let actors = self.independent.lock().unwrap();
        let mut survivor = None;
        for (&id, handle) in actors.iter() {
            let guard = handle.lock().unwrap();
            if let Some(actor) = guard.as_ref() {
                if actor.java && actor.body.uuid == expected {
                    return Some(id);
                }
                if expired && actor.body.uuid != expected && actor.body.health > 0. {
                    survivor.get_or_insert(id);
                }
            }
        }
        survivor
    }

    fn adopt(
        &self,
        id: i32,
        route: Route,
        previously_killed: bool,
        persist: impl FnOnce(&Actor) -> io::Result<()>,
    ) -> io::Result<bool> {
        let mut actors = self.independent.lock().unwrap();
        let Some(handle) = actors.get(&id) else {
            return Ok(false);
        };
        let mut guard = handle.lock().unwrap();
        let actor = guard.as_mut().unwrap();
        let xp = actor.xp;
        if !previously_killed
            && actor.original.get("exp_to_drop").is_none()
            && actor.original.get("Bukkit.expToDrop").is_none()
        {
            actor.xp = 12000;
        }
        if let Err(error) = persist(actor) {
            actor.xp = xp;
            return Err(error);
        }
        actor.route = route;
        let actor = guard.take();
        drop(guard);
        actors.remove(&id);
        *self.actor.lock().unwrap() = actor;
        Ok(true)
    }

    pub(in crate::play::world) fn java_actors(&self) -> Vec<Actor> {
        let actors = self.independent.lock().unwrap();
        actors
            .values()
            .chain([&self.actor])
            .filter_map(|a| a.lock().unwrap().as_ref().filter(|a| a.java).cloned())
            .collect()
    }

    pub(in crate::play::world) fn bodies(&self) -> Vec<Dragon> {
        let actors = self.independent.lock().unwrap();
        std::iter::once(&self.actor)
            .chain(actors.values())
            .filter_map(|handle| handle.lock().unwrap().as_ref().map(|a| a.body))
            .collect()
    }

    pub(in crate::play::world) fn command_owner(&self, id: i32) -> Option<ChunkPos> {
        self.locate(id).map(|(key, _)| key)
    }

    pub(in crate::play::world) fn plugin_tags(
        &self,
        live: &TickWorld,
        id: i32,
        hash: i32,
        replacement: Option<&EntityTags>,
    ) -> Option<Result<EntityTags, PluginBlockError>> {
        let matches = |body: Dragon| {
            body.health > 0. && id == body.id && EventData::key(id, body.uuid).1 == hash
        };
        if let Some(result) = PHASE_SNAPSHOT.with_borrow_mut(|snapshot| {
            let (runtime, body, owner, tags) = snapshot.as_mut()?;
            if !std::ptr::eq(runtime.as_ptr(), self) || !matches(*body) {
                return None;
            }
            if let Some(next) = replacement {
                if !live.owns(*owner) {
                    return Some(Err(PluginBlockError::WrongOwner));
                }
                tags.clone_from(next);
            }
            Some(Ok(tags.clone()))
        }) {
            return Some(result);
        }
        let visit = |handle: &Handle, fight: bool| {
            let mut guard = handle.try_lock().ok()?;
            let actor = guard.as_mut().filter(|actor| matches(actor.body))?;
            if let Some(tags) = replacement {
                let owner = if fight { CENTER } else { actor.body.pose.chunk() };
                if !live.owns(owner) {
                    return Some(Err(PluginBlockError::WrongOwner));
                }
                tags.write(Arc::make_mut(&mut actor.original));
            }
            Some(Ok(EntityTags::read(&actor.original)))
        };
        visit(&self.actor, true).or_else(|| {
            visit(self.independent.try_lock().ok()?.get(&id)?, false)
        })
    }

    pub(in crate::play::world) fn command_record(
        &self,
        target: crate::commands::data::Candidate,
        tags: Option<&crate::auxiliary::EntityTags>,
    ) -> io::Result<Compound> {
        let missing = || invalid("No entity was found");
        let (_, handle) = self.locate(target.id).ok_or_else(missing)?;
        let mut guard = handle.lock().unwrap();
        let actor = guard
            .as_mut()
            .filter(|a| {
                a.body.id == target.id
                    && a.body.uuid == target.uuid
                    && a.body.health > 0.
                    && a.body.pose.chunk() == target.chunk()
            })
            .ok_or_else(missing)?;
        let mut fields = actor.record()?;
        if let Some(tags) = tags {
            tags.write(&mut fields);
            tags.write(Arc::make_mut(&mut actor.original));
        }
        Ok(fields)
    }

    pub(in crate::play::world) fn reload_command_data(
        &self,
        target: crate::commands::data::Candidate,
        data: &Compound,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let missing = || invalid("No entity was found");
        let (_, handle) = self.locate(target.id).ok_or_else(missing)?;
        let mut guard = handle.lock().unwrap();
        let actor = guard.as_mut().filter(|actor| {
            actor.body.id == target.id
                && actor.body.uuid == target.uuid
                && actor.body.health > 0.
                && actor.body.pose.chunk() == target.chunk()
        }).ok_or_else(missing)?;
        let mut loaded = Actor::decode(
            actor.body.id, data, registry, actor.route.clone(), actor.xp, actor.java,
        )?;
        let proposed = loaded.body.phase;
        let raw_pose = if proposed == 10 && actor.body.phase != proposed {
            let mut pose = EntityRecord::read(data)?.pose;
            pose.motion = pose.loaded_motion();
            Some(pose)
        } else {
            None
        };
        EntityTags::read(&loaded.original).write(Arc::make_mut(&mut actor.original));
        actor.change(proposed);
        EntityTags::read(&actor.original).write(Arc::make_mut(&mut loaded.original));
        let mut pose = raw_pose
            .filter(|_| actor.body.phase != 10)
            .unwrap_or(loaded.body.pose);
        pose.hold_dragon_hover(actor.body.phase);
        if pose != actor.body.pose {
            let delta: [f64; 3] = std::array::from_fn(|i| pose.pos[i] - actor.body.pose.pos[i]);
            for part in actor.body.parts.iter_mut().chain(&mut actor.body.previous_parts) {
                for i in 0..3 {
                    part[i] += delta[i];
                }
            }
            for (height, yaw) in &mut actor.history {
                *height += delta[1];
                *yaw += pose.rotation[0] - actor.body.pose.rotation[0];
            }
            actor.body.pose = pose;
        }
        actor.body.health = loaded.body.health;
        actor.body.death_ticks = loaded.body.death_ticks;
        actor.body.ticks = loaded.body.ticks;
        actor.sitting_damage = loaded.sitting_damage;
        actor.xp = loaded.xp;
        loaded.waypoint.revision = actor.waypoint.revision.wrapping_add(u64::from(
            data.get("locator_bar_icon") != actor.original.get("locator_bar_icon"),
        ));
        actor.waypoint = loaded.waypoint;
        actor.original = loaded.original;
        Ok(())
    }

    fn locate(&self, id: i32) -> Option<(ChunkPos, Handle)> {
        let actors = self.independent.lock().unwrap();
        let handle = actors
            .range(..=id)
            .next_back()
            .filter(|(parent, _)| id - **parent <= 8)
            .map_or(&self.actor, |(_, h)| h);
        let guard = handle.lock().unwrap();
        let body = &guard.as_ref()?.body;
        (body.id..=body.id + 8).contains(&id).then(|| {
            (
                if Arc::ptr_eq(handle, &self.actor) {
                    CENTER
                } else {
                    body.pose.chunk()
                },
                handle.clone(),
            )
        })
    }

    pub(in crate::play::world) fn local_bodies(&self, live: &TickWorld) -> Vec<Dragon> {
        let local = |handle: &Handle, fight: bool| {
            let body = handle.lock().unwrap().as_ref()?.body;
            let key = if fight { CENTER } else { body.pose.chunk() };
            (body.health > 0. && live.owns(key)).then_some(body)
        };
        let independent = self.independent.lock().unwrap();
        local(&self.actor, true)
            .into_iter()
            .chain(
                independent
                    .values()
                    .filter_map(|handle| local(handle, false)),
            )
            .collect()
    }

    pub(in crate::play::world) fn projectile_hit(
        &self,
        sim: &mobs::Simulation,
        live: &TickWorld,
        shot: &mut crate::thrown::Thrown,
        damage: f32,
        cause: &'static str,
        player: bool,
        credit: Option<[u8; 16]>,
    ) -> Option<bool> {
        let Some(crate::thrown::Hit::Entity(id)) = shot.hit else {
            return None;
        };
        let (key, handle) = self.locate(id)?;
        if !live.owns(key) {
            return Some(false);
        }
        let mut guard = handle.lock().unwrap();
        let actor = guard.as_mut().filter(|a| a.body.health > 0.)?;
        let advancement = credit.and_then(|uuid| {
            AdvancementHit::player(
                sim,
                uuid,
                cause,
                Some(CriterionEntity::identity(
                    shot.id,
                    shot.kind.id(),
                    shot.pose.pos,
                )),
            )
        });
        Some(actor.projectile_hit(
            &sim.registry,
            id,
            shot,
            damage,
            cause,
            player,
            (credit, advancement),
        ))
    }

    pub(in crate::play::world) fn blast_hit(
        &self,
        live: &TickWorld,
        sim: &mobs::Simulation,
        body: Dragon,
        damage: [Option<f32>; 8],
        source: crate::play::world::farming::blast::BlastSource<'_>,
        cause: &'static str,
        center: Point,
    ) {
        use crate::play::world::farming::blast::BlastSource;
        let (attacker, credit, direct) = match source {
            BlastSource::Tnt { source, owner, .. } => (
                source.player,
                owner,
                Some((
                    source.id,
                    if source.minecart {
                        "minecraft:tnt_minecart"
                    } else {
                        "minecraft:tnt"
                    },
                )),
            ),
            BlastSource::Fireball { shot, .. } => (
                shot.owner,
                shot.player().then_some(shot.shooter),
                Some((
                    shot.id,
                    if shot.wither.is_some() {
                        "minecraft:wither_skull"
                    } else {
                        "minecraft:fireball"
                    },
                )),
            ),
            BlastSource::Creeper { entity, .. } => (entity, None, None),
            _ => (0, None, None),
        };
        if credit.is_none()
            && !crate::armor::tags::DamageTags::new(&sim.registry, cause)
                .has("minecraft:always_hurts_ender_dragons")
        {
            return;
        }
        let Some((key, handle)) = self.locate(body.id) else {
            return;
        };
        if !live.owns(key) {
            return;
        }
        let mut guard = handle.lock().unwrap();
        let Some(actor) = guard
            .as_mut()
            .filter(|a| a.body.uuid == body.uuid && a.body.health > 0.)
        else {
            return;
        };
        for (i, amount) in damage.into_iter().enumerate() {
            if let Some(amount) = amount {
                let advancement = credit.and_then(|uuid| {
                    let projectile =
                        direct.map(|(id, kind)| CriterionEntity::identity(id, kind, center));
                    AdvancementHit::player(sim, uuid, cause, projectile)
                });
                actor.hurt(
                    body.id + 1 + i as i32,
                    amount,
                    attacker,
                    credit,
                    advancement,
                );
            }
        }
    }

    pub(in crate::play::world) fn active_dragon(&self) -> Option<Dragon> {
        let snapshot = PHASE_SNAPSHOT.with_borrow(|snapshot| {
            let (runtime, dragon, _, _) = snapshot.as_ref()?;
            std::ptr::eq(runtime.as_ptr(), self).then_some(*dragon)
        });
        if snapshot.is_some() {
            return snapshot;
        }
        if let Some(actor) = self.actor.lock().unwrap().as_ref() {
            return Some(actor.body);
        }
        self.independent
            .lock()
            .unwrap()
            .values()
            .next()?
            .lock()
            .unwrap()
            .as_ref()
            .map(|a| a.body)
    }

    pub(in crate::play::world) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let local: Vec<_> = self
            .independent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&id, handle)| {
                let key = handle.lock().unwrap().as_ref()?.body.pose.chunk();
                chunks
                    .ticks_entities(live, key)
                    .then(|| (id, handle.clone()))
            })
            .collect();
        for (id, handle) in local {
            self.tick_actor(&handle, chunks, live, sim, ground, flow)?;
            let done = handle
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|a| a.body.death_ticks >= 200);
            if done {
                self.independent.lock().unwrap().remove(&id);
            }
        }
        if self.viewers.load(Ordering::Acquire) != 0
            && live.owns(CENTER)
            && chunks.contains_key(&CENTER)
        {
            if self.actor.lock().unwrap().is_none() {
                if self.ritual.active() {
                    self.ritual.tick(chunks, sim);
                } else if chunks.ticks_entities(live, CENTER) {
                    let _ = self.missing_dragon_ticks.try_update(
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                        |ticks| (ticks < DRAGON_RECOVERY_TICKS).then_some(ticks + 1),
                    );
                }
            } else {
                self.tick_actor(&self.actor, chunks, live, sim, ground, flow)?;
            }
        }
        Ok(())
    }

    fn tick_actor(
        &self,
        handle: &Handle,
        chunks: &mut Chunks,
        live: &TickWorld,
        sim: &mobs::Simulation,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let sample = {
            let mut guard = handle.lock().unwrap();
            let Some(actor) = guard.as_mut() else {
                return Ok(());
            };
            (actor.body.health > 0. && actor.random.next_bounded(10) == 0)
                .then_some(actor.body.pose.pos)
        };
        let update = sample.map(|p| sim.nearest_crystal(p, 32.));
        let targets = sim.players.mob_targets();
        let crystals = if Arc::ptr_eq(handle, &self.actor) {
            sim.alive_crystals()
        } else {
            0
        };
        let rules = sim.clock.rules();
        let mut guard = handle.lock().unwrap();
        let Some(actor) = guard.as_mut() else {
            return Ok(());
        };
        if actor.body.death_ticks >= 200 {
            return Ok(());
        }
        actor.body.ticks = actor.body.ticks.wrapping_add(1);
        actor.invulnerable = (actor.invulnerable - 1).max(0);
        if actor.body.health > 0. {
            if actor.body.phase != 10 {
                actor.route.sample_local(chunks, live, sim.dimension);
            }
            let before = actor.body;
            let shot = actor.fly(&targets, crystals, update, |p| {
                let [x, y, z] = before.pose.pos;
                distance(
                    [x, y + f64::from(8.0f32 * 0.85), z],
                    [p.pos[0], p.eye, p.pos[2]],
                ) <= 128. * 128.
                    && sim.dragon_sight(chunks, before.pose.pos, p)
            });
            let snapshot = actor.body;
            let walls = actor.walls.clone();
            let flame = snapshot.phase == 5 && actor.phase_ticks == 10;
            let contacts = actor.invulnerable <= 10;
            drop(guard);
            if let Some(target) = shot {
                sim.dragon_fireball(chunks, live, &before, target, self.fireball_events.get())?;
            }
            if flame {
                sim.dragon_flame(chunks, live, &before)?;
            }
            if contacts {
                sim.dragon_contacts(&snapshot, live);
                sim.dragon_mob_contacts(chunks, live, ground, &snapshot)?;
            }
            // No actor lock across the event bridge, loot, or block callbacks.
            let in_wall = walls.check(chunks, sim, ground, flow, &snapshot, |lo, hi| {
                let mut guard = handle.lock().unwrap();
                let actor = guard.as_mut().filter(|a| a.body.id == snapshot.id)?;
                Some(std::array::from_fn(|i| {
                    lo[i] + actor.random.next_bounded(hi[i] - lo[i] + 1)
                }))
            })?;
            if let Some(actor) = handle
                .lock()
                .unwrap()
                .as_mut()
                .filter(|a| a.body.id == snapshot.id)
            {
                actor.in_wall = in_wall;
            }
            return Ok(());
        }
        let before = actor.body.pose.pos;
        actor.body.death_ticks += 1;
        let t = actor.body.death_ticks;
        if t == 1 && !rules.mob_drops {
            actor.xp = 0;
        }
        let xp = actor.xp as f32;
        actor.body.pose.pos[1] += f64::from(0.1_f32);
        for part in &mut actor.body.parts {
            part[1] += f64::from(0.1_f32);
        }
        let after = actor.body.pose.pos;
        let source = actor.body.uuid;
        let credit = actor.credit;
        let killed = t == 1;
        let criterion = killed.then(|| actor.take_kill_criterion()).flatten();
        let origin = credit.map_or(OrbOrigin::EnvironmentalDeath(source), |trigger| {
            OrbOrigin::MobDeath { source, trigger }
        });
        drop(guard);
        if killed {
            if let Some((killer, event)) = criterion {
                sim.players.credit_gameplay(killer, || event);
            }
            if let Some(killer) = credit {
                sim.players.credit_mob(killer, "minecraft:ender_dragon");
            }
            sim.players.dragon_death(before, rules.global_sound_events);
        }
        if xp > 0. && t > 150 && t % 5 == 0 {
            let mut awards = vec![(before, (xp * 0.08) as i32, origin)];
            if t == 200 {
                awards.push((after, (xp * 0.2) as i32, origin));
            }
            ground.award_many(chunks, &awards)?;
        }
        Ok(())
    }
}

impl Actor {
    fn projectile_hit(
        &mut self,
        registry: &RegistrySnapshot,
        id: i32,
        shot: &mut crate::thrown::Thrown,
        damage: f32,
        cause: &str,
        player: bool,
        (credit, advancement): (Option<[u8; 16]>, Option<AdvancementHit<'_>>),
    ) -> bool {
        use crate::thrown::Kind;
        if self.body.phase == 9 {
            return false;
        }
        if matches!(self.body.phase, 5..=7) {
            match &mut shot.kind {
                Kind::Arrow(arrow) => {
                    arrow.fire = arrow.fire.max(20);
                    return false;
                }
                // The charge explodes and is discarded in the same contact.
                Kind::WindCharge => return false,
                _ => {}
            }
        }
        let scaled = self.part_damage(id, damage);
        if scaled < 0.01 {
            return false;
        }
        if player
            || crate::armor::tags::DamageTags::new(registry, cause)
                .has("minecraft:always_hurts_ender_dragons")
        {
            self.hurt(id, damage, shot.owner, credit, advancement);
        }
        true
    }

    fn part_damage(&self, id: i32, raw: f32) -> f32 {
        if matches!(id - self.body.id, 1 | 2) {
            raw
        } else {
            raw * 0.25 + raw.min(1.)
        }
    }

    fn hurt(
        &mut self,
        id: i32,
        raw: f32,
        player: i32,
        credit: Option<[u8; 16]>,
        advancement: Option<AdvancementHit<'_>>,
    ) -> Option<f32> {
        let damage = self.part_damage(id, raw);
        if self.body.health <= 0. || self.body.phase == 9 || damage < 0.01 {
            return None;
        }
        let applied = if self.invulnerable > 10 {
            if damage <= self.last_hurt {
                return Some(0.);
            }
            damage - self.last_hurt
        } else {
            self.invulnerable = 20;
            self.body.attacker = (player > 0).then_some(player);
            self.body.crystal = None;
            self.body.hurts = self.body.hurts.wrapping_add(1);
            damage
        };
        if credit.is_some() {
            self.credit = credit;
        }
        self.last_hurt = damage;
        let previous = self.body.health;
        self.body.health = (previous - applied).max(0.);
        if self.body.sitting() {
            self.sitting_damage += previous - self.body.health;
            if self.sitting_damage > 50. {
                if self.change(4) {
                    self.sitting_damage = 0.;
                }
            }
        } else if self.body.health == 0. {
            self.body.health = 1.;
            self.change(9);
        }
        self.killing_blow = None;
        if let Some((credit, hit)) = credit.zip(advancement) {
            hit.players.credit_gameplay(credit, || OwnerEvent::Hurt {
                victim: criterion_dragon(self.body),
                source: hit.source.clone(),
                damage: CriterionDamage {
                    dealt: damage,
                    taken: applied,
                    blocked: false,
                },
            });
            if self.body.health == 0. || self.body.phase == 9 {
                self.killing_blow = Some((credit, hit.source));
            }
        }
        Some(previous - self.body.health)
    }

    fn take_kill_criterion(&mut self) -> Option<([u8; 16], OwnerEvent)> {
        if self.body.health != 0. {
            return None;
        }
        let (player, source) = self.killing_blow.take()?;
        Some((
            player,
            OwnerEvent::Killed {
                victim: criterion_dragon(self.body),
                source,
                near_catalyst: false,
            },
        ))
    }

    fn on_crystal_destroyed(
        &mut self,
        registry: &RegistrySnapshot,
        id: i32,
        holding_player: Option<Target>,
        attacker: i32,
        owners: &std::collections::HashMap<[u8; 16], i32>,
        crystals: usize,
        advancement: Option<AdvancementHit<'_>>,
    ) {
        if self.nearest.is_some_and(|(crystal, _)| crystal == id) {
            self.nearest = None;
            let cause = holding_player.map_or(attacker, |p| p.id);
            let credit = owners
                .iter()
                .find_map(|(uuid, n)| (*n == cause).then_some(*uuid));
            let prior = self.body.hurts;
            let damage = if credit.is_some() {
                "minecraft:player_explosion"
            } else {
                "minecraft:explosion"
            };
            if credit.is_some()
                || crate::armor::tags::DamageTags::new(registry, damage)
                    .has("minecraft:always_hurts_ender_dragons")
            {
                self.hurt(self.body.id + 1, 10., cause, credit, advancement);
            }
            if prior != self.body.hurts {
                self.body.crystal = Some(id);
            }
        }
        if self.body.phase == 0
            && let Some(target) = holding_player.filter(|p| p.vulnerable)
        {
            self.strafe(target, crystals);
        }
    }
}

fn crystal_destroyer(
    players: &[Target],
    position: Point,
    attacker: i32,
    peaceful: bool,
) -> Option<Target> {
    players
        .iter()
        .find(|p| p.id == attacker)
        .copied()
        .or_else(|| {
            if peaceful {
                return None;
            }
            // The Canvas query has no targeting entity, so its range is ignored.
            nearest(
                players,
                position.map(f64::floor),
                f64::INFINITY,
                f64::INFINITY,
            )
        })
}

impl mobs::Simulation {
    /// Called after releasing the crystal and explosion guards. Obtain roster
    /// and crystal snapshots before taking the fight actor lock.
    pub(in crate::play::world) fn dragon_crystal_destroyed(
        &self,
        id: i32,
        position: Point,
        attacker: i32,
    ) {
        let Some(runtime) = self.dragon.upgrade() else {
            return;
        };
        if runtime.ritual.destroyed(id) {
            return;
        }
        if runtime.viewers.load(Ordering::Acquire) == 0 {
            return;
        }
        let players = self.players.mob_targets();
        let owners = self.players.shot_owners();
        let crystals = self.alive_crystals();
        let mut guard = runtime.actor.lock().unwrap();
        let Some(actor) = guard.as_mut().filter(|a| a.body.health > 0.) else {
            return;
        };
        let holding_player = crystal_destroyer(
            &players,
            position,
            attacker,
            self.difficulty() == crate::properties::Difficulty::Peaceful,
        );
        let player = holding_player.map_or(attacker, |p| p.id);
        let advancement = owners
            .iter()
            .find_map(|(uuid, actor)| (*actor == player).then_some(*uuid))
            .and_then(|uuid| {
                AdvancementHit::player(
                    self,
                    uuid,
                    "minecraft:player_explosion",
                    Some(CriterionEntity::identity(
                        id,
                        "minecraft:end_crystal",
                        position,
                    )),
                )
            });
        actor.on_crystal_destroyed(
            &self.registry,
            id,
            holding_player,
            attacker,
            &owners,
            crystals,
            advancement,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Command, CommandSet};
    use crate::level::MountedJava;
    use crate::play::{PlaySettings, Roster};

    #[cfg(target_os = "linux")]
    mod recovery {
        use super::*;
        use crate::auxiliary::EntityChunk;
        use crate::storage::{self, Compression, RegionChunk, RegionPos};

        const FEET: Point = [0., 128., 0.];
        const REFERENCED: [u8; 16] = [7; 16];
        const SURVIVOR: [u8; 16] = [8; 16];

        fn arena(root: &Path, dragon: Option<[u8; 16]>) -> io::Result<(World, Executor)> {
            std::fs::rename(crate::play::world::tests::java_world(root), root.join("region"))?;
            let end = root.join("DIM1");
            let region = end.join("region");
            std::fs::create_dir_all(&region)?;
            let sides = [(-1, -4..0), (0, 0..5)];
            for (x, columns) in &sides {
                for (z, rows) in &sides {
                    let mut chunks = Vec::new();
                    for cx in columns.clone() {
                        for cz in rows.clone() {
                            chunks.push(ChunkData::new_flat(
                                ChunkPos::new(cx, cz), 0, 16, &[], "minecraft:the_end",
                            ).map_err(io::Error::other)?);
                        }
                    }
                    let pos = RegionPos { x: *x, z: *z };
                    storage::write_new_chunks(&region, pos, &chunks, Compression::Deflate, 1)?;
                }
            }
            if let Some(uuid) = dragon {
                let entities = end.join("entities");
                std::fs::create_dir(&entities)?;
                let mut chunk = EntityChunk::new(CENTER);
                chunk.insert(EntityRecord::create(
                    "minecraft:ender_dragon",
                    uuid,
                    EntityPose {
                        pos: FEET,
                        ..Default::default()
                    },
                )?)?;
                storage::replace_inline(
                    &entities,
                    RegionChunk {
                        chunk: CENTER,
                        timestamp: 1,
                        compression: Compression::Deflate,
                        bytes: &crate::nbt::write_file(chunk.as_nbt()).map_err(io::Error::other)?,
                    },
                )?;
            }

            let mount = MountedJava::primary(root)?
                .dimension(BuiltinDimension::End)?
                .unwrap();
            let settings = PlaySettings::default();
            let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
            let (mut world, executor) = World::start_java(mount, &settings, Some(&registry))?;
            world.registry = Some(registry);
            let fields = [
                ("dragon_uuid", Tag::IntArray(vec![i32::from_be_bytes([7; 4]); 4])),
                ("exit_portal_location", Tag::IntArray(vec![0, 64, 0])),
                ("needs_state_scanning", Tag::Byte(0)),
            ]
            .into_iter()
            .collect();
            let document = [
                ("DataVersion", Tag::Int(DATA_VERSION)),
                ("data", Tag::Compound(fields)),
            ]
            .into_iter()
            .collect();
            saved::write_saved(&end, FILE, &document)?;
            *world.dragon_fight.lock().unwrap() = Fight::open(Some(&document), 0);
            Ok((world, executor))
        }

        fn install_simulation(world: &mut World) -> io::Result<Arc<Window>> {
            let root = world.save.root().to_path_buf();
            let settings = PlaySettings::default();
            let registry = world.registry.clone().unwrap();
            let window = world.window(CENTER, None)?;
            let control = world.live.control(CENTER).unwrap();
            control.post(crate::tick::Action::Pause).unwrap();
            world.call(CENTER, |_| ())?;
            world.call(CENTER, |_| ())?;
            assert!(control.is_frozen());
            world.time = Some(crate::play::time::Time::start(&root, &registry, world, None)?);
            world.install_ground(
                &root,
                registry.clone(),
                settings.drop_settings,
                settings.orb_settings,
            )?;
            world.install_mobs(&root, registry, Roster::default().entities(), &settings, false)?;
            Ok(window)
        }

        fn tick_fight(world: &Arc<World>, ticks: usize) -> io::Result<()> {
            let battle = world.clone();
            world.call(CENTER, move |chunks| {
                assert!(chunks.ticks_entities(&battle.live, CENTER));
                for _ in 0..ticks {
                    battle.dragon.tick(
                        chunks,
                        &battle.live,
                        battle.mobs.get().unwrap(),
                        battle.ground.get().unwrap(),
                        None,
                    )?;
                }
                Ok(())
            })?
        }

        #[test]
        fn stale_dragon_reference_replaces_once_after_1200_viewed_arena_ticks() -> io::Result<()> {
            let dir = tempfile::tempdir()?;
            let (mut world, executor) = arena(dir.path(), None)?;
            let mut first = None;
            world.refresh_dragon_ticket(&mut first, FEET)?;
            assert!(first.is_none());
            let _arena = install_simulation(&mut world)?;
            let world = Arc::new(world);
            let mut second = None;
            world.refresh_dragon_ticket(&mut first, FEET)?;
            world.refresh_dragon_ticket(&mut second, FEET)?;
            assert!(first.is_some() && second.is_some());
            tick_fight(&world, 1199)?;
            world.refresh_dragon_ticket(&mut first, FEET)?;
            world.refresh_dragon_ticket(&mut second, FEET)?;
            assert!(world.dragons().is_empty());

            drop(first.take());
            drop(second.take());
            tick_fight(&world, 10)?;
            world.refresh_dragon_ticket(&mut first, FEET)?;
            world.refresh_dragon_ticket(&mut second, FEET)?;
            assert!(world.dragons().is_empty());

            tick_fight(&world, 1)?;
            world.refresh_dragon_ticket(&mut first, FEET)?;
            let replacement = world.fight_dragon().unwrap();
            world.refresh_dragon_ticket(&mut second, FEET)?;
            assert_eq!(world.dragons().len(), 1);
            assert_eq!(world.fight_dragon().unwrap().id, replacement.id);
            assert_ne!(replacement.uuid, REFERENCED);
            let document = saved::read_saved(world.save.root(), FILE)?.unwrap();
            let Some(Tag::Compound(record)) = document.get(ENTITY) else {
                panic!("replacement should be checkpointed inline");
            };
            assert_eq!(EntityRecord::read(record)?.uuid, replacement.uuid);
            executor.shutdown().unwrap();
            Ok(())
        }

        #[test]
        fn stale_dragon_reference_adopts_survivor_at_timeout() -> io::Result<()> {
            let dir = tempfile::tempdir()?;
            let (mut world, executor) = arena(dir.path(), Some(SURVIVOR))?;
            let _arena = install_simulation(&mut world)?;
            let world = Arc::new(world);
            let mut ticket = None;
            world.refresh_dragon_ticket(&mut ticket, FEET)?;
            assert!(world.fight_dragon().is_none());
            let original = world.dragons()[0];
            assert_eq!(original.uuid, SURVIVOR);
            tick_fight(&world, 1200)?;
            world.refresh_dragon_ticket(&mut ticket, FEET)?;
            assert_eq!(world.fight_dragon().unwrap().id, original.id);
            assert_eq!(world.dragons().len(), 1);
            world.save_dragon()?;
            let document = saved::read_saved(world.save.root(), FILE)?.unwrap();
            assert_eq!(
                Fight::open(Some(&document), 0).unwrap().external_uuid(),
                Some(SURVIVOR)
            );
            executor.shutdown().unwrap();
            Ok(())
        }

        #[test]
        fn referenced_dragon_activates_before_recovery_timeout() -> io::Result<()> {
            let dir = tempfile::tempdir()?;
            let (mut world, executor) = arena(dir.path(), Some(REFERENCED))?;
            let mut ticket = None;
            world.refresh_dragon_ticket(&mut ticket, FEET)?;
            assert!(ticket.is_none());
            let _arena = install_simulation(&mut world)?;
            assert!(world.dragons().is_empty());
            world.refresh_dragon_ticket(&mut ticket, FEET)?;
            assert_eq!(world.fight_dragon().unwrap().uuid, REFERENCED);
            assert_eq!(world.dragons().len(), 1);
            executor.shutdown().unwrap();
            Ok(())
        }
    }

    #[test]
    fn phase_listener_reads_old_dragon_before_replacement_is_published() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let settings = PlaySettings::default();
        let (world, executor) = World::configured(root.path(), &settings)?;
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let key = world.spawn().chunk();
        let (_view, _) = world.watch(key)?;
        let (send, events) = std::sync::mpsc::channel();
        let runtime = Arc::downgrade(&world.dragon);
        world.install_dragon_phase_events(Some(Arc::new(move |event| {
            let body = runtime.upgrade().unwrap().active_dragon().unwrap();
            send.send((body.id, body.phase, event.previous, event.proposed))
                .unwrap();
            Some(5)
        })));

        let record = EntityRecord::create(
            "minecraft:ender_dragon",
            [1; 16],
            EntityPose {
                pos: [f64::from(key.x * 16) + 8., 80., f64::from(key.z * 16) + 8.],
                ..Default::default()
            },
        )?;
        world.dragon.insert(Actor::independent(100, &record, &registry, false)?);
        let (_, handle) = world.dragon.locate(100).unwrap();
        world.call(key, move |_| {
            handle.lock().unwrap().as_mut().unwrap().change(0);
        })?;
        assert_eq!(events.try_recv().unwrap(), (100, 10, 10, 0));
        assert_eq!(world.dragon().unwrap().phase, 5);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn dragon_scoreboard_tags_survive_a_cancelled_phase_callback() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let server = crate::play::LocalServer::with_settings(
            root.path(), 0, registry.clone(), PlaySettings::default(),
        )?;
        let world = &server.world;
        let access = world.access();
        let key = ChunkPos::new(0, 0);
        let (_view, _) = world.watch(key)?;
        world.install_dragon_phase_events(Some(Arc::new(move |event| {
            let (id, hash) = EventData::key(event.id, event.dragon.uuid);
            let read = || access.plugin_scoreboard_tags(id, hash, None, true).ok().unwrap();
            let mut tags = EntityTags::read(&read());
            assert_eq!(tags.names(), ["initial"]);
            assert!(tags.remove("initial"));
            assert!(tags.add("listener"));
            let mut fields = Compound::new();
            tags.write(&mut fields);
            assert!(access.plugin_scoreboard_tags(id, hash, Some(fields), true).is_ok());
            assert_eq!(EntityTags::read(&read()).names(), ["listener"]);
            None
        })));
        let pose = EntityPose { pos: [4.5, 100., 4.5], ..Default::default() };
        let uuid = [4; 16];
        let mut record = EntityRecord::create("minecraft:ender_dragon", uuid, pose)?;
        record.insert("Tags", Tag::List(vec![Tag::String("initial".into())]));
        world.dragon.insert(Actor::independent(100, &record, &registry, false)?);
        let (_, handle) = world.dragon.locate(100).unwrap();
        world.call(key, move |_| {
            let mut guard = handle.lock().unwrap();
            let actor = guard.as_mut().unwrap();
            assert!(!actor.change(0));
            assert_eq!(actor.body.phase, 10);
            assert_eq!(EntityTags::read(&actor.record().unwrap()).names(), ["listener"]);
        })?;
        let (id, hash) = EventData::key(100, uuid);
        let fields = world.access().plugin_scoreboard_tags(id, hash, None, false).ok().unwrap();
        assert_eq!(EntityTags::read(&fields).names(), ["listener"]);
        Ok(())
    }

    #[test]
    fn perched_flame_veto_keeps_proposed_cloud_out_of_world() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let settings = PlaySettings {
            paper_events: crate::play::PaperEvents {
                dragon_flame: Some(Arc::new({
                    let seen = seen.clone();
                    move |event| {
                        assert_eq!(event.dragon_id, 100);
                        assert_eq!(event.dragon_uuid, [1; 16]);
                        assert_ne!(event.cloud_id, event.dragon_id);
                        let mut calls = seen.lock().unwrap();
                        calls.push(event.cloud_uuid);
                        calls.len() == 2
                    }
                })),
                ..Default::default()
            },
            ..Default::default()
        };
        let (mut world, executor) = World::configured(directory.path(), &settings)?;
        world.registry = Some(registry.clone());
        world.time = Some(crate::play::time::Time::start(
            directory.path(), &registry, &world, None,
        )?);
        world.install_ground(directory.path(), registry.clone(), settings.drop_settings, settings.orb_settings)?;
        let roster = Roster::default();
        world.install_mobs(directory.path(), registry.clone(), roster.entities(), &settings, false)?;
        let world = Arc::new(world);
        world.bind_projectile_gateways();

        let key = world.spawn().chunk();
        let (_view, _) = world.watch(key)?;
        let pos = [f64::from(key.x) * 16. + 8., 85., f64::from(key.z) * 16. + 8.];
        let fields = EntityRecord::create("minecraft:ender_dragon", [1; 16], EntityPose {
            pos, ..Default::default()
        })?;
        let mut actor = Actor::independent(100, &fields, &registry, false)?;
        actor.change(5);
        actor.body.parts[0] = [pos[0] + 2., pos[1], pos[2]];
        let dragon = actor.body;
        for count in 1..=2 {
            let current = world.clone();
            world.call(key, move |chunks| {
                current.mobs.get().unwrap().dragon_flame(chunks, &current.live, &dragon)
            })??;
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), count);
            let clouds = world.cloud_snapshot(key);
            assert!(clouds.iter().all(|cloud| cloud.uuid != seen[0]));
            assert_eq!(clouds.len(), count - 1);
            if count == 2 {
                assert_eq!(clouds[0].uuid, seen[1]);
                assert_eq!(clouds[0].radius, 5.);
            }
        }
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn dragon_fireball_veto_prevents_publication_and_launch_sound() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings::default();
        let roster = Roster::default();
        let (mut world, executor) = World::open(directory.path(), TickRate::default())?;
        world.registry = Some(registry.clone());
        world.time = Some(crate::play::time::Time::start(
            directory.path(),
            &registry,
            &world,
            None,
        )?);
        world.install_ground(
            directory.path(),
            registry.clone(),
            settings.drop_settings,
            settings.orb_settings,
        )?;
        world.install_mobs(
            directory.path(),
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let world = Arc::new(world);
        world.bind_projectile_gateways();
        world.effects.attach(roster.entities())?;

        let pose = world.spawn();
        let key = pose.chunk();
        let (_view, _) = world.watch(key)?;
        let slot = roster
            .reserve(
                &world,
                &crate::play::Profile {
                    id: [42; 16],
                    name: "DragonProbe".into(),
                    properties: Vec::new(),
                },
            )?
            .unwrap();
        slot.stage(
            pose,
            Default::default(),
            crate::properties::GameMode::Creative,
            Default::default(),
        );
        slot.set_mob_active(true);
        let control = world.live.control(key).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(key, |_| ())?;
        world.call(key, |_| ())?;
        assert!(control.is_frozen());

        let mut origin = pose.pos;
        origin[1] += 6.;
        let fields = EntityRecord::create(
            "minecraft:ender_dragon",
            [1; 16],
            EntityPose {
                pos: origin,
                ..Default::default()
            },
        )?;
        let mut dragon = Actor::independent(100, &fields, &registry, false)?;
        dragon.change(1);
        let dragon = dragon.body;
        let sound_count = || -> io::Result<usize> {
            Ok(slot
                .effects
                .drain(false)?
                .into_iter()
                .filter(|packet| packet.id == 47 && packet.payload.starts_with(&1017i32.to_be_bytes()))
                .count())
        };

        for allow in [false, true] {
            let proposed = Arc::new(Mutex::new(None));
            let event: crate::play::DragonFireballEvents = Arc::new({
                let proposed = proposed.clone();
                move |event| {
                    assert_eq!(event.dragon_id, dragon.id);
                    assert_eq!(event.dragon_uuid, dragon.uuid);
                    assert_ne!(event.fireball_id, dragon.id);
                    assert!(event.chunks.contains_key(&event.fireball_pose.chunk()));
                    *proposed.lock().unwrap() = Some(event.fireball_uuid);
                    allow
                }
            });
            let current = world.clone();
            world.call(key, move |chunks| {
                let mut target = dragon.pose.pos;
                target[0] += 10.;
                current.mobs.get().unwrap().dragon_fireball(
                    chunks,
                    &current.live,
                    &dragon,
                    target,
                    Some(&event),
                )
            })??;
            let uuid = proposed.lock().unwrap().expect("launch event");
            let shots = world.shot_snapshot(key);
            assert_eq!(shots.iter().any(|shot| shot.uuid == uuid), allow);
            assert_eq!(sound_count()?, usize::from(allow));
        }
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn unlinked_crystal_uses_the_destroyed_position_for_strafe() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let fields =
            EntityRecord::create("minecraft:ender_dragon", [1; 16], EntityPose::default())?;
        let mut actor = Actor::independent(100, &fields, &registry, false)?;
        actor.change(0);
        let linked = (20, [-160., 64., 0.]);
        actor.nearest = Some(linked);
        let player = |id, x| Target {
            id,
            pos: [x, 64., 0.],
            vulnerable: true,
            lures: 0,
            tempt_range: 0.,
            eye: 65.62,
            body: crate::registry::CollisionBox {
                min: [x - 0.3, 64., -0.3],
                max: [x + 0.3, 65.8, 0.3],
            },
        };
        let players = [player(1, -160.), player(2, 180.)];
        let destroyed = [100.8, 64., 0.];
        let resolved = crystal_destroyer(&players, destroyed, -1, false);
        actor.on_crystal_destroyed(&registry, 21, resolved, -1, &Default::default(), 1, None);
        assert_eq!(actor.body.phase, 1);
        assert_eq!(actor.prey, Some(2));
        assert_eq!(actor.nearest, Some(linked));
        assert_eq!(actor.body.health, 200.);
        assert_eq!(
            crystal_destroyer(&players, destroyed, 1, false).unwrap().id,
            1
        );
        assert!(crystal_destroyer(&players, destroyed, -1, true).is_none());
        Ok(())
    }

    #[test]
    fn dragon_killing_blow_preserves_the_accepted_source_through_dying_phase() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let fields =
            EntityRecord::create("minecraft:ender_dragon", [1; 16], EntityPose::default())?;
        let mut dragon = Actor::independent(100, &fields, &registry, false)?;
        dragon.change(0);
        let root = tempfile::tempdir()?;
        let (world, executor) = World::configured(root.path(), &PlaySettings::default())?;
        let roster = Roster::default();
        let players = roster.entities();
        let credit = [2; 16];
        let slot = roster
            .reserve(
                &world,
                &crate::play::Profile {
                    id: credit,
                    name: "DragonCriteria".into(),
                    properties: vec![],
                },
            )?
            .unwrap();
        let hit = || AdvancementHit {
            players: &players,
            source: CriterionSource {
                cause: "minecraft:arrow",
                attacker: Some(CriterionEntity::identity(3, "minecraft:player", [0.; 3])),
                projectile: Some(CriterionEntity::identity(4, "minecraft:arrow", [0.; 3])),
                direct: false,
            },
        };
        dragon.body.health = 10.;
        assert_eq!(dragon.hurt(101, 4., 3, Some(credit), Some(hit())), Some(4.));
        assert_eq!(dragon.hurt(101, 4., 3, Some(credit), Some(hit())), Some(0.));
        assert!(dragon.killing_blow.is_none());
        assert_eq!(
            dragon.hurt(101, 12., 3, Some(credit), Some(hit())),
            Some(5.)
        );
        assert_eq!(dragon.body.phase, 9);
        assert_eq!(dragon.hurt(101, 20., 3, Some(credit), Some(hit())), None);
        assert!(dragon.take_kill_criterion().is_none());
        dragon.body.health = 0.;
        let (killer, kill) = dragon.take_kill_criterion().unwrap();
        assert_eq!(killer, credit);
        players.credit_gameplay(killer, || kill);
        assert!(dragon.take_kill_criterion().is_none());

        let events = slot.take_gameplay_criteria();
        let [(_, first), (_, lethal), (_, killed)] = events.as_slice() else {
            panic!("expected two accepted hits and one kill");
        };
        for (event, dealt, taken) in [(first, 4., 4.), (lethal, 12., 8.)] {
            let OwnerEvent::Hurt {
                victim: CriterionEntity::Other(victim),
                source,
                damage,
            } = event
            else {
                panic!("expected typed dragon damage");
            };
            assert_eq!(victim.kind, "minecraft:ender_dragon");
            assert_eq!(damage.dealt, dealt);
            assert_eq!(damage.taken, taken);
            assert!(!damage.blocked);
            assert!(!source.direct);
        }
        let OwnerEvent::Killed {
            victim: CriterionEntity::Other(victim),
            source,
            near_catalyst: false,
        } = killed
        else {
            panic!("expected typed dragon kill");
        };
        assert_eq!(victim.kind, "minecraft:ender_dragon");
        assert_eq!(source.cause, "minecraft:arrow");
        assert!(!source.direct);
        assert!(source.projectile.is_some());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn dragon_swept_arrows_hit_parts_and_perched_tridents_ignite() -> io::Result<()> {
        use crate::thrown::{Hit, Kind, Thrown};

        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let fields =
            EntityRecord::create("minecraft:ender_dragon", [1; 16], EntityPose::default())?;
        let mut dragon = Actor::independent(100, &fields, &registry, false)?;
        dragon.change(0);
        dragon.body.parts = [[0., 64., 20.]; 8];
        dragon.body.parts[0] = [8., 64., 8.];
        dragon.body.parts[2] = [8., 64., 3.];
        let air = registry.default_block_state("minecraft:air").unwrap();
        let sweep = |trident, z| -> io::Result<Thrown> {
            use crate::player_data::Item;
            let pose = EntityPose {
                pos: [4., 64.5, z],
                motion: [8., 0., 0.],
                ..Default::default()
            };
            let mut shot = if trident {
                Thrown::player_trident(10, 1, pose, Item::new("minecraft:trident", 1)?)?
            } else {
                Thrown::bow(
                    10,
                    1,
                    pose,
                    Item::new("minecraft:bow", 1)?,
                    false,
                    false,
                    Item::new("minecraft:arrow", 1)?,
                )?
            };
            assert!(shot.step_in_world(
                &registry,
                None,
                |_| Some(air),
                dragon.body.projectile_parts(shot.owner).collect::<Vec<_>>(),
                |_| panic!("air fixture covers the entire sweep"),
                None
            ));
            Ok(shot)
        };
        let mut arrow = sweep(false, 8.)?;
        let mut body_arrow = sweep(false, 3.)?;
        let mut trident = sweep(true, 8.)?;
        let mut hover_arrow = arrow.clone();
        assert_eq!(arrow.hit, Some(Hit::Entity(101)));
        assert_eq!(body_arrow.hit, Some(Hit::Entity(103)));
        assert_eq!(trident.hit, Some(Hit::Entity(101)));
        assert_eq!(dragon.body.projectile_parts(100).count(), 0);

        assert!(dragon.projectile_hit(
            &registry,
            101,
            &mut arrow,
            8.,
            "minecraft:arrow",
            true,
            (Some([2; 16]), None)
        ));
        assert_eq!(dragon.body.health, 192.);
        dragon.invulnerable = 0;
        assert!(dragon.projectile_hit(
            &registry,
            103,
            &mut body_arrow,
            8.,
            "minecraft:arrow",
            true,
            (None, None)
        ));
        assert_eq!(dragon.body.health, 189.);

        dragon.change(6);
        assert!(!dragon.projectile_hit(
            &registry,
            101,
            &mut trident,
            10.,
            "minecraft:trident",
            true,
            (None, None)
        ));
        assert!(matches!(trident.kind, Kind::Arrow(a) if a.fire == 20));
        assert_eq!(dragon.body.health, 189.);
        dragon.invulnerable = 0;
        dragon.change(10);
        assert!(dragon.projectile_hit(
            &registry,
            101,
            &mut hover_arrow,
            8.,
            "minecraft:arrow",
            true,
            (None, None)
        ));
        assert_eq!(dragon.body.health, 181.);
        Ok(())
    }

    #[test]
    fn dragon_perched_scan_and_charge_skip_obstructed_targets() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let fields =
            EntityRecord::create("minecraft:ender_dragon", [1; 16], EntityPose::default())?;
        let target = |id, [x, z]: [f64; 2]| Target {
            id,
            pos: [x, 0., z],
            vulnerable: true,
            lures: 0,
            tempt_range: 0.,
            eye: 1.62,
            body: crate::registry::CollisionBox {
                min: [x, 0., z],
                max: [x + 0.6, 1.8, z + 0.6],
            },
        };
        let mut dragon = Actor::independent(100, &fields, &registry, false)?;
        dragon.change(6);
        dragon.phase_ticks = 25;
        let near = target(1, [10., 0.]);
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let air = registry.default_block_state("minecraft:air").unwrap();
        let sight = |p: &Target| {
            crate::targeting::clear_path(
                &registry,
                [0., 6.8, 0.],
                [p.pos[0], p.eye, p.pos[2]],
                |[x, y, _]| Some(if x == 5 && y < 10 { stone } else { air }),
            ) == Some(true)
        };
        assert!(!sight(&near));
        dragon.think(&[near], 0, &sight, &mut None);
        assert_eq!(dragon.body.phase, 6);
        dragon.think(&[near, target(2, [0., 15.])], 0, &sight, &mut None);
        assert_eq!(dragon.body.phase, 7);

        dragon.change(6);
        dragon.phase_ticks = 99;
        let far = target(2, [0., 30.]);
        dragon.think(&[near, target(3, [30., 0.])], 0, &sight, &mut None);
        assert_eq!(dragon.body.phase, 4);
        dragon.change(6);
        dragon.phase_ticks = 99;
        dragon.think(&[near, far], 0, &sight, &mut None);
        assert_eq!(dragon.body.phase, 8);
        assert_eq!(dragon.target, Some(far.pos));
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn independent_summon_ender_dragon_hover_and_explicit_phase() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::rename(
            crate::play::world::tests::java_world(root),
            root.join("region"),
        )?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings::default();
        let roster = Roster::default();
        let key = ChunkPos::new(-1, 0);
        let origin = [-6.5, 94., 8.5];
        for round in 0..2 {
            let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
            world.registry = Some(registry.clone());
            world.time = Some(crate::play::time::Time::start(
                root, &registry, &world, None,
            )?);
            world.install_ground(
                root,
                registry.clone(),
                settings.drop_settings,
                settings.orb_settings,
            )?;
            let (view, _) = world.watch(key)?;
            let control = world.live.control(key).unwrap();
            control.post(crate::tick::Action::Pause).unwrap();
            world.call(key, |_| ())?;
            world.call(key, |_| ())?;
            assert!(control.is_frozen());
            world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;
            let world = Arc::new(world);
            world.bind_projectile_gateways();
            if round == 0 {
                for line in [
                    "/summon minecraft:ender_dragon",
                    "/summon minecraft:ender_dragon ~ ~ ~ {DragonPhase:6,Health:137f}",
                ] {
                    let Command::Summon { entity, pos } =
                        CommandSet::all().parse(line, origin, &registry).unwrap()
                    else {
                        panic!()
                    };
                    let id = world.summon_command(&view, &entity, pos)?;
                    assert!(world.dragon.locate(id + 8).is_some());
                }
            } else {
                world
                    .ground
                    .get()
                    .unwrap()
                    .activate_java_entities(world.mobs.get().unwrap())?;
            }
            assert!(world.fight_dragon().is_none());
            let mut dragons = world.dragons();
            dragons.sort_by_key(|d| d.phase);
            assert_eq!(dragons.len(), 2);
            assert_eq!((dragons[0].phase, dragons[0].health), (6, 137.));
            assert_eq!((dragons[1].phase, dragons[1].pose.pos), (10, origin));
            assert!(dragons[0].id.abs_diff(dragons[1].id) >= 9);
            let w = world.clone();
            world.call(key, move |chunks| {
                w.dragon.tick(
                    chunks,
                    &w.live,
                    w.mobs.get().unwrap(),
                    w.ground.get().unwrap(),
                    None,
                )
            })??;
            let hover = world.dragons().into_iter().find(|d| d.phase == 10).unwrap();
            assert_eq!(hover.ticks, dragons[1].ticks + 1);
            assert_eq!(hover.pose.pos, origin);
            assert_ne!(hover.parts[6], hover.pose.pos);
            world.save_ground()?;
            executor.shutdown().unwrap();
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn foreign_java_dragon_fight_adopts_matching_region_record() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let pose = EntityPose {
            pos: [1500., 86., -40.],
            ..Default::default()
        };
        let mut record = EntityRecord::create("minecraft:ender_dragon", [7; 16], pose)?;
        record.insert("DragonPhase", Tag::Int(10));
        record.insert("CustomName", Tag::String("Visitor".into()));
        record.insert("Bukkit.expToDrop", Tag::Int(731));
        let fields = [
            ("dragon_uuid", record.get("UUID").unwrap().clone()),
            ("exit_portal_location", Tag::IntArray(vec![0, 64, 0])),
            ("gateways", Tag::IntArray(vec![3, 4, 5])),
            ("needs_state_scanning", Tag::Byte(0)),
            ("respawn_crystals", Tag::List(vec![])),
            ("other_field", Tag::Long(44)),
        ]
        .into_iter()
        .collect();
        let root = [
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("data", Tag::Compound(fields)),
        ]
        .into_iter()
        .collect();
        let fight = Fight::open(Some(&root), 9).unwrap();
        let runtime = Runtime::default();
        runtime.insert(Actor::independent(20, &record, &registry, true)?);
        assert!(runtime.recovery_candidate([6; 16], false).is_none());
        let id = runtime
            .recovery_candidate(fight.external_uuid().unwrap(), false)
            .unwrap();
        assert!(runtime.adopt(id, Route::independent(), false, |_| Ok(()))?);
        assert_eq!(runtime.bodies().len(), 1);
        let actor = runtime.java_actors().pop().unwrap();
        assert_eq!(
            (actor.body.phase, actor.body.pose.pos, actor.body.uuid),
            (10, pose.pos, [7; 16])
        );
        assert_eq!(actor.record()?.get("CustomName"), record.get("CustomName"));
        assert_eq!(actor.xp, 731);
        assert_eq!(
            saved::data(&fight.store(Some(&root)))?.get("other_field"),
            Some(&Tag::Long(44))
        );
        Ok(())
    }
}
