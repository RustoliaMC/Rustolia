//! Equines normally use AbstractHorse.fedFood, bypassing Animal's
//! proportional growth. Love and health callbacks act independently.
use super::*;

impl Simulation {
    pub(in crate::play::world::mobs) fn horse_tick(&self, chunks: &Chunks, mob: &mut Mob) {
        if !mob.kind.horse_family() || mob.health <= 0. {
            return;
        }
        let mut rng = mob.brain.rng();
        let regen = rng.next_bounded(900) == 0;
        if !mob.kind.llama()
            && !mob.horse.eating
            && mob.passenger().is_none()
            && rng.next_bounded(300) == 0
        {
            let [x, y, z] = mob.pose.pos.map(|d| d.floor() as i32);
            if let Some(cell) = chunks.get(&mob.pose.chunk())
                && cell
                    .chunk
                    .read()
                    .unwrap()
                    .block(x, y - 1, z)
                    .is_some_and(|s| s.name().to_string_lossy() == "minecraft:grass_block")
            {
                mob.horse.eating = true;
            }
        }
        if mob.horse.eating {
            mob.horse.eat_ticks = mob.horse.eat_ticks.saturating_add(1);
            if mob.horse.eat_ticks > 50 {
                mob.horse.eat_ticks = 0;
                mob.horse.eating = false;
            }
        }
        mob.brain.random = rng.state().seed;
        if regen {
            self.regain(chunks, mob, 1., "REGEN");
        }
        if mob.horse.mouth_ticks > 0 {
            mob.horse.mouth_ticks -= 1;
            if mob.horse.mouth_ticks == 0 {
                mob.horse.mouth = false;
            }
        }
    }

    pub(super) fn feed_horse(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
        food: &str,
        hook: Option<love::Hook>,
        actor: [u8; 16],
    ) -> bool {
        let Some((heal, seconds, temper)) = mob.kind.horse_food(food) else {
            return false;
        };
        let mut used = false;
        let camel = mob.kind.camel();
        let breed = if mob.kind == Kind::CamelHusk {
            false
        } else if camel {
            true
        } else if mob.kind.llama() {
            food == "minecraft:hay_block"
        } else {
            Kind::horse_tempt(food)
        };
        if camel && mob.health < mob.max_health() {
            self.regain(chunks, mob, heal, "EATING");
            used = true;
        }
        if breed && mob.horse.tamed && mob.age == 0 && mob.in_love <= 0 {
            // EntityEnterLoveModeEvent cancellation suppresses love but
            // still counts as an eaten treat.
            if !love::feed(hook, chunks, mob, actor) {
                return false;
            }
            used = true;
        }
        if !camel && mob.health < mob.max_health() {
            self.regain(chunks, mob, heal, "EATING");
            used = true;
        }
        let mut rng = mob.brain.rng();
        if mob.baby() && seconds > 0 && !mob.age_locked {
            // getRandomX/Y/Z are evaluated even though ServerLevel's
            // single-client addParticle has no server broadcast.
            for _ in 0..3 {
                rng.next_double();
            }
            mob.age_up(seconds, false);
            used = true;
        }
        let horse = &mut mob.horse;
        if temper > 0 && (used || !horse.tamed) && horse.temper < horse.max_domestication {
            horse.temper = horse
                .temper
                .saturating_add(temper)
                .min(horse.max_domestication);
            used = true;
        }
        if !used {
            return false;
        }
        if !mob.kind.llama() && !camel {
            horse.mouth = true;
            horse.mouth_ticks = 30;
        }
        let cue = match mob.kind {
            Kind::ZombieHorse => "minecraft:entity.zombie_horse.eat",
            Kind::SkeletonHorse => {
                mob.brain.random = rng.state().seed;
                return true;
            }
            Kind::TraderLlama | Kind::Llama => "minecraft:entity.llama.eat",
            Kind::Camel => "minecraft:entity.camel.eat",
            Kind::CamelHusk => "minecraft:entity.camel_husk.eat",
            Kind::Horse if mob.baby() => "minecraft:entity.baby_horse.eat",
            Kind::Horse => "minecraft:entity.horse.eat",
            Kind::Donkey => "minecraft:entity.donkey.eat",
            Kind::Mule => "minecraft:entity.mule.eat",
            _ => unreachable!(),
        };
        if camel {
            self.mob_event(mob, "minecraft:eat");
            if mob.silent {
                mob.brain.random = rng.state().seed;
                return true;
            }
        }
        let pitch = 1. + (rng.next_float() - rng.next_float()) * 0.2;
        mob.brain.random = rng.state().seed;
        self.play_sound(cue, 6, mob.pose.pos, 1., pitch);
        true
    }
}
