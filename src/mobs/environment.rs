//! Base-tick exposure, landing and inside-block effects for mobs.
use super::riding::Landing;
use super::{Kind, Mob};
#[cfg(test)]
use crate::auxiliary::EntityPose;
use crate::drops::motion::Blocks;
use crate::effects::Kind as Buff;
use crate::fluids::containers::cauldron_contact;
use crate::fluids::{FluidKind, Fluids};
use crate::player_data::Exposure;
use crate::properties::Difficulty;
use crate::random::RandomSource;
use crate::registry::{BlockState, CollisionBox, RegistrySnapshot};
use std::io;

type View<'a> = Blocks<'a, &'a dyn Fn(i32, i32, i32) -> Option<u32>>;

// Timelines.DAY sets SKY_LIGHT_LEVEL via a cyclic multiplier. Weather
// blends this value toward four before Level.updateSkyBrightness truncates.
pub(crate) fn sky_darkening(time: i32, rain: f32, thunder: f32) -> u8 {
    let lerp = |alpha: f32, from: f32, to: f32| from + alpha * (to - from);
    const NIGHT: f32 = 4. / 15.;
    let factor = match time {
        133..=11867 => 1.,
        11868..=13669 => lerp((time - 11867) as f32 / 1803., 1., NIGHT),
        13670..=22330 => NIGHT,
        _ => lerp((time - 22330).rem_euclid(24000) as f32 / 1803., NIGHT, 1.),
    };
    let mut level = 15. * factor;
    let storm = thunder * rain;
    for (weight, alpha) in [(rain - storm, 0.3125), (storm, 0.52734375)] {
        if weight > 0. {
            level = lerp(weight, level, lerp(alpha, level, 4.));
        }
    }
    (15. - level) as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BeforeExtinguish {
    Powder,
    Cauldron,
    Column(crate::drops::contact::Column),
}

#[derive(Clone, Default)]
struct Contact {
    water: bool,
    lava: bool,
    lava_cauldron: bool,
    before_extinguish: Vec<([i32; 3], BeforeExtinguish)>,
    submerged: bool,
    bubble: bool,
    columns: Vec<crate::drops::contact::Column>,
    suffocating: bool,
    reset_fall: bool,
    honey_slide: Option<[f64; 3]>,
    powder: bool,
    powder_feet: bool,
    fire: u8,
    burn_contact: u8,
    cactus: bool,
    berry_bush: Option<bool>,
    wither_rose: bool,
}

impl Contact {
    fn sample(
        view: &mut View<'_>,
        bounds: CollisionBox,
        eyes: [f64; 3],
        kind: Kind,
        motion: Option<[f64; 3]>,
    ) -> io::Result<Self> {
        let mut contact = Self::default();
        // Entity.isInWall checks a thin box around the eyes, 80% of the width.
        let [ex, ey, ez] = eyes;
        let radius = f64::from((bounds.max[0] - bounds.min[0]) as f32 * 0.8) * 0.5;
        let head = CollisionBox {
            min: [ex - radius, ey - 5e-7, ez - radius],
            max: [ex + radius, ey + 5e-7, ez + radius],
        };
        let eye_cell = eyes.map(|v| v.floor() as i32);
        let inset = f64::from(1.0e-5f32);
        let [x0, y0, z0] = bounds.min.map(|v| (v + inset).floor() as i32);
        let [x1, y1, z1] = bounds.max.map(|v| (v - inset).ceil() as i32);
        // BlockPos.betweenClosed visits x first for the contact callbacks.
        for z in z0..z1 {
            for y in y0..y1 {
                for x in x0..x1 {
                    let pos = [x, y, z];
                    let Some((state, meta)) = view.at(pos)? else {
                        continue;
                    };
                    if meta.is_air {
                        continue;
                    }
                    if meta.suffocating
                        && meta
                            .collision
                            .iter()
                            .any(|shape| shape.translated(pos.map(f64::from)).intersects(&head))
                    {
                        contact.suffocating = true;
                    }
                    match state.name.as_str() {
                        "minecraft:fire" => contact.fire = contact.fire.max(1),
                        "minecraft:soul_fire" => contact.fire = 2,
                        "minecraft:cactus" => contact.cactus = true,
                        "minecraft:wither_rose" => contact.wither_rose = true,
                        "minecraft:campfire" | "minecraft:soul_campfire"
                            if state.pairs().any(|p| p == ("lit", "true")) =>
                        {
                            let amount = if state.name == "minecraft:soul_campfire" {
                                2
                            } else {
                                1
                            };
                            contact.burn_contact = contact.burn_contact.max(amount);
                        }
                        "minecraft:bubble_column" => {
                            contact.bubble |= pos == eye_cell;
                            contact
                                .columns
                                .push(crate::drops::contact::Column::at(view, pos, state)?);
                        }
                        "minecraft:honey_block" if contact.honey_slide.is_none() => {
                            contact.honey_slide =
                                motion.and_then(|v| bounds.honey_slide(pos, false, v));
                        }
                        "minecraft:powder_snow" => {
                            contact.powder = true;
                            contact
                                .before_extinguish
                                .push((pos, BeforeExtinguish::Powder));
                            // PowderSnowBlock only calls makeStuckInBlock
                            // for a living entity whose own cell is powder.
                            contact.powder_feet |=
                                pos == [eye_cell[0], bounds.min[1].floor() as i32, eye_cell[2]];
                        }
                        "minecraft:lava_cauldron"
                        | "minecraft:water_cauldron"
                        | "minecraft:powder_snow_cauldron" => {
                            if let Some(id) = (view.block)(x, y, z)
                                && let Some(level) =
                                    cauldron_contact(view.registry, id, pos, bounds)
                            {
                                if level == 0 {
                                    contact.lava_cauldron = true;
                                } else {
                                    contact
                                        .before_extinguish
                                        .push((pos, BeforeExtinguish::Cauldron));
                                }
                            }
                        }
                        "minecraft:sweet_berry_bush" if slowed_by_berries(kind) => {
                            let grown = state.pairs().any(|(k, v)| k == "age" && v != "0");
                            contact.berry_bush = Some(contact.berry_bush.unwrap_or(false) || grown);
                            contact.reset_fall = true;
                        }
                        "minecraft:cobweb"
                        | "minecraft:ladder"
                        | "minecraft:vine"
                        | "minecraft:scaffolding"
                        | "minecraft:weeping_vines"
                        | "minecraft:weeping_vines_plant"
                        | "minecraft:twisting_vines"
                        | "minecraft:twisting_vines_plant"
                        | "minecraft:cave_vines"
                        | "minecraft:cave_vines_plant"
                            if !kind.spider() =>
                        {
                            contact.reset_fall = true
                        }
                        _ => {}
                    }
                    let Some((name, height)) = view.registry.fluid_properties(meta)? else {
                        continue;
                    };
                    let above = [x, y + 1, z];
                    let full = view.fluid(above)?.is_some_and(|(kind, _)| kind == name);
                    let top = f64::from(y) + if full { 1. } else { f64::from(height) };
                    if top < bounds.min[1] + inset {
                        continue;
                    }
                    if name == "lava" {
                        contact.lava = true;
                    } else {
                        contact.water = true;
                        if x == eye_cell[0] && z == eye_cell[2] && ey >= f64::from(y) {
                            let ceiling = view.at(above)?.map(|(_, m)| m);
                            let camera_top = if view.registry.covered_source(meta, ceiling) {
                                f64::from(y + 1)
                            } else {
                                top
                            };
                            contact.submerged |= ey <= camera_top;
                        }
                    }
                }
            }
        }
        Ok(contact)
    }
}

impl BlockState {
    fn reduces_fall_distance(&self) -> bool {
        self.name == "minecraft:shelf_mushroom" || crate::chunk::Bed::is_bed(&self.name)
    }

    pub(crate) fn bounce_restitution(&self) -> f64 {
        match self.name.as_str() {
            "minecraft:slime_block" => 1.,
            _ if self.reduces_fall_distance() => 0.75,
            _ => 0.,
        }
    }

    // Block.fallOn reduces distance first for bouncy beds. Hay and honey
    // instead scale the damage after subtracting SAFE_FALL_DISTANCE.
    pub(crate) fn landing(mut distance: f64, block: Option<&BlockState>) -> Landing {
        let mut cause = "minecraft:fall";
        let modifier = match block.map(|state| state.name.as_str()) {
            Some("minecraft:slime_block" | "minecraft:powder_snow") => 0.,
            Some("minecraft:hay_block" | "minecraft:honey_block") => 0.2f32,
            Some(_) if block.is_some_and(Self::reduces_fall_distance) => {
                distance *= 0.5;
                1.
            }
            Some("minecraft:pointed_dripstone")
                if block.is_some_and(|s| {
                    s.pairs().any(|p| p == ("vertical_direction", "up"))
                        && s.pairs().any(|p| p == ("thickness", "tip"))
                }) =>
            {
                cause = "minecraft:stalagmite";
                distance += 2.5;
                2.
            }
            _ => 1.,
        };
        Landing {
            distance,
            modifier,
            cause,
        }
    }
}

impl super::Seat {
    pub(crate) fn land_on(&self, distance: f64, support: Option<&BlockState>) {
        // Leave the safe distance and attribute multiplier to the passenger.
        *self.landing.lock().unwrap() = Some(BlockState::landing(distance, support));
    }
}

impl Mob {
    pub(crate) fn apply_wither_rose(
        &mut self,
        difficulty: Difficulty,
        approve: impl FnOnce(&Self, crate::effects::Details) -> Option<bool>,
    ) -> io::Result<()> {
        if difficulty == Difficulty::Peaceful
            || self.health <= 0.
            || self.invulnerable
            || matches!(self.kind, Kind::Wither | Kind::WitherSkeleton)
        {
            return Ok(());
        }
        let effect = crate::effects::Details {
            duration: 40,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        };
        if let Some(override_effect) = approve(self, effect) {
            self.effects
                .give_with_override(Buff::Wither, effect, Some(override_effect))?;
        }
        Ok(())
    }

    fn ignores_fall_distance(&self) -> bool {
        matches!(
            self.kind,
            Kind::Shulker
                | Kind::Bee
                | Kind::Vex
                | Kind::Allay
                | Kind::Bat
                | Kind::Parrot
                | Kind::Ghast
                | Kind::HappyGhast
                | Kind::Wither
                | Kind::Phantom(_)
        )
    }

    pub(crate) fn land_on(
        &mut self,
        registry: &RegistrySnapshot,
        distance: f64,
        support: Option<&BlockState>,
    ) {
        if distance > 0.
            && !self.ignores_fall_distance()
            && !matches!(
                self.kind,
                Kind::Blaze
                    | Kind::Breeze
                    | Kind::Cat
                    | Kind::Ocelot
                    | Kind::Chicken
                    | Kind::MagmaCube(_)
                    | Kind::IronGolem
            )
        {
            let landing = BlockState::landing(distance, support);
            let multiplier = self
                .custom_value(crate::attributes::Key::FallDamage)
                .unwrap_or(1.);
            let damage = Landing {
                modifier: landing.modifier * multiplier as f32,
                ..landing
            }
            .damage(self.safe_fall_distance());
            let damage = if self.kind.llama() && distance < 6. {
                0.
            } else if self.kind.horse_family() {
                (damage * 0.5).floor()
            } else if self.kind == Kind::Frog {
                damage - 5.
            } else if self.kind == Kind::Goat {
                damage - 10.
            } else {
                damage
            };
            if damage > 0. {
                self.hazard(registry, damage, landing.cause);
                // AbstractHorse propagates the original block landing only
                // when the mount's own fall damage was positive.
                if self.kind.horse_family() {
                    for seat in [self.brain.rider.upgrade(), self.camel.rear.upgrade()]
                        .into_iter()
                        .flatten()
                    {
                        *seat.landing.lock().unwrap() = Some(landing);
                    }
                }
            }
            if self.kind == Kind::Creeper {
                self.swell = self
                    .swell
                    .saturating_add((distance * 1.5) as i32)
                    .min(self.fuse - 5);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn strider_temperature(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        approve: impl FnOnce(&Self, bool) -> bool,
    ) {
        self.strider_temperature_on(registry, block, None, approve);
    }

    /// Strider.tick checks the inside and supporting cells, the last fluid
    /// sample and the temperature of a strider vehicle before travel.
    pub(crate) fn strider_temperature_on(
        &mut self,
        registry: &RegistrySnapshot,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        vehicle: Option<&Self>,
        approve: impl FnOnce(&Self, bool) -> bool,
    ) {
        let warm_vehicle = vehicle.is_some_and(|mount| {
            mount.kind == Kind::Strider
                && !mount.brain.cold
                && mount.health > 0.
                && self.brain.mob_mount == Some(mount.id)
                && mount.mob_passenger() == Some(self.id)
        });
        let [x, y, z] = self.pose.pos;
        let cold = !warm_vehicle && !self.brain.in_lava
            && ![y, y - f64::from(0.2f32)].into_iter().any(|h| {
                block(x.floor() as i32, h.floor() as i32, z.floor() as i32)
                    .and_then(|id| registry.block_state(id))
                    .is_some_and(|s| s.name == "minecraft:lava")
            });
        if cold != self.brain.cold && approve(self, cold) {
            self.brain.cold = cold;
        }
    }

    pub(crate) fn melt_snow(&mut self, registry: &crate::registry::RegistrySnapshot) {
        self.hazard(registry, 1., "minecraft:on_fire");
    }

    pub(crate) fn hurt_water(&mut self, registry: &crate::registry::RegistrySnapshot) {
        self.hazard(registry, 1., "minecraft:drown");
    }

    pub fn daylight_check(&self, day_time: i32) -> bool {
        self.kind.undead()
            && self.phantom.as_deref().is_none_or(|p| p.burn_in_day)
            && !matches!(
                self.kind,
                Kind::Husk
                    | Kind::WitherSkeleton
                    | Kind::ZombifiedPiglin
                    | Kind::Zoglin
                    | Kind::SkeletonHorse
                    | Kind::Parched
                    | Kind::CamelHusk
            )
            && !(12542..23460).contains(&day_time.rem_euclid(24000))
    }

    /// Entity.applyEffectsFromBlocks clears fire in rain. Mob.aiStep then
    /// checks BURN_IN_DAYLIGHT and any equipped helmet.
    pub fn exposure(
        &mut self,
        sky_light: u8,
        block_light: u8,
        day_time: i32,
        rain: f32,
        thunder: f32,
        in_rain: bool,
    ) {
        if self.health <= 0. {
            return;
        }
        if in_rain {
            self.fire_ticks = 0;
        }
        let time = day_time.rem_euclid(24000);
        if !self.kind.spider() && !self.daylight_check(time) {
            return;
        }
        let raw = sky_light
            .saturating_sub(sky_darkening(time, rain, thunder))
            .max(block_light);
        let v = f32::from(raw) / 15.;
        let brightness = v / (4. - 3. * v);
        if self.kind.spider() {
            self.brain.spider_dark = brightness < 0.5;
            return;
        }
        if brightness > 0.5 {
            // Mob.isSunBurnTick draws before it checks water, rain and
            // sky visibility. Preserve that ordering for the next AI tick.
            let mut random = self.brain.rng();
            let ignite = random.next_float() * 30. < (brightness - 0.4) * 2.;
            self.brain.random = random.state().seed;
            if ignite && !self.brain.sun_protected && !in_rain && sky_light >= 15 {
                if matches!(self.kind, Kind::ZombieNautilus | Kind::ZombieHorse)
                    && self.horse.armor.is_some()
                    || self.helmet_blocks_sun(&mut random)
                {
                    self.brain.random = random.state().seed;
                    return;
                }
                self.ignite(160);
                if !self.freeze_locked {
                    self.frozen = 0;
                }
            }
        }
    }

    /// Breathing and periodic burn use the starting position and immunity
    /// before LivingEntity.tickEffects. Landing and ignition use the actual
    /// displacement and effects remaining after that countdown.
    pub fn environment(
        &mut self,
        registry: &RegistrySnapshot,
        fluids: Option<&Fluids>,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        start_tick: &Mob,
        mut before_extinguish: impl FnMut(&Mob, [i32; 3], BeforeExtinguish) -> io::Result<bool>,
    ) -> io::Result<()> {
        let mut view = Blocks { registry, block };
        let eyes = self.eyes();
        let old = start_tick.pose;
        let [x, y, z] = old.pos;
        let old_eyes = [x, y + (eyes[1] - self.pose.pos[1]), z];
        let bounds = self.body(old.pos);
        let stationary = old.pos == self.pose.pos;
        let airborne = (!self.pose.grounded).then_some(self.pose.motion);
        let mut start = Contact::sample(
            &mut view,
            bounds,
            old_eyes,
            self.kind,
            if stationary { airborne } else { None },
        )?;
        let end = if stationary {
            start.clone()
        } else {
            Contact::sample(
                &mut view,
                self.body(self.pose.pos),
                eyes,
                self.kind,
                airborne,
            )?
        };
        if (start.water || start.lava)
            && let Some(table) = fluids
        {
            let contact = view.contact(table, bounds, old_eyes[1])?;
            start.submerged = contact.eyes_inside(FluidKind::Water);
            start.water = contact.depth(FluidKind::Water) > 0.;
            start.lava = contact.depth(FluidKind::Lava) > 0.;
        }
        // Entity.baseTick saves the previous contact before testing the
        // current blocks. Powder can disappear between ticks.
        self.brain.sun_protected =
            start.water || self.brain.in_powder_snow || start.powder || end.powder;
        self.brain.in_powder_snow = end.powder;
        // Zombie.tick checks the eye fluid sampled during Entity.baseTick.
        self.brain.eyes_in_water = start.submerged;
        self.brain.in_lava = start.lava;
        if self.creaking_home.is_some() || self.kind.fire_immune() {
            self.fire_ticks = 0;
        }
        self.brain.powder_drag = end.powder_feet && self.kind != Kind::Wither;
        let [x, y, z] = self.pose.pos;
        let below = if self.pose.grounded || self.frozen > 0 || end.powder {
            let pos = [x, y - f64::from(0.2f32), z].map(|v| v.floor() as i32);
            view.at(pos)?
        } else {
            None
        };
        let support = below.map(|(state, _)| state);

        if self.fire_ticks > 0 {
            if self.fire_ticks % 20 == 0
                && !start.lava
                && (start_tick.effects.level(Buff::FireResistance) == 0
                    || !crate::armor::tags::DamageTags::new(registry, "minecraft:on_fire")
                        .has("minecraft:is_fire"))
            {
                self.hazard(registry, 1., "minecraft:on_fire");
            }
            self.fire_ticks -= 1;
        }
        if self.kind == Kind::Vex
            && let Some(ticks) = self.brain.vex.life.as_mut()
        {
            *ticks -= 1;
            if *ticks <= 0 {
                *ticks = 20;
                self.hazard(registry, 1., "minecraft:starve");
            }
        }
        if start.suffocating && self.kind != Kind::Vex {
            self.hazard(registry, 1., "minecraft:in_wall");
        }
        let mut exposure = Exposure {
            air: i32::from(self.air),
            frozen: self.frozen,
            freeze_locked: self.freeze_locked,
            ..Default::default()
        };
        if self.kind == Kind::Dolphin {
            self.fish.in_water = end.water;
            if !start.submerged || start.bubble {
                exposure.air = 4800;
            } else if exposure
                .breathe_with_effects(true, true, &start_tick.effects, |current| current - 1)
            {
                self.hazard(registry, 2., "minecraft:drown");
            }
            if let Some(dolphin) = &mut self.dolphin {
                if end.water || self.fish.rain {
                    dolphin.moistness = 2400;
                } else {
                    dolphin.moistness = dolphin.moistness.wrapping_sub(1);
                    if dolphin.moistness <= 0 {
                        self.hazard(registry, 1., "minecraft:dry_out");
                    }
                }
            }
        } else if self.kind.aquatic() {
            // WaterAnimal.handleAirSupply starts from the pre-baseTick value.
            self.fish.in_water = end.water;
            let axolotl = self.kind == Kind::Axolotl;
            exposure.air =
                if self.kind == Kind::ZombieNautilus || start.water || axolotl && self.fish.rain {
                    i32::from(self.kind.air_supply())
                } else if self.kind == Kind::Nautilus && self.no_ai {
                    exposure.air
                } else {
                    exposure.air - 1
                };
            if exposure.air <= -20 {
                exposure.air = 0;
                self.hazard(
                    registry,
                    2.,
                    if axolotl || self.kind == Kind::Nautilus {
                        "minecraft:dry_out"
                    } else {
                        "minecraft:drown"
                    },
                );
            }
        } else if exposure.breathe_with_effects(
            start.submerged && !start.bubble,
            !self.kind.undead()
                && !matches!(self.kind, Kind::IronGolem | Kind::Frog | Kind::Turtle)
                && !self.kind.guardian()
                && !self.filled_sulfur_cube()
                && !(self.kind == Kind::HappyGhast && self.baby()),
            &start_tick.effects,
            |current| {
                let Some(bonus) = self.custom_value(crate::attributes::Key::Oxygen) else {
                    return current - 1;
                };
                let mut random = self.brain.rng();
                let next = crate::attributes::Attributes::decrease_air(bonus, current, &mut random);
                self.brain.random = random.state().seed;
                next
            },
        ) {
            self.hazard(registry, 2., "minecraft:drown");
        }
        self.air = exposure.air as i16;
        if self.health <= 0. {
            return Ok(());
        }

        if start.lava {
            self.fall_distance *= 0.5;
        }
        if let Some(velocity) = end.honey_slide {
            self.pose.motion = velocity;
        }
        if end.honey_slide.is_some()
            || start.water
            || end.water
            || start.reset_fall
            || end.reset_fall
            || end.powder_feet
            || self.ignores_fall_distance()
            || (self.kind == Kind::Strider && start.lava)
        {
            self.fall_distance = 0.;
        } else if y < old.pos[1] {
            self.fall_distance += f64::from((old.pos[1] - y) as f32);
        }
        if self.pose.grounded {
            let distance = std::mem::take(&mut self.fall_distance);
            self.land_on(registry, distance, support);
            if self.health <= 0. {
                return Ok(());
            }
            if support.is_some_and(|s| s.name == "minecraft:magma_block") {
                self.hazard(registry, 1., "minecraft:hot_floor");
            }
        }

        let moving = [0, 2]
            .into_iter()
            .any(|i| (self.pose.pos[i] - old.pos[i]).abs() >= f64::from(0.003f32));
        for column in end.columns {
            if before_extinguish(self, column.pos, BeforeExtinguish::Column(column))? {
                column.apply(&mut self.pose.motion);
                if !column.open {
                    self.fall_distance = 0.;
                }
            }
        }
        if end.cactus {
            self.hazard(registry, 1., "minecraft:cactus");
        }
        if end.berry_bush == Some(true) && moving {
            self.hazard(registry, 1., "minecraft:sweet_berry_bush");
        }
        if end.wither_rose {
            crate::play::WorldAccess::wither_rose_contact(self)?;
        }
        if end.burn_contact > 0 {
            self.hazard(registry, f32::from(end.burn_contact), "minecraft:campfire");
        }
        // InsideBlockEffectType applies FIRE_IGNITE, LAVA_IGNITE, then
        // EXTINGUISH. Direct fire and lava contact can be reduced by armor.
        if end.fire > 0 && self.creaking_home.is_none() {
            if !self.kind.fire_immune() {
                self.ignite(160);
            }
            self.hazard(registry, f32::from(end.fire), "minecraft:in_fire");
        }
        // A filled cauldron has no FluidState. It neither cushions a fall
        // nor suppresses the periodic on_fire hit in Entity.baseTick.
        if (end.lava || end.lava_cauldron) && self.creaking_home.is_none() {
            if !self.kind.fire_immune() {
                self.ignite(300);
            }
            self.hazard(registry, 4., "minecraft:lava");
        }
        // A successful cauldron extinguishes immediately. Powder schedules
        // the block change first and always extinguishes after all callbacks.
        if self.health > 0. && self.fire_ticks > 0 {
            for (pos, kind) in end.before_extinguish {
                if before_extinguish(self, pos, kind)? && kind == BeforeExtinguish::Cauldron {
                    self.fire_ticks = 0;
                    break;
                }
            }
        }
        if end.water || end.powder {
            self.fire_ticks = 0;
        }
        // InsideBlockEffectType runs FREEZE once per contact and clears it
        // for fire or lava. LivingEntity.aiStep then thaws outside powder,
        // rebuilds the movement penalty and checks periodic freeze damage.
        // Skeleton.canFreeze is false, with separate conversion to a stray.
        let hurt = exposure.freeze(
            end.powder,
            matches!(
                self.kind,
                Kind::Skeleton | Kind::Stray | Kind::PolarBear | Kind::SnowGolem | Kind::Wither
            ) || self.armor_tiers().contains(&Some(0))
                || self.filled_sulfur_cube(),
            end.fire > 0 || end.lava || end.lava_cauldron,
            self.ticks.unsigned_abs(),
        );
        self.frozen = exposure.frozen;
        self.brain.frost_speed = if self.frozen > 0 && below.is_some_and(|(_, meta)| !meta.is_air) {
            -0.05f32 * (self.frozen.min(140) as f32 / 140.)
        } else {
            0.
        };
        if hurt && self.health > 0. {
            self.hazard(registry, 1., "minecraft:freeze");
        }
        if self.kind.sensitive_to_water() && start.water && self.health > 0. {
            self.hurt_water(registry);
        }
        Ok(())
    }
}

pub(super) fn slowed_by_berries(kind: Kind) -> bool {
    !matches!(kind, Kind::Bee | Kind::Fox)
}

#[test]
fn wither_rose_requires_contact_difficulty_and_owner_approval() -> io::Result<()> {
    let pose = EntityPose {
        pos: [0.5, 64., 0.5],
        ..Default::default()
    };
    let mut cow = Mob::with_uuid(1, [1; 16], Kind::Cow, pose, false);
    let registry = crate::registry::terrain_registry(&["minecraft:wither_rose"]);
    let rose = registry.default_block_state("minecraft:wither_rose").unwrap();
    let block = |x, y, z| ([x, y, z] == [0, 64, 0]).then_some(rose);
    let mut view = Blocks {
        registry: &registry,
        block: &block as &dyn Fn(i32, i32, i32) -> Option<u32>,
    };
    assert!(
        Contact::sample(&mut view, cow.body(pose.pos), cow.eyes(), Kind::Cow, None)?.wither_rose
    );
    let away = [2.5, 64., 0.5];
    assert!(
        !Contact::sample(&mut view, cow.body(away), away, Kind::Cow, None)?.wither_rose
    );
    cow.apply_wither_rose(Difficulty::Peaceful, |_, _| unreachable!())?;
    cow.invulnerable = true;
    cow.apply_wither_rose(Difficulty::Hard, |_, _| unreachable!())?;
    cow.invulnerable = false;
    let mut immune = Mob::with_uuid(2, [2; 16], Kind::WitherSkeleton, pose, false);
    immune.apply_wither_rose(Difficulty::Hard, |_, _| unreachable!())?;
    assert!(immune.effects.get(Buff::Wither).is_none());

    cow.apply_wither_rose(Difficulty::Normal, |actor, effect| {
        assert_eq!(actor.id, 1);
        assert_eq!((effect.duration, effect.amplifier), (40, 0));
        None
    })?;
    assert!(cow.effects.get(Buff::Wither).is_none());
    cow.apply_wither_rose(Difficulty::Normal, |_, _| Some(true))?;
    assert_eq!(cow.effects.get(Buff::Wither).unwrap().current().duration, 40);

    cow.tick_effects(&registry);
    cow.apply_wither_rose(Difficulty::Normal, |_, _| Some(false))?;
    assert_eq!(cow.effects.get(Buff::Wither).unwrap().current().duration, 39);
    cow.apply_wither_rose(Difficulty::Normal, |_, _| Some(true))?;
    assert_eq!(cow.effects.get(Buff::Wither).unwrap().current().duration, 40);
    Ok(())
}

#[test]
fn berry_contact_resets_fall_at_every_age_and_damages_only_moving_nonexempt_mobs() -> io::Result<()> {
    let registry = crate::registry::terrain_registry(&["minecraft:sweet_berry_bush"]);
    let bush = registry.default_block_state("minecraft:sweet_berry_bush").unwrap();
    let block = |x, y, z| ([x, y, z] == [0, 64, 0]).then_some(bush);
    let pose = EntityPose {
        pos: [0.5, 64., 0.5],
        ..Default::default()
    };
    for age in ["0", "2"] {
        let registry = {
            let mut fixture = registry.clone();
            fixture.test_block_property(bush, "age", age);
            fixture
        };
        for kind in [Kind::Cow, Kind::Bee, Kind::Fox] {
            for motion in [0., 0.002, 0.004] {
                let mut mob = Mob::with_uuid(1, [1; 16], kind, pose, false);
                mob.fall_distance = 2.;
                let old = mob.clone();
                mob.pose.pos[0] += motion;
                mob.environment(&registry, None, &block, &old, |_, _, _| unreachable!())?;
                let damage = if kind == Kind::Cow && age == "2" && motion > 0.003 {
                    1.
                } else {
                    0.
                };
                assert_eq!(
                    mob.health,
                    old.health - damage,
                    "{kind:?}, age {age}, motion {motion}"
                );
                assert_eq!(
                    mob.fall_distance,
                    if kind == Kind::Fox { 2. } else { 0. }
                );
            }
        }
    }
    Ok(())
}

#[test]
fn strider_temperature_only_changes_when_the_transition_is_allowed() {
    let registry = crate::registry::terrain_registry(&["minecraft:lava"]);
    let lava = registry.default_block_state("minecraft:lava").unwrap();
    let mut strider = Mob::with_uuid(1, [1; 16], Kind::Strider, EntityPose::default(), false);
    let dry = |_, _, _| None;
    let warm = |_, _, _| Some(lava);

    strider.brain.cold = false;
    strider.strider_temperature(&registry, &warm, |_, _| panic!("already warm"));
    strider.strider_temperature(&registry, &dry, |actor, cold| {
        assert!(cold && !actor.brain.cold);
        false
    });
    assert!(!strider.brain.cold);

    strider.strider_temperature(&registry, &dry, |_, cold| cold);
    assert!(strider.brain.cold);
    strider.strider_temperature(&registry, &dry, |_, _| panic!("already cold"));
    strider.strider_temperature(&registry, &warm, |actor, cold| {
        assert!(!cold && actor.brain.cold);
        false
    });
    assert!(strider.brain.cold);

    strider.strider_temperature(&registry, &warm, |_, cold| !cold);
    assert!(!strider.brain.cold);
}

#[test]
fn mob_jump_boost_safe_distance_applies_before_landing_multiplier() {
    assert_eq!(BlockState::landing(7., None).damage(5.), 2.);
    let hay = BlockState {
        name: "minecraft:hay_block".into(),
        properties: vec![],
    };
    assert_eq!(BlockState::landing(8., Some(&hay)).damage(5.), 0.);
    assert_eq!(BlockState::landing(10., Some(&hay)).damage(5.), 1.);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mob_cauldron_contact_requires_contents_and_layer_approval() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let pos = [40, 64, 40];
    let pose = EntityPose {
        pos: [40.5, 64.25, 40.5],
        ..Default::default()
    };
    let mut mob = Mob::with_uuid(1, [1; 16], Kind::Cat, pose, false);
    mob.fall_distance = 5.;
    let cell = |name| {
        let id = registry.default_block_state(name).unwrap();
        move |x, y, z| ([x, y, z] == pos).then_some(id)
    };
    let lava = cell("minecraft:lava_cauldron");
    let from = mob.clone();
    mob.environment(&registry, None, &lava, &from, |_, _, _| unreachable!())?;
    assert_eq!(mob.fire_ticks, 300);
    assert_eq!(mob.damage_type, "minecraft:lava");
    assert_eq!(mob.health, Kind::Cat.max_health() - 4.);
    assert_eq!(mob.fall_distance, 5.);
    for name in ["minecraft:water_cauldron", "minecraft:powder_snow_cauldron"] {
        let block = cell(name);
        mob.fire_ticks = 37;
        mob.environment(&registry, None, &block, &from, |_, _, _| Ok(false))?;
        assert_eq!(mob.fire_ticks, 36);
        mob.environment(&registry, None, &block, &from, |actor, at, kind| {
            assert_eq!((actor.id, at, kind), (1, pos, BeforeExtinguish::Cauldron));
            Ok(true)
        })?;
        assert_eq!(mob.fire_ticks, 0);
        assert!(!mob.brain.sun_protected);
        mob.environment(&registry, None, &block, &from, |_, _, _| unreachable!())?;
    }
    // In the center above the full lava surface, below the rim.
    mob.pose.pos[1] = 64.9375;
    let from = mob.clone();
    mob.environment(&registry, None, &lava, &from, |_, _, _| unreachable!())?;
    assert_eq!(mob.fire_ticks, 0);
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mob_daylight_water_and_previous_powder_contact() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let pose = EntityPose {
        pos: [8.5, 64., 8.5],
        ..Default::default()
    };
    let mut mob = Mob::with_uuid(1, [1; 16], Kind::Skeleton, pose, false);
    let from = mob.clone();
    for (block, burns) in [
        ("minecraft:water", false),
        ("minecraft:air", true),
        ("minecraft:powder_snow", false),
        ("minecraft:air", false),
        ("minecraft:air", true),
    ] {
        let id = registry.default_block_state(block).unwrap();
        let cell = |x, y, z| ([x, y, z] == [8, 64, 8]).then_some(id);
        mob.environment(&registry, None, &cell, &from, |actor, at, kind| {
            assert_eq!(block, "minecraft:powder_snow");
            assert_eq!((at, kind), ([8, 64, 8], BeforeExtinguish::Powder));
            assert!(actor.fire_ticks > 0);
            Ok(false)
        })?;
        mob.brain.random = 0;
        mob.exposure(15, 0, 6000, 0., 0., false);
        assert_eq!(
            (mob.brain.random, mob.fire_ticks > 0),
            (11, burns),
            "{block}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mob_powder_snow_slows_freezes_and_thaws() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let pose = EntityPose {
        pos: [8.5, 64., 8.5],
        grounded: true,
        ..Default::default()
    };
    let tick = |mob: &mut Mob, state: &str, ground: bool| {
        let id = registry.default_block_state(state).unwrap();
        let stone = registry.default_block_state("minecraft:stone").unwrap();
        let cell = |_, y, _| match y {
            64 | 65 => Some(id),
            63 if ground => Some(stone),
            _ => None,
        };
        let start = mob.clone();
        mob.ticks += 1;
        mob.environment(&registry, None, &cell, &start, |_, _, _| unreachable!())
    };
    let snow = "minecraft:powder_snow";
    let mut mob = Mob::new(1, Kind::Cow, pose, false)?;
    for _ in 0..159 {
        tick(&mut mob, snow, true)?;
        assert_eq!(mob.frozen, mob.ticks.min(140));
        assert_eq!(mob.health, Kind::Cow.max_health());
    }
    assert_eq!(mob.brain.frost_speed, -0.05);
    mob = Mob::load(2, &mob.save())?;
    tick(&mut mob, snow, true)?;
    assert_eq!(mob.health, Kind::Cow.max_health() - 1.);
    assert_eq!(mob.damage_type, "minecraft:freeze");
    tick(&mut mob, "minecraft:air", false)?;
    assert_eq!(mob.frozen, 138);
    assert_eq!(mob.brain.frost_speed, 0.);
    mob.freeze_locked = true;
    tick(&mut mob, snow, true)?;
    assert_eq!(mob.frozen, 138);
    tick(&mut mob, "minecraft:fire", true)?;
    assert_eq!(mob.frozen, 138);
    mob.freeze_locked = false;
    tick(&mut mob, "minecraft:fire", true)?;
    assert_eq!(mob.frozen, 0);
    let mut skeleton = Mob::new(3, Kind::Skeleton, pose, false)?;
    tick(&mut skeleton, snow, true)?;
    assert_eq!(skeleton.frozen, 0);
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mob_travel_slides_against_honey_after_drag_and_clears_the_fall() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let honey = registry
        .default_block_state("minecraft:honey_block")
        .unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let blocks = |x, y, z| Some(if [x, y, z] == [0, 64, 0] { honey } else { air });
    let mut mob = Mob::with_uuid(1, [1; 16], Kind::Cow, EntityPose::default(), false);
    mob.pose.pos = [0.9375 + mob.dimensions()[0] * 0.5, 65., 0.4];
    mob.pose.motion = [0., -0.4, 0.1];
    mob.fall_distance = 8.;
    let start = mob.clone();
    mob.travel(&registry, None, &blocks, [0.; 2], false)?;
    let before = mob.pose.motion;
    mob.environment(&registry, None, &blocks, &start, |_, _, _| unreachable!())?;
    let drag = f64::from(0.98_f32);
    assert_eq!(mob.pose.motion[1], -0.13 * drag);
    assert!((mob.pose.motion[2] - before[2] * 0.125).abs() < 1e-8);
    assert_eq!(mob.fall_distance, 0.);
    let state = registry.block_state(honey).unwrap();
    assert_eq!(BlockState::landing(13., Some(state)).damage(3.), 2.);
    Ok(())
}

#[test]
fn strider_jockey_inherits_warmth_from_its_vehicle() -> std::io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut mount = Mob::new(1, Kind::Strider, Default::default(), false)?;
    let mut rider = Mob::new(2, Kind::Strider, Default::default(), false)?;
    rider.age = -24000;
    assert!(mount.mount_command(&mut rider));
    rider.brain.cold = true;
    let dry = |_, _, _| registry.default_block_state("minecraft:air");
    rider.strider_temperature_on(&registry, &dry, Some(&mount), |_, cold| !cold);
    assert!(!rider.brain.cold);
    mount.brain.cold = true;
    rider.strider_temperature_on(&registry, &dry, Some(&mount), |_, cold| cold);
    assert!(rider.brain.cold);
    Ok(())
}
