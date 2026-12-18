//! LivingEntity.hurtServer for mobs.
use super::{Kind, Mob};
use crate::effects::Kind as Effect;
use crate::living_combat::{
    damage_after_armor_absorb, damage_after_magic_absorb, knockback_after_resistance,
};
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;

const COOLDOWN: u8 = 20;

/// Default contents of minecraft:sensitive_to_impaling when no tag was synced.
fn vanilla_impaling_target(entity: &str) -> bool {
    matches!(
        entity,
        "minecraft:axolotl"
            | "minecraft:cod"
            | "minecraft:dolphin"
            | "minecraft:elder_guardian"
            | "minecraft:glow_squid"
            | "minecraft:guardian"
            | "minecraft:nautilus"
            | "minecraft:pufferfish"
            | "minecraft:salmon"
            | "minecraft:squid"
            | "minecraft:tadpole"
            | "minecraft:tropical_fish"
            | "minecraft:turtle"
            | "minecraft:zombie_nautilus"
    )
}

impl Mob {
    pub(crate) fn pet_owner(&self) -> Option<[u8; 16]> {
        match self.kind {
            Kind::Wolf | Kind::Cat | Kind::Parrot => self.wolf.owner,
            kind if kind.horse_family() && self.horse.tamed => self.horse.owner,
            _ => None,
        }
    }

    pub(crate) fn impaling_bonus(registry: &RegistrySnapshot, weapon: &Item, entity: &str) -> f32 {
        let level = weapon.enchantment("impaling");
        if level == 0 {
            return 0.;
        }
        let tagged = registry
            .tag_ids("minecraft:entity_type", "minecraft:sensitive_to_impaling")
            .ok()
            .flatten()
            .map_or_else(
                || vanilla_impaling_target(entity),
                |ids| {
                    registry
                        .id("minecraft:entity_type", entity)
                        .is_some_and(|id| ids.contains(&id))
                },
            );
        if tagged { 2.5 * f32::from(level) } else { 0. }
    }
}

#[test]
fn stronger_hits_charge_only_the_mob_damage_delta() -> std::io::Result<()> {
    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    assert!(mob.hurt(2., [0., 0.], None));
    assert_eq!(mob.damage_cooldown, 20);
    for _ in 0..9 {
        mob.advance_damage();
    }
    let initial_health = mob.health;
    let initial_motion = mob.pose.motion;
    assert!(!mob.hurt(2., [1., 0.], None));
    assert!(mob.hurt(5., [1., 0.], None));
    assert_eq!(mob.health, initial_health - 3.);
    assert_eq!(mob.last_damage, 5.);
    assert_eq!(mob.damage_cooldown, 11);
    assert_eq!(mob.pose.motion, initial_motion);
    assert!(!mob.hurt(4., [0., 0.], None));
    mob.advance_damage();
    assert!(mob.hurt(2., [0., 0.], None));
    assert_eq!(mob.health, initial_health - 5.);
    assert_eq!(mob.damage_cooldown, 20);
    Ok(())
}

#[test]
fn generic_kill_ignores_the_previous_mob_hit() -> std::io::Result<()> {
    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    assert!(mob.hurt(6., [0.; 2], None));
    assert!(!mob.command_damage(4., "minecraft:generic", None, None));
    assert!(mob.command_damage(4., "minecraft:generic_kill", None, None));
    assert_eq!(mob.health, 0.);
    assert_eq!(mob.damage_type, "minecraft:generic_kill");
    Ok(())
}

