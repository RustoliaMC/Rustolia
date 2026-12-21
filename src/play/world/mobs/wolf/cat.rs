//! CatTemptGoal runs before AvoidEntityGoal. Nearby sudden movement
//! or looking around too quickly interrupts a wild cat's approach.
use super::*;

pub(super) fn clear_wild(mob: &mut Mob) {
    if mob.brain.tempted.take().is_some() || mob.cat.fleeing {
        mob.brain.path.clear();
        mob.brain.target = None;
    }
    mob.cat.observed = None;
    mob.cat.running = false;
    mob.cat.fleeing = false;
    mob.cat.threat = None;
}

impl Pack<'_> {
    pub(in crate::play::world::mobs) fn stray(
        &self,
        mob: &mut Mob,
        free: bool,
    ) -> Option<(Point, Point)> {
        if !free || mob.hurt_ticks == 9 || mob.brain.panic > 0 {
            clear_wild(mob);
            return None;
        }
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return None;
        }
        let mut fish = None;
        let mut danger = None;
        let mut nearest = f64::INFINITY;
        let mut fear = f64::INFINITY;
        let range = mob.tempt_range();
        for &p in self.players {
            let d = distance(mob.pose.pos, p.pos);
            if d > range.max(16.).powi(2) || !self.local(p) {
                continue;
            }
            let lure = (p.tempt_range * (range / 10.)).max(2.);
            if d < nearest && d <= lure * lure && p.lures & tempt::CAT_FOOD != 0 {
                nearest = d;
                fish = Some(p);
            }
            if !mob.cat.trusting
                && p.vulnerable
                && d < fear
                && d <= (p.tempt_range * 1.6).powi(2)
                && crate::targeting::clear_path(
                    &self.sim.registry,
                    mob.eyes(),
                    [p.pos[0], p.eye, p.pos[2]],
                    |[x, y, z]| (self.block)(x, y, z),
                ) == Some(true)
            {
                fear = d;
                danger = Some(p.pos);
            }
        }
        if mob.brain.tempt_delay[0] > 0 {
            mob.brain.tempt_delay[0] -= 1;
        } else if let Some(p) = fish
            && let Some((rotation, _)) = self.sim.players.mob_view(p.id)
        {
            let changed = mob.brain.tempted != Some(p.id);
            let (base, angles) = mob.cat.observed.unwrap_or((p.pos, [0.; 2]));
            let confident = mob.cat.trusting || mob.cat.trusted == Some(p.id);
            if changed
                || confident
                || nearest >= 36.
                || (distance(base, p.pos) <= 0.010000000000000002
                    && (angles[0] - rotation[0]).abs() <= 5.
                    && (angles[1] - rotation[1]).abs() <= 5.)
            {
                if changed {
                    clear_wild(mob);
                }
                mob.brain.tempted = Some(p.id);
                if changed || !confident {
                    mob.cat.observed = Some((
                        if changed || nearest >= 36. {
                            p.pos
                        } else {
                            base
                        },
                        if changed { [0.; 2] } else { rotation },
                    ));
                }
                if mob.kind == Kind::Ocelot {
                    return Some((p.pos, [p.pos[0], p.eye, p.pos[2]]));
                }
                let mut rng = mob.brain.rng();
                if mob.cat.trusted.is_none() && rng.next_bounded(300) == 0 {
                    mob.cat.trusted = Some(p.id);
                } else if rng.next_bounded(250) == 0 {
                    mob.cat.trusted = None;
                }
                mob.brain.random = rng.state().seed;
                if mob.ticks % 100 == 0 {
                    let sound = if mob.baby() {
                        "baby_cat"
                    } else if mob.cat.sound == "minecraft:royal" {
                        "cat_royal"
                    } else {
                        "cat"
                    };
                    self.sim.play_sound(
                        &format!("minecraft:entity.{sound}.beg_for_food"),
                        6,
                        mob.pose.pos,
                        1.,
                        1.,
                    );
                }
                return Some((p.pos, [p.pos[0], p.eye, p.pos[2]]));
            }
        }
        if mob.brain.tempted.is_some() {
            clear_wild(mob);
            mob.brain.tempt_delay[0] = 50;
        }
        mob.cat.threat = danger;
        mob.cat.running = fear < 49.;
        None
    }
}

use crate::player_data::Item;

const MORNING_GIFT: &str = "minecraft:gameplay/cat_morning_gift";

fn prey(other: &Mob) -> bool {
    other.kind == Kind::Rabbit || other.kind == Kind::Turtle && other.baby() && !other.fish.in_water
}

