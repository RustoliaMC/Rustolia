//! SetRaidStatus and ResetRaidStatus sample independently. A raid overrides
//! the ordinary schedule, including work and rest, until the reset passes.
use super::*;
use crate::play::RaidStatus;
use crate::play::world::point_light;

const PRE_RAID: u8 = 5;
const RAID: u8 = 6;
type Goal = Option<(Point, Point)>;

pub(super) fn active(mob: &Mob) -> bool {
    mob.villager
        .ai
        .current_plan()
        .is_some_and(|p| matches!(p.activity, PRE_RAID | RAID))
}

fn switch(now: i64, mob: &mut Mob, activity: u8) {
    let ai = &mut mob.villager.ai;
    ai.speed = 0.;
    ai.bell = None;
    let plan = ai.plan();
    plan.activity = activity;
    plan.next_activity = now;
    plan.hiding_place = None;
    plan.next_hide_search = now;
    plan.celebrating = false;
    plan.gaze = None;
    plan.plot = None;
    plan.pair = None;
    mob.brain.path.clear();
    mob.brain.target = None;
    mob.brain.look_target = None;
}

impl Village {
    pub(super) fn raid_goal(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        mob: &mut Mob,
        nearby: Option<(RaidStatus, bool)>,
        check: bool,
    ) -> io::Result<Option<Goal>> {
        if check && let Some((RaidStatus::Ongoing | RaidStatus::Victory, started)) = nearby {
            let activity = if started { RAID } else { PRE_RAID };
            if mob.villager.ai.plan().activity != activity {
                switch(self.now, mob, activity);
            }
        }
        if !active(mob) {
            return Ok(None);
        }
        let reset = farming::precipitation::with_level_random(|rng| Ok(rng.next_bounded(20) == 0))?;
        if reset
            && matches!(
                nearby,
                None | Some((RaidStatus::Loss | RaidStatus::Stopped, _))
            )
        {
            switch(self.now, mob, activity::IDLE);
            return Ok(None);
        }
        if mob.villager.ai.sleeping.is_some()
            || mob.villager.trades.customer().is_some()
            || mob.brain.panic > 0
        {
            mob.villager.ai.speed = 0.;
            return Ok(Some(None));
        }
        if mob.villager.ai.plan().activity == PRE_RAID {
            return Ok(Some(pre_raid(mob)?));
        }
        Ok(Some(match nearby {
            Some((RaidStatus::Ongoing, _)) => {
                mob.villager.ai.speed = f64::from(0.7f32);
                let plan = mob.villager.ai.plan();
                if plan.hiding_place.is_none() && self.now >= plan.next_hide_search {
                    plan.next_hide_search = self.now + 20;
                    let place = bell::hiding_place(chunks, mob, 24, 1.);
                    mob.villager.ai.plan().hiding_place = place;
                }
                mob.villager
                    .ai
                    .plan()
                    .hiding_place
                    .and_then(|pos| activity::approach(mob, pos, 1.))
            }
            Some((RaidStatus::Victory, _)) => self.victory(sim, chunks, mob),
            _ => None,
        }))
    }

    fn victory(&self, sim: &Simulation, chunks: &Chunks, mob: &mut Mob) -> Goal {
        mob.villager.ai.speed = 0.5;
        let origin @ [x, y, z] = mob.pose.pos.map(|v| v.floor() as i32);
        let feet = mob.pose.pos[1];
        let outside = |pos @ [x, h, z]: Pos| {
            let Some(cell) = chunks.get(&key(pos)).filter(|c| c.editable && !c.copied) else {
                return false;
            };
            let column =
                point_light::direct_sky(&cell.chunk.read().unwrap(), &sim.registry, x, h.min(y), z);
            h >= column.sky && f64::from(column.rain) <= feet
        };
        let plan = mob.villager.ai.plan();
        if !plan.celebrating {
            if self.now < plan.next_hide_search {
                return plan
                    .hiding_place
                    .and_then(|p| activity::approach(mob, p, 1.));
            }
            if !outside(origin) {
                let mut random = mob.brain.rng();
                plan.hiding_place = (0..10)
                    .map(|_| {
                        [
                            x + random.next_bounded(20) - 10,
                            y + random.next_bounded(6) - 3,
                            z + random.next_bounded(20) - 10,
                        ]
                    })
                    .find(|&p| outside(p));
                mob.brain.random = random.state().seed;
                plan.next_hide_search = self.now + 20;
                return plan
                    .hiding_place
                    .and_then(|p| activity::approach(mob, p, 1.));
            }
            plan.celebrating = true;
            plan.hiding_place = None;
            mob.brain.target = None;
            mob.brain.path.clear();
        }
        let mut random = mob.brain.rng();
        let call = random.next_bounded(100) == 0;
        mob.brain.random = random.state().seed;
        if call {
            sim.voice(mob, "celebrate");
        }
        let mut random = mob.brain.rng();
        if random.next_bounded(200) == 0 && outside(origin) {
            mob.villager.ai.plan().rocket =
                Some((random.next_bounded(16) as u8, random.next_bounded(3) as u8));
        }
        mob.brain.random = random.state().seed;
        None
    }
}

fn pre_raid(mob: &mut Mob) -> io::Result<Goal> {
    mob.villager.ai.speed = 0.75;
    let Some(meeting) = mob.villager.meeting else {
        return Ok(None);
    };
    let pos = mob.pose.pos.map(|n| n.floor() as i32);
    if farming::precipitation::with_level_random(|rng| Ok(rng.next_float() > 0.95))?
        && distance(center(pos), meeting) < 9.
    {
        mob.villager.ai.plan().ring = Some(meeting);
    }
    Ok(activity::approach(mob, meeting, 2.))
}
