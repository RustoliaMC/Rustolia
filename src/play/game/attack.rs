//! The connection owns the player's attack charge and held stack. The
//! target's region checks the live bounds and applies damage atomically.
use super::*;

#[cfg(test)]
mod comparison;
mod dragon;
mod feedback;
pub(super) use feedback::particles;
pub(super) mod grace;
#[cfg(test)]
mod sweep_tests;
mod swing;
pub(super) mod weapon;
use weapon::Weapon;

#[derive(Default)]
pub(super) struct AttackState {
    since: Option<i64>,
    held: Option<String>,
    last_swing: Option<(i64, i32)>,
    pub(super) horizontal: [f64; 2],
    vertical: f64,
    received_movement: bool,
    pub(super) smash_particles: bool,
    pub(super) impulse: grace::Impulse,
}

impl AttackState {
    fn elapsed(&self, tick: i64) -> i64 {
        tick.saturating_sub(self.since.unwrap_or(tick))
    }

    pub(super) fn on_attack(&mut self, tick: i64) {
        self.since = Some(tick);
    }

    // ServerGamePacketListenerImpl records the last accepted client delta.
    // A tick with no movement packet clears it at ClientTickEnd.
    pub(super) fn moved(&mut self, from: [f64; 3], to: [f64; 3]) {
        self.horizontal = [to[0] - from[0], to[2] - from[2]];
        self.vertical = to[1] - from[1];
        self.received_movement = true;
    }

    pub(super) fn known_movement(&self) -> [f64; 3] {
        [self.horizontal[0], self.vertical, self.horizontal[1]]
    }

    pub(super) fn client_tick_end(&mut self) {
        if !self.received_movement {
            self.horizontal = [0.; 2];
            self.vertical = 0.;
        }
        self.received_movement = false;
    }
}

/// Vanilla Items and ToolMaterial defaults, including the player's base
/// damage of 1. Speed is the float modifier added to the base speed of 4.
/// The third value is Weapon.itemDamagePerAttack, independent of mining.
pub(super) fn properties(id: &str) -> (f32, f32, u32) {
    const EMPTY: (f32, f32, u32) = (1., 0., 0);
    match id {
        "minecraft:trident" => return (9., -2.9, 1),
        "minecraft:mace" => return (6., -3.4, 1),
        _ => {}
    }
    let Some((material, tool)) = id
        .strip_prefix("minecraft:")
        .and_then(|s| s.split_once('_'))
    else {
        return EMPTY;
    };
    let bonus: f32 = match material {
        "wooden" | "golden" => 0.,
        "stone" | "copper" => 1.,
        "iron" => 2.,
        "diamond" => 3.,
        "netherite" => 4.,
        _ => return EMPTY,
    };
    match tool {
        "sword" => (4. + bonus, -2.4, 1),
        "spear" => {
            let speed = match material {
                "wooden" => -2.461_538_4,
                "stone" => -2.666_666_6,
                "copper" => -2.823_529_5,
                "iron" | "golden" => -2.947_368_4,
                "diamond" => -3.047_619,
                "netherite" => -3.130_434_8,
                _ => unreachable!(),
            };
            (1. + bonus, speed, 1)
        }
        "shovel" => (2.5 + bonus, -3., 2),
        "pickaxe" => (2. + bonus, -2.8, 2),
        "hoe" => (1., (bonus - 3.).min(0.), 2),
        "axe" => match material {
            "wooden" => (7., -3.2, 2),
            "golden" => (7., -3., 2),
            "stone" | "copper" => (9., -3.2, 2),
            "iron" => (9., -3.1, 2),
            _ => (6. + bonus, -3., 2),
        },
        _ => EMPTY,
    }
}

pub(super) fn held_speed(id: &str) -> Option<f32> {
    let (_, speed, wear) = properties(id);
    (wear != 0).then_some(speed)
}

// The packet listener allows a three-block interaction buffer beyond
// AttackRange.defaultFor. Compare the closest point on the live body.
#[cfg(test)]
fn attack_range(creative: bool) -> f64 {
    let mut player = Player::default();
    player.abilities.mode = if creative {
        GameMode::Creative
    } else {
        GameMode::Survival
    };
    player.entity_reach(3.)
}