impl Pack<'_> {
    /// Observe the transition before CatRelaxOnOwnerGoal clears its lying
    /// flag. The published sleeping position remains set on a vetoed wake.
    fn waking_owner(&self, cat: &Mob) -> bool {
        cat.kind == Kind::Cat
            && !cat.wolf.sitting
            && cat
                .cat
                .rest
                .as_ref()
                .is_some_and(|r| r.near_owner && r.lying)
            && self.owner(cat).is_some_and(|owner| {
                distance(cat.pose.pos, owner.pos) <= 16.
                    && matches!(self.sim.players.mob_view(owner.id), Some((_, None)))
                    && self
                        .sim
                        .players
                        .details(owner.id)
                        .is_none_or(|d| d.sleep_ticks >= 100)
            })
    }

    fn waking_gift(&self, day: i64, random: &mut impl RandomSource) -> io::Result<Vec<Item>> {
        // Constant keyframes in the day timeline straddle the clock wrap.
        if (362..23667).contains(&day.rem_euclid(24000)) || random.next_float() >= 0.7 {
            return Ok(Vec::new());
        }
        if let Some(result) = self
            .sim
            .loot
            .as_ref()
            .and_then(|loot| loot.roll_datapack(MORNING_GIFT, &self.sim.registry, random))
        {
            return result;
        }
        // The built-in gift pool has six weight-10 entries and one weight-2 entry.
        let gift = [
            "rabbit_hide",
            "rabbit_foot",
            "chicken",
            "feather",
            "rotten_flesh",
            "string",
            "phantom_membrane",
        ][random.next_bounded(62) as usize / 10];
        Ok(vec![Item::new(gift, 1)?])
    }

    pub(in crate::play::world::mobs) fn cat_wake(
        &self,
        cat: &Mob,
        ground: &ground::Ground,
        drops: &mut Vec<crate::drops::GroundItem>,
    ) -> io::Result<()> {
        if !self.waking_owner(cat) {
            return Ok(());
        }
        let day = self
            .sim
            .clock
            .query_clock(crate::clocks::OVERWORLD, crate::commands::TimeQuery::Day)?;
        let items = farming::precipitation::with_level_random(|rng| self.waking_gift(day, rng))?;
        if !items.is_empty() {
            let mut gifts =
                ground.prepare(self.chunks, ground::Source::Mob(cat.pose.pos), items)?;
            gifts.retain(|item| self.sim.carrier_event(self.chunks, cat, item, true, 0));
            drops.extend(gifts);
        }
        Ok(())
    }

    pub(in crate::play::world::mobs) fn cat_target(
        &self,
        cat: &mut Mob,
        decisions: &targeting::Decisions<'_>,
    ) -> Option<Target> {
        cat.brain.attack_delay = (cat.brain.attack_delay - 1).max(0);
        let previous = cat.brain.prey;
        let available = cat.wolf.owner.is_none()
            && cat.brain.tempted.is_none()
            && cat.cat.threat.is_none()
            && !cat.cat.fleeing
            && cat.brain.panic == 0
            && !cat.has_leash()
            && cat.hurt_ticks != 9;
        let mut found = None;
        if available {
            found = previous
                .and_then(|id| decisions.entity(id))
                .filter(|other| prey(other))
                .and_then(|other| decisions.combat_target(cat, other.id));
            if found.is_none() && (cat.ticks <= 1 || cat.ticks.wrapping_add(cat.id) & 1 == 0) {
                let mut rng = cat.brain.rng();
                let rabbits = rng.next_bounded(5) == 0;
                let turtles = rng.next_bounded(5) == 0;
                cat.brain.random = rng.state().seed;
                if rabbits || turtles {
                    let origin = cat.pose.chunk();
                    let radius = (cat.follow_range() / 16.).ceil() as u32;
                    found = self
                        .groups
                        .iter()
                        .filter(|(p, _)| {
                            p.x.abs_diff(origin.x) <= radius && p.z.abs_diff(origin.z) <= radius
                        })
                        .flat_map(|(_, group)| group.iter())
                        .filter(|other| {
                            prey(other)
                                && (if other.kind == Kind::Rabbit {
                                    rabbits
                                } else {
                                    turtles
                                })
                                && (other.pose.pos[1] - cat.pose.pos[1]).abs() <= 4.
                        })
                        .filter_map(|other| decisions.combat_target(cat, other.id))
                        .min_by(|a, b| {
                            distance(cat.pose.pos, a.pos).total_cmp(&distance(cat.pose.pos, b.pos))
                        });
                }
            }
        }
        cat.brain.prey = found.map(|t| t.id);
        if previous != cat.brain.prey {
            cat.brain.path.clear();
            cat.brain.target = None;
            if found.is_some() {
                cat.brain.acquisition_reason = Some(crate::mobs::TargetReason::ClosestEntity);
            }
        }
        found
    }

    pub(in crate::play::world::mobs) fn cat_chase(
        &self,
        cat: &mut Mob,
        target: Target,
    ) -> ([f32; 2], bool, Option<crate::mobs::Strike>) {
        let goal = (target.pos, [target.pos[0], target.eye, target.pos[2]]);
        let (input, jump, _) = cat.steer(&self.sim.registry, self.block, &[], Some(goal));
        let hit = crate::mobs::Strike {
            kind: Kind::Cat,
            dimensions: cat.dimensions(),
            damage: (3. + cat.effects.attack_damage_modifier()).max(0.) as f32,
            target: target.id,
            source: cat.id,
            uuid: cat.uuid,
            pose: cat.pose,
            health: cat.health,
            burning: false,
            armed: false,
            trial_knockback: false,
            baby_zombie: false,
        };
        if cat.brain.attack_delay == 0 && hit.in_reach(&target.body) && self.observed(cat, target) {
            cat.brain.attack_delay = 20;
            (input, jump, Some(hit))
        } else {
            (input, jump, None)
        }
    }

    pub(in crate::play::world::mobs) fn cat_contacts(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        strikes: &mut Vec<crate::mobs::Strike>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        for hit in strikes.extract_if(.., |hit| {
            hit.kind == Kind::Cat && (FIRST_ID..END_ID).contains(&hit.target)
        }) {
            if !grid(hit.pose.chunk())
                .filter_map(|k| next.get(&k))
                .flatten()
                .any(|m| m.id == hit.source && m.uuid == hit.uuid && m.health > 0.)
            {
                continue;
            }
            for key in grid(hit.pose.chunk()) {
                let Some(victim) = next
                    .get_mut(&key)
                    .and_then(|g| g.iter_mut().find(|m| m.id == hit.target))
                else {
                    continue;
                };
                if victim.health > 0.
                    && !victim.invulnerable
                    && hit.in_reach(&victim.body(victim.pose.pos))
                {
                    let prior = victim.damage_sequence;
                    let [x, _, z] = victim.pose.pos;
                    let push = sweep::push(victim, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
                    if victim.hurt_by_mob(&self.sim.registry, hit.damage, push, hit.source) {
                        self.sim
                            .hurt_effects(self.chunks, victim, prior, silverfish)?;
                        if victim.health <= 0. {
                            deaths.push(victim.clone());
                        }
                    }
                }
                break;
            }
        }
        Ok(())
    }
}

