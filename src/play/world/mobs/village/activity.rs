//! Daytime schedule from Timelines. Activity changes are sampled by
//! Brain.updateActivityFromSchedule, independently of POI search timing.
use super::*;
use crate::player_data::Item;
use crate::trading::Offer;

pub(super) const IDLE: u8 = 0;
pub(super) const WORK: u8 = 1;
pub(super) const MEET: u8 = 2;
pub(super) const REST: u8 = 3;
const PLAY: u8 = 4;

fn schedule(day: i64, baby: bool, villager: &Villager) -> u8 {
    match day.rem_euclid(24000) {
        0..=9 | 12000.. => REST,
        3000..=5999 | 10000..=11999 if baby => PLAY,
        2000..=8999 if !baby && villager.job.is_some() => WORK,
        9000..=10999 if !baby && villager.meeting.is_some() => MEET,
        _ => IDLE,
    }
}

pub(super) fn approach(mob: &mut Mob, pos: Pos, range: f64) -> Option<(Point, Point)> {
    let target = center(pos);
    if distance(mob.pose.pos, pos) >= range * range {
        return Some((target, target));
    }
    mob.brain.target = None;
    mob.brain.path.clear();
    mob.brain.cooldown = 20;
    mob.brain.look_target = Some(target);
    mob.brain.look_ticks = 2;
    mob.brain.looking_around = false;
    None
}

// Baby villagers run around the meeting point, or their bed when the
// village has no bell. They return when they stray, otherwise they pick a
// fresh spot nearby every couple of seconds.
fn play(mob: &mut Mob, anchor: Pos) -> Option<(Point, Point)> {
    if distance(mob.pose.pos, anchor) >= 12. * 12. {
        let target = center(anchor);
        return Some((target, target));
    }
    if !mob.brain.path.is_empty() {
        return None;
    }
    let mut random = mob.brain.rng();
    let wander = random.next_bounded(40) == 0;
    let offset = [random.next_bounded(11) - 5, random.next_bounded(11) - 5];
    mob.brain.random = random.state().seed;
    if !wander {
        return None;
    }
    let target = center([anchor[0] + offset[0], anchor[1], anchor[2] + offset[1]]);
    Some((target, target))
}

fn distance_sq(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

fn trade_display<'a>(offers: &'a [Offer], held: &Item, cycle: usize) -> Option<&'a Item> {
    let matches = |cost: &Item| cost.id == held.id;
    let mut matching = offers.iter().filter(|offer| {
        !offer.exhausted() && (matches(&offer.buy) || offer.buy_b.as_ref().is_some_and(matches))
    });
    let count = matching.clone().count();
    (count != 0).then(|| &matching.nth(cycle % count).unwrap().sell)
}

fn tag_target(children: &[defense::Child], id: i32, pos: Point) -> Option<defense::Child> {
    // Prefer the game with the fewest chasers before starting a new one.
    let count = |child: &defense::Child| {
        children
            .iter()
            .filter(|c| c.chasing == Some(child.id))
            .count()
    };
    children
        .iter()
        .filter(|child| child.id != id && (1..=5).contains(&count(child)))
        .min_by_key(|child| (count(child), child.id))
        .copied()
        .or_else(|| defense::nearest_child(children, id, pos, 16.))
}

fn bounce(grounded: bool, on_bed: bool, cooldown: &mut u8) -> Option<f64> {
    if *cooldown > 0 {
        *cooldown -= 1;
        return None;
    }
    if !grounded || !on_bed {
        return None;
    }
    *cooldown = 5;
    Some(f64::from(0.42f32 * 0.7))
}