fn arthropod(kind: crate::mobs::Kind) -> bool {
    use crate::mobs::Kind;
    // The arthropod entity type tag.
    matches!(
        kind,
        Kind::Spider | Kind::CaveSpider | Kind::Silverfish | Kind::Endermite | Kind::Bee
    )
}

fn sharpness_bonus(level: f32) -> f32 {
    if level > 0. { 0.5 + 0.5 * level } else { 0. }
}

fn melee_enchantment_damage(
    registry: &RegistrySnapshot,
    item: &Item,
    player: bool,
    species: Option<crate::mobs::Kind>,
) -> f32 {
    let level = |name| f32::from(item.enchantment(name));
    let sharp_bonus = sharpness_bonus(level("sharpness"));
    let species_bonus = species.map_or(0., |kind| {
        let mut bonus = 0.;
        if kind.undead() {
            bonus += 2.5 * level("smite");
        }
        if arthropod(kind) {
            bonus += 2.5 * level("bane_of_arthropods");
        }
        bonus
    });
    let target = if player {
        Some("minecraft:player")
    } else {
        species.map(|kind| kind.id())
    };
    let impaling = target.map_or(0., |target| {
        crate::mobs::Mob::impaling_bonus(registry, item, target)
    });
    sharp_bonus + species_bonus + impaling
}

fn attack_scale(speed: f64, elapsed: i64, legacy: bool, partial_tick: f32) -> f32 {
    if legacy {
        return 1.;
    }
    let delay = (1. / speed * 20.) as f32;
    ((elapsed as f32 + partial_tick) / delay).clamp(0., 1.)
}

fn scaled_damage(base: f32, modifier: f64, charge: f32) -> f32 {
    // Attributes.ATTACK_DAMAGE uses Spigot's default maximum of 2048.
    (f64::from(base) + modifier).clamp(0., 2048.) as f32 * (0.2 + charge * charge * 0.8)
}

fn wind_burst_multiplier(level: u8) -> Option<f64> {
    // Vanilla's lookup values and linear fallback are evaluated as floats.
    Some(f64::from(match level {
        0 => return None,
        1 => 1.2f32,
        2 => 1.75,
        3 => 2.2,
        level => 1.5 + (f32::from(level) - 1.) * 0.35,
    }))
}

const WIND_BURST_RADIUS: f32 = 3.5;

fn wind_burst_packet(center: [f64; 3], particle: u32, sound: u32, impulse: Option<f64>) -> Packet {
    let mut payload = Vec::with_capacity(64);
    for coordinate in center {
        payload.extend(coordinate.to_be_bytes());
    }
    payload.extend(WIND_BURST_RADIUS.to_be_bytes());
    payload.extend(0i32.to_be_bytes()); // No block particles.
    payload.push(u8::from(impulse.is_some()));
    if let Some(vertical) = impulse {
        for axis in [0., vertical, 0.] {
            payload.extend(axis.to_be_bytes());
        }
    }
    put_varint(&mut payload, particle as usize);
    put_varint(&mut payload, sound as usize + 1);
    payload.extend([0, 1]); // Empty weighted particle list, audible source.
    Packet { id: 36, payload }
}

#[derive(Clone, Copy)]
struct Attack {
    full: bool,
    sprint: bool,
    critical: bool,
}

impl Attack {
    fn new(
        charge: f32,
        sprinting: bool,
        can_critical: bool,
        combat: &crate::config::Combat,
    ) -> Self {
        let full = charge > 0.9;
        Self {
            full,
            sprint: full && sprinting,
            critical: full && can_critical && (!combat.disable_crits_while_sprinting || !sprinting),
        }
    }

    fn damage(self, base: f32, combat: &crate::config::Combat) -> f32 {
        if self.critical {
            base * combat.critical_hit_multiplier
        } else {
            base
        }
    }

