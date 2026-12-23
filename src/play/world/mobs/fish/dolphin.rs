//! DolphinSwimToTreasureGoal uses the same generator and border checks as
//! /locate. Only navigation in already loaded water runs on a region tick.
use super::*;
use crate::drops::GroundItem;
use crate::play::roster::MobContact;

const TREASURES: &[&str] = &[
    "minecraft:ocean_ruin_warm",
    "minecraft:ocean_ruin_cold",
    "minecraft:shipwreck",
    "minecraft:shipwreck_beached",
];

impl World {
    pub(in crate::play::world::mobs) fn dolphin_treasure(
        &self,
        center: ChunkPos,
        entity: i32,
        eye: Point,
        reach: f64,
    ) -> io::Result<Option<Cell>> {
        let simulation = self.mobs.clone();
        if !self.mob_snapshot(center).iter().any(|group| {
            group
                .iter()
                .any(|m| m.id == entity && m.kind == Kind::Dolphin)
        }) {
            return Ok(None);
        }
        let request = self.call(center, move |chunks| {
            let sim = simulation.get()?;
            let (_, _, mob) = sim.target(chunks, center, entity, eye, reach)?;
            let dolphin = mob.dolphin.as_ref()?;
            if dolphin.got_fish || mob.baby() && !mob.age_locked {
                return None;
            }
            Some((cell(mob.pose.pos), sim.clock.game_time()))
        })?;
        let Some((origin, time)) = request else {
            return Ok(None);
        };
        Ok(self
            .find_structure_with_radius(TREASURES, origin, time, 50)?
            .map(|(_, p)| p))
    }
}

fn contact(m: &Mob, id: i32, damage: f32) -> Strike {
    Strike {
        dimensions: m.dimensions(),
        kind: Kind::Dolphin,
        damage,
        target: id,
        source: m.id,
        uuid: m.uuid,
        pose: m.pose,
        health: m.health,
        burning: m.fire_ticks > 0,
        armed: false,
        trial_knockback: false,
        baby_zombie: false,
    }
}

// A restored GotFish flag intentionally has no serialized destination.
// Consult only structures already referenced by this loaded owner.
fn recovered_target(chunks: &Chunks, pos: Point) -> Option<Cell> {
    let mut best = None;
    let mut distance_sq = f64::INFINITY;
    for (key, loaded) in chunks {
        let data = loaded.chunk.read().unwrap();
        for &id in TREASURES {
            let mut consider = |x: i32, z: i32| {
                let p = [x.saturating_mul(16), 0, z.saturating_mul(16)];
                let sq = (f64::from(p[0]) - pos[0]).powi(2) + (f64::from(p[2]) - pos[2]).powi(2);
                if sq < distance_sq {
                    distance_sq = sq;
                    best = Some(p);
                }
            };
            for &reference in data.structure_references(id) {
                consider(reference as i32, (reference >> 32) as i32);
            }
            if data.structure_start_boxes(id).is_some() {
                consider(key.x, key.z);
            }
        }
    }
    best
}

// FollowPlayerRiddenEntityGoal seeks the block below and behind the
// driver, then swims ten blocks ahead until it falls twelve blocks back.
fn boat_destination(mob: &mut Mob, driver: Point, yaw: f32) -> Point {
    let [dx, dz] =
        [[0, 1], [-1, 0], [0, -1], [1, 0]][((yaw / 90. + 0.5).floor() as i32 & 3) as usize];
    let [x, y, z] = cell(driver);
    let ahead = mob.brain.pursuing;
    let offset = if ahead { 10 } else { -1 };
    let d = distance(mob.pose.pos, driver);
    if (!ahead && d < 16.) || (ahead && d > 144.) {
        mob.brain.pursuing = !ahead;
    }
    center([x + dx * offset, y - 1, z + dz * offset])
}

fn rowing(boat: &Boat) -> Option<i32> {
    if boat.is_cart() {
        return None;
    }
    let seat = boat.driver_seats().next()?;
    let [x, _, z] = boat.pose.motion;
    let input = seat.input.load(std::sync::atomic::Ordering::Relaxed);
    (boat.paddles != [false; 2] || input & 15 != 0 || x.hypot(z) > 1e-5).then_some(seat.player)
}