#[test]
fn cat_morning_gift_requires_lying_owner_and_dawn() -> io::Result<()> {
    alerts::owner_test(true, |sim, live, chunks, _| {
        let players = sim.players.mob_targets();
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        let pack = Pack::new(sim, chunks, live, &block, &players, &[]);
        let mut cat = sim.spawn(Kind::Cat, [41., 64., 40.], false)?;
        cat.wolf.owner = Some([1; 16]);
        let rest = cat.cat.rest.get_or_insert_default();
        rest.lying = true;
        rest.near_owner = true;
        let gift = |day| pack.waking_gift(day, &mut crate::random::LegacyRandomSource::new(4096));
        assert!(pack.waking_owner(&cat));
        let items = gift(0)?;
        assert_eq!(items.len(), 1);
        assert!(matches!(
            items[0].id.as_str(),
            "minecraft:rabbit_hide"
                | "minecraft:rabbit_foot"
                | "minecraft:chicken"
                | "minecraft:feather"
                | "minecraft:rotten_flesh"
                | "minecraft:string"
                | "minecraft:phantom_membrane"
        ));
        assert!(gift(362)?.is_empty());
        assert!(gift(23666)?.is_empty());
        assert!(
            pack.waking_gift(0, &mut crate::random::LegacyRandomSource::new(0))?
                .is_empty()
        );
        // The ordinary pet goal runs immediately after the wake check.
        // A second tick at dawn must not roll another gift.
        pack.goal(&mut cat, &mut None);
        assert!(!pack.waking_owner(&cat));
        Ok(())
    })
}

#[test]
fn untamed_cat_targets_rabbits_and_only_land_hatchlings() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        for (kind, age, water, expected) in [
            (Kind::Rabbit, 0, false, true),
            (Kind::Turtle, -50, false, true),
            (Kind::Turtle, 0, false, false),
            (Kind::Turtle, -50, true, false),
            (Kind::Chicken, 0, false, false),
        ] {
            let mut other = sim.spawn(kind, [41., 64., 40.], false)?;
            other.age = age;
            other.fish.in_water = water;
            let groups = [(key, Arc::new(vec![other.clone()]))];
            let pack = Pack::new(sim, chunks, live, &block, &[], &groups);
            let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
            let mut cat = sim.spawn(Kind::Cat, [40., 64., 40.], false)?;
            cat.brain.random = 123;
            let target = (0..100).find_map(|_| pack.cat_target(&mut cat, &decisions));
            assert_eq!(target.map(|t| t.id), expected.then_some(other.id));
            if let Some(target) = target {
                let hit = pack.cat_chase(&mut cat, target).2.unwrap();
                let mut strikes = vec![hit];
                let mut next = HashMap::from([(key, vec![cat.clone(), other.clone()])]);
                pack.cat_contacts(&mut next, &mut strikes, &mut Vec::new(), &mut Vec::new())?;
                assert!(strikes.is_empty());
                assert!(next[&key][1].health < other.health);
            }
            cat.wolf.owner = Some([1; 16]);
            assert!(pack.cat_target(&mut cat, &decisions).is_none());
        }
        Ok(())
    })
}
