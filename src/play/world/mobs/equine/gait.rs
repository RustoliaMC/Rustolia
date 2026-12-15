//! RandomStandGoal and the distance gate in Entity.applyMovementEmissionAndPlaySound.
use super::*;
use crate::play::world::farming::trample;

impl Simulation {
    pub(super) fn random_stand(&self, mob: &mut Mob) {
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return;
        }
        mob.horse.next_stand += 1;
        if mob.horse.next_stand <= 0 {
            return;
        }
        let mut random = mob.brain.rng();
        if random.next_bounded(1000) < mob.horse.next_stand {
            mob.horse.next_stand = -400;
            if !mob.horse.standing && !mob.horse.eating && random.next_bounded(10) == 0 {
                mob.horse.rear();
                let name = if mob.kind == Kind::Horse && mob.baby() {
                    "baby_horse"
                } else {
                    mob.kind.id().trim_start_matches("minecraft:")
                };
                self.play_sound(
                    &format!("minecraft:entity.{name}.ambient"),
                    6,
                    mob.pose.pos,
                    1.,
                    1.,
                );
            }
        }
        mob.brain.random = random.state().seed;
    }

    pub(in crate::play::world::mobs) fn horse_steps(
        &self,
        mob: &mut Mob,
        from: &Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) {
        let pos = mob.pose.pos;
        let [dx, dy, dz] = std::array::from_fn(|i| pos[i] - from.pose.pos[i]);
        mob.horse.move_dist += (dx.hypot(dz) * f64::from(0.6f32)) as f32;
        if mob.kind == Kind::SkeletonHorse && mob.immersion(&self.registry, block)[0] > 0. {
            mob.horse.move_dist += (dy.abs() * f64::from(0.6f32)) as f32;
            if mob.horse.move_dist <= mob.horse.next_step || mob.silent {
                return;
            }
            mob.horse.next_step = mob.horse.move_dist.floor() + 1.;
            let cue = if !mob.pose.grounded {
                "minecraft:entity.skeleton_horse.swim"
            } else if mob.passenger().is_none() && mob.mob_passenger().is_none() {
                "minecraft:entity.skeleton_horse.step_water"
            } else {
                mob.horse.gallop += 1;
                match mob.horse.gallop {
                    1..=5 => "minecraft:entity.skeleton_horse.step_water",
                    6 | 9 => {
                        mob.horse.gallop = 6;
                        "minecraft:entity.skeleton_horse.gallop_water"
                    }
                    _ => "minecraft:entity.skeleton_horse.swim",
                }
            };
            self.play_sound(cue, 6, pos, if mob.pose.grounded { 0.3 } else { 0.1 }, 1.);
            return;
        }
        if !mob.pose.grounded {
            return;
        }
        let landing = mob.fall_distance + f64::from((-dy).max(0.) as f32) > 1.;
        if !landing && mob.horse.move_dist <= mob.horse.next_step {
            return;
        }
        let Some([x, y, z]) =
            trample::support(&self.registry, mob.body(pos), pos, from.pose.pos, block)
        else {
            return;
        };
        let Some(id) = block(x, y, z) else { return };
        let Some(state) = self.registry.block_state(id) else {
            return;
        };
        if landing && mob.immersion(&self.registry, block)[0] <= 0. {
            let sound = if mob.baby() {
                "minecraft:entity.baby_horse.land"
            } else {
                "minecraft:entity.horse.land"
            };
            self.play_sound(sound, 6, pos, 0.4, 1.);
        }
        if mob.horse.move_dist <= mob.horse.next_step {
            return;
        }
        mob.horse.next_step = mob.horse.move_dist.floor() + 1.;
        let name = state.name.trim_start_matches("minecraft:");
        if mob.kind.llama() {
            self.play_sound("minecraft:entity.llama.step", 6, pos, 0.15, 1.);
            return;
        }
        if mob.kind.camel() {
            let sand = matches!(name, "sand" | "red_sand" | "suspicious_sand")
                || name.ends_with("_concrete_powder");
            let cue = if mob.kind == Kind::CamelHusk {
                if sand {
                    "minecraft:entity.camel_husk.step_sand"
                } else {
                    "minecraft:entity.camel_husk.step"
                }
            } else if sand {
                "minecraft:entity.camel.step_sand"
            } else {
                "minecraft:entity.camel.step"
            };
            if !mob.silent {
                self.play_sound(
                    cue,
                    6,
                    pos,
                    if mob.kind == Kind::CamelHusk { 0.4 } else { 1. },
                    1.,
                );
            }
            return;
        }
        let snow = block(x, y + 1, z)
            .and_then(|id| self.registry.block_state(id))
            .is_some_and(|s| s.name == "minecraft:snow");
        let (wood, volume, pitch) = if snow {
            (false, 1., 1.)
        } else {
            material(name)
        };
        let sound = if mob.kind == Kind::Horse && mob.passenger().is_some() {
            // Only Horse can gallop. First five steps use the wood cue,
            // then every third step emits a gallop, starting at step six.
            mob.horse.gallop += 1;
            match mob.horse.gallop {
                1..=5 => "minecraft:entity.horse.step_wood",
                6 | 9 => {
                    mob.horse.gallop = 6;
                    "minecraft:entity.horse.gallop"
                }
                _ => return,
            }
        } else if wood {
            "minecraft:entity.horse.step_wood"
        } else if mob.baby() {
            "minecraft:entity.baby_horse.step"
        } else {
            "minecraft:entity.horse.step"
        };
        self.play_sound(sound, 6, pos, volume * 0.15, pitch);
        if sound == "minecraft:entity.horse.gallop" {
            let mut random = mob.brain.rng();
            if random.next_bounded(10) == 0 {
                self.play_sound(
                    "minecraft:entity.horse.breathe",
                    6,
                    pos,
                    volume * 0.6,
                    pitch,
                );
            }
            mob.brain.random = random.state().seed;
        }
    }
}

