//! LivingEntity.hurtServer for mobs.
use super::{Kind, Mob, Strike};
use crate::armor::tags::DamageTags;
use crate::effects::Kind as Effect;
use crate::living_combat::{
    damage_after_armor_absorb, damage_after_magic_absorb, knockback_after_resistance,
};
use crate::player_data::Item;
use crate::properties::Difficulty;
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

impl Strike {
    pub(crate) fn melee_effect(
        &self,
        difficulty: Difficulty,
        effective: f32,
    ) -> Option<(Effect, crate::effects::Details)> {
        let (effect, duration) = match (self.kind, difficulty) {
            (Kind::CaveSpider, Difficulty::Normal) => (Effect::Poison, 140),
            (Kind::CaveSpider, Difficulty::Hard) => (Effect::Poison, 300),
            (Kind::WitherSkeleton, _) => (Effect::Wither, 200),
            (Kind::Husk, _) if !self.armed => (Effect::Hunger, 140 * effective as i32),
            _ => return None,
        };
        Some((
            effect,
            crate::effects::Details {
                duration,
                amplifier: 0,
                ambient: false,
                visible: true,
                icon: true,
            },
        ))
    }

    pub(crate) fn zombie_ignition(effective: f32, roll: f32) -> Option<i32> {
        (roll < effective * 0.3).then(|| 40 * effective as i32)
    }
}

impl Mob {
    pub(crate) fn record_direct(&mut self, id: i32, kind: &'static str, pos: [f64; 3]) {
        self.direct_hit = Some(super::DamageActor { id, kind, pos });
        if let Some(hit) = &mut self.criterion_hit {
            hit.direct = self.direct_hit;
        }
    }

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
    assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 2., [0., 0.], None));
    assert_eq!(mob.damage_cooldown, 20);
    for _ in 0..9 {
        mob.advance_damage();
    }
    let initial_health = mob.health;
    let initial_motion = mob.pose.motion;
    assert!(!mob.hurt(&crate::registry::terrain_registry(&[]), 2., [1., 0.], None));
    assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 5., [1., 0.], None));
    assert_eq!(mob.health, initial_health - 3.);
    assert_eq!(mob.last_damage, 5.);
    assert_eq!(mob.damage_cooldown, 11);
    assert_eq!(mob.pose.motion, initial_motion);
    assert!(!mob.hurt(&crate::registry::terrain_registry(&[]), 4., [0., 0.], None));
    mob.advance_damage();
    assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 2., [0., 0.], None));
    assert_eq!(mob.health, initial_health - 5.);
    assert_eq!(mob.damage_cooldown, 20);
    Ok(())
}

#[test]
fn generic_kill_ignores_the_previous_mob_hit() -> std::io::Result<()> {
    let mut mob = Mob::new(1, Kind::Cow, Default::default(), false)?;
    assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 6., [0.; 2], None));
    assert!(!mob.command_damage(
        &crate::registry::terrain_registry(&[]),
        4.,
        "minecraft:generic",
        None,
        None
    ));
    assert!(mob.command_damage(
        &crate::registry::terrain_registry(&[]),
        4.,
        "minecraft:generic_kill",
        None,
        None
    ));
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
    assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 5., [0.; 2], None));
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
    assert!(
        (horse.after_armor_protection(
            &crate::registry::terrain_registry(&[]),
            "minecraft:generic",
            5.
        ) - 4.2)
            .abs()
            < 1e-5
    );

    helmet.set_exact_levels(
        "minecraft:enchantments",
        [("minecraft:protection", Tag::Int(30))]
            .into_iter()
            .collect(),
    );
    mob.plugin_equipment.as_mut().unwrap()[5] = Some(Some(helmet));
    assert!(
        (mob.after_armor_protection(
            &crate::registry::terrain_registry(&[]),
            "minecraft:generic",
            10.
        ) - 2.)
            .abs()
            < 1e-5
    );
    assert_eq!(
        mob.after_armor_protection(
            &crate::registry::terrain_registry(&[]),
            "minecraft:generic_kill",
            10.
        ),
        10.
    );
    Ok(())
}