    // The knockback sound precedes the result even when the victim rejects
    // the hit. Canvas can suppress a sweep without restoring the strong sound.
    fn sounds(self, hurt: bool, eligible: bool, sweep: bool) -> impl Iterator<Item = &'static str> {
        let result = if !hurt {
            Some("minecraft:entity.player.attack.nodamage")
        } else if sweep {
            Some("minecraft:entity.player.attack.sweep")
        } else if self.critical {
            Some("minecraft:entity.player.attack.crit")
        } else if !self.full {
            Some("minecraft:entity.player.attack.weak")
        } else if !eligible {
            Some("minecraft:entity.player.attack.strong")
        } else {
            None
        };
        [
            self.sprint
                .then_some("minecraft:entity.player.attack.knockback"),
            result,
        ]
        .into_iter()
        .flatten()
    }
}

pub(super) fn climbable(view: &View, [x, y, z]: [i32; 3]) -> bool {
    let Some(block) = view.block([x, y, z]) else {
        return false;
    };
    match block.name().to_string_lossy().as_str() {
        "minecraft:ladder"
        | "minecraft:vine"
        | "minecraft:scaffolding"
        | "minecraft:weeping_vines"
        | "minecraft:weeping_vines_plant"
        | "minecraft:twisting_vines"
        | "minecraft:twisting_vines_plant"
        | "minecraft:cave_vines"
        | "minecraft:cave_vines_plant" => true,
        name if name.ends_with("_trapdoor")
            && block.property("open").is_some_and(|v| *v == "true") =>
        {
            view.block([x, y - 1, z]).is_some_and(|below| {
                *below.name() == "minecraft:ladder"
                    && below.property("facing") == block.property("facing")
            })
        }
        _ => false,
    }
}

impl Player {
    fn launch_wind_burst(&mut self, multiplier: f64, legacy_blast: bool) -> [f64; 3] {
        let levels = self.passives().blast_protection;
        let resistance = if legacy_blast {
            (1. - f64::from(levels.into_iter().max().unwrap_or(0)) * 0.15).max(0.)
        } else {
            self.attributes.explosion_multiplier(levels)
        };
        // The burst is centered at the attacker's feet, so its own eye
        // vector points straight up. It adds to MaceItem's 0.01 Y motion.
        let [x, _, z] = self.flight_motion();
        let motion = [x, f64::from(0.01f32) + multiplier * resistance, z];
        self.set_flight_motion(motion);
        self.life.state.fall_distance = 0.;
        motion
    }

    fn mace_wind_burst(&mut self, session: &mut Session<'_>, multiplier: f64) -> io::Result<()> {
        let center = self.pose.pos;
        let particle = session
            .registry
            .id("minecraft:particle_type", "minecraft:gust_emitter_large")
            .ok_or_else(|| invalid("missing Wind Burst particle"))?;
        let sound = session
            .registry
            .id(
                "minecraft:sound_event",
                "minecraft:entity.wind_charge.wind_burst",
            )
            .ok_or_else(|| invalid("missing Wind Burst sound"))?;
        if !session
            .world
            .mace_wind_burst(center, WIND_BURST_RADIUS, session.slot.id, multiplier)?
            && let Some(players) = session.world.effects.recipients.get()
        {
            players.broadcast_except(
                center,
                64.,
                wind_burst_packet(center, particle, sound, None),
                Some(session.slot.id),
            );
        }
        let motion = self.launch_wind_burst(
            multiplier,
            session.world.combat_settings().use_legacy_blast_protection,
        );
        let packet = wind_burst_packet(
            center,
            particle,
            sound,
            Some(motion[1] - f64::from(0.01f32)),
        );
        session.conn.send(packet.id, &packet.payload)?;
        session.tracked_motion(motion, false)
    }

    fn can_sweep(&self, item: &str) -> bool {
        // VanillaItemTagsProvider.SWORDS contains just the seven sword materials.
        if !self.pose.grounded || self.motion.sprint || !item.ends_with("_sword") {
            return false;
        }
        let [x, z] = self.attack.horizontal;
        let key = crate::attributes::Key::MovementSpeed;
        let speed = self
            .attributes
            .value(key, &self.native_attribute(key, self.life.armor, false));
        x * x + z * z < (f64::from(speed.max(0.) as f32) * 2.5).powi(2)
    }

    pub(super) fn attack_speed(&self) -> f64 {
        let modifier = self.inventory[self.selected]
            .as_ref()
            .and_then(|item| held_speed(&item.id))
            .unwrap_or(0.);
        self.command_value(
            crate::attributes::Key::AttackSpeed,
            self.life.effects.attack_speed().value(modifier),
        )
    }

