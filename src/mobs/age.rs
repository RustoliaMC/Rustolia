//! AgeableMob and Animal for the locally breedable farm species.
use super::{Kind, Mob};

impl Kind {
    pub(crate) fn baby_start_age(self) -> i32 {
        if self == Self::Sniffer {
            crate::entity_animals_variants::sniffer::Sniffer::BABY_START_AGE
        } else {
            -24_000
        }
    }

    pub(super) fn ageable_nonbreeding(self) -> bool {
        self.ageable_water() || self == Self::SulfurCube
    }

    pub fn farm_animal(self) -> bool {
        matches!(
            self,
            Self::Cow
                | Self::Mooshroom
                | Self::Sniffer
                | Self::Sheep
                | Self::Pig
                | Self::Chicken
                | Self::Rabbit
                | Self::Fox
                | Self::Panda
                | Self::PolarBear
                | Self::Ocelot
                | Self::Armadillo
                | Self::Goat
                | Self::Strider
                | Self::Hoglin
                | Self::Horse
                | Self::SkeletonHorse
                | Self::ZombieHorse
                | Self::Camel
                | Self::CamelHusk
                | Self::HappyGhast
                | Self::TraderLlama
                | Self::Llama
                | Self::Donkey
                | Self::Mule
                | Self::Wolf
                | Self::Cat
                | Self::Bee
                | Self::Axolotl
                | Self::Nautilus
                | Self::ZombieNautilus
                | Self::Frog
                | Self::Turtle
        )
    }

    /// HORSE_FOOD is broader than HORSE_TEMPT_ITEMS. Only zombie
    /// horses reach the red mushroom branch of handleEating.
    pub(crate) fn horse_food(self, id: &str) -> Option<(f64, i32, i32)> {
        if self == Self::ZombieHorse {
            return matches!(id, "minecraft:red_mushroom" | "red_mushroom").then_some((3., 0, 3));
        }
        if self == Self::CamelHusk {
            return matches!(id, "minecraft:rabbit_foot" | "rabbit_foot").then_some((2., 0, 0));
        }
        if self == Self::Camel {
            return matches!(id, "minecraft:cactus" | "cactus").then_some((2., 10, 0));
        }
        if self.llama() {
            return match id.strip_prefix("minecraft:").unwrap_or(id) {
                "wheat" => Some((2., 10, 3)),
                "hay_block" => Some((10., 90, 6)),
                _ => None,
            };
        }
        if !self.equine() {
            return None;
        }
        Some(match id.strip_prefix("minecraft:").unwrap_or(id) {
            "wheat" => (2., 20, 3),
            "sugar" => (1., 30, 3),
            "hay_block" => (20., 180, 0),
            "apple" | "carrot" => (3., 60, 3),
            "golden_carrot" => (4., 60, 5),
            "golden_apple" | "enchanted_golden_apple" => (10., 240, 10),
            _ => return None,
        })
    }

    pub(crate) fn horse_tempt(id: &str) -> bool {
        matches!(
            id.strip_prefix("minecraft:").unwrap_or(id),
            "golden_apple" | "enchanted_golden_apple" | "golden_carrot"
        )
    }

    /// WOLF_FOOD includes the full meat tag, six fish and rabbit stew.
    /// TamableAnimal.feed uses the FOOD component's nutrition, even for
    /// items which could apply harmful effects when eaten by a player.
    pub(crate) fn wolf_nutrition(id: &str) -> Option<i32> {
        Some(match id.strip_prefix("minecraft:").unwrap_or(id) {
            "pufferfish" | "tropical_fish" => 1,
            "cod" | "salmon" | "chicken" | "mutton" => 2,
            "beef" | "porkchop" | "rabbit" => 3,
            "rotten_flesh" => 4,
            "cooked_cod" | "cooked_rabbit" => 5,
            "cooked_chicken" | "cooked_mutton" | "cooked_salmon" => 6,
            "cooked_beef" | "cooked_porkchop" => 8,
            "rabbit_stew" => 10,
            _ => return None,
        })
    }

