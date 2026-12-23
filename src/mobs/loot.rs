//! Pinned data/minecraft/loot_table/entities pools for the standalone
//! mobs represented by Mob. Includes guaranteed saddle drops.
use super::{Kind, Mob};
use crate::player_data::Item;
use crate::random::{RandomSource, XoroshiroRandomSource};
use std::io;

pub(crate) struct LootPlayer {
    pub id: i32,
    pub pos: [f64; 3],
    pub equipment: [Option<Item>; 6],
    pub luck: f32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct LootCredit {
    pub player_kill: bool,
    pub looting: u8,
    pub lightning: bool,
}

impl LootCredit {
    pub(super) fn equipment_chance(self) -> f32 {
        0.085 + f32::from(self.looting) * 0.01
    }
}

#[derive(Default)]
struct EquipmentDropProtection<'a> {
    registry: Option<&'a crate::registry::RegistrySnapshot>,
    definitions: Option<crate::enchantment_system::EnchantmentRegistry>,
}

impl EquipmentDropProtection<'_> {
    fn prevents(&mut self, item: &Item) -> io::Result<bool> {
        use crate::enchantment_system::{EnchantmentEffectComponents, EnchantmentHelper};
        if item.components().get(crate::enchantments::ACTIVE).is_none() {
            return Ok(false);
        }
        let Some(registry) = self.registry else {
            return Ok(item.enchantment("vanishing_curse") > 0);
        };
        if self.definitions.is_none() {
            self.definitions = Some(registry.enchantment_definitions()?);
        }
        EnchantmentHelper::has_item_effect(
            item,
            None,
            self.definitions.as_ref().unwrap(),
            EnchantmentEffectComponents::PREVENT_EQUIPMENT_DROP,
        )
    }
}

impl Mob {
    /// LootCommand uses magic damage on a live entity. It invokes the
    /// table directly, without custom death hooks, equipment rolls or XP.
    pub(crate) fn command_loot(
        &self,
        rng: &mut XoroshiroRandomSource,
        player: bool,
        looting: u8,
    ) -> io::Result<Vec<Item>> {
        self.species_loot(
            rng,
            LootCredit {
                player_kill: player,
                looting,
                lightning: false,
            },
            false,
        )
    }

