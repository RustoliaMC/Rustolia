//! Owner-local FishingHooks. A login has at most one cast. A hook is
//! unsaved and disappears on holder loss, disconnect or a region split
//! separating it from its owner. Never retain the index across callbacks.
use super::*;
use crate::play::roster::{Pose, Slot};
use crate::player_data::Item;
use crate::random::{RandomSource, XoroshiroRandomSource};

mod bite;
mod motion;
mod pull;

type Pos = [i32; 3];
type Point = [f64; 3];

#[derive(Clone)]
pub(in crate::play) struct Bobber {
    pub id: i32,
    pub uuid: [u8; 16],
    pub owner: i32,
    pub pose: EntityPose,
    pub ticks: i32,
    pub biting: bool,
    pub hooked: i32,
    pub impulse_revision: u32,
    /// Pairing holds this until removal, so a fast reel still delivers
    /// the target metadata and animation in order on each connection.
    pub pulled: Arc<AtomicI32>,
}

#[derive(Clone)]
pub(super) struct Hook {
    bobber: Bobber,
    player: [u8; 16],
    cell: Weak<Snapshot>,
    random: XoroshiroRandomSource,
    luck: i32,
    lure: i32,
    bobbing: bool,
    left_owner: bool,
    last_deflector: Option<[u8; 16]>,
    attached_to_entity: bool,
    life: i32,
    open_water: bool,
    dry: i32,
    fishing: events::FishingState,
    angle: f32,
    nibble: i32,
    retrieved: bool,
    retrieving: bool,
}

#[derive(Clone, Copy)]
struct EventHook<'a> {
    id: i32,
    owner: &'a TickWorld,
    hook: &'a std::cell::RefCell<Hook>,
    retrieve: &'a dyn Fn(&str) -> Result<i32, PluginBlockError>,
}

scoped_tls_hkt::scoped_thread_local!(static EVENT_HOOK: for<'a> EventHook<'a>);

fn active_cast(owner: Option<Point>, hook: Point, local: bool, distance: f32) -> bool {
    local && owner.is_some_and(|pos| in_range(pos, hook, distance))
}

fn in_range(a: Point, b: Point, distance: f32) -> bool {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f64>()
        <= f64::from(distance).powi(2)
}

impl Simulation {
    pub(super) fn plugin_fishing_views(&self, id: i32, views: &mut Vec<PluginEntityView>) {
        for hook in self
            .hooks
            .lock()
            .unwrap()
            .values()
            .filter(|hook| hook.cell.strong_count() > 0 && (id == 0 || hook.bobber.id == id))
        {
            let bobber = &hook.bobber;
            views.push(PluginEntityView::new(
                bobber.id,
                bobber.uuid,
                "minecraft:fishing_bobber",
                bobber.pose,
                [0.25; 2],
            ));
        }
    }
}

impl WorldAccess {
    pub fn plugin_fishing_view(&self, id: i32) -> Option<[i32; 15]> {
        if EVENT_HOOK.is_set()
            && let Some(view) = EVENT_HOOK.with(|event| {
                if id == event.id && std::ptr::eq(self.live.as_ref(), event.owner) {
                    event.hook.try_borrow().ok().map(|hook| hook.view())
                } else {
                    None
                }
            })
        {
            return Some(view);
        }
        let mobs = self.mobs.upgrade()?;
        let hooks = mobs.get()?.hooks.try_lock().ok()?;
        let hook = hooks.values().find(|hook| hook.bobber.id == id && hook.cell.strong_count() > 0)?;
        Some(hook.view())
    }