    /// Vanilla data/minecraft/tags/item/{cow,sheep,pig,chicken,strider,horse}_food.json.
    pub fn is_food(&self, id: &str) -> bool {
        let item = id.strip_prefix("minecraft:").unwrap_or(id);
        match self {
            kind if kind.horse_family() => kind.horse_food(id).is_some(),
            Self::Bee => super::bee_flower(id),
            Self::Axolotl => item == "tropical_fish_bucket",
            Self::Nautilus | Self::ZombieNautilus => {
                Self::Dolphin.is_food(id)
                    || matches!(
                        item,
                        "cod_bucket"
                            | "salmon_bucket"
                            | "tropical_fish_bucket"
                            | "pufferfish_bucket"
                    )
            }
            Self::Frog | Self::Tadpole => item == "slime_ball",
            Self::Turtle => item == "seagrass",
            Self::Rabbit => matches!(item, "carrot" | "golden_carrot" | "dandelion"),
            Self::Fox => matches!(item, "sweet_berries" | "glow_berries"),
            Self::Panda => item == "bamboo",
            Self::HappyGhast => item == "snowball",
            Self::Armadillo => item == "spider_eye",
            Self::Goat => item == "wheat",
            Self::Dolphin => matches!(
                item,
                "cod" | "cooked_cod" | "salmon" | "cooked_salmon" | "pufferfish" | "tropical_fish"
            ),
            Self::Wolf => Self::wolf_nutrition(id).is_some(),
            Self::Cat | Self::Ocelot => matches!(item, "cod" | "salmon"),
            Self::Cow | Self::Mooshroom | Self::Sheep => item == "wheat",
            Self::Sniffer => item == "torchflower_seeds",
            // Warped fungus on a stick tempts but cannot be fed.
            Self::Strider => item == "warped_fungus",
            Self::Hoglin => item == "crimson_fungus",
            Self::Pig => matches!(item, "carrot" | "potato" | "beetroot"),
            Self::Chicken => matches!(
                item,
                "wheat_seeds"
                    | "melon_seeds"
                    | "pumpkin_seeds"
                    | "beetroot_seeds"
                    | "torchflower_seeds"
                    | "pitcher_pod"
            ),
            _ => false,
        }
    }
}

impl Mob {
    pub fn baby(&self) -> bool {
        self.baby_zombie
            || self.nether.as_ref().is_some_and(|state| state.baby)
            || (self.age < 0
                && (self.kind.farm_animal()
                    || self.kind.ageable_nonbreeding()
                    || self.kind == Kind::Villager))
    }

    pub fn can_toggle_age_lock(&self) -> bool {
        if self.kind == Kind::Tadpole {
            return self.health > 0. && self.brain.age_lock_timer == 0;
        }
        // All supported farm species allow golden dandelions.
        self.health > 0.
            && (self.kind.farm_animal() || self.kind.ageable_nonbreeding())
            && self.baby()
            && self.brain.age_lock_timer == 0
    }

    pub fn toggle_age_lock(&mut self) -> Option<bool> {
        if !self.can_toggle_age_lock() {
            return None;
        }
        self.age_locked = !self.age_locked;
        // AgeableMob.setAgeLockedData resets the clock in both directions.
        // It preserves ForcedAge and never clears an existing persistence flag.
        self.age = if self.kind == Kind::Tadpole {
            0
        } else {
            self.kind.baby_start_age()
        };
        self.brain.age_lock_timer = 40;
        self.persistent |= self.age_locked;
        Some(self.age_locked)
    }

    pub(crate) fn body_scale(&self) -> f32 {
        if self.kind == Kind::Villager && self.villager.ai.sleeping.is_some()
            || self.warden.as_ref().is_some_and(|w| w.buried())
        {
            return 1.; // EntityDimensions.fixed
        }
        let scale = self.attributes.scale();
        if self.kind == Kind::HappyGhast {
            return scale.min(1.);
        }
        if self.kind == Kind::Shulker {
            scale.min(3.)
        } else {
            scale
        }
    }