impl Mob {
    /// Enderman.hurtServer tries an indirect escape only for tagged damage
    /// while dismounted. The region tick handles the escape event and teleport.
    pub(crate) fn rejects_projectile(&mut self, registry: &RegistrySnapshot, cause: &str) -> bool {
        if self.kind != Kind::Enderman
            || self.brain.cart.is_some()
            || self.brain.mob_mount.is_some()
        {
            return false;
        }
        let tags = DamageTags::new(registry, cause);
        if !tags.has("minecraft:is_projectile") {
            return false;
        }
        if !self.invulnerable || tags.has("minecraft:bypasses_invulnerability") {
            self.brain.enderman.escape = Some("INDIRECT");
        }
        true
    }

    pub(crate) fn damage_after_breach(damage: f32, after_armor: f32, level: u8) -> f32 {
        let effectiveness = (1. - 0.15 * f32::from(level)).clamp(0., 1.);
        damage - (damage - after_armor) * effectiveness
    }

    /// Horizontal components are already scaled and point away from the hit.
    pub fn hurt(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        knockback: [f64; 2],
        attacker: Option<i32>,
    ) -> bool {
        let cause = if attacker.is_some() {
            "minecraft:player_attack"
        } else {
            "minecraft:generic"
        };
        self.take_damage(registry, damage, knockback, attacker, cause)
    }

