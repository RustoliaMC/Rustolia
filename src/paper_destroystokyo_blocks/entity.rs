//! PaperPathfinder, CraftRangedEntity and Paper's goal adapters.

use std::collections::BTreeSet;

use super::{BlockPos, Uuid};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathTarget {
    Location([f64; 3]),
    Entity(Uuid),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperPathResult {
    pub points: Vec<BlockPos>,
    pub next_point_index: usize,
    pub can_reach: bool,
}

impl PaperPathResult {
    pub fn final_point(&self) -> Option<BlockPos> {
        self.points.last().copied()
    }
    pub fn next_point(&self) -> Option<BlockPos> {
        self.points.get(self.next_point_index).copied()
    }
    pub fn is_done(&self) -> bool {
        self.next_point().is_none()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavigationOptions {
    pub open_doors: bool,
    pub pass_doors: bool,
    pub float: bool,
}

pub trait NavigationWorld {
    fn current_path(&self, mob: Uuid) -> Option<&PaperPathResult>;
    fn stop_pathfinding(&mut self, mob: Uuid);
    fn find_path(&mut self, mob: Uuid, target: PathTarget, reach: u32) -> Option<PaperPathResult>;
    fn move_to(&mut self, mob: Uuid, path: PaperPathResult, speed: f64) -> bool;
    fn navigation_options(&self, mob: Uuid) -> Option<NavigationOptions>;
    fn set_navigation_options(&mut self, mob: Uuid, options: NavigationOptions) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperPathfinder(pub Uuid);
pub type CraftPathfinder = PaperPathfinder;

impl PaperPathfinder {
    pub fn stop_pathfinding(self, world: &mut impl NavigationWorld) {
        world.stop_pathfinding(self.0);
    }
    pub fn current_path(self, world: &impl NavigationWorld) -> Option<&PaperPathResult> {
        world.current_path(self.0).filter(|path| !path.is_done())
    }
    pub fn has_path(self, world: &impl NavigationWorld) -> bool {
        self.current_path(world).is_some()
    }
    pub fn find_path(
        self,
        world: &mut impl NavigationWorld,
        target: PathTarget,
        reach: u32,
    ) -> Option<PaperPathResult> {
        world.find_path(self.0, target, reach)
    }
    pub fn move_to(
        self,
        world: &mut impl NavigationWorld,
        path: PaperPathResult,
        speed: f64,
    ) -> bool {
        world.move_to(self.0, path, speed)
    }
    pub fn options(self, world: &impl NavigationWorld) -> Option<NavigationOptions> {
        world.navigation_options(self.0)
    }
    pub fn set_options(self, world: &mut impl NavigationWorld, options: NavigationOptions) -> bool {
        world.set_navigation_options(self.0, options)
    }
}

pub trait RangedAttackWorld {
    fn ranged_attack(&mut self, mob: Uuid, target: Uuid, charge: f32) -> bool;
    fn set_charging_attack(&mut self, mob: Uuid, charging: bool) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CraftRangedEntity(pub Uuid);

impl CraftRangedEntity {
    pub fn ranged_attack(
        self,
        world: &mut impl RangedAttackWorld,
        target: Uuid,
        charge: f32,
    ) -> bool {
        world.ranged_attack(self.0, target, charge)
    }
    pub fn set_charging_attack(self, world: &mut impl RangedAttackWorld, charging: bool) -> bool {
        world.set_charging_attack(self.0, charging)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GoalType {
    Move,
    Look,
    Jump,
    Target,
    UnknownBehavior,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalKey {
    pub entity_type: String,
    pub key: String,
}

pub struct MobGoalHelper;

impl MobGoalHelper {
    /// Builds the Minecraft goal key from the native class descriptor after
    /// the host resolves the Bukkit mob type from its entity registry.
    pub fn goal_key(
        entity_type: &str,
        holder_class: &str,
        holder_is_mob: bool,
        goal_class: &str,
    ) -> Option<GoalKey> {
        let class = goal_class.rsplit('.').next()?;
        let rename = match class {
            "AbstractSkeleton$1" => Some("AbstractSkeletonMelee"),
            "TraderLlama$TraderLlamaDefendWanderingTraderGoal" => {
                Some("TraderLlamaDefendWanderingTraderGoal")
            }
            "AbstractIllager$RaiderOpenDoorGoal" => Some("RaiderOpenDoorGoal"),
            _ => None,
        };
        let path = if let Some(rename) = rename {
            rename.to_owned()
        } else {
            let inner = class.split_once('$').map_or(class, |(_, inner)| inner);
            if inner
                .split('$')
                .any(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()))
            {
                return None;
            }
            let common = matches!(
                entity_type,
                "Mob"
                    | "Creature"
                    | "Animals"
                    | "RangedEntity"
                    | "Tameable"
                    | "Monster"
                    | "PufferFish"
                    | "AbstractCubeMob"
            );
            let prefix = match (common, holder_is_mob) {
                (false, _) => entity_type,
                (true, false) => holder_class,
                (true, true) => "",
            };
            if inner.starts_with(prefix) {
                inner.into()
            } else {
                format!("{prefix}{inner}")
            }
        };
        let path = path
            .replace("TargetGoal", "")
            .replace("Goal", "")
            .replace("Abstract", "");
        let mut key = String::from("minecraft:");
        for (index, character) in path.chars().enumerate() {
            if index != 0 && character.is_ascii_uppercase() {
                key.push('_');
            }
            key.push(character.to_ascii_lowercase());
        }
        Some(GoalKey {
            entity_type: entity_type.to_owned(),
            key,
        })
    }

    pub fn vanilla_to_paper(mut flags: BTreeSet<GoalType>) -> BTreeSet<GoalType> {
        if flags.is_empty() {
            flags.insert(GoalType::UnknownBehavior);
        }
        flags
    }

    pub fn paper_to_vanilla(mut types: BTreeSet<GoalType>) -> BTreeSet<GoalType> {
        types.remove(&GoalType::UnknownBehavior);
        types
    }
}

pub trait Goal<C> {
    fn should_activate(&mut self, context: &mut C) -> bool;
    fn should_stay_active(&mut self, context: &mut C) -> bool;
    fn start(&mut self, context: &mut C);
    fn stop(&mut self, context: &mut C);
    fn tick(&mut self, context: &mut C);
}

pub struct PaperGoal<G> {
    pub handle: G,
    pub key: GoalKey,
    pub types: BTreeSet<GoalType>,
}

pub struct PaperCustomGoal<G> {
    pub handle: G,
    pub key: GoalKey,
    pub flags: BTreeSet<GoalType>,
}

impl<G> PaperGoal<G> {
    pub fn wrap(handle: G, key: GoalKey, flags: BTreeSet<GoalType>) -> Self {
        Self {
            handle,
            key,
            types: MobGoalHelper::vanilla_to_paper(flags),
        }
    }
}

impl<G> PaperCustomGoal<G> {
    pub fn wrap(handle: G, key: GoalKey, types: BTreeSet<GoalType>) -> Self {
        Self {
            handle,
            key,
            flags: MobGoalHelper::paper_to_vanilla(types),
        }
    }
}

macro_rules! goal_adapter {
    ($type:ident) => {
        impl<C, G: Goal<C>> Goal<C> for $type<G> {
            fn should_activate(&mut self, context: &mut C) -> bool {
                self.handle.should_activate(context)
            }
            fn should_stay_active(&mut self, context: &mut C) -> bool {
                self.handle.should_stay_active(context)
            }
            fn start(&mut self, context: &mut C) {
                self.handle.start(context);
            }
            fn stop(&mut self, context: &mut C) {
                self.handle.stop(context);
            }
            fn tick(&mut self, context: &mut C) {
                self.handle.tick(context);
            }
        }
    };
}
goal_adapter!(PaperGoal);
goal_adapter!(PaperCustomGoal);

pub type GoalId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalEntry {
    pub id: GoalId,
    pub key: GoalKey,
    pub flags: BTreeSet<GoalType>,
    pub priority: i32,
    pub running: bool,
}

pub trait GoalWorld {
    fn goals(&self, mob: Uuid, target_selector: bool) -> &[GoalEntry];
    fn add_goal(&mut self, mob: Uuid, target_selector: bool, goal: GoalEntry) -> bool;
    fn remove_goal(&mut self, mob: Uuid, target_selector: bool, id: GoalId) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperMobGoals(pub Uuid);

impl PaperMobGoals {
    pub fn add_goal(self, world: &mut impl GoalWorld, mut goal: GoalEntry) -> bool {
        goal.flags = MobGoalHelper::paper_to_vanilla(goal.flags);
        world.add_goal(self.0, goal.flags.contains(&GoalType::Target), goal)
    }

    pub fn goals<'a>(
        self,
        world: &'a impl GoalWorld,
        key: Option<&GoalKey>,
        with_type: Option<GoalType>,
        without_type: Option<GoalType>,
        running: bool,
    ) -> Vec<&'a GoalEntry> {
        let matches = |goal: &GoalEntry, kind| {
            if kind == GoalType::UnknownBehavior {
                goal.flags.is_empty()
            } else {
                goal.flags.contains(&kind)
            }
        };
        let mut seen = BTreeSet::new();
        // Bukkit consults the target selector for TARGET and the ordinary
        // selector for MOVE, LOOK, JUMP and UNKNOWN_BEHAVIOR.
        [false, true]
            .into_iter()
            .filter(|target| with_type.is_none_or(|kind| (*target) == (kind == GoalType::Target)))
            .flat_map(|target| world.goals(self.0, target))
            .filter(|goal| {
                (!running || goal.running)
                    && key.is_none_or(|key| key == &goal.key)
                    && with_type.is_none_or(|kind| matches(goal, kind))
                    && without_type.is_none_or(|kind| !matches(goal, kind))
                    && seen.insert(goal.id)
            })
            .collect()
    }

    pub fn remove_goal(self, world: &mut impl GoalWorld, id: GoalId) -> bool {
        for target in [false, true] {
            if world.goals(self.0, target).iter().any(|goal| goal.id == id) {
                return world.remove_goal(self.0, target, id);
            }
        }
        false
    }

    pub fn remove_goals(
        self,
        world: &mut impl GoalWorld,
        key: Option<&GoalKey>,
        kind: Option<GoalType>,
    ) -> usize {
        let ids: Vec<_> = self
            .goals(world, key, kind, None, false)
            .into_iter()
            .map(|goal| goal.id)
            .collect();
        ids.into_iter()
            .filter(|&id| self.remove_goal(world, id))
            .count()
    }
}