    pub fn dimensions(&self) -> [f64; 2] {
        let values = self.default_dimensions();
        let scale = self.body_scale();
        if scale == 1. {
            values
        } else {
            values.map(|v| f64::from(v as f32 * scale))
        }
    }

    /// getDefaultDimensions returns the species' explicit baby dimensions.
    /// A chick is larger than half the size of an adult chicken.
    pub(super) fn default_dimensions(&self) -> [f64; 2] {
        if let Some(mannequin) = &self.mannequin {
            return mannequin.dimensions();
        }
        if let Some(goat) = &self.goat {
            let size = if self.baby() {
                [0.45f32, 0.65]
            } else {
                [0.9, 1.3]
            };
            return size.map(|v| f64::from(if goat.airborne { v * 0.7 } else { v }));
        }
        if self.kind.camel() {
            return self.camel.dimensions(self.baby());
        }
        if let Some(cube) = self.sulfur_cube {
            return self
                .kind
                .dimensions()
                .map(|value| value * f64::from(cube.size));
        }
        if matches!(self.kind, Kind::Salmon | Kind::Pufferfish) {
            let scale = self.fish.scale(self.kind);
            return self.kind.dimensions().map(|v| f64::from(v as f32 * scale));
        }
        if self.kind == Kind::Villager && self.villager.ai.sleeping.is_some() {
            return [f64::from(0.2f32); 2];
        }
        if !self.baby() {
            return self.kind.dimensions();
        }
        let size: [f32; 2] = match self.kind {
            Kind::Zombie
            | Kind::ZombieVillager
            | Kind::Drowned
            | Kind::Husk
            | Kind::ZombifiedPiglin
            | Kind::Piglin
            | Kind::Villager => [0.49, 0.98],
            Kind::Hoglin | Kind::Zoglin => [0.75, 0.85],
            Kind::TraderLlama | Kind::Llama => [0.9 * 0.5, 1.87 * 0.5],
            Kind::Horse | Kind::SkeletonHorse | Kind::ZombieHorse => [1.3964844 * 0.7, 1.6 * 0.7],
            Kind::Donkey => [1.3964844 * 0.5, 1.5 * 0.5],
            Kind::Mule => [1.3964844 * 0.5, 1.6 * 0.5],
            Kind::Bee => [0.275, 0.25],
            Kind::Squid | Kind::GlowSquid => [0.5, 0.5],
            Kind::Dolphin => [0.9 * 0.65, 0.6 * 0.65],
            Kind::Turtle => [1.2 * 0.3, 0.4 * 0.3],
            Kind::Axolotl => [0.375, 0.21],
            Kind::Nautilus => [0.4375, 0.475],
            Kind::Cat => [0.3, 0.35],
            Kind::Wolf => [0.3, 0.425],
            Kind::Cow | Kind::Mooshroom => [0.45, 0.7],
            Kind::Sniffer => [1.9 * 0.5, 1.75 * 0.5],
            Kind::Sheep => [0.45, 0.65],
            Kind::Pig => [0.45, 0.45],
            Kind::Chicken => [0.3, 0.4],
            Kind::Rabbit => [0.24, 0.4],
            Kind::HappyGhast => [4. * 0.2375; 2],
            Kind::Fox => [0.6 * 0.6, 0.7 * 0.6],
            Kind::Panda => [1.3 * 0.5, 1.25 * 0.5],
            Kind::PolarBear => [0.7, 0.7],
            Kind::Ocelot => [0.3, 0.35],
            Kind::Armadillo => [0.7 * 0.6, 0.65 * 0.6],
            Kind::Strider => [0.45, 0.85],
            _ => unreachable!(),
        };
        size.map(f64::from)
    }

