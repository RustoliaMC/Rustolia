//! Paper goal keys and the two vanilla goal selectors owned by a mob.

use std::{borrow::Cow, fmt, ops::BitOr};

use super::names::{KeyError, NamespacedKey};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GoalKey {
    entity_class: Cow<'static, str>,
    key: NamespacedKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalKeyError {
    EntityClass,
    Key(KeyError),
}

impl GoalKey {
    /// The class is the Bukkit entity interface name, including abstract interfaces.
    pub fn new(entity_class: &str, key: NamespacedKey) -> Result<Self, GoalKeyError> {
        if entity_class.is_empty()
            || !entity_class.split('.').all(|segment| {
                let mut bytes = segment.bytes();
                bytes
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == b'_')
                    && bytes.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'$'))
            })
        {
            return Err(GoalKeyError::EntityClass);
        }
        Ok(Self {
            entity_class: Cow::Owned(entity_class.to_owned()),
            key,
        })
    }

    pub fn parse(entity_class: &str, key: &str) -> Result<Self, GoalKeyError> {
        Self::new(entity_class, key.parse().map_err(GoalKeyError::Key)?)
    }

    pub(crate) const fn vanilla(entity_class: &'static str, key: &'static str) -> Self {
        Self {
            entity_class: Cow::Borrowed(entity_class),
            key: NamespacedKey::literal("minecraft", key),
        }
    }

    pub fn entity_class(&self) -> &str {
        &self.entity_class
    }
    pub fn key(&self) -> &NamespacedKey {
        &self.key
    }
}

impl fmt::Display for GoalKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GoalKey[type={}, key={}]", self.entity_class, self.key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GoalType {
    Move,
    Look,
    Jump,
    Target,
    UnknownBehavior,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoalTypes(u8);

impl GoalTypes {
    pub const NONE: Self = Self(0);
    pub const MOVE: Self = Self(1);
    pub const LOOK: Self = Self(2);
    pub const JUMP: Self = Self(4);
    pub const TARGET: Self = Self(8);
    pub const UNKNOWN_BEHAVIOR: Self = Self::NONE;

    pub const fn contains(self, ty: GoalType) -> bool {
        if matches!(ty, GoalType::UnknownBehavior) {
            self.0 == 0
        } else {
            self.0 & (1 << ty as u8) != 0
        }
    }

    fn flags(self) -> impl Iterator<Item = usize> {
        (0..4).filter(move |flag| self.0 & (1 << flag) != 0)
    }
}

impl From<GoalType> for GoalTypes {
    fn from(value: GoalType) -> Self {
        if value == GoalType::UnknownBehavior {
            Self::NONE
        } else {
            Self(1 << value as u8)
        }
    }
}

impl BitOr for GoalTypes {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

pub trait Goal {
    fn key(&self) -> &GoalKey;
    fn types(&self) -> GoalTypes;
    fn should_activate(&mut self) -> bool;
    fn should_stay_active(&mut self) -> bool {
        self.should_activate()
    }
    fn start(&mut self) {}
    fn stop(&mut self) {}
    fn tick(&mut self) {}
    fn is_interruptible(&self) -> bool {
        true
    }
    fn requires_update_every_tick(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GoalId(u64);

struct Entry {
    id: GoalId,
    priority: i32,
    goal: Box<dyn Goal>,
    flags: GoalTypes,
    running: bool,
}

impl Entry {
    fn stop(&mut self) {
        if self.running {
            self.running = false;
            self.goal.stop();
        }
    }
}

#[derive(Default)]
struct Selector {
    entries: Vec<Entry>,
    disabled: u8,
}

impl Selector {
    fn tick(&mut self) {
        for entry in &mut self.entries {
            if entry.running
                && (entry.flags.0 & self.disabled != 0 || !entry.goal.should_stay_active())
            {
                entry.stop();
            }
        }
        let mut locks = [None; 4];
        for (index, entry) in self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.running)
        {
            for flag in entry.flags.flags() {
                locks[flag] = Some(index);
            }
        }
        for index in 0..self.entries.len() {
            let entry = &self.entries[index];
            let flags = entry.flags;
            if entry.running
                || flags.0 & self.disabled != 0
                || !flags.flags().all(|flag| {
                    locks[flag].map_or(entry.priority < i32::MAX, |owner| {
                        let current = &self.entries[owner];
                        current.goal.is_interruptible() && entry.priority < current.priority
                    })
                })
                || !self.entries[index].goal.should_activate()
            {
                continue;
            }
            for flag in flags.flags() {
                if let Some(owner) = locks[flag] {
                    self.entries[owner].stop();
                }
                locks[flag] = Some(index);
            }
            let entry = &mut self.entries[index];
            entry.running = true;
            entry.goal.start();
        }
        self.tick_running(true);
    }

    fn tick_running(&mut self, force: bool) {
        for entry in &mut self.entries {
            if entry.running && (force || entry.goal.requires_update_every_tick()) {
                entry.goal.tick();
            }
        }
    }
}

/// A selector pair for one mob. The owning region supplies exclusive access.
#[derive(Default)]
pub struct MobGoals {
    selectors: [Selector; 2],
    next_id: u64,
}

impl MobGoals {
    pub fn add_goal(&mut self, priority: i32, goal: impl Goal + 'static) -> GoalId {
        let id = GoalId(self.next_id);
        self.next_id += 1;
        let flags = goal.types();
        self.selectors[usize::from(flags.contains(GoalType::Target))]
            .entries
            .push(Entry {
                id,
                priority,
                goal: Box::new(goal),
                flags,
                running: false,
            });
        id
    }