    fn species_loot(
        &self,
        rng: &mut XoroshiroRandomSource,
        credit: LootCredit,
        death: bool,
    ) -> io::Result<Vec<Item>> {
        let LootCredit {
            player_kill,
            looting,
            lightning,
        } = credit;
        let bonus = |r: &mut XoroshiroRandomSource| {
            if looting == 0 {
                0
            } else {
                (r.next_float() * f32::from(looting)).round() as i32
            }
        };
        // The furnace_smelt modifier checks the entity's is_on_fire flag.
        let food = |raw, cooked| if self.fire_ticks > 0 { cooked } else { raw };
        let mut drops = Vec::new();
        let mut add = |id: &str, count: i32| -> io::Result<()> {
            let mut remaining = count;
            while remaining > 0 {
                drops.push(Item::new(id, remaining.min(64) as u8)?);
                remaining -= 64;
            }
            Ok(())
        };
        match self.kind {
            Kind::Fox | Kind::Panda => {
                if self.kind == Kind::Panda {
                    add("minecraft:bamboo", 1)?;
                }
            }
            Kind::Villager
            | Kind::WanderingTrader
            | Kind::Vex
            | Kind::Giant
            | Kind::Illusioner
            | Kind::Mannequin
            | Kind::Axolotl
            | Kind::Frog
            | Kind::Tadpole => {}
            Kind::Turtle => {
                let count = rng.next_bounded(3);
                let bonus = if looting == 0 {
                    0
                } else {
                    (rng.next_float() * f32::from(looting)).round() as i32
                };
                add("minecraft:seagrass", count + bonus)?;
                if death && lightning {
                    add("minecraft:bowl", 1)?;
                }
            }
            Kind::Nautilus => {
                if player_kill && rng.next_float() < 0.05 + 0.01 * f32::from(looting) {
                    add("minecraft:nautilus_shell", 1)?;
                }
            }
            Kind::ZombieNautilus => {
                if player_kill {
                    let count = rng.next_bounded(4);
                    let bonus = if looting == 0 {
                        0
                    } else {
                        (rng.next_float() * f32::from(looting)).round() as i32
                    };
                    add("minecraft:rotten_flesh", count + bonus)?;
                }
            }
            Kind::Dolphin => {
                let count = rng.next_bounded(2);
                let bonus = if looting == 0 {
                    0
                } else {
                    (rng.next_float() * f32::from(looting)).round() as i32
                };
                add(food("minecraft:cod", "minecraft:cooked_cod"), count + bonus)?;
            }
            Kind::Squid | Kind::GlowSquid => {
                let count = 1 + rng.next_bounded(3);
                let bonus = if looting == 0 {
                    0
                } else {
                    (rng.next_float() * f32::from(looting)).round() as i32
                };
                let item = if self.kind == Kind::Squid {
                    "minecraft:ink_sac"
                } else {
                    "minecraft:glow_ink_sac"
                };
                add(item, count + bonus)?;
            }
            Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish => {
                let item = match self.kind {
                    Kind::Cod => food("minecraft:cod", "minecraft:cooked_cod"),
                    Kind::Salmon => food("minecraft:salmon", "minecraft:cooked_salmon"),
                    _ => self.kind.id(),
                };
                add(item, 1)?;
                if rng.next_float() < 0.05 {
                    add("minecraft:bone_meal", 1)?;
                }
            }
            Kind::Allay | Kind::Wolf | Kind::Piglin | Kind::PiglinBrute => {}
            Kind::Pillager => {
                if self.captain() && self.brain.raid.is_none() {
                    let mut bottle = Item::new("minecraft:ominous_bottle", 1)?;
                    bottle.set_ominous_amplifier(rng.next_bounded(5) as u32)?;
                    drops.push(bottle);
                }
            }
            Kind::Vindicator | Kind::Evoker => {
                if self.kind == Kind::Evoker {
                    add("minecraft:totem_of_undying", 1)?;
                }
                if player_kill {
                    let mut count = rng.next_int_inclusive(0, 1);
                    if looting != 0 {
                        count += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    while count > 0 {
                        add("minecraft:emerald", count.min(64))?;
                        count -= 64;
                    }
                }
            }
            Kind::Guardian | Kind::ElderGuardian => {
                let elder = self.kind == Kind::ElderGuardian;
                let extra = |r: &mut XoroshiroRandomSource| {
                    if looting == 0 {
                        0
                    } else {
                        (f32::from(looting) * r.next_float()).round() as i32
                    }
                };
                let mut stacks = |name: &str, mut n: i32| -> io::Result<()> {
                    while n > 0 {
                        add(name, n.min(64))?;
                        n -= 64;
                    }
                    Ok(())
                };
                let shards = rng.next_int_inclusive(0, 2) + extra(rng);
                stacks("minecraft:prismarine_shard", shards)?;
                let cod = if elder { 3 } else { 2 };
                let choice = rng.next_bounded(cod + 3);
                if choice < cod {
                    stacks(
                        food("minecraft:cod", "minecraft:cooked_cod"),
                        1 + extra(rng),
                    )?;
                } else if choice < cod + 2 {
                    stacks("minecraft:prismarine_crystals", 1 + extra(rng))?;
                }
                if elder && player_kill {
                    stacks("minecraft:wet_sponge", 1)?;
                }
                if player_kill && rng.next_float() < 0.025 + 0.01 * f32::from(looting) {
                    let fish = match rng.next_bounded(100) {
                        0..=59 => food("minecraft:cod", "minecraft:cooked_cod"),
                        60..=84 => food("minecraft:salmon", "minecraft:cooked_salmon"),
                        85..=86 => "minecraft:tropical_fish",
                        _ => "minecraft:pufferfish",
                    };
                    stacks(fish, 1)?;
                }
                if elder && rng.next_bounded(5) == 4 {
                    stacks("minecraft:tide_armor_trim_smithing_template", 1)?;
                }
            }
            Kind::Ravager => add("minecraft:saddle", 1)?,
            Kind::Warden => add("minecraft:sculk_catalyst", 1)?,
            Kind::SnowGolem => add("minecraft:snowball", rng.next_int_inclusive(0, 15))?,
            Kind::CopperGolem => {
                let mut count = rng.next_int_inclusive(1, 3);
                if looting > 0 {
                    count += (rng.next_float() * f32::from(looting)).round() as i32;
                }
                while count > 0 {
                    add("minecraft:copper_ingot", count.min(64))?;
                    count -= 64;
                }
            }
            Kind::IronGolem => {
                add("minecraft:poppy", rng.next_int_inclusive(0, 2))?;
                add("minecraft:iron_ingot", rng.next_int_inclusive(3, 5))?;
            }
            Kind::Camel | Kind::HappyGhast => {} // VanillaEntityLoot: only equipped items.
            Kind::SkeletonHorse | Kind::ZombieHorse | Kind::CamelHusk => {
                let (id, count) = if self.kind == Kind::SkeletonHorse {
                    ("minecraft:bone", rng.next_bounded(3))
                } else {
                    ("minecraft:rotten_flesh", 2 + rng.next_bounded(2))
                };
                let bonus = if looting == 0 {
                    0
                } else {
                    (rng.next_float() * f32::from(looting)).round() as i32
                };
                add(id, count + bonus)?;
            }
            Kind::Horse | Kind::Donkey | Kind::Mule | Kind::TraderLlama | Kind::Llama => {
                let mut count = rng.next_int_inclusive(0, 2);
                if looting > 0 {
                    count += (f32::from(looting) * rng.next_float()).round() as i32;
                }
                while count > 0 {
                    add("minecraft:leather", count.min(64))?;
                    count -= 64;
                }
            }
            Kind::Cow | Kind::Mooshroom => {
                add(
                    "minecraft:leather",
                    rng.next_int_inclusive(0, 2) + bonus(rng),
                )?;
                add(
                    food("minecraft:beef", "minecraft:cooked_beef"),
                    rng.next_int_inclusive(1, 3) + bonus(rng),
                )?;
            }
            Kind::Pig => add(
                food("minecraft:porkchop", "minecraft:cooked_porkchop"),
                rng.next_int_inclusive(1, 3) + bonus(rng),
            )?,
            Kind::Sheep => {
                add(
                    food("minecraft:mutton", "minecraft:cooked_mutton"),
                    rng.next_int_inclusive(1, 2) + bonus(rng),
                )?;
                if !self.sheared {
                    add(super::wool_item(self.wool_color), 1)?;
                }
            }
            Kind::Chicken => {
                add(
                    "minecraft:feather",
                    rng.next_int_inclusive(0, 2) + bonus(rng),
                )?;
                add(
                    food("minecraft:chicken", "minecraft:cooked_chicken"),
                    1 + bonus(rng),
                )?;
            }
            Kind::Rabbit => {
                let hide = rng.next_int_inclusive(0, 1);
                let mut bonus = || {
                    if looting == 0 {
                        0
                    } else {
                        (rng.next_float() * f32::from(looting)).round() as i32
                    }
                };
                add("minecraft:rabbit_hide", hide + bonus())?;
                add(
                    food("minecraft:rabbit", "minecraft:cooked_rabbit"),
                    1 + bonus(),
                )?;
                let chance = if looting == 0 {
                    0.1
                } else {
                    0.13 + 0.03 * f32::from(looting - 1)
                };
                if player_kill && rng.next_float() < chance {
                    add("minecraft:rabbit_foot", 1)?;
                }
            }
            Kind::Strider => add(
                "minecraft:string",
                rng.next_int_inclusive(2, 5) + bonus(rng),
            )?,
            Kind::Bee | Kind::Bat => {}
            Kind::Parrot => {
                let count = rng.next_int_inclusive(1, 2);
                let extra = if looting > 0 {
                    (rng.next_float() * f32::from(looting)).round() as i32
                } else {
                    0
                };
                add("minecraft:feather", count + extra)?;
            }
            Kind::Hoglin | Kind::Zoglin => {
                let entries: &[(&str, i32, i32)] = if self.kind == Kind::Hoglin {
                    &[
                        (
                            food("minecraft:porkchop", "minecraft:cooked_porkchop"),
                            2,
                            4,
                        ),
                        ("minecraft:leather", 0, 1),
                    ]
                } else {
                    &[("minecraft:rotten_flesh", 1, 3)]
                };
                for &(id, min, max) in entries {
                    let count = rng.next_int_inclusive(min, max);
                    let extra = if looting > 0 {
                        (rng.next_float() * f32::from(looting)).round() as i32
                    } else {
                        0
                    };
                    add(id, count + extra)?;
                }
            }
            Kind::Cat => add(
                "minecraft:string",
                rng.next_int_inclusive(0, 2) + bonus(rng),
            )?,
            Kind::Ocelot | Kind::Armadillo | Kind::Goat | Kind::Sniffer => {}
            Kind::PolarBear => {
                let id = if rng.next_bounded(4) < 3 {
                    food("minecraft:cod", "minecraft:cooked_cod")
                } else {
                    food("minecraft:salmon", "minecraft:cooked_salmon")
                };
                let mut count = rng.next_int_inclusive(0, 2);
                if looting != 0 {
                    count += (f32::from(looting) * rng.next_float()).round() as i32;
                }
                while count > 0 {
                    add(id, count.min(64))?;
                    count -= 64;
                }
            }
            Kind::Wither => add("minecraft:nether_star", 1)?,
            Kind::WitherSkeleton => {
                // entities/wither_skeleton. ItemStack.getCount clamps -1 to
                // zero before EnchantedCountIncrease calls ItemStack.grow.
                for (id, min, max) in [("minecraft:coal", -1, 1), ("minecraft:bone", 0, 2)] {
                    let mut count = rng.next_int_inclusive(min, max).max(0);
                    if looting != 0 {
                        count += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    while count > 0 {
                        add(id, count.min(64))?;
                        count -= 64;
                    }
                }
                let skull_chance = if looting == 0 {
                    0.025
                } else {
                    0.035 + 0.01 * f32::from(looting - 1)
                };
                if player_kill && rng.next_float() < skull_chance {
                    add("minecraft:wither_skeleton_skull", 1)?;
                }
            }
            Kind::Ghast | Kind::Creeper => {
                if self.kind == Kind::Ghast {
                    let mut tears = rng.next_int_inclusive(0, 1);
                    if looting != 0 {
                        tears += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    while tears > 0 {
                        add("minecraft:ghast_tear", tears.min(64))?;
                        tears -= 64;
                    }
                }
                let mut count = rng.next_int_inclusive(0, 2);
                if looting != 0 {
                    count += (f32::from(looting) * rng.next_float()).round() as i32;
                }
                while count > 0 {
                    add("minecraft:gunpowder", count.min(64))?;
                    count -= 64;
                }
                if death
                    && self.kind == Kind::Ghast
                    && player_kill
                    && self.brain.ghast.killed_by_fireball
                {
                    add("minecraft:music_disc_tears", 1)?;
                }
            }
            Kind::Breeze => {
                if player_kill {
                    let mut count = rng.next_int_inclusive(1, 2);
                    if looting > 0 {
                        count += (f32::from(looting) * (1. + rng.next_float())).round() as i32;
                    }
                    while count > 0 {
                        add("minecraft:breeze_rod", count.min(64))?;
                        count -= 64;
                    }
                }
            }
            Kind::Blaze | Kind::Phantom(_) => {
                // Both pools gate all draws on killed_by_player.
                // EnchantedCountIncrease only draws when a killer has Looting.
                if player_kill {
                    let mut count = rng.next_int_inclusive(0, 1);
                    if looting != 0 {
                        count += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    while count > 0 {
                        let item = if self.kind == Kind::Blaze {
                            "minecraft:blaze_rod"
                        } else {
                            "minecraft:phantom_membrane"
                        };
                        add(item, count.min(64))?;
                        count -= 64;
                    }
                }
            }
            Kind::Enderman => {
                let mut count = rng.next_int_inclusive(0, 1);
                if looting != 0 {
                    count += (f32::from(looting) * rng.next_float()).round() as i32;
                }
                while count > 0 {
                    add("minecraft:ender_pearl", count.min(16))?;
                    count -= 16;
                }
            }
            Kind::Shulker => {
                if rng.next_float() < 0.5 + 0.0625 * f32::from(looting) {
                    add("minecraft:shulker_shell", 1)?;
                }
            }
            Kind::Spider | Kind::CaveSpider => {
                let eye = player_kill.then_some(("minecraft:spider_eye", -1, 1));
                for (id, min, max) in std::iter::once(("minecraft:string", 0, 2)).chain(eye) {
                    let mut count = rng.next_int_inclusive(min, max);
                    if looting != 0 {
                        count += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    while count > 0 {
                        add(id, count.min(64))?;
                        count -= 64;
                    }
                }
            }
            Kind::MagmaCube(size) => {
                if death && let Some(variant) = self.brain.eaten_by_frog {
                    add(
                        match variant {
                            "minecraft:warm" => "minecraft:pearlescent_froglight",
                            "minecraft:cold" => "minecraft:verdant_froglight",
                            _ => "minecraft:ochre_froglight",
                        },
                        1,
                    )?;
                }
                // The ordinary pool excludes tiny cubes. Only frogs use the
                // alternate froglight entries.
                if size >= 2 {
                    let mut count = rng.next_int_inclusive(-2, 1).max(0);
                    if looting != 0 {
                        count += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    while count > 0 {
                        add("minecraft:magma_cream", count.min(64))?;
                        count -= 64;
                    }
                }
            }
            Kind::Slime(1) if death && self.brain.eaten_by_frog.is_some() => {
                add("minecraft:slime_ball", 1)?
            }
            Kind::Slime(1) => add(
                "minecraft:slime_ball",
                rng.next_int_inclusive(0, 2) + bonus(rng),
            )?,
            Kind::Creaking
            | Kind::Endermite
            | Kind::Silverfish
            | Kind::Slime(_)
            | Kind::SulfurCube => {}
            Kind::Skeleton | Kind::Stray | Kind::Bogged | Kind::Parched => {
                let mut amount = |max| {
                    let mut count = rng.next_int_inclusive(0, max);
                    if looting > 0 {
                        count += (f32::from(looting) * rng.next_float()).round() as i32;
                    }
                    count
                };
                for id in ["minecraft:arrow", "minecraft:bone"] {
                    let mut count = amount(2);
                    while count > 0 {
                        add(id, count.min(64))?;
                        count -= 64;
                    }
                }
                if matches!(self.kind, Kind::Stray | Kind::Bogged | Kind::Parched)
                    && player_kill
                    && amount(1) > 0
                {
                    // The loot table sets a base potion on a tipped arrow.
                    // Fired arrows use custom effects instead.
                    use crate::nbt::{Compound, Tag};
                    let mut potion = Compound::new();
                    let id = if self.kind == Kind::Parched {
                        "minecraft:weakness"
                    } else if self.kind == Kind::Bogged {
                        "minecraft:poison"
                    } else {
                        "minecraft:slowness"
                    };
                    potion.insert("potion", Tag::String(id.into()));
                    let mut components = Compound::new();
                    components.insert(crate::brewing::CONTENTS, Tag::Compound(potion));
                    let mut fields = Compound::new();
                    fields.insert("id", Tag::String("minecraft:tipped_arrow".into()));
                    fields.insert("components", Tag::Compound(components));
                    drops.push(Item::parse(&fields)?);
                }
            }
            Kind::Witch => {
                // The stick entry has weight two. LootPool selects a fresh
                // entry on each roll, then applies that entry's set_count.
                const POOL: [&str; 7] = [
                    "minecraft:glowstone_dust",
                    "minecraft:sugar",
                    "minecraft:spider_eye",
                    "minecraft:glass_bottle",
                    "minecraft:gunpowder",
                    "minecraft:stick",
                    "minecraft:stick",
                ];
                for _ in 0..rng.next_int_inclusive(1, 3) {
                    let item = POOL[rng.next_bounded(7) as usize];
                    add(item, rng.next_int_inclusive(0, 2))?;
                }
                add("minecraft:redstone", rng.next_int_inclusive(4, 8))?;
            }
            Kind::ZombifiedPiglin => {
                for id in ["minecraft:rotten_flesh", "minecraft:gold_nugget"] {
                    let mut n = rng.next_int_inclusive(0, 1);
                    if looting > 0 {
                        n += (rng.next_float() * f32::from(looting)).round() as i32;
                    }
                    while n > 0 {
                        add(id, n.min(64))?;
                        n -= 64;
                    }
                }
                let chance = if looting == 0 {
                    0.025
                } else {
                    0.035 + f32::from(looting - 1) * 0.01
                };
                if player_kill && rng.next_float() < chance {
                    add("minecraft:gold_ingot", 1)?;
                }
            }
            Kind::Zombie | Kind::ZombieVillager | Kind::Drowned | Kind::Husk => {
                let mut flesh = rng.next_int_inclusive(0, 2);
                if looting > 0 {
                    flesh += (f32::from(looting) * rng.next_float()).round() as i32;
                }
                while flesh > 0 {
                    add("minecraft:rotten_flesh", flesh.min(64))?;
                    flesh -= 64;
                }
                if self.kind == Kind::Drowned {
                    if player_kill && rng.next_float() < 0.11 + 0.02 * f32::from(looting) {
                        add("minecraft:copper_ingot", 1)?;
                    }
                } else if player_kill && rng.next_float() < 0.025 + 0.01 * f32::from(looting) {
                    let rare = [
                        "minecraft:iron_ingot",
                        "minecraft:carrot",
                        food("minecraft:potato", "minecraft:baked_potato"),
                    ];
                    add(rare[rng.next_bounded(3) as usize], 1)?;
                }
            }
        }

        Ok(drops)
    }

    // LivingEntity excludes babies. Monster overrides both gates, while
    // Hoglin (an Animal) overrides only experience. The caller checks mob_drops.
    pub(crate) fn should_drop_loot(&self) -> bool {
        !self.baby()
            || self.kind.zombie()
            || matches!(self.kind, Kind::Piglin | Kind::PiglinBrute | Kind::Zoglin)
    }

    fn should_drop_experience(&self) -> bool {
        self.kind != Kind::Tadpole && (self.should_drop_loot() || self.kind == Kind::Hoglin)
    }

    #[cfg(test)]
    pub(crate) fn death_drops(
        &self,
        rng: &mut XoroshiroRandomSource,
        credit: LootCredit,
        table: Option<Vec<Item>>,
    ) -> io::Result<(Vec<Item>, i32)> {
        self.death_drops_with_registry(rng, credit, table, None)
    }

    /// Table replacement preserves equipment rolls, inventory recovery and XP.
    pub(crate) fn death_drops_with_registry(
        &self,
        rng: &mut XoroshiroRandomSource,
        credit: LootCredit,
        table: Option<Vec<Item>>,
        registry: Option<&crate::registry::RegistrySnapshot>,
    ) -> io::Result<(Vec<Item>, i32)> {
        let mut protection = EquipmentDropProtection {
            registry,
            ..Default::default()
        };
        let mut blocked = 0;
        if self.kind == Kind::Allay
            && let Some(item) = self.equipped_item(0)
            && protection.prevents(&item)?
        {
            blocked = 1;
        }
        let (mut drops, xp, equipment) = self.ordinary_death_drops(rng, credit, table, blocked)?;
        self.recover_death_inventory(registry, (equipment | blocked) & 1 != 0, &mut drops)?;
        Ok((drops, xp))
    }

    pub(crate) fn recover_death_inventory(
        &self,
        registry: Option<&crate::registry::RegistrySnapshot>,
        main_hand_dropped: bool,
        drops: &mut Vec<Item>,
    ) -> io::Result<()> {
        let mut protection = EquipmentDropProtection {
            registry,
            ..Default::default()
        };
        let mut recover = |item: &Item| -> io::Result<()> {
            if !protection.prevents(item)? {
                drops.push(item.clone());
            }
            Ok(())
        };
        if self.kind == Kind::Allay {
            if !main_hand_dropped && let Some(item) = self.equipped_item(0) {
                recover(&item)?;
            }
            // Allay's cargo uses a separate inventory from its main hand.
            drops.extend(self.allay.cargo.as_deref().cloned());
        } else if self.kind.horse_family() && self.horse.chested {
            for item in self.horse.slots.iter().flatten() {
                recover(item)?;
            }
            drops.push(Item::new("minecraft:chest", 1)?);
        }
        Ok(())
    }

    fn ordinary_death_drops(
        &self,
        rng: &mut XoroshiroRandomSource,
        credit: LootCredit,
        table: Option<Vec<Item>>,
        blocked: u8,
    ) -> io::Result<(Vec<Item>, i32, u8)> {
        let player_kill = credit.player_kill;
        if !self.should_drop_loot() {
            // Equipment is independent of the species table and custom death loot.
            let mut drops = Vec::new();
            if self.drop_chance(0).is_none()
                && self.plugin_equipment_slot(0).is_none()
                && let Some(item) = self.mouth.as_deref()
                && item.enchantment("vanishing_curse") == 0
                && (self.mouth_drop
                    || self.kind == Kind::Dolphin
                        && player_kill
                        && rng.next_float() < credit.equipment_chance())
            {
                drops.push(item.clone());
            }
            let equipped = self.drop_custom_equipment(rng, credit, blocked, &mut drops)?
                | self.drop_overrides(rng, credit, blocked, &mut drops);
            let xp = if player_kill {
                self.experience_reward(rng, 0)
            } else {
                0
            };
            return Ok((drops, xp, equipped));
        }

        let mut drops = match table {
            Some(items) => items,
            None => self.species_loot(rng, credit, true)?,
        };
        match self.kind {
            Kind::SulfurCube if self.drop_chance(6).is_none() => {
                drops.extend(self.mouth.as_deref().cloned())
            }
            Kind::Fox | Kind::Panda
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if let Some(item) = self.mouth.as_deref()
                    && (self.mouth_drop
                        || player_kill && rng.next_float() < credit.equipment_chance())
                {
                    drops.push(item.clone());
                }
            }
            Kind::Dolphin
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if let Some(item) = self.mouth.as_deref()
                    && item.enchantment("vanishing_curse") == 0
                    && (self.mouth_drop
                        || player_kill && rng.next_float() < credit.equipment_chance())
                {
                    drops.push(item.clone());
                }
            }
            Kind::Pillager
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if player_kill
                    && let Some(mut bow) = self.main_hand()
                    && rng.next_float() < credit.equipment_chance()
                {
                    let upper = rng.next_bounded(465 - 3);
                    bow.set_damage((465 - rng.next_bounded(1 + upper)) as u32)?;
                    drops.push(bow);
                }
            }
            Kind::Vindicator
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if player_kill
                    && rng.next_float() < credit.equipment_chance()
                    && let Some(mut axe) = self.main_hand()
                {
                    let upper = rng.next_bounded(250 - 3);
                    axe.set_damage((250 - rng.next_bounded(1 + upper)) as u32)?;
                    drops.push(axe);
                }
            }
            Kind::CopperGolem
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if let Some(item) = self.carried_item()
                    && item.enchantment("minecraft:vanishing_curse") == 0
                {
                    drops.push(item.clone());
                }
            }
            Kind::Piglin | Kind::PiglinBrute => {
                if let Some(state) = &self.nether {
                    drops.extend(state.inventory.iter().cloned());
                    if self.drop_chance(1).is_none() {
                        drops.extend(state.offhand.iter().cloned());
                    }
                }
            }
            Kind::Wolf if self.drop_chance(6).is_none() => {
                if let Some(item) = &self.wolf.armor {
                    drops.push(item.clone());
                }
            }
            Kind::WitherSkeleton
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                // Mob.dropCustomDeathLoot: standard equipment chance and
                // nested damage roll for a 131-durability stone sword.
                if player_kill && rng.next_float() < credit.equipment_chance() {
                    let mut sword = Kind::wither_sword();
                    let upper = rng.next_bounded(131 - 3);
                    sword.set_damage((131 - rng.next_bounded(1 + upper)) as u32)?;
                    drops.push(sword);
                }
            }
            Kind::Enderman => {
                // Enderman.dropCustomDeathLoot uses a silk-touch tool.
                // The supported holdable states each yield their own item.
                if let Some(block) = &self.carried_block {
                    drops.push(Item::new(&block.name().to_string_lossy(), 1)?);
                }
            }
            Kind::Witch
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if player_kill
                    && let Some(potion) = self.carried_item()
                    && rng.next_float() < credit.equipment_chance()
                {
                    drops.push(potion.clone());
                }
            }
            Kind::ZombifiedPiglin
                if self.drop_chance(0).is_none() && self.plugin_equipment_slot(0).is_none() =>
            {
                if player_kill
                    && rng.next_float() < credit.equipment_chance()
                    && let Some(mut item) = self.main_hand()
                {
                    let inner = rng.next_bounded(32 - 3);
                    item.set_damage((32 - rng.next_bounded(1 + inner)) as u32)?;
                    drops.push(item);
                }
            }
            Kind::Drowned => {
                if self.drop_chance(1).is_none()
                    && self.gear.shell
                    && self.plugin_equipment_slot(1).is_none()
                {
                    drops.push(Item::new("minecraft:nautilus_shell", 1)?);
                }
            }
            _ => {}
        }
        if self.kind.horse_family() || self.kind.nautilus() || self.kind == Kind::HappyGhast {
            if self.drop_chance(6).is_none()
                && let Some(armor) = &self.horse.armor
                && (self.kind != Kind::HappyGhast
                    || self.horse.armor_drop
                    || player_kill && rng.next_float() < credit.equipment_chance())
                && armor.enchantment("vanishing_curse") == 0
            {
                drops.push(armor.clone());
            }
        }
        if self.drop_chance(7).is_none()
            && let Some(item) = &self.saddle
        {
            drops.push(item.clone());
        }
        if self.drop_chance(5).is_none()
            && self.captain()
            && self.plugin_equipment_slot(5).is_none()
        {
            drops.push(Item::ominous_banner());
        }
        let mut equipped = self.drop_custom_equipment(rng, credit, blocked, &mut drops)?
            | self.drop_overrides(rng, credit, blocked, &mut drops);
        if !player_kill {
            return Ok((drops, 0, equipped));
        }
        if let Some(hands) = &self.protectors {
            for (slot, item) in hands.iter().enumerate() {
                let Some(item) = item.as_ref().filter(|_| {
                    blocked & (1 << slot) == 0
                        && self.drop_chance(slot).is_none()
                        && self.plugin_equipment_slot(slot).is_none()
                }) else {
                    continue;
                };
                if item.enchantment("minecraft:vanishing_curse") == 0
                    && rng.next_float() < credit.equipment_chance()
                {
                    drops.push(item.clone());
                    equipped |= 1 << slot;
                }
            }
        }
        let equipment =
            if self.kind.rolls_gear() || matches!(self.kind, Kind::Piglin | Kind::PiglinBrute) {
                self.gear_loot(rng, credit, &mut drops)?
            } else {
                0
            };
        Ok((drops, self.experience_reward(rng, equipment), equipped))
    }

    // SculkCatalystListener invokes getExperienceReward independently of the
    // player kill timer and mob_drops. Do not generate a second set of loot.
    pub(crate) fn catalyst_reward(&self, rng: &mut impl RandomSource) -> i32 {
        if !self.should_drop_experience() {
            return 0;
        }
        let equipment =
            if self.kind.rolls_gear() || matches!(self.kind, Kind::Piglin | Kind::PiglinBrute) {
                self.gear_experience(rng)
            } else {
                0
            };
        self.experience_reward(rng, equipment)
    }

    fn experience_reward(&self, rng: &mut impl RandomSource, equipment: i32) -> i32 {
        if !self.should_drop_experience() {
            return 0;
        }
        // Animal.getBaseExperienceReward and Monster's unequipped reward.
        let xp = match self.kind {
            Kind::Phantom(_) => 5,
            Kind::Piglin => 5 + equipment,
            Kind::PiglinBrute => 20 + equipment,
            Kind::Hoglin if self.baby() => 3,
            Kind::Hoglin | Kind::Zoglin => 5,
            Kind::Villager
            | Kind::WanderingTrader
            | Kind::IronGolem
            | Kind::SnowGolem
            | Kind::CopperGolem
            | Kind::Allay
            | Kind::Tadpole
            | Kind::Bat
            | Kind::Mannequin => 0,
            Kind::Cod
            | Kind::Salmon
            | Kind::TropicalFish
            | Kind::Pufferfish
            | Kind::Squid
            | Kind::GlowSquid
            | Kind::Axolotl
            | Kind::Dolphin
            | Kind::Turtle
            | Kind::Nautilus
            | Kind::ZombieNautilus => 1 + rng.next_bounded(3),
            _ if self.kind.rolls_gear() => 5 + equipment,
            Kind::Witch if self.carried_item().is_some() => 6 + rng.next_bounded(3),
            Kind::Zombie
            | Kind::ZombieVillager
            | Kind::Drowned
            | Kind::Husk
            | Kind::Witch
            | Kind::Creeper
            | Kind::Spider
            | Kind::CaveSpider
            | Kind::Skeleton
            | Kind::Stray
            | Kind::Bogged
            | Kind::Parched
            | Kind::Shulker
            | Kind::Enderman
            | Kind::Silverfish
            | Kind::Giant => 5,
            Kind::Illusioner if self.armed_archer() => 6 + rng.next_bounded(3),
            Kind::Illusioner => 5,
            Kind::Guardian | Kind::ElderGuardian | Kind::Blaze | Kind::Breeze | Kind::Evoker => 10,
            Kind::Pillager if self.main_hand().is_none() => 5,
            Kind::Pillager | Kind::ZombifiedPiglin | Kind::WitherSkeleton | Kind::Vindicator => {
                5 + 1 + rng.next_bounded(3)
            } // equipped main hand
            Kind::Chicken if self.chicken_jockey => 10,
            Kind::Ravager => 20,
            Kind::Warden | Kind::Ghast => 5,
            Kind::Creaking => 0,
            Kind::Wither => 50,
            Kind::Endermite => 3,
            Kind::Vex => 3 + 1 + rng.next_bounded(3),
            Kind::Slime(size) | Kind::MagmaCube(size) => i32::from(size),
            Kind::SulfurCube => 1 + rng.next_bounded(2),
            Kind::Horse
            | Kind::ZombieHorse
            | Kind::SkeletonHorse
            | Kind::Parrot
            | Kind::Rabbit
            | Kind::Fox
            | Kind::Panda
            | Kind::PolarBear
            | Kind::Ocelot
            | Kind::Armadillo
            | Kind::Goat
            | Kind::Camel
            | Kind::CamelHusk
            | Kind::HappyGhast
            | Kind::TraderLlama
            | Kind::Llama
            | Kind::Mule
            | Kind::Donkey
            | Kind::Cow
            | Kind::Mooshroom
            | Kind::Sniffer
            | Kind::Pig
            | Kind::Sheep
            | Kind::Chicken
            | Kind::Cat
            | Kind::Frog
            | Kind::Bee
            | Kind::Wolf
            | Kind::Strider => 1 + rng.next_bounded(3),
        };
        // Zombie.getBaseExperienceReward scales only the base reward:
        // floor(5 * 2.5) = 12, then Mob adds the ordinary equipment bonus.
        if self.baby_zombie { xp + 7 } else { xp }
    }
}