    pub fn age_tick(&mut self) {
        if self.kind == Kind::Tadpole {
            self.brain.age_lock_timer = self.brain.age_lock_timer.saturating_sub(1);
            return;
        }
        if self.kind == Kind::Villager && self.health > 0. {
            if self.age > 0 || !self.age_locked {
                self.age -= self.age.signum();
            }
            self.villager.unhappy_ticks = (self.villager.unhappy_ticks - 1).max(0);
            return;
        }
        if !(self.kind.farm_animal() || self.kind.ageable_nonbreeding() || self.kind == Kind::Parrot)
            || self.health <= 0.
        {
            return;
        }
        self.brain.forced_age_timer = self.brain.forced_age_timer.saturating_sub(1);
        self.brain.age_lock_timer = self.brain.age_lock_timer.saturating_sub(1);
        if self.age != 0 {
            self.reset_love();
            if self.age > 0 {
                self.age -= 1;
            } else if !self.age_locked && !self.kind.undead_horse() {
                self.age += 1;
                if self.age == 0 {
                    self.resize_sulfur_cube(2);
                }
            }
        } else if self.in_love > 0 {
            self.in_love -= 1;
        }
    }

    /// Animal.resetLove clears the timer but retains the last breeder.
    pub fn reset_love(&mut self) {
        self.in_love = 0;
    }

    // Only maturation through ageUp applies the accumulated forced time.
    // Natural ageing in aiStep above simply reaches zero.
    pub(crate) fn age_up(&mut self, seconds: i32, forced: bool) -> bool {
        let next = self.age.wrapping_add(seconds.wrapping_mul(20)).min(0);
        if forced {
            // AgeableMob uses Java int arithmetic for accumulated growth.
            self.forced_age = self.forced_age.wrapping_add(next.wrapping_sub(self.age));
            if self.brain.forced_age_timer == 0 {
                self.brain.forced_age_timer = 40;
            }
        }
        let age = if next == 0 { self.forced_age } else { next };
        if self.baby() && age >= 0 {
            self.resize_sulfur_cube(2);
        }
        self.age = age;
        true
    }

    /// The caller validates the held item. Return whether Animal.mobInteract
    /// would use one item, including when the rounded growth increment is zero.
    pub fn feed(&mut self, actor: [u8; 16]) -> bool {
        if !self.kind.farm_animal() || self.health <= 0. {
            return false;
        }
        if self.age == 0 && self.in_love <= 0 && self.kind != Kind::HappyGhast {
            self.in_love = 600;
            self.love_cause = Some(actor);
            self.brain.heart_sequence = self.brain.heart_sequence.wrapping_add(1);
            return true;
        }
        if self.baby() && !self.age_locked {
            return self.age_up(((self.age.wrapping_neg() / 20) as f32 * 0.1) as i32, true);
        }
        false
    }

