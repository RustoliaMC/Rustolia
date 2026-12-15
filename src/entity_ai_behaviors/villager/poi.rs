use std::collections::HashMap;

use super::*;

pub fn poi_competitor_scan() -> OneShot {
    BehaviorBuilder::checked(
        "PoiCompetitorScan",
        [JOB_SITE.present(), NEARBY.present()],
        |c| {
            let Some(&job) = c.memory.get(JOB_SITE) else {
                return false;
            };
            if job.dimension != c.entity().dimension || !c.world.owns_block(job.pos) {
                return true;
            }
            let Some(poi) = c.world.poi_at(job.pos) else {
                return true;
            };
            let nearby = c.memory.get(NEARBY).cloned().unwrap_or_default();
            let mut winner = c.actor;
            let mut xp = c.entity().villager_xp;
            for other in nearby {
                if other == c.actor {
                    continue;
                }
                let Some(villager) = c
                    .world
                    .entity(other)
                    .filter(|e| e.kind == "villager" && e.alive)
                else {
                    continue;
                };
                if c.world.brain(other).and_then(|b| b.get(JOB_SITE)) != Some(&job)
                    || !c.world.profession_matches_poi(other, poi)
                {
                    continue;
                }
                let loser = if xp > villager.villager_xp {
                    other
                } else {
                    xp = villager.villager_xp;
                    std::mem::replace(&mut winner, other)
                };
                if loser == c.actor {
                    c.memory.erase(JOB_SITE);
                } else if let Some(brain) = c.world.brain_mut(loser) {
                    brain.erase(JOB_SITE);
                }
            }
            true
        },
    )
}

pub fn reset_profession() -> OneShot {
    BehaviorBuilder::checked("ResetProfession", [JOB_SITE.absent()], |c| {
        let body = c.entity();
        if matches!(body.profession, "none" | "nitwit")
            || body.villager_xp != 0
            || body.villager_level > 1
        {
            return false;
        }
        let Some(profession) = c.world.profession_event(c.actor, "none") else {
            return false;
        };
        c.emit(Command::Profession(profession));
        c.emit(Command::RefreshBrain);
        true
    })
}
pub fn set_closest_home_as_walk_target(speed: f32) -> OneShot {
    let mut cache = HashMap::<BlockPos, Tick>::new();
    let mut last: Tick = 0;
    BehaviorBuilder::checked(
        "SetClosestHomeAsWalkTarget",
        [WALK.absent(), HOME.absent()],
        move |c| {
            let now = c.world.game_time();
            if now.wrapping_sub(last) < 20 {
                return false;
            }
            let center = c.block();
            let homes = c.world.home_pois(center, 48);
            let closest = homes
                .iter()
                .map(|(pos, _)| center.distance_squared(*pos))
                .min_by(f64::total_cmp);
            if !closest.is_some_and(|distance| distance > 4.) {
                return false;
            }

            last = now.wrapping_add(c.world.level_random().below(20) as i64);
            let mut tried = 0;
            let mut candidates = Vec::new();
            for (pos, poi) in homes {
                if cache.contains_key(&pos) {
                    continue;
                }
                tried += 1;
                if tried >= 5 {
                    continue;
                }
                cache.insert(pos, last.wrapping_add(40));
                candidates.push((pos, poi));
            }
            if let Some(path) = c
                .world
                .path_to_pois(c.actor, &candidates)
                .filter(|path| path.can_reach)
            {
                if c.world.poi_at(path.target).is_some() {
                    c.memory.set(WALK, WalkTarget::new(path.target, speed, 1));
                    c.emit(Command::DebugPoi(path.target));
                }
            } else if tried < 5 {
                cache.retain(|_, expiry| *expiry >= last);
            }
            true
        },
    )
}
pub fn set_walk_target_from_block_memory(
    key: MemoryKey<GlobalPos>,
    speed: f32,
    close: i32,
    too_far: i32,
    too_long: Tick,
) -> OneShot {
    BehaviorBuilder::checked(
        "SetWalkTargetFromBlockMemory",
        [CANT_REACH.registered(), WALK.absent(), key.present()],
        move |c| {
            let Some(&target) = c.memory.get(key) else {
                return false;
            };
            if target.dimension == c.entity().dimension
                && c.memory
                    .get(CANT_REACH)
                    .is_none_or(|&time| c.world.game_time().wrapping_sub(time) <= too_long)
            {
                let distance = target.pos.manhattan(c.block());
                if distance > i64::from(too_far) {
                    for attempt in 1..=1000 {
                        let position = c.random_position(RandomPosition::Towards {
                            horizontal: 15,
                            vertical: 7,
                            target: target.pos.bottom_center(),
                        });
                        if attempt == 1000 {
                            break;
                        }
                        if let Some(pos) = position
                            .filter(|p| p.block().manhattan(c.block()) <= i64::from(too_far))
                        {
                            c.memory.set(WALK, WalkTarget::new(pos, speed, close));
                            return true;
                        }
                    }
                } else {
                    if distance > i64::from(close) {
                        c.memory
                            .set(WALK, WalkTarget::new(target.pos, speed, close));
                    }
                    return true;
                }
            }
            c.emit(Command::ReleasePoi(key.0, target));
            c.memory.erase(key);
            c.memory.set(CANT_REACH, c.timestamp);
            true
        },
    )
}

