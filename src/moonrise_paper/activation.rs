#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}
impl Aabb {
    pub fn new(a: [f64; 3], b: [f64; 3]) -> Option<Self> {
        if !a.iter().chain(&b).all(|v| v.is_finite()) {
            return None;
        }
        Some(Self {
            min: std::array::from_fn(|i| a[i].min(b[i])),
            max: std::array::from_fn(|i| a[i].max(b[i])),
        })
    }
    pub fn inflate(self, x: f64, y: f64, z: f64) -> Option<Self> {
        let delta = [x, y, z];
        Self::new(
            std::array::from_fn(|i| self.min[i] - delta[i]),
            std::array::from_fn(|i| self.max[i] + delta[i]),
        )
    }
    pub fn intersects(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] < other.max[i] && self.max[i] > other.min[i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationType {
    Water,
    FlyingMonster,
    Villager,
    Monster,
    Animal,
    Raider,
    Misc,
}
#[derive(Debug, Default, Clone, Copy)]
pub struct EntityClass {
    pub water_animal: bool,
    pub ageable_water_creature: bool,
    pub nautilus: bool,
    pub villager: bool,
    pub ghast: bool,
    pub phantom: bool,
    pub raider: bool,
    pub enemy: bool,
    pub pathfinder: bool,
    pub ambient: bool,
}
impl ActivationType {
    pub fn classify(class: EntityClass) -> Self {
        if class.water_animal || class.ageable_water_creature || class.nautilus {
            Self::Water
        } else if class.villager {
            Self::Villager
        } else if class.ghast || class.phantom {
            Self::FlyingMonster
        } else if class.raider {
            Self::Raider
        } else if class.enemy {
            Self::Monster
        } else if class.pathfinder || class.ambient {
            Self::Animal
        } else {
            Self::Misc
        }
    }
    fn wakeup_group(self) -> Option<usize> {
        match self {
            Self::Animal => Some(0),
            Self::Villager => Some(1),
            Self::Monster | Self::Raider => Some(2),
            Self::FlyingMonster => Some(3),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    #[default]
    Ordinary,
    EyeOfEnder,
    Player,
    ThrowableProjectile,
    EnderDragon,
    EnderDragonPart,
    WitherBoss,
    HurtingProjectile,
    Lightning,
    PrimedTnt,
    FallingBlock,
    Minecart,
    Boat,
    EndCrystal,
    Firework,
    Trident,
    Item,
    Arrow,
    Marker,
    ExperienceOrb,
}
impl EntityKind {
    fn always_active(self) -> bool {
        matches!(
            self,
            Self::EyeOfEnder
                | Self::Player
                | Self::ThrowableProjectile
                | Self::EnderDragon
                | Self::EnderDragonPart
                | Self::WitherBoss
                | Self::HurtingProjectile
                | Self::Lightning
                | Self::PrimedTnt
                | Self::FallingBlock
                | Self::Minecart
                | Self::Boat
                | Self::EndCrystal
                | Self::Firework
                | Self::Trident
        )
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WakeupRule {
    pub quota: u32,
    pub every: i64,
    pub duration: i64,
}

#[derive(Debug, Clone)]
pub struct ActivationConfig {
    pub ranges: [i32; 7],
    pub simulation_distance: i32,
    pub world_height: i32,
    pub ignore_spectators: bool,
    pub tick_markers: bool,
    /// Animals, villagers, monsters and raiders, then flying monsters.
    pub wakeup: [WakeupRule; 4],
    pub villagers_active_for_panic: bool,
    pub villagers_work_immunity_after: i64,
    pub villagers_work_immunity_for: i64,
}
impl ActivationConfig {
    pub fn initialize(&self, activation_type: ActivationType, kind: EntityKind) -> bool {
        self.ranges[activation_type as usize] <= 0 || kind.always_active()
    }
}
#[derive(Debug, Default, Clone, Copy)]
pub struct Immunities {
    pub fire_ticks: i32,
    pub in_water_and_pushed: bool,
    pub on_ground: bool,
    pub horizontal_speed_squared: f64,
    pub arrow_in_ground: bool,
    pub climbing_jumping_hurt_effects_or_freezing: bool,
    pub mob_has_target: bool,
    pub bee_angry_or_traveling_to_hive_or_flower: bool,
    pub villager_panicking: bool,
    pub villager_working: bool,
    pub llama_in_caravan: bool,
    pub animal_baby_or_in_love: bool,
    pub sheep_sheared: bool,
    pub creeper_ignited: bool,
    pub mob_target_tasks: bool,
}

#[derive(Debug)]
pub struct ActivationEntity {
    pub id: i32,
    pub kind: EntityKind,
    pub activation_type: ActivationType,
    pub bounds: Aabb,
    pub owned_by_region: bool,
    pub spectator: bool,
    pub default_active: bool,
    pub tick_count: i32,
    pub alive: bool,
    pub portal_active: bool,
    pub portal_cooldown: i32,
    pub player_leash: bool,
    pub activated_tick: i64,
    pub immunity_tick: i64,
    pub temporarily_active: bool,
    pub immunity: Immunities,
}
#[derive(Debug, Default)]
pub struct ActivationRange {
    remaining: [u32; 4],
}
impl ActivationRange {
    pub fn refill(&mut self, config: &ActivationConfig) {
        for (count, rule) in self.remaining.iter_mut().zip(config.wakeup) {
            *count = count.saturating_add(1).min(rule.quota);
        }
    }

    pub fn activate_entities(
        &mut self,
        config: &ActivationConfig,
        tick: i64,
        players: &mut [ActivationEntity],
        entities: &mut [ActivationEntity],
    ) {
        self.refill(config);
        let max_range = config.ranges.into_iter().max().unwrap_or(0).min(
            config
                .simulation_distance
                .saturating_mul(16)
                .saturating_sub(8),
        );
        let height = f64::from(config.world_height);
        for player in players {
            player.activated_tick = tick;
            if config.ignore_spectators && player.spectator {
                continue;
            }
            let max_range = f64::from(max_range);
            let Some(max_box) = player.bounds.inflate(max_range, height, max_range) else {
                continue;
            };
            let boxes = config.ranges.map(|range| {
                player
                    .bounds
                    .inflate(f64::from(range), height, f64::from(range))
            });
            for entity in entities.iter_mut() {
                if !entity.owned_by_region
                    || (!config.tick_markers && entity.kind == EntityKind::Marker)
                    || tick <= entity.activated_tick
                    || !max_box.intersects(entity.bounds)
                {
                    continue;
                }
                if entity.default_active
                    || boxes[entity.activation_type as usize]
                        .is_some_and(|bounds| bounds.intersects(entity.bounds))
                {
                    entity.activated_tick = tick;
                }
            }
        }
    }

    pub fn check_immunities(
        &mut self,
        config: &ActivationConfig,
        tick: i64,
        entity: &ActivationEntity,
    ) -> Option<i64> {
        let inactive = tick.wrapping_sub(entity.activated_tick);
        if let Some(group) = entity.activation_type.wakeup_group() {
            let rule = config.wakeup[group];
            if inactive > rule.every && self.remaining[group] > 0 {
                self.remaining[group] -= 1;
                if rule.duration >= 0 {
                    return Some(rule.duration);
                }
            }
        }
        let state = entity.immunity;
        if state.fire_ticks > 0 {
            return Some(2);
        }
        if entity.immunity_tick >= tick {
            return Some(1);
        }
        if (state.in_water_and_pushed && entity.activation_type != ActivationType::Water)
            || !state.on_ground
            || state.horizontal_speed_squared > 9.999_999_747_378_752e-6
        {
            return Some(100);
        }
        if (entity.kind == EntityKind::Arrow && !state.arrow_in_ground)
            || state.climbing_jumping_hurt_effects_or_freezing
        {
            return Some(1);
        }
        if state.mob_has_target || state.bee_angry_or_traveling_to_hive_or_flower {
            return Some(20);
        }
        if config.villagers_active_for_panic && state.villager_panicking {
            return Some(100);
        }
        if state.villager_working
            && config.villagers_work_immunity_after > 0
            && inactive >= config.villagers_work_immunity_after
        {
            return Some(config.villagers_work_immunity_for);
        }
        if state.llama_in_caravan {
            return Some(1);
        }
        if state.animal_baby_or_in_love {
            return Some(5);
        }
        if state.sheep_sheared {
            return Some(1);
        }
        if state.creeper_ignited {
            return Some(20);
        }
        if state.mob_target_tasks {
            return Some(0);
        }
        (entity.kind == EntityKind::ExperienceOrb).then_some(20)
    }

    pub fn check_if_active(
        &mut self,
        config: &ActivationConfig,
        tick: i64,
        entity: &mut ActivationEntity,
    ) -> bool {
        if entity.kind == EntityKind::Firework
            || (entity.kind == EntityKind::Item
                && entity.tick_count.wrapping_add(entity.id) % 4 == 0)
            || entity.default_active
            || entity.tick_count < 200
            || !entity.alive
            || entity.portal_active
            || entity.portal_cooldown > 0
            || entity.player_leash
        {
            return true;
        }
        entity.temporarily_active = false;
        if entity.activated_tick >= tick {
            return true;
        }
        if tick.wrapping_sub(entity.activated_tick).wrapping_sub(1) % 20 != 0 {
            return false;
        }
        if let Some(immunity) = self
            .check_immunities(config, tick, entity)
            .filter(|value| *value >= 0)
        {
            entity.activated_tick = tick.wrapping_add(immunity);
        } else {
            entity.temporarily_active = true;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> ActivationConfig {
        ActivationConfig {
            ranges: [4; 7],
            simulation_distance: 4,
            world_height: 384,
            ignore_spectators: true,
            tick_markers: false,
            wakeup: [WakeupRule {
                quota: 1,
                every: 20,
                duration: 5,
            }; 4],
            villagers_active_for_panic: true,
            villagers_work_immunity_after: 20,
            villagers_work_immunity_for: 20,
        }
    }
    fn entity() -> ActivationEntity {
        ActivationEntity {
            id: 1,
            kind: EntityKind::Ordinary,
            activation_type: ActivationType::Monster,
            bounds: Aabb::new([0.0; 3], [1.0; 3]).unwrap(),
            owned_by_region: true,
            spectator: false,
            default_active: false,
            tick_count: 200,
            alive: true,
            portal_active: false,
            portal_cooldown: 0,
            player_leash: false,
            activated_tick: 0,
            immunity_tick: -1,
            temporarily_active: false,
            immunity: Immunities {
                on_ground: true,
                ..Immunities::default()
            },
        }
    }
    #[test]
    fn classification_and_shared_monster_wakeup_budget() {
        assert_eq!(
            ActivationType::classify(EntityClass {
                raider: true,
                enemy: true,
                pathfinder: true,
                ..EntityClass::default()
            }),
            ActivationType::Raider
        );
        assert_eq!(
            ActivationType::classify(EntityClass {
                nautilus: true,
                pathfinder: true,
                ..EntityClass::default()
            }),
            ActivationType::Water
        );
        let config = config();
        let mut tracker = ActivationRange::default();
        tracker.refill(&config);
        let mut monster = entity();
        let mut raider = ActivationEntity {
            activation_type: ActivationType::Raider,
            ..entity()
        };
        assert!(!tracker.check_if_active(&config, 20, &mut monster));
        assert!(tracker.check_if_active(&config, 21, &mut monster));
        assert_eq!(monster.activated_tick, 26);
        assert!(tracker.check_if_active(&config, 21, &mut raider));
        assert!(raider.temporarily_active);
    }
    #[test]
    fn activation_boxes_apply_region_and_spectator_filters() {
        let config = config();
        let mut tracker = ActivationRange::default();
        let mut players = [ActivationEntity {
            kind: EntityKind::Player,
            spectator: true,
            ..entity()
        }];
        let mut entities = [
            entity(),
            ActivationEntity {
                owned_by_region: false,
                ..entity()
            },
        ];
        tracker.activate_entities(&config, 1, &mut players, &mut entities);
        assert_eq!(players[0].activated_tick, 1);
        assert_eq!(entities[0].activated_tick, 0);
        players[0].spectator = false;
        tracker.activate_entities(&config, 2, &mut players, &mut entities);
        assert_eq!(entities[0].activated_tick, 2);
        assert_eq!(entities[1].activated_tick, 0);
        assert!(Aabb::new([f64::NAN; 3], [0.0; 3]).is_none());
    }
}