#[test]
fn equipped_mob_protection_applies_with_a_twenty_point_cap() -> std::io::Result<()> {
    use crate::nbt::Tag;
    use crate::player_data::Item;

    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    let mut helmet = Item::new("minecraft:diamond_helmet", 1)?;
    helmet.set_exact_levels(
        "minecraft:enchantments",
        [("minecraft:protection", Tag::Int(4))]
            .into_iter()
            .collect(),
    );
    mob.plugin_equipment.get_or_insert_with(Default::default)[5] = Some(Some(helmet.clone()));
    assert!(mob.hurt(5., [0.; 2], None));
    assert!((mob.health - 5.8).abs() < 1e-5);

    let mut horse = Mob::new(2, Kind::Horse, Default::default(), false)?;
    let mut body = Item::new("minecraft:iron_horse_armor", 1)?;
    body.set_exact_levels(
        "minecraft:enchantments",
        [("minecraft:protection", Tag::Int(4))]
            .into_iter()
            .collect(),
    );
    horse.horse.armor = Some(body);
    assert!((horse.after_armor_protection("minecraft:generic", 5.) - 4.2).abs() < 1e-5);

    helmet.set_exact_levels(
        "minecraft:enchantments",
        [("minecraft:protection", Tag::Int(30))]
            .into_iter()
            .collect(),
    );
    mob.plugin_equipment.as_mut().unwrap()[5] = Some(Some(helmet));
    assert!((mob.after_armor_protection("minecraft:generic", 10.) - 2.).abs() < 1e-5);
    assert_eq!(
        mob.after_armor_protection("minecraft:generic_kill", 10.),
        10.
    );
    Ok(())
}

impl Mob {
    pub(crate) fn fire_aspect_ticks(existing: i32, level: u8) -> i32 {
        if level == 0 {
            existing
        } else {
            existing.max(80 * i32::from(level))
        }
    }

    pub(crate) fn damage_after_breach(damage: f32, after_armor: f32, level: u8) -> f32 {
        let effectiveness = (1. - 0.15 * f32::from(level)).clamp(0., 1.);
        damage - (damage - after_armor) * effectiveness
    }

    /// Horizontal components are already scaled and point away from the hit.
    pub fn hurt(&mut self, damage: f32, knockback: [f64; 2], attacker: Option<i32>) -> bool {
        let cause = if attacker.is_some() {
            "minecraft:player_attack"
        } else {
            "minecraft:generic"
        };
        self.take_damage(damage, knockback, attacker, cause)
    }