pub(in crate::play::world::mobs) fn can_retaliate(
    mob: &Mob,
    id: i32,
    decisions: &targeting::Decisions<'_>,
) -> bool {
    !mob.baby()
        && !decisions
            .entity(id)
            .is_some_and(|entity| entity.kind.guardian())
        && !decisions.allied(mob, id)
}

fn retaliation(
    mob: &mut Mob,
    decisions: &targeting::Decisions<'_>,
    universal_anger: bool,
) -> Option<Target> {
    let eligible = |mob: &Mob, id| {
        can_retaliate(mob, id, decisions)
            .then(|| decisions.combat_target(mob, id))
            .flatten()
    };
    let previous = mob.brain.prey;
    let mut enemy = previous.and_then(|id| eligible(mob, id));
    if mob.hurt_ticks == 9
        && let Some(attacker) = mob.attacker
        && (!universal_anger || decisions.entity(attacker).is_some())
        && let Some(candidate) = eligible(mob, attacker)
        && let Some(selected) = decisions.decide(
            mob,
            previous,
            Some(candidate),
            crate::mobs::TargetReason::TargetAttackedEntity,
        )
    {
        enemy = selected.and_then(|target| eligible(mob, target.id));
        mob.brain.retaliating = enemy.is_some();
    }
    mob.brain.prey = enemy.map(|target| target.id);
    if enemy.is_none() {
        mob.brain.retaliating = false;
    }
    enemy
}