impl Village {
    fn play_tag(
        &self,
        mob: &mut Mob,
        children: &[defense::Child],
        sim: &Simulation,
        block: &Read<'_>,
    ) -> Option<(Point, Point)> {
        let pos = mob.pose.pos;
        let mut random = mob.brain.rng();
        let plan = mob.villager.ai.plan();
        let mut chasing = plan
            .chasing
            .and_then(|id| children.iter().find(|c| c.id == id).copied());
        if mob.brain.path.is_empty() {
            plan.chasing = None;
            let start = random.next_bounded(10) == 0;
            mob.brain.random = random.state().seed;
            if !start {
                return None;
            }
            if children.iter().any(|c| c.chasing == Some(mob.id)) {
                for _ in 0..10 {
                    let [x, y, z] = pos.map(|v| v.floor() as i32);
                    let x = x + random.next_int_inclusive(-20, 20);
                    let z = z + random.next_int_inclusive(-20, 20);
                    mob.brain.random = random.state().seed;
                    let open = |y| {
                        block(x, y, z)
                            .and_then(|id| sim.registry.block_metadata(id))
                            .map(|m| m.collision.is_empty() && !m.has_fluid)
                    };
                    for height in (y - 8..=y + 8).rev() {
                        let cell = [x, height, z];
                        if open(height) == Some(true)
                            && open(height - 1) == Some(false)
                            && self
                                .tickets
                                .iter()
                                .any(|(&p, &n)| n > 0 && is_village(&[p], cell))
                        {
                            let goal = center(cell);
                            mob.villager.ai.speed = 0.6;
                            return Some((goal, goal));
                        }
                    }
                }
                return None;
            }
            chasing = tag_target(children, mob.id, pos);
            plan.chasing = chasing.map(|c| c.id);
        }
        let child = chasing?;
        mob.villager.ai.speed = 0.6;
        mob.brain.look_target = Some(child.eyes);
        mob.brain.look_ticks = 2;
        Some((
            if distance_sq(pos, child.pos) <= 1. {
                pos
            } else {
                child.pos
            },
            child.eyes,
        ))
    }

    fn show_trades(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        block: &Read<'_>,
        players: &[crate::mobs::Target],
        mob: &mut Mob,
        activity: u8,
    ) -> io::Result<()> {
        if mob.baby()
            || !matches!(activity, IDLE | MEET | WORK)
            || matches!(mob.villager.profession, NONE | NITWIT)
            || mob.plugin_equipment_slot(0).is_some()
            || mob.protectors.is_some()
        {
            return Ok(());
        }
        let eyes = mob.eyes();
        let mut players: Vec<_> = players
            .iter()
            .filter(|p| distance_sq(p.pos, mob.pose.pos) <= 17.)
            .collect();
        players.sort_unstable_by(|a, b| {
            distance_sq(a.pos, mob.pose.pos)
                .total_cmp(&distance_sq(b.pos, mob.pose.pos))
                .then(a.id.cmp(&b.id))
        });
        for player in players {
            let look = [player.pos[0], player.eye, player.pos[2]];
            let Some(details) = sim.players.details(player.id) else {
                continue;
            };
            let Some(held) = details
                .inventory
                .get(details.selected)
                .and_then(Option::as_ref)
            else {
                continue;
            };
            if crate::targeting::clear_path(&sim.registry, eyes, look, |[x, y, z]| block(x, y, z))
                != Some(true)
            {
                continue;
            }
            sim.initialize_trades(mob, chunks)?;
            let cycle = self.now.div_euclid(40) as usize;
            if let Some(item) = mob
                .villager
                .trades
                .offers
                .as_deref()
                .and_then(|offers| trade_display(offers, held, cycle))
            {
                // The carried-item view replicates this transient preview
                // without moving an item into the villager's inventory.
                mob.allay.held = Some(Box::new(item.clone()));
                mob.brain.look_target = Some(look);
                mob.brain.look_ticks = 2;
                mob.brain.looking_around = false;
                break;
            }
        }
        Ok(())
    }