    pub fn plugin_fishing_edit(&self, id: i32, request: &str) -> Result<i32, PluginBlockError> {
        use PluginBlockError::{Unavailable, WrongOwner};
        if let Some(request) = request.strip_prefix("event_retrieve ")
            && EVENT_HOOK.is_set()
        {
            return EVENT_HOOK.with(|event| {
                if event.id == id && std::ptr::eq(self.live.as_ref(), event.owner) {
                    (event.retrieve)(request)
                } else {
                    Err(Unavailable)
                }
            });
        }
        let mobs = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = mobs.get().ok_or(Unavailable)?;
        let mut hook = sim.hooks.try_lock().map_err(|_| Unavailable)?.values()
            .find(|hook| hook.bobber.id == id).cloned().ok_or(Unavailable)?;
        let owner = hook.bobber.owner;
        let key = hook.bobber.pose.chunk();
        let live = sim.owner.upgrade().ok_or(Unavailable)?;
        if !live.owns(key) || !sim.players.owns_entity(owner) {
            return Err(WrongOwner);
        }
        let mut fields = request.split_whitespace();
        let action = fields.next().ok_or(Unavailable)?;
        if action == "remove" && fields.next().is_none() {
            sim.hooks.lock().unwrap().remove(&owner);
            return Ok(1);
        }
        if action == "edit" {
            let mut reply = events::FishingReply::default();
            reply.read_edits(fields).ok_or(Unavailable)?;
            if reply.target.is_none() && reply.pulls.is_empty() {
                hook.apply_fishing_state(reply.state, reply.reset, reply.enter_lure);
                sim.hooks.lock().unwrap().insert(owner, key, hook);
                return Ok(1);
            }
            return self.with_plugin_entity_column(key, id, |chunks| {
                let ground = self.ground.upgrade().ok_or(Unavailable)?;
                let ground = ground.get().ok_or(Unavailable)?;
                if let Some(target) = reply.target {
                    if target != 0 && !hook.has_target(sim, chunks, &live, ground, target) {
                        return Err(Unavailable);
                    }
                    hook.set_target(target);
                }
                if let Some(player) = sim.players.angler(owner, hook.player, &live) {
                    for target in reply.pulls {
                        hook.pull_target(sim, chunks, &live, ground, player, target);
                    }
                }
                hook.apply_fishing_state(reply.state, reply.reset, reply.enter_lure);
                sim.hooks.lock().unwrap().insert(owner, key, hook);
                Ok(1)
            });
        }
        let hand = match (action, fields.next(), fields.next()) {
            ("retrieve", Some("0"), None) => 0,
            ("retrieve", Some("1"), None) => 1,
            _ => return Err(Unavailable),
        };
        let player = sim.players.angler(owner, hook.player, &live).ok_or(Unavailable)?;
        let (inventory, _) = sim.players.plugin_inventory_snapshot(owner).ok_or(Unavailable)?;
        let slot = if hand == 0 { inventory.selected } else { 40 };
        let rod = inventory.inventory[slot].as_ref()
            .filter(|item| item.id == "minecraft:fishing_rod").ok_or(Unavailable)?;
        let luck = sim.players.plugin_living_attribute(owner, "minecraft:luck")
            .map_or(0., |(_, total, _)| total as f32);
        self.with_plugin_entity_column(key, id, |chunks| {
            let ground = self.ground.upgrade().ok_or(Unavailable)?;
            let ground = ground.get().ok_or(Unavailable)?;
            let wear = hook.retrieve(sim, chunks, ground, player, (rod, hand), luck).map_err(|_| Unavailable)?;
            let mut hooks = sim.hooks.lock().unwrap();
            if let Some(wear) = wear {
                hooks.remove(&owner);
                Ok(1 + wear as i32)
            } else {
                hooks.insert(owner, key, hook);
                Ok(1)
            }
        })
    }
}

