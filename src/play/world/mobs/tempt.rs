//! TemptGoal for farm animals and striders. Index only food holders in this owner's
//! loaded chunks. Selection never asks a different owner for player data.
use crate::mobs::{Kind, Mob, Target};
use crate::play::roster::Equipment;
use crate::region::ChunkPos;
use std::collections::HashMap;

type Point = [f64; 3];

const WHEAT: u32 = 1;
const SEEDS: u32 = 2;
const VEGETABLE: u32 = 4;
const STICK: u32 = 8;
const FUNGUS: u32 = 16;
const GOLDEN_FOOD: u32 = 32;
pub(super) const WOLF_INTEREST: u32 = 64;
const FLOWER: u32 = 128;
pub(super) const CAT_FOOD: u32 = 256;
const HAY: u32 = 512;
const AXOLOTL_FOOD: u32 = 1024;
const FROG_FOOD: u32 = 2048;
const TURTLE_FOOD: u32 = 4096;
const CACTUS: u32 = 8192;
const RABBIT: u32 = 16384;
const PANDA: u32 = 32768;
const ARMADILLO: u32 = 1 << 16;
const NAUTILUS: u32 = 1 << 17;
const HARNESS: u32 = 1 << 18;
const SNOWBALL: u32 = 1 << 19;
const RED_MUSHROOM: u32 = 1 << 20;
const TORCHFLOWER: u32 = 1 << 22;
const RABBIT_FOOT: u32 = 1 << 21;
pub(super) const SPRINTING: u32 = 1 << 31;

impl Target {
    /// Main and offhand are the first two equipment entries. Capture the
    /// predicates while the roster is locked, without cloning either stack.
    pub(in crate::play) fn temptation(equipment: &Equipment, flags: u8) -> (u32, f64) {
        let mut held = if flags & 8 != 0 { SPRINTING } else { 0 };
        for item in equipment[..2].iter().flatten() {
            // Torchflower seeds also tempt chickens.
            if Kind::Sniffer.is_food(&item.id) {
                held |= TORCHFLOWER;
            }
            if item.id == "minecraft:red_mushroom" {
                held |= RED_MUSHROOM;
            }
            if item.id == "minecraft:rabbit_foot" {
                held |= RABBIT_FOOT;
            }
            if crate::mobs::Horse::harness(item) {
                held |= HARNESS;
            } else if Kind::HappyGhast.is_food(&item.id) {
                held |= SNOWBALL;
            }
            if Kind::Nautilus.is_food(&item.id) {
                held |= NAUTILUS;
            }
            if Kind::Rabbit.is_food(&item.id) {
                held |= RABBIT;
            }
            if Kind::Panda.is_food(&item.id) {
                held |= PANDA;
            }
            if item.id == "minecraft:bone" || Kind::Wolf.is_food(&item.id) {
                held |= WOLF_INTEREST;
            }
            held |= match item.id.as_str() {
                "minecraft:carrot_on_a_stick" => STICK,
                // STRIDER_TEMPT_ITEMS is one goal for both items.
                "minecraft:warped_fungus" | "minecraft:warped_fungus_on_a_stick" => FUNGUS,
                id if Kind::Cat.is_food(id) => CAT_FOOD,
                id if Kind::Bee.is_food(id) => FLOWER,
                "minecraft:hay_block" => HAY,
                "minecraft:tropical_fish_bucket" => AXOLOTL_FOOD,
                "minecraft:slime_ball" => FROG_FOOD,
                "minecraft:seagrass" => TURTLE_FOOD,
                "minecraft:cactus" => CACTUS,
                "minecraft:spider_eye" => ARMADILLO,
                id if Kind::horse_tempt(id) => GOLDEN_FOOD,
                id if Kind::Cow.is_food(id) => WHEAT,
                id if Kind::Chicken.is_food(id) => SEEDS,
                id if Kind::Pig.is_food(id) => VEGETABLE,
                _ => 0,
            };
        }
        // TargetingConditions.forNonCombat().ignoreLineOfSight() still
        // applies LivingEntity.getVisibilityPercent and its two-block floor.
        let mut visibility: f64 = if flags & 2 != 0 { 0.8 } else { 1. };
        if flags & 0x20 != 0 {
            let armor = equipment[2..].iter().flatten().count();
            let cover = (armor as f32 / 4.).max(0.1);
            visibility *= 0.7 * f64::from(cover);
        }
        (held, (10. * visibility).max(2.))
    }
}