    // Player.tick resets on a different item type, not on a durability
    // change or a switch between two stacks of the same item.
    pub(super) fn tick_attack(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if self.dead() {
            self.attack = AttackState::default();
            return Ok(());
        }
        let tick = session.slot.tick();
        let held = self.inventory[self.selected]
            .as_ref()
            .map(|stack| stack.id.as_str());
        let changed = self.attack.since.is_none() || self.attack.held.as_deref() != held;
        let legacy = session
            .world
            .combat_settings()
            .restore_old_attack_delay_mechanics;
        if changed {
            let previous = self.attack.held.as_deref().and_then(held_speed);
            self.attack.held = held.map(str::to_owned);
            if legacy || previous != held.and_then(held_speed) {
                self.sync_attack_speed(session)?;
            }
        }
        if changed || legacy || self.attack.since.is_some_and(|start| tick < start) {
            self.attack.since = Some(tick);
        }
        Ok(())
    }

    pub(super) fn plugin_attack_status(&self, session: &Session<'_>) -> (f32, bool) {
        let legacy = session.world.combat_settings().restore_old_attack_delay_mechanics;
        let elapsed = self.attack.elapsed(session.slot.tick());
        let speed = self.attack_speed();
        let critical = attack_scale(speed, elapsed, legacy, 0.5) > 0.9
            && self.can_critical_attack(session).unwrap_or(false);
        (attack_scale(speed, elapsed, legacy, 0.), critical)
    }

    // Player.canCriticalAttack already excludes sprinting. The additional
    // Canvas gate in attack cannot enable a sprinting critical hit.
    fn can_critical_attack(&self, session: &Session<'_>) -> io::Result<bool> {
        Ok(self.life.state.fall_distance > 0.
            && self.ride.is_none()
            && !self.pose.grounded
            && !self.motion.sprint
            && !self.life.effects.mobility_restricted()
            && !climbable(&session.view, self.pose.pos.map(|p| p.floor() as i32))
            && !hazards::Contact::at(session, self, false)?.water)
    }

    // The packet dispatcher already excludes dead, loading, teleporting
    // and spectator players. Piercing items use a separate attack action.
    pub(super) fn attack_entity(
        &mut self,
        session: &mut Session<'_>,
        entity: i32,
    ) -> io::Result<()> {
        self.strike(session, entity, false)
    }