    fn jump_on_bed(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        block: &Read<'_>,
        mob: &mut Mob,
    ) -> Option<(Point, Point)> {
        if !(10..12000).contains(&self.day.rem_euclid(24000)) {
            return None;
        }
        let origin = mob.pose.chunk();
        let plan = mob.villager.ai.plan();
        let bed = if let Some(bed) = plan.jump_bed {
            bed
        } else {
            if !mob.brain.path.is_empty() {
                return None;
            }
            let bed = (-3..=3)
                .flat_map(|dx| (-3..=3).map(move |dz| ChunkPos::new(origin.x + dx, origin.z + dz)))
                .filter_map(|key| chunks.get(&key))
                .filter(|loaded| loaded.editable && !loaded.copied)
                .flat_map(|loaded| &loaded.village_sites.points)
                .filter(|site| site.kind.id == HOME)
                .map(|site| (distance(mob.pose.pos, site.pos), site.pos))
                .filter(|(d, [x, y, z])| {
                    *d <= 48. * 48.
                        && block(*x, *y + 1, *z)
                            .and_then(|id| sim.registry.block_metadata(id))
                            .is_some_and(|m| m.collision.is_empty())
                })
                .min_by(|(a, p), (b, q)| a.total_cmp(b).then(p.cmp(q)))?
                .1;
            let mut random = mob.brain.rng();
            plan.jumps = random.next_int_inclusive(3, 6) as u8;
            mob.brain.random = random.state().seed;
            plan.jump_bed = Some(bed);
            plan.walk_ticks = 100;
            plan.jump_cooldown = 0;
            bed
        };
        let jumpable = |[x, y, z]: Pos| {
            block(x, y, z)
                .and_then(|id| sim.registry.block_state(id))
                .is_some_and(|state| state.name.ends_with("_bed"))
        };
        let [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
        let surface = jumpable([x, y, z]);
        let over = surface || jumpable([x, y - 1, z]);
        if !jumpable(bed)
            || if over {
                plan.jumps == 0
            } else {
                plan.walk_ticks == 0
            }
        {
            plan.jump_bed = None;
            mob.brain.target = None;
            mob.brain.path.clear();
            return None;
        }
        let target = center(bed);
        if over {
            mob.brain.target = None;
            mob.brain.path.clear();
            if let Some(impulse) = bounce(mob.pose.grounded, surface, &mut plan.jump_cooldown) {
                mob.pose.motion[1] = impulse;
                plan.jumps -= 1;
            }
            return Some((mob.pose.pos, target));
        }
        plan.walk_ticks -= 1;
        let dx = target[0] - mob.pose.pos[0];
        let dz = target[2] - mob.pose.pos[2];
        if mob.pose.grounded && dx.hypot(dz) < 1.45 && (target[1] - mob.pose.pos[1]).abs() < 0.9 {
            mob.pose.motion = [dx * 0.15, 0.3, dz * 0.15];
        }
        Some(([target[0], f64::from(bed[1] + 1), target[2]], target))
    }

    pub(in crate::play::world::mobs) fn social(mob: &Mob, now: i64) -> bool {
        mob.kind == Kind::Villager
            && mob.health > 0.
            && !mob.baby()
            && mob.brain.panic == 0
            && mob.hurt_ticks == 0
            && mob.villager.ai.sleeping.is_none()
            && !mob.villager.ai.hiding(now)
            && mob.villager.ai.current_plan().is_some_and(|p| {
                matches!(p.activity, IDLE | MEET)
                    && (now < p.last_gossip || now.saturating_sub(p.last_gossip) >= 1200)
            })
    }

    fn work(&self, sim: &Simulation, chunks: &Chunks, mob: &mut Mob, pos: Pos) -> io::Result<()> {
        // WorkAtPoi updates the cooldown on a successful coin toss, even
        // if the villager is still walking to the job site.
        if self.now - mob.villager.ai.plan().work_check < 300
            || !farming::precipitation::with_level_random(|rng| Ok(rng.next_bounded(2) == 0))?
        {
            return Ok(());
        }
        mob.villager.ai.plan().work_check = self.now;
        if distance(mob.pose.pos, pos) >= 1.73 * 1.73 {
            return Ok(());
        }
        mob.villager.last_worked = Some(self.now);
        let profession = mob.villager.profession;
        if !matches!(profession, NONE | NITWIT) {
            let job = profession.trim_start_matches("minecraft:");
            sim.play_sound(
                &format!("minecraft:entity.villager.work_{job}"),
                6,
                mob.pose.pos,
                1.,
                1.,
            );
        }
        let snapshot = mob.clone();
        mob.villager.trades.restock_if(self.now, self.day, |offer| {
            sim.trade_event(&snapshot, chunks, -1, 3, offer, None)
                .is_some()
        });
        Ok(())
    }

    pub(in crate::play::world::mobs) fn goal(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        block: &Read<'_>,
        players: &[crate::mobs::Target],
        mob: &mut Mob,
    ) -> io::Result<Option<(Point, Point)>> {
        if sim.dimension != crate::level::BuiltinDimension::Overworld || mob.health <= 0. {
            return Ok(None);
        }
        mob.allay.held = None;
        self.defense.sense(sim, mob, block);
        if mob.villager.ai.sleeping.is_none() {
            self.acquire_pois(sim, chunks, block, mob)?;
        }
        let pos = mob.pose.pos.map(|p| p.floor() as i32);
        let active = raid::active(mob);
        let check =
            farming::precipitation::with_level_random(|random| Ok(random.next_bounded(20) == 0))?;
        let nearby = if check || active || !self.rings.is_empty() || mob.villager.ai.bell.is_some()
        {
            sim.nearby_raid(pos)
        } else {
            None
        };
        if (active || check)
            && let Some(goal) = self.raid_goal(sim, chunks, mob, nearby, check)?
        {
            self.stop_giving(mob)?;
            return Ok(goal);
        }
        // ReactToBell never enters HIDE in a raid, even before SetRaidStatus runs.
        if nearby.is_none()
            && let Some(hiding) = self.react_to_bell(chunks, mob)
        {
            self.stop_giving(mob)?;
            return Ok(hiding);
        }
        let scheduled = schedule(self.day, mob.baby(), &mob.villager);
        let plan = mob.villager.ai.plan();
        if self.now >= plan.next_activity {
            plan.next_activity = self.now + 21;
            plan.activity = scheduled;
        }
        let activity = plan.activity;
        if activity != PLAY {
            plan.chasing = None;
            if mob.villager.ai.speed == 0.6 {
                mob.villager.ai.speed = 0.;
            }
        }
        if !matches!(activity, PLAY | IDLE) || !mob.baby() {
            mob.villager.ai.plan().jump_bed = None;
        }
        if mob.brain.panic > 0
            || mob.villager.trades.customer().is_some()
            || mob.villager.ai.sleeping.is_some()
        {
            self.stop_giving(mob)?;
            return Ok(None);
        }
        if let Some(goal) = self.hero_goal(sim, block, mob, activity)? {
            return Ok(goal);
        }
        self.show_trades(sim, chunks, block, players, mob, activity)?;
        if activity == IDLE
            && let Some((target, eyes)) = mob.villager.ai.plan().gaze
        {
            mob.brain.look_target = Some(eyes);
            mob.brain.look_ticks = 2;
            mob.brain.looking_around = false;
            if (0..3)
                .map(|i| (mob.pose.pos[i] - target[i]).powi(2))
                .sum::<f64>()
                <= 4.
            {
                mob.brain.path.clear();
                mob.brain.target = None;
                mob.brain.cooldown = 20;
                return Ok(None);
            }
            return Ok(Some((target, eyes)));
        }
        if activity != REST
            && let Some(target) = self.meals.wanted(self.now, sim, block, mob)
        {
            return Ok(Some((target, target)));
        }
        if let Some(p) = mob.villager.potential_job {
            let plan = mob.villager.ai.plan();
            if plan.assigned.is_some() || matches!(activity, IDLE | PLAY | WORK) {
                plan.assigned.get_or_insert(self.now);
                return Ok(approach(mob, p, 2.));
            }
        }
        if mob.baby() && matches!(activity, PLAY | IDLE) {
            if activity == PLAY && mob.villager.ai.plan().jump_bed.is_none() {
                let visible: Vec<_> = self
                    .defense
                    .children
                    .iter()
                    .copied()
                    .filter(|child| {
                        child.id != mob.id
                            && distance_sq(mob.pose.pos, child.pos) <= 256.
                            && crate::targeting::clear_path(
                                &sim.registry,
                                mob.eyes(),
                                child.eyes,
                                |[x, y, z]| block(x, y, z),
                            ) == Some(true)
                    })
                    .collect();
                if !visible.is_empty() {
                    return Ok(self.play_tag(mob, &visible, sim, block));
                }
            }
            mob.villager.ai.plan().chasing = None;
            if let Some(goal) = self.jump_on_bed(sim, chunks, block, mob) {
                return Ok(Some(goal));
            }
        }
        match (activity, &mob.villager) {
            (WORK, Villager { job: Some(p), .. }) => {
                let p = *p;
                self.work(sim, chunks, mob, p)?;
                if let Some(plot) = farmer::goal(self.now, sim, block, mob, p)? {
                    return Ok(approach(mob, plot, 1.0));
                }
                Ok(approach(mob, p, 1.73))
            }
            (
                MEET,
                Villager {
                    meeting: Some(p), ..
                },
            ) => {
                let p = *p;
                Ok(approach(mob, p, 6.))
            }
            (REST, Villager { home: Some(p), .. }) => {
                let p = *p;
                Ok(approach(mob, p, 2.))
            }
            (PLAY, Villager { meeting, home, .. }) if mob.baby() => {
                let anchor = meeting.or(*home);
                Ok(anchor.and_then(|p| play(mob, p)))
            }
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_matching_in_stock_trades() -> io::Result<()> {
        let offer = Offer {
            buy: Item::new("emerald", 2)?,
            buy_b: Some(Item::new("book", 1)?),
            sell: Item::new("bookshelf", 1)?,
            uses: 0,
            max_uses: 1,
            xp: 0,
            multiplier: 0.,
            demand: 0,
            special: 0,
            reward_exp: false,
            ignore_discounts: false,
        };
        let mut sold_out = offer.clone();
        sold_out.uses = sold_out.max_uses;
        let offers = [sold_out, offer];
        assert_eq!(
            trade_display(&offers, &Item::new("emerald", 1)?, 40),
            Some(&offers[1].sell)
        );
        assert_eq!(
            trade_display(&offers, &Item::new("book", 1)?, 0),
            Some(&offers[1].sell)
        );
        assert_eq!(trade_display(&offers, &Item::new("stone", 1)?, 0), None);
        assert_eq!(
            trade_display(&offers[..1], &Item::new("emerald", 1)?, 0),
            None
        );
        Ok(())
    }

    #[test]
    fn tag_chases_the_nearest_other_child() {
        let child = |id, x| defense::Child {
            id,
            pos: [x, 0., 0.],
            eyes: [x, 0.75, 0.],
            chasing: None,
        };
        let children = [child(1, 0.), child(2, 17.), child(3, 3.), child(4, 4.)];
        assert_eq!(
            tag_target(&children, 1, [0.; 3]).map(|child| child.id),
            Some(3)
        );
        assert!(tag_target(&children[..2], 1, [0.; 3]).is_none());
        let mut game = children;
        game[2].chasing = Some(4);
        assert_eq!(tag_target(&game, 1, [0.; 3]).unwrap().id, 4);
    }

    #[test]
    fn jumps_only_when_grounded_on_a_bed_and_ready() {
        let mut cooldown = 0;
        assert!(bounce(true, true, &mut cooldown).unwrap() > 0.);
        for _ in 0..5 {
            assert_eq!(bounce(true, true, &mut cooldown), None);
        }
        assert_eq!(bounce(false, true, &mut cooldown), None);
        assert_eq!(bounce(true, false, &mut cooldown), None);
        assert!(bounce(true, true, &mut cooldown).is_some());
    }
}