// The registry does not carry SoundType. Most surfaces share volume
// and pitch, and AbstractHorse groups all five wood sound sets together.
fn material(name: &str) -> (bool, f32, f32) {
    match name {
        "anvil" | "chipped_anvil" | "damaged_anvil" | "bell" => return (false, 0.3, 1.),
        "gold_block" | "diamond_block" | "emerald_block" | "redstone_block" | "hopper"
        | "turtle_egg" | "sniffer_egg" | "rail" | "powered_rail" | "detector_rail"
        | "activator_rail" => return (false, 1., 1.5),
        "note_block"
        | "bookshelf"
        | "chest"
        | "trapped_chest"
        | "crafting_table"
        | "jukebox"
        | "carved_pumpkin"
        | "jack_o_lantern"
        | "brown_mushroom_block"
        | "red_mushroom_block"
        | "mushroom_stem"
        | "pumpkin"
        | "melon"
        | "cocoa"
        | "daylight_detector"
        | "end_rod"
        | "chorus_plant"
        | "chorus_flower"
        | "loom"
        | "barrel"
        | "cartography_table"
        | "fletching_table"
        | "lectern"
        | "smithing_table"
        | "campfire"
        | "soul_campfire"
        | "composter"
        | "bee_nest"
        | "beehive"
        | "bamboo_block"
        | "stripped_bamboo_block" => return (true, 1., 1.),
        _ => {}
    }
    let plank = name.strip_prefix("stripped_").unwrap_or(name);
    let wood = [
        "oak", "dark_oak", "pale_oak", "acacia", "spruce", "birch", "jungle", "poplar", "mangrove",
        "cherry", "bamboo", "crimson", "warped",
    ]
    .iter()
    .any(|wood| {
        plank.strip_prefix(*wood).is_some_and(|end| {
            matches!(
                end,
                "_log"
                    | "_wood"
                    | "_stem"
                    | "_hyphae"
                    | "_planks"
                    | "_slab"
                    | "_stairs"
                    | "_door"
                    | "_trapdoor"
                    | "_fence"
                    | "_fence_gate"
                    | "_mosaic"
                    | "_mosaic_stairs"
                    | "_mosaic_slab"
            )
        })
    });
    (wood, 1., 1.)
}