    /// Resolve one melee hit. A spear stab is a full-strength strike that
    /// never sprints, critically hits or sweeps.
    fn strike(&mut self, session: &mut Session<'_>, entity: i32, stab: bool) -> io::Result<()> {
        self.tick_attack(session)?;
        let tick = session.slot.tick();
        let combat = &session.world.combat_settings();
        let spin_slot = self.spin_slot();
        let slot = spin_slot.unwrap_or(self.selected);
        let held = self.inventory[slot].as_ref();
        let id = held.map_or("", |item| item.id.as_str());
        let max_damage = if held.is_some() {
            let Some(meta) = session
                .registry
                .id("minecraft:item", id)
                .and_then(|i| session.registry.item_metadata(i))
            else {
                return Ok(());
            };
            if !meta.enabled || (id.ends_with("_spear") && !stab) {
                return Ok(());
            }
            meta.max_damage
        } else {
            0
        };
        let (damage, _, wear) = properties(id);
        let elapsed = self.attack.elapsed(tick);
        let legacy = combat.restore_old_attack_delay_mechanics;
        let speed = self.attack_speed();
        let charge = if stab {
            1.
        } else {
            attack_scale(speed, elapsed, legacy, 0.5)
        };
        let level = |name| held.map_or(0., |item| f32::from(item.enchantment(name)));
        let player = session.slot.is_player(entity);
        // Look up the victim's species only for enchantments that need it.
        let species =
            if !player && level("smite") + level("bane_of_arthropods") + level("impaling") > 0. {
                session
                    .world
                    .mob_snapshot(session.view.center)
                    .iter()
                    .flat_map(|group| group.iter())
                    .find(|mob| mob.id == entity)
                    .map(|mob| mob.kind)
            } else {
                None
            };
        let magic = charge * held.map_or(0., |item| {
            melee_enchantment_damage(session.registry, item, player, species)
        });
        let mut base = if spin_slot.is_some() {
            scaled_damage(8., 0., charge)
        } else if self.attributes.has(crate::attributes::Key::AttackDamage)
            || self.equipment_affected(crate::attributes::Key::AttackDamage)
        {
            scaled_damage(
                self.attribute_value(crate::attributes::Key::AttackDamage) as f32,
                0.,
                charge,
            )
        } else {
            scaled_damage(damage, self.life.effects.attack_damage_modifier(), charge)
        };
        let distance = self.life.state.fall_distance;
        let eye = self.entity_eye();
        let reach = self.entity_reach(session.interaction_buffer);
        // Interaction.skipAttackInteraction records the attacking player and
        // game time; `response` decides whether the hand swings.
        if let Some(response) = session.world.click_interaction(
            entity,
            session.slot.profile_id,
            true,
            session.level_time.game_time(),
        ) {
            if response {
                self.swing_interaction(session, false, true)?;
            }
            return Ok(());
        }
        // BlockAttachedEntity.skipAttackInteraction handles a player's hit
        // even at zero strength, before ordinary melee damage and wear.
        if session.world.attack_cushion(
            &session.view,
            session.slot,
            entity,
            eye,
            reach,
            self.abilities.mode,
        )? || session.world.attack_painting(
            &session.view,
            session.slot,
            entity,
            eye,
            reach,
            self.abilities.mode == GameMode::Creative,
        )? || session
            .world
            .use_frame(
                &session.view,
                session.slot,
                entity,
                eye,
                reach,
                self.abilities.mode == GameMode::Creative,
                world::FrameAction::Hit(0.),
            )?
            .is_some()
        {
            return Ok(());
        }
        let can_damage = base > 0. || magic > 0.;
        let smash = id == "minecraft:mace"
            && can_damage
            && !self.pose.grounded
            && crate::living_combat::can_mace_smash(distance as f32, self.gliding());
        let wind_burst = if smash && !self.abilities.flying {
            wind_burst_multiplier(held.map_or(0, |item| item.enchantment("wind_burst")))
        } else {
            None
        };
        if smash {
            // MaceItem modifies only the bonus (including Density). Eligibility
            // and the impact sound both use the actual fall distance.
            let distance = if combat.mace.ignore_fall_distance {
                1.
            } else if combat.mace.fall_distance_limit == -1. {
                distance
            } else {
                distance.min(combat.mace.fall_distance_limit)
            };
            base += crate::living_combat::mace_smash_bonus_damage(distance as f32)
                + level("density") * 0.5 * distance as f32;
        }
        let dragon = dragon::Target::select(session.world, entity);
        let boat = session.world.attackable_boat(&session.view, entity);
        if can_damage {
            let reply = session.world.use_stand(
                &session.view,
                session.slot,
                0,
                held,
                world::StandAction::Hit {
                    i: entity,
                    damage: base + magic,
                    reach,
                    may_build: self.abilities.mode.may_build(),
                },
            )?;
            if !matches!(reply, world::StandReply::Pass) {
                if matches!(reply, world::StandReply::Handled) {
                    self.attack.on_attack(tick);
                    if self.vulnerable() {
                        self.exhaust(session, "ATTACK", 0.1)?;
                    }
                }
                return Ok(());
            }
        }
        if can_damage
            && let Some(reply) = session.world.use_knot(
                &session.view,
                session.slot,
                false,
                world::KnotAction::Hit(entity, reach),
            )?
        {
            if !matches!(reply, world::LeadUse::Denied(_)) {
                self.attack.on_attack(tick);
                if self.vulnerable() {
                    self.exhaust(session, "ATTACK", 0.1)?;
                }
            }
            return Ok(());
        }
        let bullet = session
            .world
            .break_bullet(&session.view, entity, eye, reach, can_damage)?;
        let living = boat.is_none() && bullet.is_none();
        let attack = Attack::new(
            charge,
            self.motion.sprint && !stab,
            // EnderDragonPart delegates damage to a LivingEntity, but is
            // not itself a living target for Player.canCriticalAttack.
            charge > 0.9
                && living
                && !dragon.is_some_and(|target| target.part())
                && !stab
                && self.can_critical_attack(session)?,
            combat,
        );
        base = attack.damage(base, combat);
        let knockback = self.command_value(crate::attributes::Key::Knockback, 0.) as f32;
        let extra =
            f64::from(knockback + level("knockback")) * 0.5 + if attack.sprint { 0.5 } else { 0. };
        let (sin, cos) = crate::physics::sin_cos_degrees(self.pose.rotation[0]);
        let eligible = attack.full && !attack.critical && self.can_sweep(id);
        let sweep = eligible && !combat.disable_sweeping_edge;
        if let Some(crystal) = session.world.crystal(entity) {
            if can_damage
                && session.world.attack_crystal(
                    &session.view,
                    session.slot,
                    crystal,
                    eye,
                    reach,
                    base + magic,
                )?
            {
                self.attack.on_attack(tick);
                // Non-living targets do not trigger postHurtEnemy equipment wear.
                if self.vulnerable() {
                    self.exhaust(session, "ATTACK", 0.1)?;
                }
            }
            return Ok(());
        }
        let weapon = Weapon {
            cause: if smash {
                Some("mace_smash")
            } else if stab {
                Some("spear")
            } else {
                None
            },
            breach: level("breach") as u8,
            fire_aspect: level("fire_aspect") as u8,
            name: held.and_then(weapon::custom_name),
        };
        let hit = world::Hit {
            entity,
            player: session.slot.id,
            uuid: session.slot.profile_id,
            eye,
            reach,
            damage: base + magic,
            critical: attack.critical,
            cooled: attack_scale(speed, elapsed, legacy, 0.),
            disable_shield: id.ends_with("_axe")
                && self
                    .life
                    .active
                    .as_ref()
                    .is_none_or(|(active, _)| active.hand() == crate::consumption::Hand::Main),
            knockback: [-f64::from(sin) * extra, f64::from(cos) * extra],
            sweep: sweep.then(|| {
                let n = level("sweeping_edge");
                let sharp_bonus = sharpness_bonus(level("sharpness"));
                let ratio = self
                    .command_value(crate::attributes::Key::Sweep, f64::from(n / (n + 1.)))
                    as f32;
                world::Sweep {
                    origin: self.pose.pos,
                    direction: [-sin, cos],
                    damage: (1. + ratio * base + sharp_bonus) * charge,
                    attacker: session.slot.name.clone(),
                }
            }),
        };
        if let Some((reply, redirected)) = session.world.attack_wind(
            &session.view,
            &hit,
            self.pose.rotation,
            magic,
            session.controls,
        )? {
            for text in &reply.messages {
                session.message(text)?;
            }
            if !reply.cancelled {
                if !reply.keep_attack_charge {
                    self.attack.on_attack(tick);
                }
                if redirected {
                    // Player.makeSound excludes the attacker on a successful redirect.
                    self.attack_sound_peers(session, "minecraft:entity.player.attack.nodamage")?;
                } else if can_damage {
                    for sound in attack.sounds(false, false, false) {
                        self.attack_sound(session, sound)?;
                    }
                }
            }
            return Ok(());
        }
        let secondary = hit.sweep.clone();
        let outcome = if let Some(dragon) = dragon {
            dragon.hit(session, &hit)?
        } else if !living {
            let outcome = if let Some(key) = boat {
                session.world.hit_boat(
                    &session.view,
                    session.slot,
                    key,
                    &hit,
                    self.abilities.mode == GameMode::Creative,
                )?
            } else {
                // ShulkerBullet.hurtServer destroys the projectile on the
                // owner. Keep its former bounds for nearby sweep victims.
                bullet.map(|bounds| world::HitOutcome {
                    hurt: can_damage,
                    lost: 0.,
                    center: std::array::from_fn(|i| (bounds.min[i] + bounds.max[i]) * 0.5),
                    bounds,
                    keep_charge: false,
                    grounded: false,
                })
            };
            if let Some(accepted) = &outcome
                && accepted.hurt
                && sweep
            {
                let kills = session
                    .world
                    .sweep_mobs(&session.view, &hit, accepted.bounds)?;
                for _ in 0..kills {
                    session.time.score_mob_kill(&session.slot.name);
                }
            }
            outcome
        } else if player {
            self.attack_peer(session, hit, weapon)?
        } else {
            let result = if weapon.changes_damage() {
                let cause = match weapon.damage_type() {
                    "mace_smash" => "minecraft:mace_smash",
                    "spear" => "minecraft:spear",
                    _ => "minecraft:player_attack",
                };
                session.world.hit_mob_with_weapon(
                    &session.view,
                    hit,
                    cause,
                    weapon.breach,
                    weapon.fire_aspect,
                )?
            } else {
                session.world.hit_mob(&session.view, hit)?
            };
            result.map(|(outcome, kills)| {
                for _ in 0..kills {
                    session.time.score_mob_kill(&session.slot.name);
                }
                outcome
            })
        };
        let Some(outcome) = outcome else {
            return Ok(());
        };
        // Player.onAttack precedes hurtOrSimulate. A valid target still
        // consumes the charge when its damage cooldown blocks this hit.
        if !outcome.keep_charge {
            self.attack.on_attack(tick);
        }
        if !can_damage {
            return Ok(());
        }
        for sound in attack.sounds(outcome.hurt, eligible, sweep) {
            self.attack_sound(session, sound)?;
        }
        if !outcome.hurt {
            return Ok(());
        }
        if extra > 0. {
            self.motion.sprint = false;
            let [x, y, z] = self.flight_motion();
            self.set_flight_motion([x * 0.6, y, z * 0.6]);
        }
        // Canvas gates doSweepAttack, while attackVisualEffects still uses
        // the original sweep predicate to suppress the usual strong sound.
        if let Some(secondary) = secondary {
            for pending in session.slot.offer_sweep(entity, outcome.bounds, &secondary) {
                self.await_hit(session, pending)?;
            }
            let body = self.geometry().body(self.pose.pos);
            let center = [
                self.pose.pos[0] - f64::from(sin),
                (body.min[1] + body.max[1]) * 0.5,
                self.pose.pos[2] + f64::from(cos),
            ];
            feedback::sweep(session, center, [-sin, cos])?;
        } else if attack.critical {
            feedback::animate(session, entity, 1)?;
        }
        if magic > 0. {
            feedback::animate(session, entity, 2)?;
        }
        if smash && living {
            let center = [outcome.center[0], outcome.bounds.min[1], outcome.center[2]];
            self.smash_radial(session, entity, center, distance > 5.)?;
            self.smash(session, outcome.grounded, distance)?;
            if let Some(multiplier) = wind_burst {
                self.mace_wind_burst(session, multiplier)?;
            } else {
                self.life.state.fall_distance = 0.;
            }
        }
        // Player.itemAttackInteraction calls hurtEnemy only for living targets.
        if living {
            self.wear_equipment(session, slot, wear, max_damage)?;
        }
        if outcome.lost > 0. && outcome.lost.is_finite() {
            self.stats.custom(
                session,
                "minecraft:damage_dealt",
                (outcome.lost * 10.).round() as i32,
            );
        }
        if !session
            .world
            .visual_settings()
            .particles
            .disable_new_combat_particles
            && outcome.lost > 2.
        {
            feedback::damage_hearts(session, outcome.center, outcome.lost)?;
        }
        if self.vulnerable() {
            self.exhaust(session, "ATTACK", 0.1)?;
        }
        if player && session.flush_location_while_knockback {
            session.conn.flush_packets()?;
        }
        Ok(())
    }