    fn remove(&mut self, mut matches: impl FnMut(&Entry) -> bool) -> usize {
        let mut removed = 0;
        for selector in &mut self.selectors {
            selector.entries.retain_mut(|entry| {
                if !matches(entry) {
                    return true;
                }
                entry.stop();
                removed += 1;
                false
            });
        }
        removed
    }

    pub fn remove_goal(&mut self, id: GoalId) -> bool {
        self.remove(|entry| entry.id == id) != 0
    }
    pub fn remove_by_key(&mut self, key: &GoalKey) -> usize {
        self.remove(|entry| entry.goal.key() == key)
    }
    pub fn remove_all_goals(&mut self) -> usize {
        self.remove(|_| true)
    }
    pub fn remove_goals_of_type(&mut self, ty: GoalType) -> usize {
        self.remove(|entry| has_paper_type(entry, ty))
    }

    pub fn has_goal(&self, key: &GoalKey) -> bool {
        self.get_goal(key).is_some()
    }
    pub fn get_goal(&self, key: &GoalKey) -> Option<&dyn Goal> {
        self.get_all_goals().find(|goal| goal.key() == key)
    }
    pub fn get_goals<'a>(&'a self, key: &'a GoalKey) -> impl Iterator<Item = &'a dyn Goal> {
        self.get_all_goals().filter(move |goal| goal.key() == key)
    }
    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.selectors.iter().flat_map(|selector| &selector.entries)
    }
    pub fn get_all_goals(&self) -> impl Iterator<Item = &dyn Goal> {
        self.entries().map(|entry| entry.goal.as_ref())
    }
    pub fn get_all_goals_of_type(&self, ty: GoalType) -> impl Iterator<Item = &dyn Goal> {
        self.entries()
            .filter(move |entry| has_paper_type(entry, ty))
            .map(|entry| entry.goal.as_ref())
    }
    pub fn get_all_goals_without(&self, ty: GoalType) -> impl Iterator<Item = &dyn Goal> {
        self.entries()
            .filter(move |entry| !entry.flags.contains(ty))
            .map(|entry| entry.goal.as_ref())
    }
    pub fn get_running_goals(&self) -> impl Iterator<Item = &dyn Goal> {
        self.entries()
            .filter(|entry| entry.running)
            .map(|entry| entry.goal.as_ref())
    }
    pub fn get_running_goals_of_type(&self, ty: GoalType) -> impl Iterator<Item = &dyn Goal> {
        self.entries()
            .filter(move |entry| entry.running && has_paper_type(entry, ty))
            .map(|entry| entry.goal.as_ref())
    }
    pub fn get_running_goals_without(&self, ty: GoalType) -> impl Iterator<Item = &dyn Goal> {
        self.entries()
            .filter(move |entry| {
                entry.running
                    && if ty == GoalType::UnknownBehavior {
                        entry.flags.contains(ty)
                    } else {
                        !entry.flags.contains(ty)
                    }
            })
            .map(|entry| entry.goal.as_ref())
    }

    pub fn set_control_flag(&mut self, target_selector: bool, ty: GoalType, enabled: bool) {
        let disabled = &mut self.selectors[usize::from(target_selector)].disabled;
        let flag = GoalTypes::from(ty).0;
        if enabled {
            *disabled &= !flag;
        } else {
            *disabled |= flag;
        }
    }

    pub fn tick(&mut self) {
        self.selectors[1].tick();
        self.selectors[0].tick();
    }

    pub fn tick_running_goals(&mut self, force: bool) {
        self.selectors[1].tick_running(force);
        self.selectors[0].tick_running(force);
    }
}

fn has_paper_type(entry: &Entry, ty: GoalType) -> bool {
    entry.flags.contains(ty) && (ty == GoalType::Target || !entry.flags.contains(GoalType::Target))
}
