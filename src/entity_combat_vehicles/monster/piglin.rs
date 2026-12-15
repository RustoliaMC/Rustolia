//! Piglin poses and admiring and hunting memories.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PiglinArmPose {
    AttackingWithMeleeWeapon,
    CrossbowHold,
    CrossbowCharge,
    AdmiringItem,
    Dancing,
    #[default]
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timed<T> {
    pub value: T,
    pub expires_after: u64,
}

impl<T> Timed<T> {
    pub fn new(value: T, now: u64, duration: u64) -> Self {
        Self {
            value,
            expires_after: now.saturating_add(duration),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WantedItem {
    pub loved: bool,
    pub distance_squared: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HuntTarget {
    pub uuid: u128,
    pub hoglin: bool,
    pub dead_or_dying: bool,
    pub can_be_hunted: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Offhand {
    #[default]
    Empty,
    BlocksAttacks,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PiglinBrain {
    pub admiring_item: Option<Timed<()>>,
    pub admiring_disabled: Option<Timed<()>>,
    pub disable_walk_to_admire: Option<Timed<()>>,
    pub time_trying_to_reach: Option<i32>,
    pub nearest_visible_wanted_item: Option<WantedItem>,
    pub attack_target: Option<HuntTarget>,
    pub nearest_visible_huntable_hoglin: Option<HuntTarget>,
    pub angry_at: Option<Timed<u128>>,
    pub hunted_recently: Option<Timed<()>>,
    pub cant_reach_walk_target_since: Option<u64>,
}

impl PiglinBrain {
    pub fn expire_memories(&mut self, now: u64) {
        for slot in [
            &mut self.admiring_item,
            &mut self.admiring_disabled,
            &mut self.disable_walk_to_admire,
            &mut self.hunted_recently,
        ] {
            if slot.is_some_and(|memory| now > memory.expires_after) {
                *slot = None;
            }
        }
        if self
            .angry_at
            .is_some_and(|memory| now > memory.expires_after)
        {
            self.angry_at = None;
        }
    }
}

/// Draws from the level random stream, in the same order as the behavior.
pub trait HuntRandom {
    fn inclusive(&mut self, min: u64, max: u64) -> u64;
}

fn remember_hunt(brain: &mut PiglinBrain, now: u64, random: &mut impl HuntRandom) {
    brain.hunted_recently = Some(Timed::new((), now, random.inclusive(600, 2400)));
}

pub struct RememberIfHoglinWasKilled;

impl RememberIfHoglinWasKilled {
    pub fn run(brain: &mut PiglinBrain, now: u64, random: &mut impl HuntRandom) -> bool {
        let Some(target) = brain.attack_target else {
            return false;
        };
        if target.hoglin && target.dead_or_dying {
            remember_hunt(brain, now, random);
        }
        true
    }
}

pub struct StartAdmiringItemIfSeen {
    pub admire_duration: u64,
}

impl StartAdmiringItemIfSeen {
    pub fn run(&self, brain: &mut PiglinBrain, now: u64) -> bool {
        if brain.admiring_item.is_some()
            || brain.admiring_disabled.is_some()
            || brain.disable_walk_to_admire.is_some()
            || !brain
                .nearest_visible_wanted_item
                .is_some_and(|item| item.loved)
        {
            return false;
        }
        brain.admiring_item = Some(Timed::new((), now, self.admire_duration));
        true
    }
}

/// The caller supplies the current attackability and nearest-target checks
/// for the initiating piglin and the nearby adult piglins.
pub struct HuntParticipant<'a> {
    pub brain: &'a mut PiglinBrain,
    pub can_hunt: bool,
    pub target_attackable: bool,
    pub prefer_new_target: bool,
}

impl HuntParticipant<'_> {
    fn set_anger_target(&mut self, target: HuntTarget, now: u64, random: &mut impl HuntRandom) {
        if self.target_attackable {
            self.brain.cant_reach_walk_target_since = None;
            self.brain.angry_at = Some(Timed::new(target.uuid, now, 600));
            if target.hoglin && self.can_hunt {
                remember_hunt(self.brain, now, random);
            }
        }
    }
}

pub struct StartHuntingHoglin;

pub enum VisibleAdult<'a> {
    Nearby(usize),
    Other(&'a mut PiglinBrain),
}

impl StartHuntingHoglin {
    /// Nearby adults receive the anger broadcast in slice order. Visible
    /// adults can overlap the broadcast recipients and receive a separate cooldown.
    pub fn run(
        mut body: HuntParticipant<'_>,
        baby: bool,
        nearby_adults: &mut [HuntParticipant<'_>],
        visible_adults: &mut [VisibleAdult<'_>],
        now: u64,
        random: &mut impl HuntRandom,
    ) -> bool {
        let Some(target) = body.brain.nearest_visible_huntable_hoglin else {
            return false;
        };
        if baby
            || body.brain.angry_at.is_some()
            || body.brain.hunted_recently.is_some()
            || visible_adults.iter().any(|adult| match adult {
                VisibleAdult::Nearby(index) => nearby_adults
                    .get(*index)
                    .is_some_and(|adult| adult.brain.hunted_recently.is_some()),
                VisibleAdult::Other(brain) => brain.hunted_recently.is_some(),
            })
        {
            return false;
        }
        body.set_anger_target(target, now, random);
        remember_hunt(body.brain, now, random);
        for adult in &mut *nearby_adults {
            if adult.can_hunt && target.can_be_hunted && adult.prefer_new_target {
                adult.set_anger_target(target, now, random);
            }
        }
        for adult in visible_adults {
            let brain = match adult {
                VisibleAdult::Nearby(index) => {
                    nearby_adults.get_mut(*index).map(|adult| &mut *adult.brain)
                }
                VisibleAdult::Other(brain) => Some(&mut **brain),
            };
            if let Some(brain) = brain {
                remember_hunt(brain, now, random);
            }
        }
        true
    }
}

pub struct StopAdmiringIfItemTooFarAway {
    pub max_distance: f64,
}

impl StopAdmiringIfItemTooFarAway {
    pub fn run(&self, brain: &mut PiglinBrain, offhand: Offhand) -> bool {
        if brain.admiring_item.is_none()
            || offhand != Offhand::Empty
            || brain
                .nearest_visible_wanted_item
                .is_some_and(|item| item.distance_squared < self.max_distance * self.max_distance)
        {
            return false;
        }
        brain.admiring_item = None;
        true
    }
}

pub struct StopAdmiringIfTiredOfTryingToReachItem {
    pub max_time: i32,
    pub disable_time: u64,
}

impl StopAdmiringIfTiredOfTryingToReachItem {
    pub fn run(&self, brain: &mut PiglinBrain, offhand: Offhand, now: u64) -> bool {
        if brain.admiring_item.is_none()
            || brain.nearest_visible_wanted_item.is_none()
            || offhand != Offhand::Empty
        {
            return false;
        }
        match brain.time_trying_to_reach {
            None => brain.time_trying_to_reach = Some(0),
            Some(time) if time > self.max_time => {
                brain.admiring_item = None;
                brain.time_trying_to_reach = None;
                brain.disable_walk_to_admire = Some(Timed::new((), now, self.disable_time));
            }
            Some(time) => brain.time_trying_to_reach = Some(time.wrapping_add(1)),
        }
        true
    }
}

pub struct StopHoldingItemIfNoLongerAdmiring;

impl StopHoldingItemIfNoLongerAdmiring {
    pub fn run(brain: &PiglinBrain, offhand: Offhand, barter_or_put_away: impl FnOnce()) -> bool {
        if brain.admiring_item.is_none() && offhand == Offhand::Other {
            barter_or_put_away();
            return true;
        }
        false
    }
}
