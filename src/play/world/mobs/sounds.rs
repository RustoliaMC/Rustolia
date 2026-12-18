use super::{Kind, Mob, Simulation};
use crate::play::world::reward_random;
use crate::protocol::{Packet, sound};
use crate::random::RandomSource;
use std::io;

const HOSTILE: u8 = 5;
const NEUTRAL: u8 = 6;

fn reset_ambient(mob: &mut Mob) {
    mob.brain.ambient_ticks =
        if mob.kind.hostile() || matches!(mob.kind, Kind::Villager | Kind::WanderingTrader) {
            -80
        } else if mob.kind == Kind::HappyGhast && mob.passenger().is_some() {
            -720
        } else if mob.kind == Kind::Ocelot {
            -900
        } else if mob.kind == Kind::Turtle {
            -200
        } else if mob.kind.horse_family() {
            -400
        } else {
            -120
        };
}

impl Simulation {
    pub(in crate::play) fn raid_horn(&self, raid: i32, spawn: [i32; 3], seed: i64) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let Some(sound) = self
            .registry
            .id("minecraft:sound_event", "minecraft:event.raid.horn")
        else {
            return;
        };
        let category = if self.reload.get(self.mc245394, |s| s.mc245394) {
            HOSTILE
        } else {
            NEUTRAL
        };
        self.players
            .raid_horn(&owner, raid, spawn, seed, sound, category);
    }

    /// EntityType.create snaps the head and body to a wrapped random yaw.
    /// EntityType.spawn plays the ambient sound only on successful admission.
    pub(super) fn egg_spawn(&self, mob: &mut Mob) -> io::Result<()> {
        let angle = reward_random()?.next_float() * 360.;
        let yaw = if angle >= 180. { angle - 360. } else { angle };
        mob.pose.rotation = [yaw, 0.];
        mob.brain.head_yaw = yaw;
        mob.brain.last_head_yaw = yaw;
        mob.brain.body_yaw = yaw;
        Ok(())
    }

    /// Mob.baseTick compares with the old counter, drawing even during the
    /// quiet interval. The first check after spawn starts at zero.
    pub(super) fn ambient(&self, mob: &mut Mob) {
        if mob.health <= 0. {
            return;
        }
        let mut random = mob.brain.rng();
        let play = random.next_bounded(1000) < mob.brain.ambient_ticks;
        mob.brain.random = random.state().seed;
        if play {
            reset_ambient(mob);
            self.play_ambient(mob);
        } else {
            mob.brain.ambient_ticks += 1;
        }
    }

    pub(super) fn play_ambient(&self, mob: &mut Mob) {
        if mob.in_shell() {
            return;
        }
        if mob.silent {
            return;
        }
        if mob.kind == Kind::Parrot {
            let mut random = mob.brain.rng();
            self.parrot_ambient(mob.pose.pos, NEUTRAL, &mut random);
            mob.brain.random = random.state().seed;
            return;
        }
        if mob.kind == Kind::Bat && mob.bat_flags & 1 != 0 {
            let mut random = mob.brain.rng();
            let quiet = random.next_bounded(4) != 0;
            mob.brain.random = random.state().seed;
            if quiet {
                return;
            }
        }
        if matches!(
            mob.kind,
            Kind::Bee
                | Kind::IronGolem
                | Kind::CopperGolem
                | Kind::Breeze
                | Kind::Pufferfish
                | Kind::Tadpole
                | Kind::SulfurCube
        ) || mob.kind == Kind::Creaking && mob.brain.creaking.active
            || mob.kind == Kind::Villager && mob.villager.ai.sleeping.is_some()
            || mob.kind.cube_size().is_some()
            || (mob.kind == Kind::Shulker && mob.brain.peek == 0)
            || (mob.kind == Kind::Strider && (mob.brain.panic > 0 || mob.brain.tempted.is_some()))
        {
            return;
        }
        let cue = if mob.kind.nether() && mob.brain.prey.is_some() {
            "angry"
        } else if mob.kind == Kind::Piglin && mob.nether.as_ref().is_some_and(|n| n.dancing > 0) {
            "celebrate"
        } else if matches!(mob.kind, Kind::Piglin | Kind::Hoglin)
            && mob.nether.as_ref().is_some_and(|n| n.flee.is_some())
        {
            "retreat"
        } else if mob.kind == Kind::Turtle {
            if mob.fish.in_water || !mob.pose.grounded || mob.baby() {
                return;
            }
            "ambient_land"
        } else if let Some(warden) = &mob.warden {
            // Pose.ROARING, EMERGING and DIGGING suppress ambient sounds.
            if matches!(warden.pose, 11 | 13 | 14) {
                return;
            }
            match warden.anger {
                80.. => "angry",
                40.. => "agitated",
                _ => "ambient",
            }
        } else if matches!(mob.kind, Kind::Villager | Kind::WanderingTrader)
            && mob.villager.trades.customer().is_some()
        {
            "trade"
        } else if mob.kind == Kind::Wolf {
            if mob.wolf.anger_end > 0 {
                "growl"
            } else {
                let mut rng = mob.brain.rng();
                let vocal = rng.next_bounded(3) == 0;
                mob.brain.random = rng.state().seed;
                if !vocal {
                    "ambient"
                } else if mob.wolf.owner.is_some() && mob.health < 20. {
                    "whine"
                } else {
                    "pant"
                }
            }
        } else if let Some(panda) = &mob.panda {
            match panda.variant() {
                2 => "worried_ambient",
                6 => "aggressive_ambient",
                _ => "ambient",
            }
        } else if mob.fox.as_ref().is_some_and(|f| f.sleeping()) {
            "sleep"
        } else if mob.kind == Kind::PolarBear && mob.baby() {
            "ambient_baby"
        } else if mob.kind == Kind::Cat {
            if mob.wolf.owner.is_none() {
                "stray_ambient"
            } else if mob.in_love > 0 {
                "purr"
            } else {
                let mut rng = mob.brain.rng();
                let trill = rng.next_bounded(4) == 0;
                mob.brain.random = rng.state().seed;
                if trill { "purreow" } else { "ambient" }
            }
        } else if mob.kind == Kind::Enderman && mob.brain.prey.is_some() {
            "scream"
        } else if mob.kind == Kind::Dolphin && mob.fish.in_water
            || mob.kind == Kind::SkeletonHorse && mob.brain.eyes_in_water
        {
            "ambient_water"
        } else if mob.kind == Kind::Axolotl {
            if mob.fish.in_water {
                "idle_water"
            } else {
                "idle_air"
            }
        } else {
            "ambient"
        };
        self.voice(mob, cue);
    }

    /// Called once per full hit. A fatal hit replaces the ordinary hurt cue.
    pub(super) fn hit_sound(&self, mob: &mut Mob) {
        self.mob_event(mob, "minecraft:entity_damage");
        if std::mem::take(&mut mob.brain.revived_hit) {
            return;
        }
        if mob.health <= 0. {
            self.mob_event(mob, "minecraft:entity_die");
        }
        if mob.health > 0. {
            reset_ambient(mob);
            if mob.kind == Kind::Wolf && mob.wolf.absorbed && mob.wolf.armor_cracked {
                self.play_sound(
                    "minecraft:item.wolf_armor.crack",
                    NEUTRAL,
                    mob.pose.pos,
                    1.,
                    1.,
                );
            }
            let cue = if mob.in_shell() {
                "hurt_reduced"
            } else if mob.kind == Kind::Turtle && mob.baby() {
                "hurt_baby"
            } else if mob.kind == Kind::Shulker && mob.brain.peek == 0 {
                "hurt_closed"
            } else {
                "hurt"
            };
            self.voice(mob, cue);
        } else {
            let cue = if mob.kind == Kind::Turtle && mob.baby() {
                "death_baby"
            } else {
                "death"
            };
            self.voice(mob, cue);
        }
        if mob.squid.as_ref().is_some_and(|s| s.attacker.is_some()) {
            self.squirt(mob);
        }
    }

    pub(super) fn voice(&self, mob: &mut Mob, cue: &str) {
        if mob.silent {
            return;
        }
        let hostile = mob.kind.hostile() || mob.kind == Kind::Shulker;
        let mut random = mob.brain.rng();
        // Strider.mobInteract uses pitch 1 even when feeding a baby.
        let baby_pitch = mob.baby() && !(mob.kind == Kind::Strider && cue == "eat");
        let mut pitch =
            (random.next_float() - random.next_float()) * 0.2 + if baby_pitch { 1.5 } else { 1. };
        mob.brain.random = random.state().seed;
        let kind = match mob.kind {
            Kind::CopperGolem => match mob.copper.as_ref().map(|g| g.weather) {
                Some(3) => "copper_golem_oxidized",
                Some(2) => "copper_golem_weathered",
                _ => "copper_golem",
            },
            Kind::Goat if cue != "step" && mob.goat.as_ref().is_some_and(|g| g.screaming) => {
                "goat.screaming"
            }
            Kind::Pufferfish => "puffer_fish",
            Kind::Mooshroom => "cow",
            Kind::SulfurCube if mob.sulfur_cube.is_some_and(|cube| cube.size == 1) => {
                "small_sulfur_cube"
            }
            Kind::Wolf if mob.baby() => "baby_wolf",
            Kind::Cat if mob.baby() => "baby_cat",
            Kind::Nautilus if mob.baby() => "baby_nautilus",
            Kind::Cat if mob.cat.sound == "minecraft:royal" => "cat_royal",
            Kind::Chicken if mob.baby() => "baby_chicken",
            Kind::Pig if mob.baby() => "baby_pig",
            Kind::HappyGhast if mob.baby() => "ghastling",
            Kind::TraderLlama => "llama",
            Kind::CaveSpider => "spider",
            Kind::Horse if mob.baby() => "baby_horse",
            _ => mob.kind.id().trim_start_matches("minecraft:"),
        };
        let key = if mob.kind == Kind::Sniffer && cue == "ambient" {
            "minecraft:entity.sniffer.idle".to_owned()
        } else if mob.kind == Kind::Allay && cue == "ambient" {
            if mob.allay.held.is_some() {
                "minecraft:entity.allay.ambient_with_item".to_owned()
            } else {
                "minecraft:entity.allay.ambient_without_item".to_owned()
            }
        } else if mob.kind == Kind::Drowned
            && mob.brain.drowned.water
            && matches!(cue, "ambient" | "hurt" | "death")
        {
            format!("minecraft:entity.{kind}.{cue}_water")
        } else if (mob.kind.nautilus() && !mob.brain.eyes_in_water
            || mob.kind.guardian() && !mob.brain.guardian.water)
            && matches!(cue, "ambient" | "hurt" | "death")
        {
            format!("minecraft:entity.{kind}.{cue}_land")
        } else if mob.kind == Kind::Wolf
            && mob.wolf.absorbed
            && mob.wolf.armor.is_some()
            && cue == "hurt"
        {
            "minecraft:item.wolf_armor.damage".to_owned()
        } else if mob.kind == Kind::Wolf
            && !mob.baby()
            && mob.wolf.sound != "minecraft:classic"
            && cue != "step"
        {
            format!(
                "minecraft:entity.wolf_{}.{cue}",
                mob.wolf.sound.trim_start_matches("minecraft:")
            )
        } else if mob.kind == Kind::Slime(1) || (mob.kind == Kind::MagmaCube(1) && cue != "jump") {
            format!("minecraft:entity.{kind}.{cue}_small")
        } else {
            format!("minecraft:entity.{kind}.{cue}")
        };
        let category = if hostile { HOSTILE } else { NEUTRAL };
        let volume = match mob.kind {
            Kind::Bat => {
                pitch *= 0.95;
                0.1
            }
            Kind::Warden if cue == "attack_impact" => 10.,
            Kind::Warden => 4.,
            Kind::Ghast => 5.,
            Kind::HappyGhast => {
                pitch = 1.;
                if mob.baby() { 1. } else { 4. }
            }
            Kind::ZombifiedPiglin if cue == "angry" => {
                pitch *= 1.8;
                2.
            }
            Kind::Bee
            | Kind::Wolf
            | Kind::Cow
            | Kind::Mooshroom
            | Kind::Squid
            | Kind::GlowSquid => 0.4,
            kind if kind.horse_family() => 0.8,
            Kind::Slime(size) | Kind::MagmaCube(size) => 0.4 * f32::from(size),
            _ => 1.,
        };
        let pitch = match (mob.kind.cube_size(), cue) {
            (Some(1), "jump") => pitch * 1.4,
            (Some(_), "jump") => pitch * 0.8,
            (Some(_), "squish") => pitch / 0.8,
            _ => pitch,
        };
        self.play_sound(&key, category, mob.pose.pos, volume, pitch);
    }

    pub(super) fn infested_sound(&self, pos: [f64; 3]) {
        // InfestedMobEffect calls Entity.playSound rather than a hurt reaction.
        self.play_sound("minecraft:entity.silverfish.hurt", HOSTILE, pos, 1., 1.);
    }

    pub(super) fn saddle_sound(&self, mob: &mut Mob, equip: bool) {
        if mob.silent {
            return;
        }
        if !equip {
            self.play_sound(
                "minecraft:item.saddle.unequip",
                NEUTRAL,
                mob.pose.pos,
                1.,
                1.,
            );
        } else if mob.ticks > 0 {
            let key = if mob.kind == Kind::Pig {
                "minecraft:entity.pig.saddle"
            } else {
                "minecraft:entity.strider.saddle"
            };
            let mut rng = mob.brain.rng();
            let seed = rng.next_long();
            mob.brain.random = rng.state().seed;
            self.sound_at(key, NEUTRAL, mob.pose.pos, 1., 1., seed);
        }
    }

    pub(in crate::play::world) fn play_sound(
        &self,
        key: &str,
        category: u8,
        origin: [f64; 3],
        volume: f32,
        pitch: f32,
    ) {
        // Level.playSound draws the sound sample seed independently of the mob.
        let seed = self.sound_seed.lock().unwrap().next_long();
        self.sound_at(key, category, origin, volume, pitch, seed);
    }

    pub(super) fn sound_at(
        &self,
        key: &str,
        category: u8,
        origin: [f64; 3],
        volume: f32,
        pitch: f32,
        seed: i64,
    ) {
        let Some(id) = self.registry.id("minecraft:sound_event", key) else {
            return;
        };
        let packet = Packet {
            id: sound::SOUND,
            payload: sound::packet(id, category, origin, volume, pitch, seed),
        };
        self.players
            .broadcast(origin, f64::from(volume.max(1.)) * 16., packet);
    }
}