impl Schools<'_> {
    fn boat_driver(&self, mob: &Mob) -> Option<(Target, f32)> {
        let following = mob.fish.leader;
        let origin = if let Some(id) = following {
            let [x, _, z] = cell(self.players.iter().find(|p| p.id == id)?.pos);
            ChunkPos::new(x >> 4, z >> 4)
        } else {
            mob.pose.chunk()
        };
        let search = inflate(mob.body(mob.pose.pos), 5.);
        let (player, yaw) = {
            let keys = grid(origin)
                .filter(|&key| self.active(key))
                .collect::<Vec<_>>();
            let boats = self.sim.boats.lock().unwrap();
            keys.into_iter()
                .filter_map(|key| boats.get(&key))
                .flatten()
                .find_map(|boat| {
                    if following.is_none() && !search.intersects_entity(&boat.body()) {
                        return None;
                    }
                    let id = rowing(boat)?;
                    if following.is_some_and(|old| old != id) {
                        return None;
                    }
                    let player = self.players.iter().find(|p| p.id == id)?;
                    Some((*player, boat.pose.rotation[0]))
                })?
        };
        let yaw = self
            .sim
            .players
            .enderman_view(player.id)
            .map_or(yaw, |(_, rot, _)| rot[0]);
        Some((player, yaw))
    }

    fn guardian_escape(&self, mob: &mut Mob) -> Option<Point> {
        let pos = mob.pose.pos;
        let guardians = self.nearby(mob.pose.chunk()).filter(|m| m.kind.guardian());
        let threat = targeting::avoid_threat(self.sim, mob, guardians, self.block)?;
        let mut random = mob.brain.rng();
        let destination =
            self.destination(pos, Some(threat.pose.pos), Activity::Avoid, &mut random);
        mob.brain.random = random.state().seed;
        let path = self.route(cell(pos), destination?);
        let end = center(*path.first()?);
        if distance(threat.pose.pos, end) <= distance(threat.pose.pos, pos) {
            return None;
        }
        mob.brain.path = path;
        mob.brain.target = Some(end);
        Some(end)
    }

    fn dolphin_navigation(&self, mob: &mut Mob, select: bool) -> Option<Point> {
        if !self.players.is_empty()
            && (select || mob.fish.leader.is_some())
            && let Some((player, yaw)) = self.boat_driver(mob)
        {
            if mob.fish.leader.replace(player.id).is_none() {
                mob.fish.activity = Activity::Follow;
                mob.brain.repath_delay = 0;
                mob.brain.pursuing = false;
            }
            if select && mob.brain.repath_delay <= 1 {
                let ahead = mob.brain.pursuing;
                let to = boat_destination(mob, player.pos, yaw);
                mob.brain.path = self.route(cell(mob.pose.pos), cell(to));
                mob.brain.target = Some(to);
                mob.brain.repath_delay = if ahead != mob.brain.pursuing { 0 } else { 10 };
            }
            return mob.brain.target;
        }
        if mob.fish.leader.take().is_some() {
            mob.brain.pursuing = false;
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.repath_delay = 0;
            mob.fish.activity = Activity::Idle;
        }
        if mob.fish.activity == Activity::Avoid && !mob.brain.path.is_empty() {
            return mob.brain.target;
        }
        mob.fish.activity = Activity::Idle;
        if select && let Some(goal) = self.guardian_escape(mob) {
            mob.fish.activity = Activity::Avoid;
            return Some(goal);
        }
        None
    }

    fn air_goal(&self, [x, y, z]: Cell) -> Point {
        for dy in 0..=8 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let at = [x + dx, y + dy, z + dz];
                    if (self.block)(at[0], at[1], at[2])
                        .and_then(|id| self.sim.registry.block_metadata(id))
                        .is_some_and(|m| !m.has_fluid && m.collision.is_empty())
                    {
                        return center(at);
                    }
                }
            }
        }
        center([x, y + 8, z])
    }

    fn dolphin_jump(&self, mob: &mut Mob, select: bool) -> bool {
        let state = mob.dolphin.as_mut().unwrap();
        if state.jumping {
            let [dx, dy, dz] = mob.pose.motion;
            let pitch = mob.pose.rotation[1];
            if mob.pose.grounded
                || (dy * dy < 0.03 && pitch != 0. && pitch.abs() < 10. && mob.fish.in_water)
            {
                state.jumping = false;
                mob.pose.rotation[1] = 0.;
                return false;
            }
            mob.pose.rotation[1] = if dy * dy < 0.03 && pitch != 0. {
                pitch * 0.8
            } else {
                (-dy).atan2(dx.hypot(dz)).to_degrees() as f32
            };
            return true;
        }
        if !select || !mob.fish.in_water {
            return false;
        }
        let mut rng = mob.brain.rng();
        let try_jump = rng.next_bounded(5) == 0;
        mob.brain.random = rng.state().seed;
        if !try_jump {
            return false;
        }
        let [x, y, z] = cell(mob.pose.pos);
        let [dx, dz] = [[0, 1], [-1, 0], [0, -1], [1, 0]]
            [((mob.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3) as usize];
        for step in [0, 1, 4, 5, 6, 7] {
            let [x, z] = [x + dx * step, z + dz * step];
            if !self.water([x, y, z])
                || !(1..=2).all(|up| {
                    (self.block)(x, y + up, z)
                        .and_then(|id| self.sim.registry.block_metadata(id))
                        .is_some_and(|b| b.is_air)
                })
            {
                return false;
            }
        }
        state.jumping = true;
        mob.pose.motion[0] += f64::from(dx) * 0.6;
        mob.pose.motion[1] += 0.7;
        mob.pose.motion[2] += f64::from(dz) * 0.6;
        mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
        mob.brain.path.clear();
        self.sim
            .play_sound("minecraft:entity.dolphin.jump", 6, mob.pose.pos, 1., 1.);
        true
    }

    fn treasure_goal(&self, mob: &mut Mob, chunks: &Chunks) -> Option<Point> {
        let pos = mob.pose.pos;
        let state = mob.dolphin.as_mut().unwrap();
        if !state.got_fish || mob.air < 100 {
            return None;
        }
        let Some(target) = state.treasure.or_else(|| recovered_target(chunks, pos)) else {
            state.got_fish = false;
            return None;
        };
        if state.treasure.replace(target).is_none() {
            state.treasure_sequence = state.treasure_sequence.wrapping_add(1);
        }
        let delta = [
            f64::from(target[0]) + 0.5 - pos[0],
            f64::from(target[2]) + 0.5 - pos[2],
        ];
        let dist = delta[0].hypot(delta[1]);
        if dist < 4. {
            state.got_fish = false;
            state.treasure = None;
            mob.brain.path.clear();
            return None;
        }
        if let Some(next) = mob.brain.path.last() {
            return Some(center(*next));
        }
        let [x, y, z] = cell(pos);
        let angle = delta[1].atan2(delta[0]);
        let mut rng = mob.brain.rng();
        let mut dest = None;
        for (width, height, arc) in [(16, 1, 0.125), (8, 4, 0.5), (8, 5, 0.5)] {
            for _ in 0..10 {
                let theta = angle + (rng.next_double() * 2. - 1.) * arc * std::f64::consts::PI;
                let step = (f64::from(width) * rng.next_double().sqrt()).min(dist);
                let p = [
                    x + (theta.cos() * step).round() as i32,
                    y + rng.next_int_inclusive(-height, height),
                    z + (theta.sin() * step).round() as i32,
                ];
                if p != [x, y, z] && self.water(p) {
                    dest = Some(center(p));
                    break;
                }
            }
            if dest.is_some() {
                break;
            }
        }
        if dest.is_none() {
            state.got_fish = false;
            state.treasure = None;
        } else if rng.next_bounded(40) == 0 {
            state.treasure_sequence = state.treasure_sequence.wrapping_add(1);
        }
        mob.brain.random = rng.state().seed;
        dest
    }

    pub(super) fn dolphin(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        select: bool,
        decisions: &targeting::Decisions<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let state = mob.dolphin.as_mut().unwrap();
        let was_chasing = std::mem::take(&mut state.chasing);
        state.next_play = state.next_play.saturating_sub(1).max(0);
        let result = self.dolphin_swim(mob, chunks, select, decisions);
        let state = mob.dolphin.as_mut().unwrap();
        if state.chasing && !was_chasing && !mob.silent {
            self.sim
                .play_sound("minecraft:entity.dolphin.play", 6, mob.pose.pos, 1., 1.);
        } else if was_chasing && !state.chasing && mob.mouth.is_some() {
            let mut random = mob.brain.rng();
            state.next_play = random.next_bounded(100);
            mob.brain.random = random.state().seed;
        }
        result
    }

    fn dolphin_swim(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        select: bool,
        decisions: &targeting::Decisions<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let pos = mob.pose.pos;
        let enemy = retaliation(mob, decisions, self.sim.clock.rules().universal_anger);
        let water = mob.immersion(&self.sim.registry, self.block)[0] > 0.;
        mob.fish.in_water = water;
        if !water && mob.pose.grounded && !mob.fish.rain {
            let mut rng = mob.brain.rng();
            for axis in [0, 2] {
                mob.pose.motion[axis] += f64::from((rng.next_float() * 2. - 1.) * 0.2);
            }
            mob.pose.motion[1] += 0.5;
            mob.pose.rotation[0] = rng.next_float() * 360.;
            mob.pose.grounded = false;
            mob.brain.random = rng.state().seed;
            mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
        }
        if mob.dolphin.as_ref().unwrap().jumping && self.dolphin_jump(mob, false) {
            return (mob.swim_axolotl(None, 0.), false, None);
        }
        if water {
            mob.pose.motion[1] += 0.005;
        }
        let mut goal = None;
        let mut pace = 1.;
        let mut strike = None;
        if water && mob.air < 140 {
            goal = Some(self.air_goal(cell(pos)));
            mob.pose.motion[1] += 0.03;
        } else if water && let Some(destination) = self.treasure_goal(mob, chunks) {
            goal = Some(destination);
            pace = 1.3;
        }
        let dolphin = mob.dolphin.as_mut().unwrap();
        dolphin.attack_time = dolphin.attack_time.saturating_sub(1);
        let current = dolphin.swimmer.take();
        if goal.is_none() && water {
            let swimmers = self
                .swimmers
                .get_or_insert_with(|| self.sim.players.swimmers(self.live));
            let current_player = self.players.iter().find(|p| {
                Some(p.id) == current
                    && Some(p.id) != mob.brain.prey
                    && swimmers.contains(&p.id)
                    && distance(pos, p.pos) < 256.
            });
            let swimmer = current_player.or_else(|| {
                self.players
                    .iter()
                    .filter(|p| {
                        distance(pos, p.pos) <= 100.
                            && self.live.owns(ChunkPos::new(
                                (p.pos[0].floor() as i32) >> 4,
                                (p.pos[2].floor() as i32) >> 4,
                            ))
                    })
                    .min_by(|a, b| distance(pos, a.pos).total_cmp(&distance(pos, b.pos)))
                    .filter(|p| swimmers.contains(&p.id) && Some(p.id) != mob.brain.prey)
            });
            if let Some(player) = swimmer {
                dolphin.swimmer = Some(player.id);
                let fresh = current != Some(player.id);
                if fresh
                    || select
                        && farming::precipitation::with_level_random(|rng| {
                            Ok(rng.next_bounded(6) == 0)
                        })
                        .unwrap_or(false)
                {
                    self.sim
                        .players
                        .mob_contact(MobContact::Dolphin, contact(mob, player.id, 0.));
                }
                if distance(pos, player.pos) < 6.25 {
                    mob.brain.path.clear();
                    return (mob.swim_axolotl(None, 0.), false, None);
                }
                goal = Some(player.pos);
                pace = 4.;
            }
        }
        if goal.is_none() && self.dolphin_jump(mob, select) {
            return (mob.swim_axolotl(None, 0.), false, None);
        }
        if goal.is_none()
            && let Some(foe) = enemy
        {
            let hit = contact(mob, foe.id, mob.melee_damage());
            if mob.dolphin.as_ref().unwrap().attack_time == 0
                && hit.in_reach(&foe.body)
                && crate::targeting::clear_path(
                    &self.sim.registry,
                    mob.eyes(),
                    [foe.pos[0], foe.eye, foe.pos[2]],
                    |[x, y, z]| (self.block)(x, y, z),
                ) == Some(true)
            {
                strike = Some(hit);
                mob.dolphin.as_mut().unwrap().attack_time = 20;
                self.sim
                    .play_sound("minecraft:entity.dolphin.attack", 6, pos, 1., 1.);
            }
            goal = Some(foe.pos);
            pace = 1.2;
        }
        if goal.is_none()
            && mob.dolphin.as_ref().unwrap().next_play == 0
            && let Some(fluids) = &self.sim.fluids
            && let Some(item) = items_near(
                self.dolphin_items,
                mob.pose.chunk(),
                inflate(mob.body(pos), 8.),
            )
            .find(|item| item.in_water(&self.sim.registry, fluids, self.block))
        {
            mob.dolphin.as_mut().unwrap().chasing = true;
            goal = Some(item.pos());
            pace = 1.2;
        }
        if water && goal.is_none() {
            goal = self.dolphin_navigation(mob, select);
        } else if matches!(mob.fish.activity, Activity::Avoid | Activity::Follow) {
            mob.fish.leader = None;
            mob.fish.activity = Activity::Idle;
            mob.brain.pursuing = false;
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.repath_delay = 0;
        }
        let waypoint = self.waypoint(mob, goal, select && mob.fish.activity != Activity::Follow);
        (mob.swim_axolotl(waypoint, pace), false, strike)
    }
}