    /// Keep the held stack fixed until the victim decides the hit. No tick
    /// worker waits here. Each connection also services incoming requests
    /// so simultaneous attacks cannot deadlock waiting for the other peer.
    fn attack_peer(
        &mut self,
        session: &mut Session<'_>,
        hit: world::Hit,
        weapon: Weapon,
    ) -> io::Result<Option<world::HitOutcome>> {
        let _weapon = (weapon.changes_damage() || weapon.name.is_some())
            .then(|| weapon::Offer::new(session.world, &hit, weapon));
        let Some(pending) = session.slot.offer_hit(hit, self.pose.pos) else {
            return Ok(None);
        };
        self.await_hit(session, pending)
    }

    fn await_hit(
        &mut self,
        session: &mut Session<'_>,
        mut pending: roster::combat::Pending,
    ) -> io::Result<Option<world::HitOutcome>> {
        use std::sync::mpsc::TryRecvError;
        loop {
            match pending.wait_slice(Duration::from_millis(2)) {
                Ok(outcome) => return Ok(outcome),
                Err(TryRecvError::Disconnected) => return Ok(None),
                Err(TryRecvError::Empty) => self.tick_player_hits(session)?,
            }
        }
    }
}

#[cfg(test)]
mod wind_burst_tests {
    use super::*;

