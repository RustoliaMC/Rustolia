use std::any::{Any, TypeId};
use std::collections::{BTreeSet, HashMap};

use super::world::Context;

pub type Tick = i64;
pub type MemoryName = &'static str;

pub struct MemoryKey<T>(pub MemoryName, fn(&T) -> bool);
impl<T> Copy for MemoryKey<T> {}
impl<T> Clone for MemoryKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> MemoryKey<T> {
    pub const fn new(name: MemoryName) -> Self {
        Self(name, |_| false)
    }
}
impl<T> MemoryKey<Vec<T>> {
    /// Vanilla erases collection-valued memories when the collection is empty.
    pub const fn collection(name: MemoryName) -> Self {
        Self(name, Vec::is_empty)
    }
}
impl<T: 'static> MemoryKey<T> {
    pub fn present(self) -> Requirement {
        self.require(MemoryStatus::Present)
    }
    pub fn absent(self) -> Requirement {
        self.require(MemoryStatus::Absent)
    }
    pub fn registered(self) -> Requirement {
        self.require(MemoryStatus::Registered)
    }
    fn require(self, status: MemoryStatus) -> Requirement {
        Requirement {
            name: self.0,
            kind: TypeId::of::<T>(),
            status,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryStatus {
    Present,
    Absent,
    Registered,
}

#[derive(Clone, Copy, Debug)]
pub struct Requirement {
    pub name: MemoryName,
    kind: TypeId,
    pub status: MemoryStatus,
}

struct Slot {
    kind: TypeId,
    value: Option<(Box<dyn Any>, Option<Tick>)>,
}

#[derive(Default)]
pub struct Memories(HashMap<MemoryName, Slot>);

impl Memories {
    pub fn register<T: 'static>(&mut self, key: MemoryKey<T>) -> bool {
        self.register_requirements([key.registered()])
    }

    /// Register all listed keys, preserving existing values. Returns false on a type conflict.
    pub fn register_requirements(
        &mut self,
        requirements: impl IntoIterator<Item = Requirement>,
    ) -> bool {
        let mut valid = true;
        for requirement in requirements {
            let slot = self.0.entry(requirement.name).or_insert(Slot {
                kind: requirement.kind,
                value: None,
            });
            valid &= slot.kind == requirement.kind;
        }
        valid
    }

    pub fn check(&self, r: Requirement) -> bool {
        self.0.get(r.name).is_some_and(|slot| {
            slot.kind == r.kind
                && match r.status {
                    MemoryStatus::Present => slot.value.is_some(),
                    MemoryStatus::Absent => slot.value.is_none(),
                    MemoryStatus::Registered => true,
                }
        })
    }

    pub fn get<T: 'static>(&self, key: MemoryKey<T>) -> Option<&T> {
        self.0.get(key.0)?.value.as_ref()?.0.downcast_ref()
    }

    pub fn has<T: 'static>(&self, key: MemoryKey<T>) -> bool {
        self.get(key).is_some()
    }
    pub fn set<T: 'static>(&mut self, key: MemoryKey<T>, value: T) -> bool {
        self.write(key, value, None)
    }
    pub fn set_with_expiry<T: 'static>(&mut self, key: MemoryKey<T>, value: T, ttl: Tick) -> bool {
        self.write(key, value, Some(ttl))
    }
    fn write<T: 'static>(&mut self, key: MemoryKey<T>, value: T, ttl: Option<Tick>) -> bool {
        let Some(slot) = self
            .0
            .get_mut(key.0)
            .filter(|s| s.kind == TypeId::of::<T>())
        else {
            return false;
        };
        slot.value = (!(key.1)(&value)).then(|| {
            (
                Box::new(value) as Box<dyn Any>,
                ttl.filter(|&ttl| ttl != Tick::MAX),
            )
        });
        true
    }
    pub fn set_or_erase<T: 'static>(&mut self, key: MemoryKey<T>, value: Option<T>) {
        if let Some(value) = value {
            self.set(key, value);
        } else {
            self.erase(key);
        }
    }
    pub fn erase<T: 'static>(&mut self, key: MemoryKey<T>) {
        if self.check(key.registered()) {
            self.erase_name(key.0);
        }
    }
    pub fn erase_name(&mut self, name: MemoryName) {
        if let Some(slot) = self.0.get_mut(name) {
            slot.value = None;
        }
    }
    /// Advance expiry once per brain tick, before running behaviors.
    pub fn tick_expiry(&mut self) {
        for slot in self.0.values_mut() {
            if let Some((_, Some(ttl))) = &mut slot.value {
                if *ttl <= 0 {
                    slot.value = None;
                } else {
                    *ttl -= 1;
                }
            }
        }
    }
}