pub(in crate::play::world::mobs) type Items = HashMap<ChunkPos, Arc<Vec<GroundItem>>>;

fn items_near(
    items: &Items,
    center: ChunkPos,
    bounds: CollisionBox,
) -> impl Iterator<Item = &GroundItem> {
    grid(center)
        .filter_map(move |key| items.get(&key))
        .flat_map(|group| group.iter())
        .filter(move |item| {
            !item.is_removed()
                && item.pickup_delay() <= 0
                && bounds.intersects_entity(&item.bounds())
        })
}

fn pickup_bounds(mob: &Mob) -> CollisionBox {
    let mut bounds = mob.body(mob.pose.pos);
    for axis in [0, 2] {
        bounds.min[axis] -= 1.;
        bounds.max[axis] += 1.;
    }
    bounds
}

fn can_pick_up(mob: &Mob) -> bool {
    mob.health > 0.
        && !mob.no_ai
        && mob.hand_item(0).is_none()
        && mob.dolphin.as_ref().is_some_and(|state| state.can_pick_up)
}

impl Simulation {
    pub(in crate::play::world::mobs) fn dolphin_items(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        live: &TickWorld,
        items: &Items,
        key: ChunkPos,
        id: i32,
    ) -> io::Result<()> {
        let writable = |key| {
            live.owns(key)
                && chunks.get(&key).is_some_and(|loaded| {
                    loaded.editable && !loaded.copied && loaded.writing.strong_count() == 0
                })
        };
        if !writable(key) {
            return Ok(());
        }
        let Some(snapshot) = self.state.lock().unwrap().by_chunk.get(&key).cloned() else {
            return Ok(());
        };
        let Some(index) = snapshot
            .iter()
            .position(|m| m.id == id && m.dolphin.is_some() && m.health > 0. && !m.no_ai)
        else {
            return Ok(());
        };
        let mob = &snapshot[index];
        if let Some(stack) = mob.mouth.as_deref() {
            let mut hand = mob.eyes();
            hand[1] -= f64::from(0.3_f32);
            let mut drops =
                ground.prepare(chunks, ground::Source::Mob(hand), vec![stack.clone()])?;
            let mut random = mob.brain.rng();
            drops[0].dolphin_toss(mob.uuid, mob.pose.rotation, &mut random);
            drops.retain(|item| self.carrier_event(chunks, mob, item, true, 0));
            let _save = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&key)
                && Arc::ptr_eq(group, &snapshot)
            {
                let actual = &mut Arc::make_mut(group)[index];
                actual.mouth = None;
                actual.brain.random = random.state().seed;
                ground.publish(drops);
            }
            return Ok(());
        }
        if !self.clock.rules().mob_griefing || !can_pick_up(mob) {
            return Ok(());
        }
        for item in items_near(items, key, pickup_bounds(mob)) {
            let Some(stack) = item.item() else { continue };
            if !writable(item.chunk())
                || !ground.still_present(item)
                || !crate::menu::supported_with_registry(stack, &self.registry)
                || !self.carrier_event(chunks, mob, item, false, 0)
            {
                continue;
            }
            let _save = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            if let Some(group) = state.by_chunk.get_mut(&key)
                && Arc::ptr_eq(group, &snapshot)
                && ground.villager_take(item, id, None)?
            {
                let actual = &mut Arc::make_mut(group)[index];
                actual.mouth = Some(Box::new(stack.clone()));
                actual.mouth_drop = true;
                break;
            }
        }
        Ok(())
    }
}