fn stroll_near_poi(
    name: &'static str,
    key: MemoryKey<GlobalPos>,
    speed: f32,
    close: i32,
    max: i32,
    around: bool,
) -> OneShot {
    let mut next = 0;
    BehaviorBuilder::checked(name, [WALK.registered(), key.present()], move |c| {
        let Some(&target) = c.memory.get(key) else {
            return false;
        };
        if target.dimension != c.entity().dimension
            || target.pos.center().distance_squared(c.position()) >= f64::from(max).powi(2)
        {
            return false;
        }
        if c.timestamp > next {
            if around {
                let pos = c.random_position(RandomPosition::Land {
                    horizontal: 8,
                    vertical: 6,
                });
                c.memory
                    .set_or_erase(WALK, pos.map(|p| WalkTarget::new(p, speed, 1)));
                next = c.timestamp.wrapping_add(180);
            } else {
                c.memory
                    .set(WALK, WalkTarget::new(target.pos, speed, close));
                next = c.timestamp.wrapping_add(80);
            }
        }
        true
    })
}
pub fn stroll_around_poi(key: MemoryKey<GlobalPos>, speed: f32, max: i32) -> OneShot {
    stroll_near_poi("StrollAroundPoi", key, speed, 1, max, true)
}
pub fn stroll_to_poi(key: MemoryKey<GlobalPos>, speed: f32, close: i32, max: i32) -> OneShot {
    stroll_near_poi("StrollToPoi", key, speed, close, max, false)
}

pub fn yield_job_site(speed: f32) -> OneShot {
    BehaviorBuilder::checked(
        "YieldJobSite",
        [
            POTENTIAL_JOB_SITE.present(),
            JOB_SITE.absent(),
            NEARBY.present(),
            WALK.registered(),
            LOOK.registered(),
        ],
        move |c| {
            let body = c.entity();
            if body.baby || body.profession != "none" {
                return false;
            }
            let Some(&job) = c.memory.get(POTENTIAL_JOB_SITE) else {
                return false;
            };
            if job.dimension != body.dimension || !c.world.owns_block(job.pos) {
                return true;
            }
            let Some(poi) = c.world.poi_at(job.pos) else {
                return true;
            };
            let nearby = c.memory.get(NEARBY).cloned().unwrap_or_default();
            for id in nearby {
                if id == c.actor
                    || !c
                        .world
                        .entity(id)
                        .is_some_and(|entity| entity.alive && entity.kind == "villager")
                    || c.world
                        .brain(id)
                        .is_some_and(|brain| brain.has(POTENTIAL_JOB_SITE))
                    || !c.world.profession_matches_poi(id, poi)
                {
                    continue;
                }
                let occupied = c
                    .world
                    .brain(id)
                    .and_then(|brain| brain.get(JOB_SITE))
                    .copied();
                let eligible = match occupied {
                    Some(pos) => pos.pos == job.pos,
                    None => c
                        .world
                        .create_path(id, job.pos, poi.valid_range, None)
                        .is_some_and(|path| path.can_reach),
                };
                if !eligible {
                    continue;
                }
                c.memory.erase(WALK);
                c.memory.erase(LOOK);
                c.memory.erase(POTENTIAL_JOB_SITE);
                if occupied.is_none() {
                    if let Some(brain) = c.world.brain_mut(id) {
                        brain.set(LOOK, job.pos.into());
                        brain.set(WALK, WalkTarget::new(job.pos, speed, 1));
                        brain.set(POTENTIAL_JOB_SITE, job);
                    }
                    c.emit(Command::DebugPoi(job.pos));
                }
                break;
            }
            true
        },
    )
}