    #[test]
    fn mace_wind_burst_launch_scales_and_resets_fall_distance() {
        assert_eq!(wind_burst_multiplier(0), None);
        for (level, expected) in [(1, 1.2f32), (2, 1.75), (3, 2.2), (4, 2.55)] {
            let multiplier = wind_burst_multiplier(level).unwrap();
            assert_eq!(multiplier, f64::from(expected));
            let mut player = Player::default();
            player.life.state.fall_distance = 7.;
            player.attack.impulse.smash([0., 64., 0.]);
            let motion = player.launch_wind_burst(multiplier, false);
            assert_eq!(motion, [0., f64::from(0.01f32) + multiplier, 0.]);
            assert_eq!(player.life.state.fall_distance, 0.);
            assert_eq!(player.attack.impulse.land(7., 65.), -1.);
        }
    }

    #[test]
    fn mace_wind_burst_packet_contains_vertical_impulse_only_for_the_attacker() -> io::Result<()> {
        for impulse in [None, Some(1.75)] {
            let packet = wind_burst_packet([1., 64., -2.], 5, 9, impulse);
            assert_eq!(packet.id, 36);
            let mut body = packet.payload.as_slice();
            for coordinate in [1., 64., -2.] {
                assert_eq!(f64::from_be_bytes(read(&mut body)?), coordinate);
            }
            assert_eq!(f32::from_be_bytes(read(&mut body)?), 3.5);
            assert_eq!(i32::from_be_bytes(read(&mut body)?), 0);
            assert_eq!(read::<1>(&mut body)?, [u8::from(impulse.is_some())]);
            if let Some(vertical) = impulse {
                for axis in [0., vertical, 0.] {
                    assert_eq!(f64::from_be_bytes(read(&mut body)?), axis);
                }
            }
            assert_eq!(varint(&mut body, 5)?, 5);
            assert_eq!(varint(&mut body, 5)?, 10);
            assert_eq!(body, &[0, 1]);
        }
        Ok(())
    }
}