#[test]
fn dolphin_avoids_both_guardians_and_follows_only_a_rowed_boat() -> io::Result<()> {
    alerts::with_owner(|sim, live, _, key| {
        let water = sim.registry.default_block_state("minecraft:water");
        let block = |_, _, _| water;
        let items = Items::new();
        for kind in [Kind::Guardian, Kind::ElderGuardian] {
            let guardian = sim.spawn(kind, [42., 64., 40.], false)?;
            let groups = [(key, Arc::new(vec![guardian.clone()]))];
            let schools = Schools::new(sim, live, &groups, &[], &block, &items);
            let mut dolphin = sim.spawn(Kind::Dolphin, [40., 64., 40.], false)?;
            dolphin.brain.random = 12345;
            let end = schools.dolphin_navigation(&mut dolphin, true).unwrap();
            assert_eq!(dolphin.fish.activity, Activity::Avoid);
            assert!(distance(end, guardian.pose.pos) > 4.);
            assert!(!dolphin.brain.path.is_empty());
        }
        let mut dolphin = sim.spawn(Kind::Dolphin, [40., 64., 40.], false)?;
        let mut boat = Boat::new(
            123,
            [2; 16],
            "minecraft:oak_boat",
            EntityPose {
                pos: [42., 65., 40.],
                ..Default::default()
            },
        );
        let seat = Arc::new(crate::mobs::Seat::new(boat.id, 7, [3; 16]));
        boat.attach_saved(&seat);
        let players = [Target {
            id: 7,
            pos: boat.pose.pos,
            eye: 66.,
            body: boat.body(),
            vulnerable: true,
            lures: 0,
            tempt_range: 0.,
        }];
        let schools = Schools::new(sim, live, &[], &players, &block, &items);
        sim.boats.lock().unwrap().insert(key, vec![boat]);
        assert!(schools.dolphin_navigation(&mut dolphin, true).is_none());
        seat.input.store(1, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            schools.dolphin_navigation(&mut dolphin, true),
            Some([42.5, 64.5, 39.5])
        );
        assert_eq!(
            schools.dolphin_navigation(&mut dolphin, true),
            Some([42.5, 64.5, 50.5])
        );
        assert_eq!(dolphin.fish.leader, Some(7));
        dolphin.pose.pos[2] = 26.;
        dolphin.brain.repath_delay = 0;
        schools.dolphin_navigation(&mut dolphin, true);
        assert!(!dolphin.brain.pursuing);
        seat.input.store(0, std::sync::atomic::Ordering::Relaxed);
        assert!(schools.dolphin_navigation(&mut dolphin, true).is_none());
        assert!(dolphin.brain.path.is_empty());
        assert_eq!(dolphin.fish.leader, None);
        Ok(())
    })
}