#[test]
fn credited_species_drops_use_only_the_current_main_hand() -> io::Result<()> {
    let registry = crate::registry::terrain_registry(&[]);
    let mut pig = Mob::new(1, Kind::Pig, Default::default(), false)?;
    assert!(pig.hurt(&registry, 20., [0.; 2], Some(2)));
    assert_eq!(pig.health, 0.);
    pig.credit_player_hit([1; 16]);
    let mut player = LootPlayer {
        id: 2,
        pos: [0.; 3],
        luck: 0.,
        equipment: Default::default(),
    };
    let mut sword = Item::new("minecraft:diamond_sword", 1)?;
    sword.set_exact_levels(
        "minecraft:enchantments",
        [("minecraft:looting", crate::nbt::Tag::Int(3))]
            .into_iter()
            .collect(),
    );
    player.equipment[0] = Some(sword);
    let tables = crate::loot::LootTables::default();
    let roll = |player: &LootPlayer, seed| -> io::Result<u8> {
        let (items, _) = crate::loot::LootTables::mob_drops(
            Some(&tables),
            &registry,
            &pig,
            Some(player),
            None,
            &mut XoroshiroRandomSource::new(seed),
        )?;
        assert_eq!(items[0].id, "minecraft:porkchop");
        Ok(items[0].count)
    };
    let mut max_bonus = 0;
    for seed in 0..32 {
        let boosted = roll(&player, seed)?;
        player.equipment.swap(0, 1);
        let plain = roll(&player, seed)?;
        player.equipment.swap(0, 1);
        assert!((1..=3).contains(&plain));
        assert!(boosted >= plain && boosted <= plain + 3);
        max_bonus = max_bonus.max(boosted - plain);
    }
    assert_eq!(max_bonus, 3);
    Ok(())
}