#[test]
fn melee_trident_impaling_only_adds_damage_to_tagged_victims() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = world::World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let roster = Roster::default();
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let settings = PlaySettings::default();
    world.install_mobs(
        dir.path(),
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Trident".into(),
                id: [9; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
    let mut session = Session::new(
        &mut conn,
        &registry,
        &world,
        &slot,
        world.time.as_ref().unwrap(),
        &settings,
        view,
    );
    let mut player = Player::default();
    player.waiting = false;
    player.abilities.change_mode(GameMode::Survival, true);
    player.client_load.confirm();
    player.pose.pos = [40., 65., 40.];
    player.pose.grounded = true;
    session.refresh(&player)?;

    let mut weapon = Item::new("minecraft:trident", 1)?;
    weapon.set_levels(
        "minecraft:enchantments",
        [("minecraft:impaling", crate::nbt::Tag::Int(2))]
            .into_iter()
            .collect(),
    );
    let health = |id| {
        world
            .mob_snapshot(CENTER)
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == id)
            .unwrap()
            .health
    };
    for (kind, bonus) in [("minecraft:turtle", 5.), ("minecraft:cow", 0.)] {
        let id = world.summon(&session.view, kind, [41.5, 65., 40.])?;
        let before = health(id);
        player.inventory[0] = Some(weapon.clone());
        player.tick_attack(&mut session)?;
        player
            .attack
            .on_attack(session.slot.tick().saturating_sub(100));
        player.strike(&mut session, id, false)?;
        assert_eq!(before - health(id), 9. + bonus, "{kind}");
    }
    executor.shutdown().unwrap();
    Ok(())
}
