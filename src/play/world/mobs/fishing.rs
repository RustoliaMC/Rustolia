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
    wait: i32,
    approach: i32,
    angle: f32,
    nibble: i32,
}

fn active_cast(owner: Option<Point>, hook: Point, local: bool) -> bool {
    local && owner.is_some_and(|pos| in_range(pos, hook))
}

fn in_range(a: Point, b: Point) -> bool {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f64>()
        <= 32. * 32.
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
                    && in_range(hook.bobber.pose.pos, pose.pos)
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
            let hook = Hook {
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
                wait: 0,
                approach: 0,
                angle: 0.,
                nibble: 0,
            };
            if hook
                .event(sim, chunks, Some(hand), FishingAction::Fishing)
                .is_none()
            {
                return Ok(None);
            }
            sim.rod_sound(pose.pos, false);
            if hook
                .event(sim, chunks, None, FishingAction::Launch)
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
            let active = |pose: EntityPose| active_cast(owner, pose.pos, live.owns(pose.chunk()));
            let keep = active(hook.bobber.pose)
                && hook.step(self, chunks, live, ground)?
                && active(hook.bobber.pose);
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
    fn attached(&self, sim: &Simulation, loaded: &Loaded) -> bool {
        sim.gameplay_editable(loaded) && self.cell.ptr_eq(&Arc::downgrade(&loaded.chunk))
    }

    fn event(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        hand: Option<u32>,
        action: FishingAction,
    ) -> Option<i32> {
        let Some(handler) = &sim.fishing_events else {
            return Some(match action {
                FishingAction::CaughtFish { xp, .. } => xp,
                _ => 0,
            });
        };
        let Bobber {
            id,
            uuid,
            pose,
            biting,
            ..
        } = self.bobber;
        let chunk = chunks.get(&pose.chunk())?.chunk.read().unwrap().clone();
        handler(FishingEvent {
            player: self.player,
            hand,
            id,
            uuid,
            pose,
            open_water: self.open_water,
            biting,
            bobbing: self.bobbing,
            wait: self.wait,
            approach: self.approach,
            nibble: self.nibble,
            action,
            chunk,
            owner: sim.owner.upgrade()?,
        })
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
                    let Some(edited) = self.event(
                        sim,
                        chunks,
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
                .event(sim, chunks, Some(hand), FishingAction::InGround)
                .is_none()
            {
                return Ok(None);
            }
            wear = 2;
        }
        if wear == 0
            && self
                .event(sim, chunks, Some(hand), FishingAction::ReelIn)
                .is_none()
        {
            return Ok(None);
        }
        Ok(Some(wear))
    }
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
            wait: 0,
            approach: 0,
            angle: 0.,
            nibble: 1,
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