#[test]
fn juvenile_water_mobs_skip_death_tables_and_experience_until_adulthood() -> io::Result<()> {
    let mut rng = XoroshiroRandomSource::new(73);
    let credit = LootCredit { player_kill: true, ..Default::default() };
    for kind in [Kind::Squid, Kind::GlowSquid, Kind::Dolphin] {
        let mut mob = Mob::new(1, kind, Default::default(), false)?;
        mob.age = -1;
        let replacement = || Item::new("minecraft:diamond", 1).map(|item| vec![item]);
        for table in [None, Some(replacement()?)] {
            let (items, xp) = mob.death_drops(&mut rng, credit, table)?;
            assert!(items.is_empty());
            assert_eq!(xp, 0);
        }
        assert_eq!(mob.catalyst_reward(&mut rng), 0);
        mob.age = 0;
        let (items, xp) = mob.death_drops(&mut rng, credit, Some(replacement()?))?;
        assert_eq!(items[0].id, "minecraft:diamond");
        assert!((1..=3).contains(&xp));
    }
    let mut zombie = Mob::new(2, Kind::Zombie, Default::default(), false)?;
    zombie.baby_zombie = true;
    assert!(zombie.should_drop_loot() && zombie.should_drop_experience());
    let mut hoglin = Mob::new(3, Kind::Hoglin, Default::default(), false)?;
    hoglin.age = -1;
    assert!(!hoglin.should_drop_loot() && hoglin.should_drop_experience());
    assert_eq!(hoglin.death_drops(&mut rng, credit, None)?.1, 3);
    Ok(())
}