#[test]
fn dolphin_retaliates_against_a_skeleton_and_alerts_only_eligible_pod_members() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let skeleton = sim.spawn(Kind::Skeleton, [40.75, 64., 40.], false)?;
        let guardian = sim.spawn(Kind::ElderGuardian, [41., 64., 40.], false)?;
        let groups = [(key, Arc::new(vec![skeleton.clone(), guardian.clone()]))];
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
        let block = |_, _, _| sim.registry.default_block_state("minecraft:air");
        let items = Items::new();
        let mut schools = Schools::new(sim, live, &groups, &[], &block, &items);
        let mut adult = sim.spawn(Kind::Dolphin, [40., 64., 40.], false)?;
        let prior = adult.clone();
        adult.attacker = Some(skeleton.id);
        adult.hurt_ticks = 9;
        let (_, _, strike) = schools.dolphin(&mut adult, chunks, false, &decisions);
        assert_eq!(adult.brain.prey, Some(skeleton.id));
        assert_eq!(strike.unwrap().target, skeleton.id);

        let mut batch = alerts::Batch::default();
        batch.observe(&prior, &adult);
        let mut baby = sim.spawn(Kind::Dolphin, [42., 64., 40.], false)?;
        baby.age = -24000;
        let nearby = sim.spawn(Kind::Dolphin, [42., 64., 40.], false)?;
        let salmon = sim.spawn(Kind::Salmon, [42., 64., 40.], false)?;
        let ally = sim.spawn(Kind::Dolphin, [42., 64., 40.], false)?;
        use crate::play::operators::format_uuid;
        use crate::play::time::teams::TeamAction;
        for action in [
            TeamAction::Add("allies".into(), None),
            TeamAction::Join("allies".into(), format_uuid(ally.uuid)),
            TeamAction::Join("allies".into(), format_uuid(skeleton.uuid)),
        ] {
            sim.clock.change_team(&sim.clock.teams(), action)?.unwrap();
        }
        let mut next = HashMap::from([(key, vec![nearby, baby, salmon, ally])]);
        batch.publish(sim, &mut next, &decisions, &block);
        let pod = &next[&key];
        assert_eq!(pod[0].brain.prey, Some(skeleton.id));
        assert!(pod[0].attacker.is_none());
        assert!(pod[1..].iter().all(|mob| mob.brain.prey.is_none()));
        let mut victim = prior;
        victim.hurt_ticks = 9;
        victim.attacker = Some(guardian.id);
        assert!(retaliation(&mut victim, &decisions, false).is_none());
        Ok(())
    })
}