#[derive(Default)]
pub(super) struct Foods<'a> {
    pub(super) filter: Option<&'a crate::mobs::TargetFilter<'a>>,
    chunks: HashMap<ChunkPos, Vec<(usize, &'a Target)>>,
}

fn stop(mob: &mut Mob) {
    if mob.brain.tempted.take().is_some() {
        mob.brain.path.clear();
        mob.brain.target = None;
        mob.brain.tempt_delay[usize::from(mob.brain.tempting_stick)] = 50; // reducedTickDelay(100)
        mob.brain.tempting_stick = false;
    }
}

impl<'a> Foods<'a> {
    pub(super) fn collect(players: &'a [Target], loaded: impl Fn(ChunkPos) -> bool) -> Self {
        let mut result = Self::default();
        for (index, player) in players.iter().enumerate() {
            if player.lures & !SPRINTING == 0 {
                continue;
            }
            let [x, _, z] = player.pos;
            let cell = ChunkPos::new((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
            if loaded(cell) {
                result.chunks.entry(cell).or_default().push((index, player));
            }
        }
        result
    }

    fn nearest(&self, mob: &Mob, kind: u32) -> Option<Target> {
        let center = mob.pose.chunk();
        let mut best = (f64::INFINITY, usize::MAX);
        let mut found = None;
        let range = mob.tempt_range();
        let mut consider = |players: &[(usize, &'a Target)]| {
            for &(index, player) in players {
                if player.lures & kind == 0 {
                    continue;
                }
                let [dx, dy, dz]: Point = std::array::from_fn(|i| player.pos[i] - mob.pose.pos[i]);
                let distance = dx * dx + dy * dy + dz * dz;
                let visible = (player.tempt_range * (range / 10.)).max(2.);
                // ServerEntityGetter keeps the first player in a tie.
                if distance <= visible * visible && (distance, index) < best {
                    best = (distance, index);
                    found = Some(player);
                }
            }
        };
        if range > 16. {
            // A large attribute must not turn into quadratic empty-chunk
            // scans. This map only contains players in loaded cells.
            for players in self.chunks.values() {
                consider(players);
            }
        } else {
            for z in center.z - 1..=center.z + 1 {
                for x in center.x - 1..=center.x + 1 {
                    if let Some(players) = self.chunks.get(&ChunkPos::new(x, z)) {
                        consider(players);
                    }
                }
            }
        }
        let player = *found?;
        if let Some(filter) = self.filter {
            filter(
                mob,
                mob.brain.prey,
                Some(player),
                crate::mobs::TargetReason::Tempt,
            )?
        } else {
            Some(player)
        }
    }

    pub(super) fn approach(&self, mob: &mut Mob) -> Option<(Point, Point)> {
        let food = match mob.kind {
            Kind::Cow | Kind::Mooshroom | Kind::Sheep | Kind::Goat => WHEAT,
            Kind::Sniffer => TORCHFLOWER,
            Kind::Chicken => SEEDS,
            Kind::Rabbit => RABBIT,
            Kind::Panda => PANDA,
            Kind::Armadillo => ARMADILLO,
            Kind::Nautilus | Kind::ZombieNautilus => NAUTILUS,
            Kind::Axolotl => AXOLOTL_FOOD,
            Kind::Frog | Kind::Tadpole => FROG_FOOD,
            Kind::Turtle => TURTLE_FOOD,
            Kind::Pig => VEGETABLE,
            Kind::Bee => FLOWER,
            Kind::Strider => FUNGUS,
            Kind::TraderLlama | Kind::Llama => HAY,
            Kind::HappyGhast if !mob.baby() && mob.horse.armor.is_none() => SNOWBALL | HARNESS,
            Kind::HappyGhast => SNOWBALL,
            Kind::Camel => CACTUS,
            Kind::CamelHusk => RABBIT_FOOT,
            Kind::ZombieHorse => RED_MUSHROOM,
            Kind::SkeletonHorse => return None,
            kind if kind.equine() => GOLDEN_FOOD,
            _ => return None,
        };
        if mob.brain.mate.is_some()
            || mob.in_shell()
            || mob.brain.panic > 0
            || mob.hurt_ticks == 9
            || mob.health <= 0.
        {
            stop(mob);
            return None;
        }
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return None;
        }
        // All these species use canScare=false. Continuation calls canUse
        // again, selecting the closest matching player even if it changes.
        let mut current = None;
        if mob.brain.tempted.is_some() {
            current = self.nearest(
                mob,
                if mob.brain.tempting_stick {
                    STICK
                } else {
                    food
                },
            );
            if current.is_none() {
                stop(mob);
            }
        }
        if current.is_none() {
            // Pigs register two equal priority goals, the stick first.
            // Only an eligible, inactive goal advances its own cooldown.
            for stick in [true, false] {
                if stick && mob.kind != Kind::Pig {
                    continue;
                }
                let delay = &mut mob.brain.tempt_delay[usize::from(stick)];
                if *delay > 0 {
                    *delay -= 1;
                    continue;
                }
                current = self.nearest(mob, if stick { STICK } else { food });
                if current.is_some() {
                    mob.brain.tempting_stick = stick;
                    break;
                }
            }
        }
        let player = current?;
        mob.brain.tempted = Some(player.id);
        mob.brain.parent = None;
        mob.brain.parent_delay = 0;
        let [x, _, z] = player.pos;
        Some((player.pos, [x, player.eye, z]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_data::Item;

    fn holder(id: i32, x: f64, hand: usize, item: &str) -> Target {
        let mut equipment: Equipment = Default::default();
        equipment[hand] = Some(Item::new(item, 1).unwrap());
        let (lures, tempt_range) = Target::temptation(&equipment, 0);
        let pos = [x, 64., 0.];
        Target {
            id,
            pos,
            lures,
            tempt_range,
            eye: 65.62,
            vulnerable: false, // Creative players can tempt animals.
            body: crate::registry::CollisionBox { min: pos, max: pos },
        }
    }

    fn animal(kind: Kind) -> Mob {
        let mut mob = Mob::new(2, kind, Default::default(), false).unwrap();
        mob.pose.pos = [0., 64., 0.];
        mob
    }

    #[test]
    fn temptation_checks_hands_visibility_and_armor() {
        let mut gear: Equipment = Default::default();
        gear[0] = Some(Item::new("wheat", 1).unwrap());
        gear[1] = Some(Item::new("pitcher_pod", 1).unwrap());
        assert_eq!(Target::temptation(&gear, 0), (WHEAT | SEEDS, 10.));
        assert_eq!(Target::temptation(&gear, 2).1, 8.);
        assert_eq!(Target::temptation(&gear, 0x20).1, 2.);
        gear[2] = Some(Item::new("iron_boots", 1).unwrap());
        gear[5] = Some(Item::new("iron_helmet", 1).unwrap());
        assert_eq!(Target::temptation(&gear, 0x20).1, 3.5);
    }

    #[test]
    fn temptation_selects_nearest_loaded_holder_in_range() {
        let players = [
            holder(1, -3., 1, "wheat"),
            holder(2, 10., 0, "wheat"),
            holder(3, 1., 0, "beetroot_seeds"),
            holder(4, 10.001, 0, "potato"),
        ];
        let loaded = Foods::collect(&players, |p| p.x == 0);
        let mut calf = animal(Kind::Cow);
        calf.age = -24000;
        calf.brain.parent = Some(9);
        let (feet, eyes) = loaded.approach(&mut calf).unwrap();
        assert_eq!(feet, players[1].pos);
        assert_eq!(eyes, [10., 65.62, 0.]);
        assert!(calf.brain.parent.is_none());
        assert!(loaded.approach(&mut animal(Kind::Pig)).is_none());
        let mut hen = animal(Kind::Chicken);
        loaded.approach(&mut hen);
        assert_eq!(hen.brain.tempted, Some(3));
        let both = Foods::collect(&players, |_| true);
        both.approach(&mut calf);
        assert_eq!(calf.brain.tempted, Some(1));
        let mut sheep = animal(Kind::Sheep);
        both.approach(&mut sheep);
        assert_eq!(sheep.brain.tempted, Some(1));
    }

    #[test]
    fn sniffer_follows_only_torchflower_seeds_in_either_hand() {
        let players = [
            holder(1, 1., 0, "wheat_seeds"),
            holder(2, 3., 1, "torchflower_seeds"),
            holder(3, 6., 0, "torchflower_seeds"),
        ];
        let mut mob = animal(Kind::Sniffer);
        for (i, player) in players.iter().enumerate().skip(1) {
            let foods = Foods::collect(&players[i..], |_| true);
            assert_eq!(foods.approach(&mut mob).unwrap().0, player.pos);
            assert_eq!(mob.brain.tempted, Some(player.id));
            assert!(foods.approach(&mut animal(Kind::Chicken)).is_some());
        }
        assert!(
            Foods::collect(&players[..1], |_| true)
                .approach(&mut mob)
                .is_none()
        );
        assert!(mob.brain.tempted.is_none());
    }

    #[test]
    fn strider_temptation_uses_one_goal_for_both_fungus_items() {
        let players = [
            holder(1, 2., 0, "crimson_fungus"),
            holder(2, 5., 1, "warped_fungus_on_a_stick"),
            holder(3, 7., 0, "warped_fungus"),
        ];
        let mut mob = animal(Kind::Strider);
        let loaded = Foods::collect(&players, |_| true);
        assert_eq!(loaded.approach(&mut mob).unwrap().0, players[1].pos);
        assert!(!mob.brain.tempting_stick);
        assert!(loaded.approach(&mut animal(Kind::Pig)).is_none());
        let next = Foods::collect(&players[2..], |_| true);
        assert_eq!(next.approach(&mut mob).unwrap().0, players[2].pos);
        assert_eq!(mob.brain.tempt_delay, [0, 0]);
    }

    #[test]
    fn temptation_respects_equal_priority_goals_and_cooldown() {
        let players = [
            holder(1, 3., 0, "beetroot"),
            holder(2, 8., 1, "carrot_on_a_stick"),
        ];
        let both = Foods::collect(&players, |_| true);
        let vegetable = Foods::collect(&players[..1], |_| true);
        let mut pig = animal(Kind::Pig);
        both.approach(&mut pig);
        assert_eq!(pig.brain.tempted, Some(2));
        vegetable.approach(&mut pig);
        assert_eq!(pig.brain.tempted, Some(1));
        both.approach(&mut pig);
        assert_eq!(pig.brain.tempted, Some(1));
        pig.brain.path.push([1, 64, 0]);
        pig.ticks = 3; // selector skips this tick for id 2
        let none = Foods::default();
        assert!(none.approach(&mut pig).is_none());
        assert_eq!(pig.brain.tempted, Some(1));
        pig.ticks = 4;
        assert!(none.approach(&mut pig).is_none());
        assert!(pig.brain.path.is_empty() && pig.brain.tempted.is_none());
        for _ in 0..49 {
            pig.ticks += 2;
            assert!(vegetable.approach(&mut pig).is_none());
        }
        pig.ticks += 2;
        assert!(vegetable.approach(&mut pig).is_some());
        pig.brain.mate = Some(77);
        assert!(vegetable.approach(&mut pig).is_none());
        assert!(pig.brain.tempted.is_none());
    }
}
