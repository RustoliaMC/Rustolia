//! Camel.getBodyAnchorAnimationYOffset, rider order and transient dash state.
//! Only the signed start tick is persistent. Passenger leases belong to the
//! player sessions and must never keep a disconnected player alive.
use super::{Kind, Mob, Seat};
use std::sync::{Arc, Weak};

#[derive(Clone, Debug, Default)]
pub(crate) struct Camel {
    pub last_pose_tick: i64,
    pub cooldown: u8,
    pub dashing: bool,
    pub locked: bool,
    pub leash_pull: bool,
    pub startled: bool,
    pub synced_tame: bool,
    pub rest_delay: u8,
    pub rear: Weak<Seat>,
    /// Non-player rear passenger. Only the live entity id is held here.
    pub rear_mob: Option<i32>,
    pub animation_time: i64,
}

impl Camel {
    pub fn sitting(&self) -> bool {
        self.last_pose_tick < 0
    }

    pub fn elapsed(&self, now: i64) -> i64 {
        now.saturating_sub(self.last_pose_tick.saturating_abs())
    }

    pub fn transitioning(&self, now: i64) -> bool {
        self.elapsed(now) < if self.sitting() { 40 } else { 52 }
    }

    pub fn still(&self, now: i64) -> bool {
        self.sitting() || self.transitioning(now)
    }

    pub fn stand_at(&mut self, now: i64) {
        self.last_pose_tick = now.saturating_sub(53).max(0);
    }

    pub fn dimensions(&self, baby: bool) -> [f64; 2] {
        let size: [f32; 2] = match (baby, self.sitting()) {
            (false, false) => [1.7, 2.375],
            (false, true) => [1.7, 2.375 - 1.43],
            (true, false) => [0.95, 1.4],
            (true, true) => [0.95, 0.425],
        };
        size.map(f64::from)
    }

    pub fn eye_height(&self, baby: bool) -> f64 {
        f64::from(match (baby, self.sitting()) {
            (false, false) => 2.275f32,
            (false, true) => 0.845,
            (true, false) => 1.38,
            (true, true) => 0.41,
        })
    }

    fn anchor(&self, front: bool, time: i64) -> f64 {
        // Babies cannot be mounted. The adult seat interpolates in two
        // segments, with different flex points for the front and rear.
        let base = self.dimensions(false)[1] - 0.375;
        let drop = 1.43f32 - 0.2;
        let bottom = 1.43 - drop;
        let down = self.sitting();
        let (duration, half, flex) = match (down, front) {
            (true, true) => (40., 28., 0.5),
            (true, false) => (40., 28., 0.1),
            (false, true) => (52., 24., 0.6),
            (false, false) => (52., 32., 0.35),
        };
        let elapsed = self.elapsed(time).max(0) as f32;
        if elapsed >= duration {
            return base + if down { f64::from(bottom) } else { 0. };
        }
        let mid = 1.43 - flex * drop;
        let [start, mid, end] = if down {
            [1.43, mid, bottom]
        } else {
            [bottom - 1.43, bottom - mid, 0.]
        };
        let offset = if elapsed < half {
            start + elapsed / half * (mid - start)
        } else {
            mid + (elapsed - half) / (duration - half) * (end - mid)
        };
        base + f64::from(offset)
    }
}

impl Mob {
    pub(crate) fn front_rider(&self) -> Option<Arc<Seat>> {
        self.ghast_seats()
            .next()
            .or_else(|| self.camel.rear.upgrade())
    }

    pub(crate) fn sole_rider(&self) -> Option<Arc<Seat>> {
        if self.kind == Kind::HappyGhast {
            let mut seats = self.ghast_seats();
            let only = seats.next()?;
            return seats.next().is_none().then_some(only);
        }
        match (self.brain.rider.upgrade(), self.camel.rear.upgrade()) {
            (Some(seat), None) | (None, Some(seat)) => Some(seat),
            _ => None,
        }
    }

    pub(crate) fn carries_player(&self, seat: &Arc<Seat>) -> bool {
        self.passenger().is_some()
            && (self.brain.rider.as_ptr() == Arc::as_ptr(seat)
                || self.camel.rear.as_ptr() == Arc::as_ptr(seat)
                || self.kind == Kind::HappyGhast
                    && self.ghast_seats().any(|s| Arc::ptr_eq(&s, seat)))
    }

    pub(crate) fn rider_ids(&self) -> [Option<i32>; 4] {
        if self.kind == Kind::HappyGhast && self.health > 0. && self.mob_passenger().is_none() {
            let mut seats = self.ghast_seats();
            return std::array::from_fn(|_| seats.next().map(|seat| seat.player));
        }
        if self.kind.camel() && self.health > 0. {
            let front = self.brain.rider.upgrade().map(|s| s.player).or_else(|| self.mob_passenger());
            let rear = self.camel.rear.upgrade().map(|s| s.player).or(self.camel.rear_mob);
            let mut seats = [front, rear].into_iter().flatten();
            return std::array::from_fn(|_| seats.next());
        }
        [self.passenger().or_else(|| self.mob_passenger()), None, None, None]
    }

    pub(crate) fn promote_rider(&mut self) {
        if self.kind == Kind::HappyGhast {
            self.compact_ghast_seats();
        }
        if self.kind.camel() && self.brain.rider.strong_count() == 0 && self.mob_passenger().is_none() {
            self.brain.rider = std::mem::take(&mut self.camel.rear);
            self.horse.jump_pending = 0.;
        }
    }

    pub(crate) fn camel_attachment(&self, front: bool, now: i64) -> [f64; 3] {
        let (sin, cos) = crate::physics::sin_cos_degrees(self.pose.rotation[0]);
        let offset = if front { 0.5f32 } else { -0.7 };
        [
            -f64::from(offset * sin),
            self.camel.anchor(front, now),
            f64::from(offset * cos),
        ]
    }
}