impl World {
    pub(in crate::play) fn bobbers<'a>(&self, area: impl Into<TrackingView<'a>>) -> Vec<Bobber> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        sim.hooks
            .lock()
            .unwrap()
            .values()
            .filter(|hook| hook.cell.strong_count() > 0 && view.visible(hook.bobber.pose.chunk()))
            .map(|hook| hook.bobber.clone())
            .collect()
    }

    /// FishingRodItem awards the item use for a cast only. A retrieval
    /// can also have zero wear, including a veto that keeps the bobber.
    pub(in crate::play) fn fish(
        &self,
        view: &View,
        slot: &Slot,
        pose: Pose,
        eye: f64,
        (rod, hand): (&Item, u32),
        [lure, luck]: [i32; 2],
        bonus: f32,
    ) -> io::Result<Option<(bool, u32)>> {
        let mobs = self.mobs.clone();
        let ground = self.ground.clone();
        let rod = rod.clone();
        let (id, player) = (slot.id, slot.profile_id);
        self.call(view.center, move |chunks| {
            let (Some(sim), Some(ground)) = (mobs.get(), ground.get()) else {
                return Ok(None);
            };
            let Some(live) = sim.owner.upgrade() else {
                return Ok(None);
            };
            if sim.fluids.is_none() || sim.players.shot_player(id, &live) != Some(player) {
                return Ok(None);
            }
            let current = {
                let mut hooks = sim.hooks.lock().unwrap();
                hooks.prune(|hook| hook.cell.strong_count() == 0);
                hooks.get(&id).cloned()
            };
            if let Some(mut hook) = current {
                let mut wear = 0;
                let key = hook.bobber.pose.chunk();
                if hook.player == player
                    && in_range(hook.bobber.pose.pos, pose.pos, hook.fishing.distance)
                    && live.owns(key)
                    && chunks
                        .get(&key)
                        .is_some_and(|loaded| hook.attached(sim, loaded))
                {
                    let result =
                        hook.retrieve(sim, chunks, ground, pose.pos, (&rod, hand), bonus)?;
                    if let Some(damage) = result {
                        wear = damage;
                    } else {
                        // Veto keeps the cast. Retain consumed random draws.
                        sim.hooks
                            .lock()
                            .unwrap()
                            .insert(id, hook.bobber.pose.chunk(), hook);
                        sim.rod_sound(pose.pos, true);
                        return Ok(Some((false, 0)));
                    }
                }
                sim.hooks.lock().unwrap().remove(&id);
                sim.rod_sound(pose.pos, true);
                return Ok(Some((false, wear)));
            }

            let mut random = reward_random()?;
            let cast = motion::cast(pose, eye, &mut random);
            let Some(loaded) = chunks
                .get(&cast.chunk())
                .filter(|c| sim.gameplay_editable(c) && live.owns(cast.chunk()))
            else {
                return Ok(None);
            };
            let mut uuid = [0; 16];
            getrandom::fill(&mut uuid).map_err(io::Error::other)?;
            uuid[6] = (uuid[6] & 15) | 64;
            uuid[8] = (uuid[8] & 63) | 128;
            let mut hook = Hook {
                bobber: Bobber {
                    id: sim.allocate()?,
                    uuid,
                    owner: id,
                    pose: cast,
                    ticks: 0,
                    biting: false,
                    hooked: 0,
                    impulse_revision: 0,
                    pulled: Arc::default(),
                },
                player,
                cell: Arc::downgrade(&loaded.chunk),
                random,
                luck,
                lure,
                bobbing: false,
                left_owner: false,
                last_deflector: None,
                attached_to_entity: false,
                life: 0,
                open_water: true,
                dry: 0,
                fishing: Default::default(),
                angle: 0.,
                nibble: 0,
                retrieved: false,
                retrieving: false,
            };
            if hook
                .event(sim, chunks, ground, Some(hand), FishingAction::Fishing)
                .is_none()
            {
                return Ok(None);
            }
            sim.rod_sound(pose.pos, false);
            if hook
                .event(sim, chunks, ground, None, FishingAction::Launch)
                .is_some()
            {
                sim.hooks
                    .lock()
                    .unwrap()
                    .insert(id, hook.bobber.pose.chunk(), hook);
            }
            Ok(Some((true, 0)))
        })?
    }
}