    pub(crate) fn creative_hit(&mut self, damage: f32, knockback: [f64; 2], attacker: i32) -> bool {
        self.hurt_living(damage, knockback, Some(attacker), "minecraft:player_attack")
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hurt_by_weapon(
        &mut self,
        damage: f32,
        knockback: [f64; 2],
        attacker: i32,
        cause: &'static str,
        breach: u8,
        fire_aspect: u8,
        creative: bool,
    ) -> bool {
        if (self.invulnerable && !creative)
            || !self.living_hit(damage, knockback, Some(attacker), cause, false, breach)
        {
            return false;
        }
        if !self.kind.fire_immune() && self.effects.level(Effect::FireResistance) == 0 {
            self.fire_ticks =
                Self::fire_aspect_ticks(i32::from(self.fire_ticks), fire_aspect) as i16;
        }
        true
    }

    /// Only a snowball against a blaze has a nonzero thrown damage amount.
    /// No zero-damage hit can pass the stronger-hit cooldown check.
    pub fn hurt_thrown(
        &mut self,
        projectile: i32,
        attacker: Option<i32>,
        knockback: [f64; 2],
    ) -> bool {
        self.thrown_damage(0., projectile, attacker, knockback)
    }

    pub(crate) fn thrown_damage(
        &mut self,
        damage: f32,
        projectile: i32,
        attacker: Option<i32>,
        knockback: [f64; 2],
    ) -> bool {
        self.projectile_contact(damage, projectile, attacker, knockback, "minecraft:thrown")
    }

    pub(crate) fn projectile_contact(
        &mut self,
        damage: f32,
        projectile: i32,
        attacker: Option<i32>,
        knockback: [f64; 2],
        cause: &'static str,
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        if !self.take_damage(damage, knockback, attacker, cause) {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    /// A stronger follow-up hit changes health but retains the earlier
    /// damage packet and must not consume any knockback random draws.
    pub fn hurt_magic(
        &mut self,
        amount: f32,
        projectile: i32,
        attacker: Option<i32>,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(amount, push, attacker, "minecraft:indirect_magic") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_unowned_fangs(&mut self, projectile: i32) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        if !self.take_damage(6., [0.; 2], None, "minecraft:magic") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_firework(
        &mut self,
        damage: f32,
        projectile: i32,
        owner: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(
            damage,
            push,
            (owner > 0).then_some(owner),
            "minecraft:fireworks",
        ) {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    /// out_of_world bypasses armor and knockback but shares the normal cooldown.
    pub fn hurt_void(&mut self) -> bool {
        self.hazard(4., "minecraft:out_of_world")
    }

    pub(crate) fn hurt_arrow(
        &mut self,
        damage: f32,
        owner: Option<i32>,
        projectile: i32,
        trident: bool,
        creative: bool,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        if self.invulnerable && !creative || self.kind == Kind::Shulker && self.brain.peek == 0 {
            return false;
        }
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        let cause = if trident {
            "minecraft:trident"
        } else {
            "minecraft:arrow"
        };
        if !self.hurt_living(damage, push, owner, cause) {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        if !trident && self.creaking_home.is_none() {
            self.brain.arrows = self.brain.arrows.saturating_add(1);
        }
        true
    }

    pub(crate) fn hurt_wind_charge(
        &mut self,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(1., push, owner, "minecraft:wind_charge") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_wither_skull(
        &mut self,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let (amount, cause) = if owner.is_some() {
            (8., "minecraft:wither_skull")
        } else {
            (5., "minecraft:magic")
        };
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(amount, push, owner, cause) {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_large_fireball(
        &mut self,
        owner: Option<i32>,
        projectile: i32,
        player: bool,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        let cause = if owner.is_some() {
            "minecraft:fireball"
        } else {
            "minecraft:unattributed_fireball"
        };
        let reflected = self.kind == Kind::Ghast && player;
        if self.invulnerable
            || !self.living_hit(
                if reflected { 1000. } else { 6. },
                push,
                owner,
                cause,
                reflected,
                0,
            )
        {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        self.brain.ghast.killed_by_fireball = reflected && self.health <= 0.;
        true
    }

    pub(crate) fn hurt_small_fireball(
        &mut self,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        let cause = if owner.is_some() {
            "minecraft:fireball"
        } else {
            "minecraft:unattributed_fireball"
        };
        if !self.take_damage(5., push, owner, cause) {
            return false;
        }
        self.ignite(100);
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_shulker_bullet(
        &mut self,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(4., push, owner, "minecraft:mob_projectile") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_by_falling_block(
        &mut self,
        damage: f32,
        source: i32,
        cause: &'static str,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let push = if self.damage_cooldown <= COOLDOWN / 2 {
            impulse(self)
        } else {
            [0.; 2]
        };
        // This entity is both the direct and causing entity. It grants
        // no player kill credit and is not an indirect projectile.
        self.take_damage(damage, push, Some(source), cause)
    }

    pub(crate) fn hurt_creeper_blast(&mut self, damage: f32, entity: i32) {
        // Both direct and indirect sources resolve to the Creeper itself.
        // ServerExplosion supplies the independent exposure-scaled impulse.
        self.take_damage(damage, [0.; 2], Some(entity), "minecraft:player_explosion");
    }

    pub(crate) fn hurt_lightning(&mut self) {
        // eventEntityDamager is only a Bukkit attribution. The vanilla
        // damage type has no attacker, no knockback and no fire tag.
        self.hazard(
            if self.kind == Kind::Turtle {
                f32::MAX
            } else {
                5.
            },
            "minecraft:lightning_bolt",
        );
    }

    pub(crate) fn hurt_pillar(&mut self, damage: f32) {
        self.hazard(damage, "minecraft:explosion");
    }

    pub(crate) fn hurt_anchor(&mut self, damage: f32) {
        self.hazard(damage, "minecraft:bad_respawn_point");
    }

    /// The directly damaging entity and the player who shattered it
    /// have separate network identities. ServerExplosion applies the push.
    pub(crate) fn hurt_crystal(&mut self, damage: f32, crystal: i32, attacker: i32) {
        let full = self.damage_cooldown <= COOLDOWN / 2;
        let cause = (attacker > 0).then_some(attacker);
        let kind = if cause.is_some() {
            "minecraft:player_explosion"
        } else {
            "minecraft:explosion"
        };
        if self.take_damage(damage, [0.; 2], cause, kind) && full {
            self.damage_projectile = Some(crystal);
        }
    }

    pub(crate) fn knockback_scale(&self) -> f64 {
        let resistance = self
            .custom_value(crate::attributes::Key::Resistance)
            .unwrap_or_else(|| {
                self.inherent_resistance()
                    + f64::from(self.gear.stats().knockback_resistance)
                    + f64::from(self.horse.defense().2)
            });
        knockback_after_resistance(1., resistance)
    }

    pub(crate) fn hurt_sonic_boom(
        &mut self,
        source: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let push = if self.damage_cooldown <= COOLDOWN / 2 {
            impulse(self)
        } else {
            [0.; 2]
        };
        self.take_damage(10., push, Some(source), "minecraft:sonic_boom")
    }

    pub(crate) fn hurt_by_thorns(&mut self, knockback: [f64; 2], source: i32) -> bool {
        self.take_damage(2., knockback, Some(source), "minecraft:thorns")
    }

    pub(crate) fn hurt_by_mob(&mut self, damage: f32, knockback: [f64; 2], source: i32) -> bool {
        self.take_damage(damage, knockback, Some(source), "minecraft:mob_attack")
    }

    pub(crate) fn hurt_by_ram(&mut self, damage: f32, knockback: [f64; 2], source: i32) -> bool {
        self.take_damage(
            damage,
            knockback,
            Some(source),
            "minecraft:mob_attack_no_aggro",
        )
    }

    pub(crate) fn hurt_by_conduit(&mut self) -> bool {
        self.hazard(4., "minecraft:magic")
    }

    pub(super) fn hazard(&mut self, damage: f32, cause: &'static str) -> bool {
        let result = self.take_damage(damage, [0.; 2], None, cause);
        if self.kind == Kind::Enderman && self.health > 0. {
            let mut random = self.brain.rng();
            if random.next_bounded(10) != 0 {
                self.brain
                    .enderman
                    .escape
                    .get_or_insert(if cause == "minecraft:drown" {
                        "DROWN"
                    } else {
                        "CRITICAL_HIT"
                    });
            }
            self.brain.random = random.state().seed;
        }
        result
    }

    fn absorb_wolf_hit(&mut self, cost: f32, cause: &str) -> bool {
        if matches!(
            cause,
            "minecraft:out_of_world"
                | "minecraft:generic_kill"
                | "minecraft:cramming"
                | "minecraft:drown"
                | "minecraft:dry_out"
                | "minecraft:freeze"
                | "minecraft:in_wall"
                | "minecraft:indirect_magic"
                | "minecraft:magic"
                | "minecraft:outside_border"
                | "minecraft:starve"
                | "minecraft:thorns"
                | "minecraft:wither"
        ) {
            return false;
        }
        let Some(item) = &mut self.wolf.armor else {
            return false;
        };
        let mut rng = self.brain.rng();
        // BODY equipment is outside the four slots of #enchantable/armor.
        let wear = crate::enchantments::wear(item, cost.ceil() as u32, false, &mut rng);
        self.brain.random = rng.state().seed;
        let damage = item.damage().saturating_add(wear);
        let max = item.durability(64);
        let cracks = |n: u32| {
            let left = 1. - (n.min(max) as f32 / max as f32);
            [0.95, 0.69, 0.32].map(|threshold| left < threshold)
        };
        self.wolf.armor_cracked = cracks(item.damage()) != cracks(damage);
        if wear > 0 && damage >= max {
            self.wolf.broken_sequence = self.wolf.broken_sequence.wrapping_add(1);
            self.wolf.armor = None;
        } else if wear > 0 {
            item.set_damage(damage).expect("bounded wolf armor damage");
        }
        true
    }

    pub(crate) fn command_damage(
        &mut self,
        amount: f32,
        cause: &'static str,
        origin: Option<[f64; 3]>,
        attacker: Option<i32>,
    ) -> bool {
        let mut push = [0.; 2];
        if let Some([x, _, z]) = origin.filter(|_| !crate::armor::tags::no_knockback(cause)) {
            let dx = self.pose.pos[0] - x;
            let dz = self.pose.pos[2] - z;
            let d = dx.hypot(dz);
            if d > 1e-5 {
                push = [dx / d * f64::from(0.4f32), dz / d * f64::from(0.4f32)];
            }
        }
        self.take_damage(amount, push, attacker, cause)
    }

    fn take_damage(
        &mut self,
        damage: f32,
        direction: [f64; 2],
        attacker: Option<i32>,
        cause: &'static str,
    ) -> bool {
        if self.invulnerable
            && !matches!(cause, "minecraft:out_of_world" | "minecraft:generic_kill")
        {
            return false;
        }
        self.hurt_living(damage, direction, attacker, cause)
    }

    fn hurt_living(
        &mut self,
        damage: f32,
        direction: [f64; 2],
        attacker: Option<i32>,
        cause: &'static str,
    ) -> bool {
        self.living_hit(damage, direction, attacker, cause, false, 0)
    }

    fn living_hit(
        &mut self,
        damage: f32,
        [x, z]: [f64; 2],
        attacker: Option<i32>,
        cause: &'static str,
        reflected: bool,
        breach: u8,
    ) -> bool {
        if self.kind == Kind::Wither && !self.wither_damage(cause) {
            return false;
        }
        if self.creaking_home.is_some() && !crate::armor::tags::bypasses_invulnerability(cause) {
            return self.creaking_hit(attacker, cause);
        }
        if self.kind.guardian() {
            self.brain.guardian.forced_stroll = true;
        }
        if self.kind == Kind::Bat && self.bat_flags & 1 != 0 {
            self.brain.bat_disturbed = true;
        }
        // Axolotl.hurtServer rolls before LivingEntity's hurt cooldown.
        if self.kind == Kind::Axolotl && self.health > 0. {
            let mut random = self.brain.rng();
            if random.next_bounded(3) == 0
                && ((random.next_bounded(3) as f32) < damage
                    || self.health < self.max_health() * 0.5)
                && damage < self.health
                && self.fish.in_water
                && attacker.is_some()
                && self.fish.playing_dead == 0
            {
                self.fish.playing_dead = 200;
                self.fish.play_dead_regen = true;
            }
            self.brain.random = random.state().seed;
        }
        if self.warden.as_ref().is_some_and(|warden| warden.buried())
            && !crate::armor::tags::bypasses_invulnerability(cause)
        {
            return false;
        }
        let multiplier = self.knockback_scale();
        let (x, z) = (x * multiplier, z * multiplier);
        let power = x.hypot(z);
        if self.health <= 0. || !power.is_finite() {
            return false;
        }
        if crate::armor::tags::is_fire(cause)
            && ((!reflected && self.kind.fire_immune())
                || self.effects.level(Effect::FireResistance) > 0)
        {
            return false;
        }
        // LivingEntity.hurtServer resets inactivity even for a hit stopped
        // by the damage cooldown below.
        self.brain.no_action_time = 0;
        // Silverfish.hurtServer notifies its goal before the cooldown
        // check. ALWAYS_TRIGGERS_SILVERFISH contains only magic.
        if self.kind == Kind::Silverfish
            && self.brain.wake_friends == 0
            && (attacker.is_some() || cause == "minecraft:magic")
        {
            self.brain.wake_friends = 10; // Goal.adjustedTickDelay(20)
        }
        // Armadillo.hurtServer reduces raw damage even while unrolling.
        let damage = if self.in_shell() {
            (damage - 1.) * 0.5
        } else {
            damage
        };
        let damage = if damage < 0. {
            0.
        } else if damage.is_finite() {
            damage
        } else {
            f32::MAX
        };
        // Paper subtracts the previous raw hit before armor. A stronger hit
        // during the first half does not restart the timer or knock back again.
        let partial =
            self.damage_cooldown > COOLDOWN / 2 && !crate::armor::tags::bypasses_cooldown(cause);
        let mut cost = damage;
        if partial {
            if damage <= self.last_damage {
                return false;
            }
            cost -= self.last_damage;
        }
        // LivingEntity's freezing modifier applies after the raw hurt
        // cooldown comparison (#freeze_hurts_extra_types).
        if cause == "minecraft:freeze"
            && matches!(self.kind, Kind::Blaze | Kind::Strider | Kind::MagmaCube(_))
        {
            cost *= 5.;
        }
        // Wolf.actuallyHurt intercepts the accepted raw delta before
        // LivingEntity armor, Resistance and absorption, including the
        // final blow which breaks the armor. Hurt cooldown remains active.
        let armored_wolf = self.kind == Kind::Wolf && self.absorb_wolf_hit(cost, cause);
        if armored_wolf {
            cost = 0.;
        }
        if !crate::armor::tags::bypasses_armor(cause) {
            if self.gear.helmet()
                && matches!(
                    cause,
                    "minecraft:falling_stalactite"
                        | "minecraft:falling_anvil"
                        | "minecraft:falling_block"
                )
            {
                cost *= 0.75;
            }
            let mut armor = self.gear.stats();
            if self.kind.equine() || self.kind.nautilus() {
                let (points, toughness, _) = self.horse.defense();
                armor.armor += points;
                armor.toughness += toughness;
            }
            armor.armor += self.inherent_armor() + if self.brain.covered { 20 } else { 0 };
            if let Some(points) = self.custom_value(crate::attributes::Key::Armor) {
                armor.armor = points as i32;
            }
            if let Some(toughness) = self.custom_value(crate::attributes::Key::Toughness) {
                armor.toughness = toughness as f32;
            }
            if armor.armor > 0 {
                let armored = damage_after_armor_absorb(
                    cost,
                    armor.armor.clamp(0, 30) as f32,
                    armor.toughness.clamp(0., 20.),
                );
                cost = if breach == 0 {
                    armored
                } else {
                    Self::damage_after_breach(cost, armored, breach)
                };
            }
        }
        // Resistance and enchantment protection precede the witch modifier
        // and absorption. These reductions leave lastHurt at the raw damage.
        let bypasses_effects = matches!(cause, "starve" | "minecraft:starve");
        let resistance = self
            .effects
            .get(Effect::Resistance)
            .filter(|_| !crate::armor::tags::bypasses_invulnerability(cause))
            .map(|effect| effect.current().amplifier);
        cost = damage_after_magic_absorb(cost, resistance, 0., false, bypasses_effects);
        if !bypasses_effects {
            cost = self.after_armor_protection(cause, cost);
        }
        if self.kind == Kind::Witch
            && matches!(
                cause,
                "minecraft:magic"
                    | "minecraft:indirect_magic"
                    | "minecraft:sonic_boom"
                    | "minecraft:thorns"
            )
        {
            cost *= 0.15;
        }
        cost -= self.effects.absorb(cost);
        // Animal.actuallyHurt resets breeding only after accepting damage.
        if matches!(self.kind, Kind::Wolf | Kind::Parrot) {
            self.wolf.sitting = false;
            self.wolf.absorbed = armored_wolf;
        }
        if self.kind.farm_animal() && !armored_wolf {
            self.reset_love();
        }
        self.last_damage = damage;
        if self.kind == Kind::IronGolem {
            let max = self.max_health();
            let cracks = |health: f32| {
                [0.75, 0.5, 0.25]
                    .into_iter()
                    .filter(|&t| health / max < t)
                    .count()
            };
            self.golem.cracked |= cracks(self.health) != cracks((self.health - cost).max(0.));
        }
        if let Some(squid) = &mut self.squid {
            squid.hurt(self.kind, attacker);
        }
        if self.kind == Kind::Armadillo && !self.no_ai && self.health > cost {
            self.armadillo_hurt(attacker, cause);
        }
        self.health = (self.health - cost).max(0.);
        self.brain.revived_hit = false;
        // The region performs the event before committing loot.
        if self.health <= 0. {
            self.brain.pending_protection = !crate::armor::tags::bypasses_invulnerability(cause);
        }
        if !partial
            || self.health <= 0.
                && matches!(
                    cause,
                    "minecraft:mace_smash"
                        | "minecraft:spear"
                        | "minecraft:falling_anvil"
                        | "minecraft:falling_block"
                        | "minecraft:falling_stalactite"
                )
        {
            self.attacker = attacker;
            self.damage_projectile = None;
            self.damage_type = cause;
        }
        if !partial {
            self.damage_cooldown = COOLDOWN;
            self.hurt_ticks = 10;
            self.damage_sequence = self.damage_sequence.wrapping_add(1);
            if power > 0. {
                let [vx, vy, vz] = self.pose.motion;
                let y = if self.pose.grounded {
                    (vy * 0.5 + power).min(0.4)
                } else {
                    vy
                };
                self.pose.motion = [vx * 0.5 + x, y, vz * 0.5 + z];
            }
        }
        if self.kind.camel() {
            self.camel.startled = true;
        } else if self.kind.equine() {
            let mut rng = self.brain.rng();
            if rng.next_bounded(3) == 0 {
                self.horse.rear();
            }
            self.brain.random = rng.state().seed;
        }
        // Defer ownership changes until the region tick can move the
        // resident between groups without racing the hit publication.
        if self.kind == Kind::Shulker && self.health > 0. && self.health < self.max_health() * 0.5 {
            let mut rng = self.brain.rng();
            self.brain.shulker_teleport |= rng.next_bounded(4) == 0;
            self.brain.random = rng.state().seed;
        }
        // LivingEntity.hurtServer calls onMobHurt even for a lethal hit, a
        // zero-damage projectile, or an accepted stronger hit without a sound.
        if self.kind != Kind::Silverfish && self.effects.get(Effect::Infested).is_some() {
            self.brain.infested_hits += 1;
        }
        if self.kind.zombie()
            && let Some(id) = self.brain.prey.or(attacker)
            && id != self.id
        {
            self.brain.reinforcement_targets.push(id);
        }
        true
    }

    pub fn advance_damage(&mut self) {
        if self.brain.arrows > 0 {
            if self.brain.remove_arrow_time == 0 {
                self.brain.remove_arrow_time =
                    (30u32.saturating_sub(self.brain.arrows) * 20) as u16;
            }
            self.brain.remove_arrow_time = self.brain.remove_arrow_time.saturating_sub(1);
            if self.brain.remove_arrow_time == 0 {
                self.brain.arrows -= 1;
            }
        }
        if self.hurt_ticks > 0 {
            self.hurt_ticks -= 1;
        }
        self.damage_cooldown = self.damage_cooldown.saturating_sub(1);
    }
}

#[test]
fn fire_aspect_ignites_accepted_melee_and_preserves_longer_burns() -> std::io::Result<()> {
    let mut cow = Mob::initialize(1, [1; 16], Kind::Cow, Default::default(), false);
    let hit = |mob: &mut Mob, amount, level| {
        mob.hurt_by_weapon(
            amount,
            [0.; 2],
            7,
            "minecraft:player_attack",
            0,
            level,
            false,
        )
    };
    assert!(hit(&mut cow, 1., 2));
    assert_eq!(cow.fire_ticks, 160);
    assert!(!hit(&mut cow, 1., 4));
    assert_eq!(cow.fire_ticks, 160);
    assert!(hit(&mut cow, 2., 1));
    assert_eq!(cow.fire_ticks, 160);

    let mut blaze = Mob::initialize(2, [2; 16], Kind::Blaze, Default::default(), false);
    assert!(hit(&mut blaze, 1., 2));
    assert_eq!(blaze.fire_ticks, 0);

    let mut protected = Mob::initialize(3, [3; 16], Kind::Cow, Default::default(), false);
    protected.effects.give(
        Effect::FireResistance,
        crate::effects::Instance::visible(Effect::FireResistance, 200, 0).current(),
    )?;
    assert!(hit(&mut protected, 1., 2));
    assert_eq!(protected.fire_ticks, 0);
    assert_eq!(Mob::fire_aspect_ticks(-20, 0), -20);
    Ok(())
}

#[test]
fn breach_reduces_only_the_mitigation_of_the_accepted_melee_hit() {
    for (level, expected) in [(0, 3.), (1, 4.05), (4, 7.2), (7, 10.)] {
        let mut mob = Mob::initialize(1, [1; 16], Kind::Cow, Default::default(), false);
        mob.attributes.set(crate::attributes::Key::Armor, 20.);
        mob.attributes.set(crate::attributes::Key::Toughness, 8.);
        let health = mob.health;
        assert!(mob.hurt_by_weapon(10., [0.; 2], 7, "minecraft:mace_smash", level, 0, false));
        assert!((health - mob.health - expected).abs() < 1e-5);
        assert_eq!(mob.damage_type, "minecraft:mace_smash");
    }
}

#[test]
fn falling_blocks_keep_their_source_even_on_a_fatal_cooldown_delta() {
    for cause in [
        "minecraft:falling_anvil",
        "minecraft:falling_block",
        "minecraft:falling_stalactite",
    ] {
        let mut mob = Mob::initialize(1, [1; 16], Kind::Cow, Default::default(), false);
        assert!(mob.hurt(1., [0.; 2], None));
        assert!(mob.hurt_by_falling_block(20., 8, cause, |_| [0.; 2]));
        assert_eq!(mob.health, 0.);
        assert_eq!(mob.damage_type, cause);
        assert_eq!(mob.attacker, Some(8));
    }
}