/// Random source supplied by the host. A Java-compatible implementation can be
/// attached to the level, entity, or shuffle stream independently.
pub trait Random {
    fn next_u64(&mut self) -> u64;
    fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % bound;
            }
        }
    }
    fn float(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / 16_777_216.0
    }
}

/// Minecraft's legacy 48-bit random sequence. Useful for deterministic hosts.
#[derive(Clone, Debug)]
pub struct LegacyRandom(u64);
impl LegacyRandom {
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;
    pub fn new(seed: i64) -> Self {
        Self((seed as u64 ^ Self::MULTIPLIER) & Self::MASK)
    }
    fn bits(&mut self, bits: u32) -> u32 {
        self.0 = self.0.wrapping_mul(Self::MULTIPLIER).wrapping_add(11) & Self::MASK;
        (self.0 >> (48 - bits)) as u32
    }
}
impl Random for LegacyRandom {
    fn next_u64(&mut self) -> u64 {
        let high = i64::from(self.bits(32) as i32) << 32;
        high.wrapping_add(i64::from(self.bits(32) as i32)) as u64
    }
    fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        if bound <= i32::MAX as u64 {
            if bound.is_power_of_two() {
                return (bound * u64::from(self.bits(31))) >> 31;
            }
            loop {
                let sample = u64::from(self.bits(31));
                let result = sample % bound;
                if sample - result + bound - 1 <= i32::MAX as u64 {
                    return result;
                }
            }
        }
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let sample = self.next_u64();
            if sample >= threshold {
                return sample % bound;
            }
        }
    }
    fn float(&mut self) -> f32 {
        self.bits(24) as f32 / 16_777_216.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntRange {
    min: i32,
    max: i32,
}
impl IntRange {
    pub const fn new(min: i32, max: i32) -> Option<Self> {
        if min <= max {
            Some(Self { min, max })
        } else {
            None
        }
    }
    pub const fn fixed(value: i32) -> Self {
        Self {
            min: value,
            max: value,
        }
    }
    pub const fn min(self) -> i32 {
        self.min
    }
    pub const fn max(self) -> i32 {
        self.max
    }
    pub fn sample(self, rng: &mut dyn Random) -> i32 {
        (i64::from(self.min)
            + rng.below((i64::from(self.max) - i64::from(self.min) + 1) as u64) as i64)
            as i32
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Status {
    #[default]
    Stopped,
    Running,
}

pub trait BehaviorControl {
    fn status(&self) -> Status;
    fn requirements(&self) -> Vec<Requirement>;
    fn required_memories(&self) -> BTreeSet<MemoryName> {
        self.requirements().into_iter().map(|r| r.name).collect()
    }
    fn try_start(&mut self, context: &mut Context<'_>) -> bool;
    fn tick_or_stop(&mut self, context: &mut Context<'_>);
    fn do_stop(&mut self, context: &mut Context<'_>);
    fn debug_string(&self) -> String;
}

pub trait BehaviorHooks {
    fn check_start(&mut self, _: &mut Context<'_>) -> bool {
        true
    }
    fn start(&mut self, _: &mut Context<'_>) {}
    fn can_continue(&mut self, _: &mut Context<'_>) -> bool {
        false
    }
    fn tick(&mut self, _: &mut Context<'_>) {}
    fn stop(&mut self, _: &mut Context<'_>) {}
}

pub const DEFAULT_DURATION: IntRange = IntRange::fixed(60);

pub struct Behavior<H> {
    name: &'static str,
    rate_key: Option<String>,
    requirements: Vec<Requirement>,
    duration: IntRange,
    timeout: bool,
    status: Status,
    end: Tick,
    hooks: H,
}
impl<H: BehaviorHooks> Behavior<H> {
    pub fn new(
        name: &'static str,
        requirements: impl IntoIterator<Item = Requirement>,
        duration: IntRange,
        hooks: H,
    ) -> Self {
        Self {
            name,
            rate_key: Some(name.to_ascii_lowercase()),
            requirements: requirements.into_iter().collect(),
            duration,
            timeout: true,
            status: Status::Stopped,
            end: 0,
            hooks,
        }
    }
    pub fn without_timeout(mut self) -> Self {
        self.timeout = false;
        self
    }
    pub fn end_timestamp(&self) -> Tick {
        self.end
    }
    pub fn hooks(&self) -> &H {
        &self.hooks
    }
}
impl<H: BehaviorHooks> BehaviorControl for Behavior<H> {
    fn status(&self) -> Status {
        self.status
    }
    fn requirements(&self) -> Vec<Requirement> {
        self.requirements.clone()
    }
    fn try_start(&mut self, c: &mut Context<'_>) -> bool {
        if self
            .rate_key
            .as_deref()
            .and_then(|key| c.world.behavior_tick_rate(c.actor, key))
            .is_some_and(|rate| rate >= 0 && c.timestamp < self.end.wrapping_add(rate))
            || !self.requirements.iter().all(|r| c.memory.check(*r))
            || !self.hooks.check_start(c)
        {
            return false;
        }
        self.status = Status::Running;
        self.end = c
            .timestamp
            .wrapping_add(i64::from(self.duration.sample(c.world.level_random())));
        self.hooks.start(c);
        true
    }
    fn tick_or_stop(&mut self, c: &mut Context<'_>) {
        if (!self.timeout || c.timestamp <= self.end) && self.hooks.can_continue(c) {
            self.hooks.tick(c);
        } else {
            self.do_stop(c);
        }
    }
    fn do_stop(&mut self, c: &mut Context<'_>) {
        self.status = Status::Stopped;
        self.hooks.stop(c);
    }
    fn debug_string(&self) -> String {
        self.name.into()
    }
}

struct Idle;
impl BehaviorHooks for Idle {
    fn can_continue(&mut self, _: &mut Context<'_>) -> bool {
        true
    }
}
pub fn do_nothing(duration: IntRange) -> impl BehaviorControl {
    let mut behavior = Behavior::new("DoNothing", [], duration, Idle);
    behavior.rate_key = None;
    behavior
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidWeight(pub i32);

/// Serialized fields of a shuffling entry. An omitted weight decodes to one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WeightedRecord<T> {
    pub data: T,
    pub weight: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct WeightedEntry<T> {
    pub data: T,
    weight: i32,
    key: f64,
}
impl<T> WeightedEntry<T> {
    pub fn weight(&self) -> i32 {
        self.weight
    }
}

#[derive(Clone, Debug)]
pub struct ShufflingList<T> {
    entries: Vec<WeightedEntry<T>>,
}
impl<T> Default for ShufflingList<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}
impl<T> ShufflingList<T> {
    pub fn new(entries: impl IntoIterator<Item = (T, i32)>) -> Result<Self, InvalidWeight> {
        let mut list = Self::default();
        for (data, weight) in entries {
            list.add(data, weight)?;
        }
        Ok(list)
    }
    pub fn decode(
        records: impl IntoIterator<Item = WeightedRecord<T>>,
    ) -> Result<Self, InvalidWeight> {
        Self::new(
            records
                .into_iter()
                .map(|entry| (entry.data, entry.weight.unwrap_or(1))),
        )
    }

    pub fn encode(&self) -> impl Iterator<Item = WeightedRecord<&T>> {
        self.entries.iter().map(|entry| WeightedRecord {
            data: &entry.data,
            weight: Some(entry.weight),
        })
    }

    pub fn add(&mut self, data: T, weight: i32) -> Result<(), InvalidWeight> {
        if weight <= 0 {
            return Err(InvalidWeight(weight));
        }
        self.entries.push(WeightedEntry {
            data,
            weight,
            key: 0.0,
        });
        Ok(())
    }
    pub fn weighted_key(random: f32, weight: i32) -> Result<f64, InvalidWeight> {
        if weight <= 0 {
            return Err(InvalidWeight(weight));
        }
        Ok(-f64::from(random).powf(f64::from(1.0f32 / weight as f32)))
    }
    fn draw_keys(&mut self, rng: &mut dyn Random) {
        for entry in &mut self.entries {
            entry.key = -f64::from(rng.float()).powf(f64::from(1.0f32 / entry.weight as f32));
        }
    }
    pub fn shuffle(&mut self, rng: &mut dyn Random) {
        self.draw_keys(rng);
        self.entries.sort_by(|a, b| a.key.total_cmp(&b.key));
    }
    pub fn shuffled_order(&mut self, rng: &mut dyn Random) -> Vec<usize> {
        self.draw_keys(rng);
        let mut order: Vec<_> = (0..self.entries.len()).collect();
        order.sort_by(|&a, &b| self.entries[a].key.total_cmp(&self.entries[b].key));
        order
    }
    pub fn entries(&self) -> &[WeightedEntry<T>] {
        &self.entries
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|entry| &entry.data)
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries.iter_mut().map(|entry| &mut entry.data)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrderPolicy {
    Ordered,
    Shuffled,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunningPolicy {
    RunOne,
    TryAll,
}

pub type WeightedBehaviors = ShufflingList<Box<dyn BehaviorControl>>;
pub struct GateBehavior {
    name: &'static str,
    entry: Vec<Requirement>,
    exit: Vec<MemoryName>,
    order: OrderPolicy,
    run: RunningPolicy,
    children: WeightedBehaviors,
    status: Status,
}
impl GateBehavior {
    pub fn new(
        entry: Vec<Requirement>,
        exit: Vec<MemoryName>,
        order: OrderPolicy,
        run: RunningPolicy,
        children: WeightedBehaviors,
    ) -> Self {
        Self {
            name: "GateBehavior",
            entry,
            exit,
            order,
            run,
            children,
            status: Status::Stopped,
        }
    }
}
pub struct RunOne;
impl RunOne {
    pub fn create(entry: Vec<Requirement>, children: WeightedBehaviors) -> GateBehavior {
        let mut gate = GateBehavior::new(
            entry,
            vec![],
            OrderPolicy::Shuffled,
            RunningPolicy::RunOne,
            children,
        );
        gate.name = "RunOne";
        gate
    }
}
impl BehaviorControl for GateBehavior {
    fn status(&self) -> Status {
        self.status
    }
    fn requirements(&self) -> Vec<Requirement> {
        self.entry
            .iter()
            .copied()
            .chain(self.children.iter().flat_map(|child| child.requirements()))
            .collect()
    }
    fn try_start(&mut self, c: &mut Context<'_>) -> bool {
        if !self.entry.iter().all(|r| c.memory.check(*r)) {
            return false;
        }
        self.status = Status::Running;
        if self.order == OrderPolicy::Shuffled {
            self.children.shuffle(c.world.shuffle_random());
        }
        for child in self.children.iter_mut() {
            if child.status() == Status::Stopped
                && child.try_start(c)
                && self.run == RunningPolicy::RunOne
            {
                break;
            }
        }
        true
    }
    fn tick_or_stop(&mut self, c: &mut Context<'_>) {
        for child in self
            .children
            .iter_mut()
            .filter(|b| b.status() == Status::Running)
        {
            child.tick_or_stop(c);
        }
        if !self.children.iter().any(|b| b.status() == Status::Running) {
            self.do_stop(c);
        }
    }
    fn do_stop(&mut self, c: &mut Context<'_>) {
        self.status = Status::Stopped;
        for child in self
            .children
            .iter_mut()
            .filter(|b| b.status() == Status::Running)
        {
            child.do_stop(c);
        }
        for &key in &self.exit {
            c.memory.erase_name(key);
        }
    }
    fn debug_string(&self) -> String {
        let running: BTreeSet<_> = self
            .children
            .iter()
            .filter(|b| b.status() == Status::Running)
            .map(|b| b.debug_string())
            .collect();
        format!("{}: {running:?}", self.name)
    }
}