impl Simulation {
    fn rod_sound(&self, position: Point, reel: bool) {
        let pitch = 0.4 / (self.sound_seed.lock().unwrap().next_float() * 0.4 + 0.8);
        let (cue, volume) = if reel {
            ("minecraft:entity.fishing_bobber.retrieve", 1.)
        } else {
            ("minecraft:entity.fishing_bobber.throw", 0.5)
        };
        self.play_sound(cue, 6, position, volume, pitch);
    }

    pub(super) fn tick_hooks(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let mut local = Vec::new();
        {
            let mut hooks = self.hooks.lock().unwrap();
            hooks.prune(|hook| hook.cell.strong_count() == 0);
            hooks.retain_active(chunks, live, |key, hook| {
                if !chunks
                    .get(&key)
                    .is_some_and(|loaded| hook.attached(self, loaded))
                {
                    return false;
                }
                local.push(hook.clone());
                true
            });
        }
        for mut hook in local {
            let id = hook.bobber.owner;
            let owner = self.players.angler(id, hook.player, live);
            let active = |hook: &Hook| {
                let pose = hook.bobber.pose;
                active_cast(owner, pose.pos, live.owns(pose.chunk()), hook.fishing.distance)
            };
            let keep = active(&hook) && hook.step(self, chunks, live, ground)?
                && !hook.retrieved && active(&hook);
            let mut hooks = self.hooks.lock().unwrap();
            if hooks
                .get(&id)
                .is_some_and(|current| current.bobber.id == hook.bobber.id)
            {
                if keep {
                    hooks.insert(id, hook.bobber.pose.chunk(), hook);
                } else {
                    hooks.remove(&id);
                }
            }
        }
        Ok(())
    }
}

impl Hook {
    pub(super) fn from_source(
        sim: &Simulation,
        chunks: &Chunks,
        pose: EntityPose,
        owner: i32,
        player: [u8; 16],
    ) -> io::Result<Self> {
        let mut random = reward_random()?;
        let cast = motion::cast(Pose { pos: pose.pos, rotation: pose.rotation, grounded: false }, 0., &mut random);
        let key = cast.chunk();
        let loaded = chunks.get(&key).filter(|c| sim.gameplay_editable(c))
            .ok_or_else(|| invalid("unavailable fishing column"))?;
        Ok(Self {
            bobber: Bobber {
                id: sim.allocate()?,
                uuid: super::summon::fishing_identity()?,
                owner,
                pose: cast,
                ticks: 0,
                biting: false,
                hooked: 0,
                impulse_revision: 0,
                pulled: Arc::default(),
            },
            player,
            cell: Arc::downgrade(&loaded.chunk),
            random,
            luck: 0,
            lure: 0,
            bobbing: false,
            left_owner: false,
            last_deflector: None,
            attached_to_entity: false,
            life: 0,
            open_water: true,
            dry: 0,
            fishing: Default::default(),
            angle: 0.,
            nibble: 0,
            retrieved: false,
            retrieving: false,
        })
    }

    pub(super) fn draft(&self) -> &Bobber {
        &self.bobber
    }

    pub(super) fn edit_launch(&mut self, motion: Point, rotation: Option<[f32; 2]>,
            fishing: Option<events::FishingReply>) -> io::Result<()> {
        if motion.iter().any(|v| !v.is_finite() || v.abs() > crate::drops::motion::MAX_COMPONENT) {
            return Err(invalid("invalid fishing hook motion"));
        }
        self.bobber.pose.motion = motion;
        if let Some(rotation) = rotation {
            self.bobber.pose.rotation = rotation;
        }
        if let Some(reply) = fishing {
            self.apply_fishing_state(reply.state, reply.reset, reply.enter_lure);
            if let Some(target) = reply.target {
                self.set_target(target);
            }
        }
        self.bobber.pose.validate()
    }

    fn view(&self) -> [i32; 15] {
        let mut values = [0; 15];
        values[0] = self.bobber.owner;
        values[1] = i32::from(self.open_water) | (i32::from(self.bobbing) << 1);
        values[2] = self.bobber.hooked;
        values[3..].copy_from_slice(&self.fishing.words());
        values
    }