    pub(crate) fn creative_hit(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        knockback: [f64; 2],
        attacker: i32,
    ) -> bool {
        self.hurt_living(
            registry,
            damage,
            knockback,
            Some(attacker),
            "minecraft:player_attack",
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hurt_by_weapon(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        knockback: [f64; 2],
        attacker: i32,
        cause: &'static str,
        breach: u8,
        fire_aspect: u8,
        creative: bool,
    ) -> bool {
        if (self.invulnerable
            && !creative
            && !DamageTags::new(registry, cause).has("minecraft:bypasses_invulnerability"))
            || !self.living_hit(
                registry,
                damage,
                knockback,
                Some(attacker),
                cause,
                false,
                breach,
            )
        {
            return false;
        }
        if fire_aspect > 0 && !self.kind.fire_immune() {
            self.ignite(80 * i32::from(fire_aspect));
        }
        true
    }

    /// Only a snowball against a blaze has a nonzero thrown damage amount.
    /// No zero-damage hit can pass the stronger-hit cooldown check.
    pub fn hurt_thrown(
        &mut self,
        registry: &RegistrySnapshot,
        projectile: i32,
        attacker: Option<i32>,
        knockback: [f64; 2],
    ) -> bool {
        self.thrown_damage(registry, 0., projectile, attacker, knockback)
    }

    pub(crate) fn thrown_damage(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        projectile: i32,
        attacker: Option<i32>,
        knockback: [f64; 2],
    ) -> bool {
        self.projectile_contact(
            registry,
            damage,
            projectile,
            attacker,
            knockback,
            "minecraft:thrown",
        )
    }

    pub(crate) fn projectile_contact(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        projectile: i32,
        attacker: Option<i32>,
        knockback: [f64; 2],
        cause: &'static str,
    ) -> bool {
        let full = self.full_hit(registry, cause);
        if !self.take_damage(registry, damage, knockback, attacker, cause) {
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
        registry: &RegistrySnapshot,
        amount: f32,
        projectile: i32,
        attacker: Option<i32>,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.full_hit(registry, "minecraft:indirect_magic");
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(registry, amount, push, attacker, "minecraft:indirect_magic") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_unowned_fangs(
        &mut self,
        registry: &RegistrySnapshot,
        projectile: i32,
    ) -> bool {
        let full = self.full_hit(registry, "minecraft:magic");
        if !self.take_damage(registry, 6., [0.; 2], None, "minecraft:magic") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_firework(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        projectile: i32,
        owner: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.full_hit(registry, "minecraft:fireworks");
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(
            registry,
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
    pub fn hurt_void(&mut self, registry: &RegistrySnapshot) -> bool {
        self.hurt_void_with_amount(registry, 4.)
    }

    pub(crate) fn hurt_void_with_amount(
        &mut self,
        registry: &RegistrySnapshot,
        amount: f32,
    ) -> bool {
        self.hazard(registry, amount, "minecraft:out_of_world")
    }

    pub(crate) fn hurt_arrow(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        owner: Option<i32>,
        owner_kind: Option<&str>,
        projectile: i32,
        trident: bool,
        creative: bool,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let cause = if trident {
            "minecraft:trident"
        } else {
            "minecraft:arrow"
        };
        if self.invulnerable
            && !creative
            && !DamageTags::new(registry, cause).has("minecraft:bypasses_invulnerability")
            || self.kind == Kind::Shulker && self.brain.peek == 0
            || self.wither_friend_damage(registry, owner_kind)
        {
            return false;
        }
        let full = self.full_hit(registry, cause);
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.hurt_living(registry, damage, push, owner, cause) {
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
        registry: &RegistrySnapshot,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.full_hit(registry, "minecraft:wind_charge");
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(registry, 1., push, owner, "minecraft:wind_charge") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_wither_skull(
        &mut self,
        registry: &RegistrySnapshot,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let (amount, cause) = if owner.is_some() {
            (8., "minecraft:wither_skull")
        } else {
            (5., "minecraft:magic")
        };
        let full = self.full_hit(registry, cause);
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(registry, amount, push, owner, cause) {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_large_fireball(
        &mut self,
        registry: &RegistrySnapshot,
        owner: Option<i32>,
        projectile: i32,
        player: bool,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let cause = if owner.is_some() {
            "minecraft:fireball"
        } else {
            "minecraft:unattributed_fireball"
        };
        let full = self.full_hit(registry, cause);
        let push = if full { impulse(self) } else { [0.; 2] };
        let reflected = self.kind == Kind::Ghast && player;
        if self.invulnerable
            && !DamageTags::new(registry, cause).has("minecraft:bypasses_invulnerability")
            || !self.living_hit(
                registry,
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
        registry: &RegistrySnapshot,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let cause = if owner.is_some() {
            "minecraft:fireball"
        } else {
            "minecraft:unattributed_fireball"
        };
        let full = self.full_hit(registry, cause);
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(registry, 5., push, owner, cause) {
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
        registry: &RegistrySnapshot,
        owner: Option<i32>,
        projectile: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let full = self.full_hit(registry, "minecraft:mob_projectile");
        let push = if full { impulse(self) } else { [0.; 2] };
        if !self.take_damage(registry, 4., push, owner, "minecraft:mob_projectile") {
            return false;
        }
        if full {
            self.damage_projectile = Some(projectile);
        }
        true
    }

    pub(crate) fn hurt_by_falling_block(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        source: i32,
        cause: &'static str,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let push = if self.full_hit(registry, cause) {
            impulse(self)
        } else {
            [0.; 2]
        };
        // This entity is both the direct and causing entity. It grants
        // no player kill credit and is not an indirect projectile.
        self.take_damage(registry, damage, push, Some(source), cause)
    }

    pub(crate) fn hurt_creeper_blast(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        entity: i32,
    ) {
        // Both direct and indirect sources resolve to the Creeper itself.
        // ServerExplosion supplies the independent exposure-scaled impulse.
        self.take_damage(
            registry,
            damage,
            [0.; 2],
            Some(entity),
            "minecraft:player_explosion",
        );
    }

    pub(crate) fn hurt_lightning(&mut self, registry: &RegistrySnapshot) {
        // eventEntityDamager is only a Bukkit attribution. The vanilla
        // damage type has no attacker, no knockback and no fire tag.
        let damage = if self.kind == Kind::Turtle {
            f32::MAX
        } else {
            5.
        };
        self.hazard(registry, damage, "minecraft:lightning_bolt");
    }

    pub(crate) fn hurt_pillar(&mut self, registry: &RegistrySnapshot, damage: f32) {
        self.hazard(registry, damage, "minecraft:explosion");
    }

    pub(crate) fn hurt_anchor(&mut self, registry: &RegistrySnapshot, damage: f32) {
        self.hazard(registry, damage, "minecraft:bad_respawn_point");
    }

    /// The directly damaging entity and the player who shattered it
    /// have separate network identities. ServerExplosion applies the push.
    pub(crate) fn hurt_crystal(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        crystal: i32,
        attacker: i32,
    ) -> bool {
        let cause = (attacker > 0).then_some(attacker);
        let kind = if cause.is_some() {
            "minecraft:player_explosion"
        } else {
            "minecraft:explosion"
        };
        let full = self.full_hit(registry, kind);
        let accepted = self.take_damage(registry, damage, [0.; 2], cause, kind);
        if accepted && full {
            self.damage_projectile = Some(crystal);
        }
        accepted
    }

    pub(crate) fn knockback_scale(&self) -> f64 {
        let resistance = self
            .custom_value(crate::attributes::Key::Resistance)
            .unwrap_or_else(|| {
                self.inherent_resistance()
                    + f64::from(self.armor_stats().knockback_resistance)
                    + f64::from(self.horse.defense().2)
            });
        if self.filled_sulfur_cube() {
            1. - resistance.clamp(-2., 1.)
        } else {
            knockback_after_resistance(1., resistance)
        }
    }

    pub(crate) fn hurt_sonic_boom(
        &mut self,
        registry: &RegistrySnapshot,
        source: i32,
        impulse: impl FnOnce(&mut Self) -> [f64; 2],
    ) -> bool {
        let push = if self.full_hit(registry, "minecraft:sonic_boom") {
            impulse(self)
        } else {
            [0.; 2]
        };
        self.take_damage(registry, 10., push, Some(source), "minecraft:sonic_boom")
    }

    pub(crate) fn hurt_by_thorns(
        &mut self,
        registry: &RegistrySnapshot,
        knockback: [f64; 2],
        source: i32,
    ) -> bool {
        self.take_damage(registry, 2., knockback, Some(source), "minecraft:thorns")
    }

    pub(crate) fn hurt_by_mob(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        knockback: [f64; 2],
        source: i32,
    ) -> bool {
        self.take_damage(
            registry,
            damage,
            knockback,
            Some(source),
            "minecraft:mob_attack",
        )
    }

    pub(crate) fn hurt_by_strike(
        &mut self,
        registry: &RegistrySnapshot,
        hit: &Strike,
        push: [f64; 2],
    ) -> bool {
        !self.wither_friend_damage(registry, Some(hit.kind.id()))
            && self.hurt_by_mob(registry, hit.damage, push, hit.source)
    }

    pub(crate) fn hurt_by_ram(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        knockback: [f64; 2],
        source: i32,
    ) -> bool {
        self.take_damage(
            registry,
            damage,
            knockback,
            Some(source),
            "minecraft:mob_attack_no_aggro",
        )
    }

    pub(crate) fn hurt_by_conduit(&mut self, registry: &RegistrySnapshot) -> bool {
        self.hazard(registry, 4., "minecraft:magic")
    }

    pub(super) fn hazard(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        cause: &'static str,
    ) -> bool {
        let result = self.take_damage(registry, damage, [0.; 2], None, cause);
        if self.kind == Kind::Enderman && self.health > 0. {
            let mut random = self.brain.rng();
            if random.next_bounded(10) != 0 {
                self.brain.enderman.escape.get_or_insert(
                    if DamageTags::new(registry, cause).has("minecraft:is_drowning") {
                        "DROWN"
                    } else {
                        "CRITICAL_HIT"
                    },
                );
            }
            self.brain.random = random.state().seed;
        }
        result
    }

    fn absorb_wolf_hit(&mut self, cost: f32) -> bool {
        let Some(item) = &mut self.wolf.armor else {
            return false;
        };
        self.wolf.armor_cracked = false;
        let max = item.durability(64);
        if max == 0 {
            return true;
        }
        let mut rng = self.brain.rng();
        // BODY equipment is outside the four slots of #enchantable/armor.
        let amount = cost.ceil() as i32;
        let wear = crate::enchantments::wear(item, amount as u32, false, &mut rng) as i32;
        self.brain.random = rng.state().seed;
        if wear == 0 {
            return true;
        }
        let wear = crate::play::WorldAccess::entity_item_damage(self.id, self.uuid, item, wear);
        let Some(wear) = wear.filter(|wear| *wear != 0) else {
            return true;
        };
        let before = item.damage().min(max);
        let damage = ((before as i32).wrapping_add(wear).max(0) as u32).min(max);
        let cracks = |n: u32| {
            let left = 1. - (n.min(max) as f32 / max as f32);
            [0.95, 0.69, 0.32].map(|threshold| left < threshold)
        };
        self.wolf.armor_cracked = cracks(before) != cracks(damage);
        if damage == max {
            self.wolf.broken_sequence = self.wolf.broken_sequence.wrapping_add(1);
            self.wolf.armor = None;
        } else {
            item.set_damage(damage).expect("bounded wolf armor damage");
        }
        true
    }

    pub(crate) fn command_damage(
        &mut self,
        registry: &RegistrySnapshot,
        amount: f32,
        cause: &'static str,
        origin: Option<[f64; 3]>,
        attacker: Option<i32>,
    ) -> bool {
        let mut push = [0.; 2];
        if let Some([x, _, z]) = origin {
            let dx = self.pose.pos[0] - x;
            let dz = self.pose.pos[2] - z;
            let d = dx.hypot(dz);
            if d > 1e-5 {
                push = [dx / d * f64::from(0.4f32), dz / d * f64::from(0.4f32)];
            }
        }
        self.take_damage(registry, amount, push, attacker, cause)
    }

    fn full_hit(&self, registry: &RegistrySnapshot, cause: &str) -> bool {
        self.damage_cooldown <= COOLDOWN / 2
            || DamageTags::new(registry, cause).has("minecraft:bypasses_cooldown")
    }

    fn take_damage(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        direction: [f64; 2],
        attacker: Option<i32>,
        cause: &'static str,
    ) -> bool {
        if self.invulnerable
            && !DamageTags::new(registry, cause).has("minecraft:bypasses_invulnerability")
        {
            return false;
        }
        self.hurt_living(registry, damage, direction, attacker, cause)
    }

    fn hurt_living(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        direction: [f64; 2],
        attacker: Option<i32>,
        cause: &'static str,
    ) -> bool {
        self.living_hit(registry, damage, direction, attacker, cause, false, 0)
    }

    fn living_hit(
        &mut self,
        registry: &RegistrySnapshot,
        damage: f32,
        [x, z]: [f64; 2],
        attacker: Option<i32>,
        cause: &'static str,
        reflected: bool,
        breach: u8,
    ) -> bool {
        let tags = DamageTags::new(registry, cause);
        if self.filled_sulfur_cube() && self.health > 0. {
            if tags.has("minecraft:is_fire") {
                self.prime_sulfur_cube(false);
            } else if tags.has("minecraft:is_explosion") {
                self.prime_sulfur_cube(true);
            }
            if tags.has("minecraft:sulfur_cube_with_block_immune_to") {
                if !tags.has("minecraft:no_knockback") && x.hypot(z) > 0. && damage.is_finite() {
                    let source = attacker.and_then(crate::play::WorldAccess::sulfur_hit_source);
                    self.sulfur_hit_impulse([x, z], damage, source);
                }
                return true;
            }
            if self.sulfur_primed() && !tags.has("minecraft:bypasses_invulnerability") {
                return false;
            }
        }
        if self.kind == Kind::Wither && !self.wither_damage(registry, cause) {
            return false;
        }
        if self.creaking_home.is_some() && !tags.has("minecraft:bypasses_invulnerability") {
            return self.creaking_hit(attacker, cause);
        }
        if self.kind.guardian() {
            self.brain.guardian.forced_stroll = true;
        }
        if self.kind == Kind::Bat && self.bat_flags & 1 != 0 {
            self.brain.bat_disturbed = true;
        }
        // Axolotl.hurtServer rolls before LivingEntity's hurt cooldown.
        if self.kind == Kind::Axolotl && !self.no_ai && self.health > 0. {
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
            && !tags.has("minecraft:bypasses_invulnerability")
        {
            return false;
        }
        // Mobs with a shield equipped guard the front half-plane. Test
        // direction before resistance or #no_knockback removes the impulse.
        if !tags.has("minecraft:bypasses_shield") && (x != 0. || z != 0.) {
            let yaw = f64::from(self.pose.rotation[0]).to_radians();
            if z * yaw.cos() - x * yaw.sin() < 0.
                && (0..2).any(|slot| {
                    self.equipped_item(slot)
                        .is_some_and(|item| item.id == "minecraft:shield")
                })
            {
                return false;
            }
        }
        let multiplier = if tags.has("minecraft:no_knockback") {
            0.
        } else {
            self.knockback_scale()
        };
        let (x, z) = (x * multiplier, z * multiplier);
        let power = x.hypot(z);
        if self.health <= 0. || !power.is_finite() {
            return false;
        }
        if tags.has("minecraft:is_fire")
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
            && (attacker.is_some() || tags.has("minecraft:always_triggers_silverfish"))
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
            self.damage_cooldown > COOLDOWN / 2 && !tags.has("minecraft:bypasses_cooldown");
        let mut cost = damage;
        if partial {
            if damage <= self.last_damage {
                return false;
            }
            cost -= self.last_damage;
        }
        // LivingEntity's freezing modifier applies after the raw hurt
        // cooldown comparison (#freeze_hurts_extra_types).
        if tags.has("minecraft:is_freezing")
            && matches!(self.kind, Kind::Blaze | Kind::Strider | Kind::MagmaCube(_))
        {
            cost *= 5.;
        }
        // Wolf.actuallyHurt intercepts the accepted raw delta before
        // LivingEntity armor, Resistance and absorption, including the
        // final blow which breaks the armor. Hurt cooldown remains active.
        let armored_wolf = self.kind == Kind::Wolf
            && !tags.has("minecraft:bypasses_wolf_armor")
            && self.absorb_wolf_hit(cost);
        if armored_wolf {
            cost = 0.;
        }
        if !tags.has("minecraft:bypasses_armor") {
            if tags.has("minecraft:damages_helmet") && self.equipped_item(5).is_some() {
                cost *= 0.75;
            }
            let mut armor = self.armor_stats();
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
        let bypasses_effects = tags.has("minecraft:bypasses_effects");
        let resistance = self
            .effects
            .get(Effect::Resistance)
            .filter(|_| !tags.has("minecraft:bypasses_resistance"))
            .map(|effect| effect.current().amplifier);
        cost = damage_after_magic_absorb(cost, resistance, 0., false, bypasses_effects);
        if !bypasses_effects {
            cost = self.after_armor_protection(registry, cause, cost);
        }
        if self.kind == Kind::Witch && tags.has("minecraft:witch_resistant_to") {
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
        self.criterion_hit = attacker.map(|attacker| super::CriterionHit {
            attacker,
            cause,
            dealt: damage,
            taken: damage,
            direct: None,
        });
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
            self.brain.pending_protection = !tags.has("minecraft:bypasses_invulnerability");
        }
        // A lethal cooldown delta owns the death source even without a new hurt packet.
        if !partial || self.health <= 0. {
            self.direct_hit = None;
            self.attacker = attacker;
            self.damage_type = cause;
        }
        if !partial {
            self.damage_projectile = None;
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
        self.kill_credit = self
            .kill_credit
            .and_then(|(uuid, ticks)| (ticks > 1).then(|| (uuid, ticks - 1)));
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
            &crate::registry::terrain_registry(&[]),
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
    assert_eq!(protected.fire_ticks, 160);
    Ok(())
}

#[test]
fn breach_reduces_only_the_mitigation_of_the_accepted_melee_hit() {
    for (level, expected) in [(0, 3.), (1, 4.05), (4, 7.2), (7, 10.)] {
        let mut mob = Mob::initialize(1, [1; 16], Kind::Cow, Default::default(), false);
        mob.attributes.set(crate::attributes::Key::Armor, 20.);
        mob.attributes.set(crate::attributes::Key::Toughness, 8.);
        let health = mob.health;
        assert!(mob.hurt_by_weapon(
            &crate::registry::terrain_registry(&[]),
            10.,
            [0.; 2],
            7,
            "minecraft:mace_smash",
            level,
            0,
            false
        ));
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
        assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 1., [0.; 2], None));
        assert!(mob.hurt_by_falling_block(
            &crate::registry::terrain_registry(&[]),
            20.,
            8,
            cause,
            |_| [0.; 2]
        ));
        assert_eq!(mob.health, 0.);
        assert_eq!(mob.damage_type, cause);
        assert_eq!(mob.attacker, Some(8));
    }
}

#[cfg(test)]
mod wither_friend_tests {
    use super::*;

    #[test]
    fn wither_rejects_undead_melee_and_projectiles_above_half_health() -> std::io::Result<()> {
        let registry = crate::registry::terrain_registry(&[]);
        let mut boss = Mob::new(1, Kind::Wither, Default::default(), false)?;
        let health = boss.health;
        let strike = Strike {
            kind: Kind::WitherSkeleton,
            dimensions: [0.7, 2.4],
            damage: 8.,
            target: boss.id,
            source: 2,
            uuid: [2; 16],
            pose: Default::default(),
            health: 20.,
            burning: false,
            armed: true,
            trial_knockback: false,
            baby_zombie: false,
        };
        assert!(!boss.hurt_by_strike(&registry, &strike, [0.; 2]));
        for trident in [false, true] {
            assert!(!boss.hurt_arrow(
                &registry,
                8.,
                Some(2),
                Some("minecraft:drowned"),
                3,
                trident,
                false,
                |_| [0.; 2]
            ));
        }
        assert_eq!(boss.health, health);
        assert_eq!(boss.wither.as_ref().unwrap().destroy, 0);
        assert!(boss.hurt_arrow(
            &registry,
            8.,
            Some(2),
            Some("minecraft:pillager"),
            3,
            false,
            false,
            |_| [0.; 2]
        ));
        assert!(boss.health < health);
        Ok(())
    }
}

#[test]
fn enderman_projectile_rejection_follows_damage_tags_and_mounts() -> std::io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let mut mob = Mob::initialize(1, [1; 16], Kind::Enderman, Default::default(), false);
    for cause in [
        "arrow",
        "trident",
        "thrown",
        "mob_projectile",
        "wind_charge",
        "wither_skull",
        "fireball",
        "unattributed_fireball",
    ] {
        assert!(mob.rejects_projectile(&registry, cause), "{cause}");
        assert_eq!(mob.brain.enderman.escape.take(), Some("INDIRECT"));
        mob.brain.cart = Some(2);
        assert!(!mob.rejects_projectile(&registry, cause));
        mob.brain.cart = None;
        mob.brain.mob_mount = Some(3);
        assert!(!mob.rejects_projectile(&registry, cause));
        mob.brain.mob_mount = None;
        assert_eq!(mob.brain.enderman.escape, None);
    }
    for cause in [
        "player_explosion",
        "explosion",
        "indirect_magic",
        "magic",
        "spit",
    ] {
        assert!(!mob.rejects_projectile(&registry, cause), "{cause}");
    }
    assert_eq!(mob.brain.enderman.escape, None);
    Ok(())
}

#[test]
fn turtle_explicit_lightning_damage_preserves_amount_and_bolt_is_lethal() {
    let registry = crate::registry::terrain_registry(&[]);
    let mut turtle = Mob::initialize(1, [1; 16], Kind::Turtle, Default::default(), false);
    let health = turtle.health;
    assert!(turtle.command_damage(&registry, 1., "minecraft:lightning_bolt", None, None));
    assert_eq!(turtle.health, health - 1.);
    turtle.hurt_lightning(&registry);
    assert!(turtle.health <= 0.);
}

#[test]
fn disabled_axolotl_does_not_roll_or_request_play_dead() {
    let registry = crate::registry::terrain_registry(&[]);
    let mut enabled = Mob::initialize(1, [1; 16], Kind::Axolotl, Default::default(), false);
    enabled.fish.in_water = true;
    enabled.brain.random = (0..100)
        .find(|&seed| {
            enabled.brain.random = seed;
            enabled.brain.rng().next_bounded(3) == 0
        })
        .unwrap();
    let mut disabled = enabled.clone();
    disabled.no_ai = true;
    let seed = disabled.brain.random;
    for mob in [&mut enabled, &mut disabled] {
        assert!(mob.command_damage(&registry, 3., "minecraft:player_attack", None, Some(7)));
    }
    assert_eq!(enabled.fish.playing_dead, 200);
    assert!(enabled.fish.play_dead_regen);
    assert_eq!(disabled.fish.playing_dead, 0);
    assert!(!disabled.fish.play_dead_regen);
    assert_eq!(disabled.brain.random, seed);
}

#[test]
fn accepted_mace_smash_records_computed_overkill_damage() {
    let registry = crate::registry::terrain_registry(&[]);
    let mut cow = Mob::initialize(1, [1; 16], Kind::Cow, Default::default(), false);
    assert!(cow.hurt_by_weapon(
        &registry,
        100.,
        [0.; 2],
        7,
        "minecraft:mace_smash",
        0,
        0,
        false
    ));
    let hit = cow.criterion_hit.unwrap();
    assert_eq!(
        (hit.attacker, hit.cause, hit.dealt),
        (7, "minecraft:mace_smash", 100.)
    );
    assert!(!cow.hurt_by_weapon(
        &registry,
        100.,
        [0.; 2],
        7,
        "minecraft:mace_smash",
        0,
        0,
        false
    ));
}