    /// Sheep.ate calls ageUp(60) after a successful regrowth event.
    pub fn graze_growth(&mut self) {
        if self.kind == Kind::Sheep && self.baby() && !self.age_locked {
            self.age_up(60, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nbt::Tag;

    fn animal(kind: Kind) -> Mob {
        Mob::new(1, kind, Default::default(), false).unwrap()
    }

    #[test]
    fn old_adult_save_and_breeder_survive_love_timeout() {
        let mut old = animal(Kind::Cow).save();
        for key in ["Age", "ForcedAge", "AgeLocked", "InLove"] {
            old.remove(key);
        }
        let mut cow = Mob::load(2, &old).unwrap();
        assert!(cow.feed([3; 16]));
        assert!(!cow.feed([4; 16]));
        assert_eq!(cow.brain.heart_sequence, 1);
        cow.age_tick();
        let mut loaded = Mob::load(3, &cow.save()).unwrap();
        assert_eq!(loaded.in_love, 599);
        assert_eq!(loaded.brain.heart_sequence, 0);
        for _ in 0..599 {
            loaded.age_tick();
        }
        assert_eq!(loaded.in_love, 0);
        assert_eq!(loaded.love_cause, Some([3; 16]));
        assert!(loaded.feed([4; 16]));
        loaded.reset_love();
        loaded.age = 6000;
        assert!(!loaded.feed([5; 16]));
        loaded.age_tick();
        let saved = Mob::load(4, &loaded.save()).unwrap();
        assert_eq!((saved.age, saved.love_cause), (5999, Some([4; 16])));
    }

    #[test]
    fn natural_and_forced_maturation_take_different_paths() {
        let mut lamb = animal(Kind::Sheep);
        lamb.age = -23999;
        assert!(lamb.feed([9; 16]));
        let mut saved = Mob::load(2, &lamb.save()).unwrap();
        assert_eq!((saved.age, saved.forced_age), (-21619, 2380));
        assert!(saved.love_cause.is_none());
        saved.age = -199;
        assert!(saved.feed([9; 16]));
        assert_eq!(saved.age, -199);
        saved.age_locked = true;
        let mut locked = Mob::load(3, &saved.save()).unwrap();
        assert!(!locked.feed([9; 16]));
        locked.age_tick();
        locked.graze_growth();
        assert_eq!(locked.age, -199);
        saved.age_locked = false;
        let mut grown = saved.clone();
        for _ in 0..199 {
            grown.age_tick();
        }
        assert_eq!(grown.age, 0);
        saved.graze_growth();
        assert_eq!(saved.age, 2380);
    }

    #[test]
    fn golden_dandelion_resets_age_and_preserves_forced_age_across_toggles() {
        let mut calf = animal(Kind::Cow);
        assert_eq!(calf.toggle_age_lock(), None);
        calf.age = -23999;
        assert!(calf.feed([7; 16]));
        assert_eq!(calf.toggle_age_lock(), Some(true));
        assert_eq!((calf.age, calf.forced_age), (-24000, 2380));
        assert!(calf.persistent);
        assert!(!calf.feed([7; 16]));
        for remaining in (1..=40).rev() {
            assert_eq!(calf.brain.age_lock_timer, remaining);
            assert_eq!(calf.toggle_age_lock(), None);
            calf.age_tick();
        }
        assert_eq!(calf.age, -24000);
        assert_eq!(calf.toggle_age_lock(), Some(false));
        calf.age_tick();
        assert_eq!(calf.age, -23999);
        assert!(calf.persistent);
        // Cooldown and particles are transient. Repeat the cycle enough
        // times to exceed the original birth-to-maturity interval.
        for _ in 0..10 {
            calf = Mob::load(1, &calf.save()).unwrap();
            assert!(calf.feed([7; 16]));
            assert_eq!(calf.toggle_age_lock(), Some(true));
            calf = Mob::load(1, &calf.save()).unwrap();
            assert!(calf.age_locked);
            assert_eq!(calf.brain.forced_age_timer, 0);
            assert_eq!(calf.toggle_age_lock(), Some(false));
        }
        assert_eq!(Mob::load(1, &calf.save()).unwrap().forced_age, 26360);
    }

    #[test]
    fn listener_love_duration_round_trips_and_only_positive_timers_count_down() {
        for ticks in [i32::MIN, 0, 601, i32::MAX] {
            let mut cow = animal(Kind::Cow);
            assert!(cow.feed([3; 16]));
            cow.in_love = ticks;
            let mut loaded = Mob::load(2, &cow.save()).unwrap();
            assert_eq!(loaded.in_love, ticks);
            loaded.age_tick();
            assert_eq!(loaded.in_love, if ticks > 0 { ticks - 1 } else { ticks });
            assert_eq!(loaded.feed([4; 16]), ticks <= 0);
        }
    }

    #[test]
    fn reject_foreign_or_invalid_animal_data() {
        let mut other = animal(Kind::Zombie).save();
        other.insert("Age", Tag::Int(-1));
        assert!(Mob::load(1, &other).is_err());
        let pig = animal(Kind::Pig).save();
        for (key, bad) in [
            ("Age", Tag::Short(-1)),
            ("ForcedAge", Tag::Short(-1)),
            ("InLove", Tag::Short(601)),
            ("AgeLocked", Tag::Byte(2)),
            ("LoveCause", Tag::IntArray(vec![1; 3])),
        ] {
            let mut tag = pig.clone();
            tag.insert(key, bad);
            assert!(Mob::load(1, &tag).is_err(), "{key}");
        }
    }
}