    fn attached(&self, sim: &Simulation, loaded: &Loaded) -> bool {
        sim.gameplay_editable(loaded) && self.cell.ptr_eq(&Arc::downgrade(&loaded.chunk))
    }

    fn event(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        hand: Option<u32>,
        action: FishingAction,
    ) -> Option<(i32, bool)> {
        if self.retrieved {
            return None;
        }
        let Some(handler) = &sim.fishing_events else {
            return Some((match action {
                FishingAction::CaughtFish { xp, .. } => xp,
                _ => 0,
            }, false));
        };
        let Bobber {
            id,
            uuid,
            pose,
            biting,
            ..
        } = self.bobber;
        let chunk = chunks.get(&pose.chunk())?.chunk.read().unwrap().clone();
        let live = sim.owner.upgrade()?;
        let edits = Arc::new(Mutex::new(events::FishingReply::default()));
        let hook = std::cell::RefCell::new(self.clone());
        let retrieve = |request: &str| {
            hook.try_borrow_mut().map_err(|_| PluginBlockError::Unavailable)?
                .retrieve_from_event(sim, chunks, ground, &live, request)
        };
        let active = EventHook { id, owner: &live, hook: &hook, retrieve: &retrieve };
        let approval = EVENT_HOOK.set(active, || handler(FishingEvent {
            player: self.player,
            hand,
            id,
            uuid,
            pose,
            open_water: self.open_water,
            biting,
            bobbing: self.bobbing,
            wait: self.fishing.wait,
            approach: self.fishing.approach,
            state: self.fishing,
            hooked: self.bobber.hooked,
            nibble: self.nibble,
            action,
            chunk,
            owner: live.clone(),
            edits: edits.clone(),
        }));
        *self = hook.into_inner();
        let reply = std::mem::take(&mut *edits.lock().unwrap());
        self.apply_event_edits(sim, chunks, ground, &live, &reply);
        if self.retrieved {
            return None;
        }
        approval.map(|exp| (exp, reply.target.is_some()))
    }

    fn apply_event_edits(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        live: &TickWorld,
        reply: &events::FishingReply,
    ) {
        self.apply_fishing_state(reply.state, reply.reset, reply.enter_lure);
        if let Some(target) = reply.target
            && (target == 0 || self.has_target(sim, chunks, live, ground, target))
        {
            self.set_target(target);
        }
        if let Some(player) = sim.players.angler(self.bobber.owner, self.player, live) {
            for &target in &reply.pulls {
                self.pull_target(sim, chunks, live, ground, player, target);
            }
        }
    }

    fn retrieve_from_event(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        live: &TickWorld,
        request: &str,
    ) -> Result<i32, PluginBlockError> {
        use PluginBlockError::Unavailable;
        let mut fields = request.split_whitespace();
        let hand = match fields.next() {
            Some("0") => 0,
            Some("1") => 1,
            _ => return Err(Unavailable),
        };
        let owner = self.bobber.owner;
        let player = sim.players.angler(owner, self.player, live).ok_or(Unavailable)?;
        let (inventory, _) = sim.players.plugin_inventory_snapshot(owner).ok_or(Unavailable)?;
        let slot = if hand == 0 { inventory.selected } else { 40 };
        let rod = inventory.inventory[slot].as_ref()
            .filter(|item| item.id == "minecraft:fishing_rod").ok_or(Unavailable)?;
        // A listener may handle the retrieval event it just caused.
        if self.retrieving || self.retrieved {
            return Ok(1);
        }
        if fields.clone().next().is_some() {
            let mut edits = events::FishingReply::default();
            edits.read_edits(fields).ok_or(Unavailable)?;
            self.apply_event_edits(sim, chunks, ground, live, &edits);
        }
        let luck = sim.players.plugin_living_attribute(owner, "minecraft:luck")
            .map_or(0., |(_, total, _)| total as f32);
        let wear = self.retrieve(sim, chunks, ground, player, (rod, hand), luck)
            .map_err(|_| Unavailable)?;
        self.retrieved = wear.is_some();
        if self.retrieved {
            let mut hooks = sim.hooks.lock().unwrap();
            if hooks.get(&owner).is_some_and(|hook| hook.bobber.id == self.bobber.id) {
                hooks.remove(&owner);
            }
        }
        // Status 1 leaves the enclosing retrieval in charge, 2 is a veto,
        // and 3 or greater carries the damage from a completed retrieval.
        Ok(wear.map_or(2, |wear| 3 + wear as i32))
    }

    fn apply_fishing_state(&mut self, state: Option<events::FishingState>, reset: bool, enter_lure: bool) {
        if let Some(state) = state {
            self.fishing = state;
        }
        if enter_lure {
            self.angle = self.lure_angle();
        }
        if reset {
            self.reset_wait();
            self.fishing.approach = 0;
        }
    }

    fn set_target(&mut self, target: i32) {
        if self.bobber.hooked != target {
            self.bobber.hooked = target;
            self.attached_to_entity = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn retrieve(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        player: Point,
        (rod, hand): (&Item, u32),
        bonus: f32,
    ) -> io::Result<Option<u32>> {
        self.retrieving = true;
        let result = self.reel(sim, chunks, ground, player, (rod, hand), bonus);
        self.retrieving = false;
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn reel(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        player: Point,
        (rod, hand): (&Item, u32),
        bonus: f32,
    ) -> io::Result<Option<u32>> {
        let mut wear = 0;
        if self.bobber.hooked != 0 {
            let Some(cost) = self.pull(sim, chunks, ground, player, hand) else {
                return Ok(None);
            };
            wear = cost;
        } else if self.nibble > 0 {
            let pos = self.bobber.pose.pos;
            let stacks = sim.reward(
                chunks,
                "minecraft:gameplay/fishing",
                LiveReward::Fishing {
                    id: self.bobber.id,
                    pos,
                    tool: rod,
                    open_water: self.open_water,
                    luck: self.luck as f32 + bonus,
                },
            )?;
            // FishingHook evaluates its generated items before firing the
            // individual CAUGHT_FISH callbacks or creating any dropped stack.
            sim.players.fished(self.player, &stacks);
            let drops = ground.prepare(chunks, ground::Source::Mob(pos), stacks)?;
            let mut catches = Vec::new();
            for mut item in drops {
                item.set_pickup_delay(0);
                let mut xp = self.random.next_bounded(6) + 1;
                if sim.fishing_events.is_some() {
                    let Some((edited, _)) = self.event(
                        sim,
                        chunks,
                        ground,
                        Some(hand),
                        FishingAction::CaughtFish {
                            item: Box::new(item.clone()),
                            xp,
                        },
                    ) else {
                        return Ok(None);
                    };
                    xp = edited;
                }
                catches.push((item, xp));
            }
            if !catches.is_empty() {
                // One award per ItemTags.FISHES stack, never junk or treasure.
                let fish = catches
                    .iter()
                    .filter(|(drop, _)| {
                        drop.item().is_some_and(|stack| {
                            matches!(
                                stack.id.as_str(),
                                "minecraft:cod"
                                    | "minecraft:cooked_cod"
                                    | "minecraft:salmon"
                                    | "minecraft:cooked_salmon"
                                    | "minecraft:pufferfish"
                                    | "minecraft:tropical_fish"
                            )
                        })
                    })
                    .count();
                {
                    let _rewards = sim.rewards.read().unwrap();
                    ground.land_catch(chunks, player, self.bobber.uuid, self.player, catches)?;
                }
                for _ in 0..fish {
                    sim.players.credit_statistic(
                        self.bobber.owner,
                        self.player,
                        "minecraft:custom",
                        "minecraft:fish_caught",
                        1,
                    );
                }
            }
            wear = 1;
        }
        if self.bobber.pose.grounded {
            if self
                .event(sim, chunks, ground, Some(hand), FishingAction::InGround)
                .is_none()
            {
                return Ok(None);
            }
            wear = 2;
        }
        if wear == 0
            && self
                .event(sim, chunks, ground, Some(hand), FishingAction::ReelIn)
                .is_none()
        {
            return Ok(None);
        }
        Ok(Some(wear))
    }
}

#[test]
fn cast_callback_configures_native_lure_countdown() -> io::Result<()> {
    use super::live_loot_tests::{COLUMN, world};
    let root = tempfile::tempdir()?;
    let settings = PlaySettings {
        fishing_events: Some(Arc::new(|event| {
            let mut reply = events::FishingReply::default();
            match event.action {
                FishingAction::Fishing => {
                    reply.state = Some(events::FishingState {
                        wait_range: [7, 7],
                        lure_range: [3, 3],
                        lure_angle: [45., 45.],
                        influences: 0,
                        ..event.state
                    });
                    reply.reset = true;
                }
                FishingAction::Lured => {
                    reply.state = Some(events::FishingState { approach: 9, ..event.state });
                }
                _ => return None,
            }
            event.edit(reply);
            Some(0)
        })),
        ..Default::default()
    };
    let (world, executor, _roster) = world(root.path(), &[], settings)?;
    let (view, _) = world.watch(COLUMN)?;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(COLUMN, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = ground.get().unwrap();
        let pose = EntityPose { pos: [8.5, 65., 8.5], ..Default::default() };
        let mut hook = Hook::from_source(sim, chunks, pose, 1, [2; 16])?;
        assert!(hook.event(sim, chunks, ground, Some(0), FishingAction::Fishing).is_some());
        assert_eq!(hook.fishing.wait, 7);
        assert_eq!(hook.fishing.approach, 0);
        assert_eq!(hook.lure_angle(), 45.);
        for _ in 0..7 {
            hook.catch_tick(sim, chunks, ground, &HashMap::new(), [8, 65, 8]);
        }
        assert_eq!(hook.fishing.approach, 9);
        assert_eq!(hook.angle, 45.);
        Ok(())
    })??;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn reeling_uses_live_rod_open_water_and_fractional_luck_for_the_fishing_event() -> io::Result<()> {
    use super::live_loot_tests::{COLUMN, world};
    let root = tempfile::tempdir()?;
    let table = r#"{
        "type":"minecraft:fishing",
        "pools":[{
            "rolls":0,"bonus_rolls":2,
            "conditions":[
                {"type":"minecraft:match_tool","predicate":{"items":"minecraft:fishing_rod"}},
                {"type":"minecraft:entity_properties","entity":"this",
                 "predicate":{"minecraft:type_specific/fishing_hook":{"in_open_water":true}}}
            ],
            "entries":[{"type":"minecraft:item","name":"minecraft:emerald"}]
        }]
    }"#;
    let (send, events) = std::sync::mpsc::channel();
    let settings = PlaySettings {
        fishing_events: Some(Arc::new(move |event| {
            if let FishingAction::CaughtFish { item, .. } = event.action {
                send.send(item.item().unwrap().id.clone()).unwrap();
            }
            Some(0)
        })),
        ..Default::default()
    };
    let (world, executor, _roster) = world(
        root.path(),
        &[("minecraft/loot_table/gameplay/fishing.json", table)],
        settings,
    )?;
    let (view, _) = world.watch(COLUMN)?;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(COLUMN, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = ground.get().unwrap();
        let pos = [8.5, 65., 8.5];
        let rod = Item::new("minecraft:fishing_rod", 1)?;
        let mut hook = Hook {
            bobber: Bobber {
                id: 1,
                uuid: [1; 16],
                owner: 0,
                pose: EntityPose {
                    pos,
                    ..Default::default()
                },
                ticks: 0,
                biting: true,
                hooked: 0,
                impulse_revision: 0,
                pulled: Arc::default(),
            },
            player: [2; 16],
            cell: Arc::downgrade(&chunks[&COLUMN].chunk),
            random: XoroshiroRandomSource::new(1),
            luck: 0,
            lure: 0,
            bobbing: true,
            left_owner: true,
            last_deflector: None,
            attached_to_entity: false,
            life: 0,
            open_water: false,
            dry: 0,
            fishing: Default::default(),
            angle: 0.,
            nibble: 1,
            retrieved: false,
            retrieving: false,
        };
        assert_eq!(
            hook.retrieve(sim, chunks, ground, pos, (&rod, 0), 0.5)?,
            Some(1)
        );
        assert!(ground.hook_items(COLUMN).is_empty());
        hook.open_water = true;
        assert_eq!(
            hook.retrieve(sim, chunks, ground, pos, (&rod, 0), 0.5)?,
            Some(1)
        );
        Ok(())
    })??;
    assert_eq!(events.try_iter().collect::<Vec<_>>(), ["minecraft:emerald"]);
    assert_eq!(world.drops(COLUMN, 0).items.len(), 1);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn fish_event_retrieval_is_synchronous_and_respects_the_nested_veto() -> io::Result<()> {
    use super::live_loot_tests::{COLUMN, world};
    let root = tempfile::tempdir()?;
    let attempts = Arc::new(AtomicI32::new(0));
    let access = Arc::new(OnceLock::<WorldAccess>::new());
    let settings = PlaySettings {
        fishing_events: Some(Arc::new({
            let attempts = attempts.clone();
            let access = access.clone();
            move |event| {
                let retrieve = || access.get().unwrap().plugin_fishing_edit(event.id, "event_retrieve 1").unwrap();
                match event.action {
                    FishingAction::Fishing => {
                        assert_eq!(retrieve(), 2);
                        assert_eq!(retrieve(), 5);
                    }
                    FishingAction::InGround => {
                        let attempt = attempts.fetch_add(1, Ordering::Relaxed);
                        // A callback for this retrieval can call retrieve itself.
                        assert_eq!(retrieve(), 1);
                        if attempt == 0 {
                            return None;
                        }
                    }
                    _ => panic!("unexpected fishing phase"),
                }
                Some(0)
            }
        })),
        ..Default::default()
    };
    let (world, executor, roster) = world(root.path(), &[], settings)?;
    assert!(access.set(world.access()).is_ok());
    let (view, _) = world.watch(COLUMN)?;
    let profile = Profile { id: [9; 16], name: "Angler".into(), properties: vec![] };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let pos = [8.5, 65., 8.5];
    let rod = Item::new("fishing_rod", 1)?;
    let mut equipment: roster::Equipment = Default::default();
    let mut inventory: crate::menu::Inventory = std::array::from_fn(|_| None);
    equipment[1] = Some(rod.clone());
    inventory[40] = Some(rod);
    slot.stage(Pose { pos, ..Default::default() }, equipment, GameMode::Survival, Default::default());
    slot.move_to(COLUMN)?;
    slot.set_mob_active(true);
    slot.refresh_details(roster::DetailSource {
        inventory: &inventory, selected: 0, vitals: Default::default(), max_health: 20.,
        experience: Default::default(), xp_delay: 0, sleep_ticks: 0,
    });
    let actor = slot.id;
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(COLUMN, move |chunks| -> io::Result<()> {
        let sim = residents.get().unwrap();
        let ground = ground.get().unwrap();
        let mut hook = Hook::from_source(sim, chunks, EntityPose { pos, ..Default::default() }, actor, profile.id)?;
        hook.bobber.pose.grounded = true;
        assert!(hook.event(sim, chunks, ground, Some(1), FishingAction::Fishing).is_none());
        assert!(hook.retrieved);
        assert!(!EVENT_HOOK.is_set());
        Ok(())
    })??;
    assert_eq!(attempts.load(Ordering::Relaxed), 2);
    drop(slot);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
