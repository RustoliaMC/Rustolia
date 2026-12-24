use super::{
    advancements::gameplay::{
        Damage as CriterionDamage, Entity as CriterionEntity, OwnerEvent, Source as CriterionSource,
    },
    *,
};
use crate::effects::{ActiveEffects, Kind};
use crate::living_combat::knockback_after_resistance;
use crate::player_data::{Exposure, FoodChange, Vitals};

mod anchor;
mod arrow;
#[cfg(test)]
mod bed_comparison;
pub(super) mod bed_spawn;
mod breach;
mod combat_tracker;
mod credit;
mod death;
pub(super) mod end;
mod farmland;
mod fireball;
pub(super) mod players;
mod protection;
#[cfg(test)]
mod scoreboard;
mod splash;
mod strikes;

fn powder_fall_sound(distance: f64) -> Option<&'static str> {
    if distance >= 7. {
        Some("minecraft:entity.player.big_fall")
    } else if distance >= 4. {
        Some("minecraft:entity.player.small_fall")
    } else {
        None
    }
}

impl PlaySettings {
    // Hunger and meals enter through life_event. Cake calls the controls
    // provider directly on its owner, so join the two listeners here.
    pub(in crate::play) fn install_food_controls(&mut self, players: PlayerEntities) {
        let Some(handler) = self.food_level_change_events.take() else {
            return;
        };
        let previous = self.controls.take();
        self.controls = Some(Arc::new(move |id, action| {
            let PlayerControl::Food { level, item } = action else {
                return previous
                    .as_ref()
                    .map_or_else(ControlReply::default, |f| f(id, action));
            };
            let mut reply = previous.as_ref().map_or_else(ControlReply::default, |f| {
                f(
                    id,
                    PlayerControl::Food {
                        level,
                        item: item.clone(),
                    },
                )
            });
            if !reply.cancelled
                && let Some(world) = players.dimension(id)
            {
                let proposed = match reply.life {
                    Some(LifeChange::Food(value)) => value,
                    _ => level,
                };
                match handler(GameplayActor { world, id }, proposed, item.as_ref()) {
                    Some(value) => reply.life = Some(LifeChange::Food(value)),
                    None => reply.cancelled = true,
                }
            }
            reply
        }));
    }
}

#[derive(Clone, Copy)]
enum Impact<'a> {
    Command(&'a command::mailbox::harm::Hit),
    BlockBlast([f64; 3], Option<u32>),
    PluginBlast(crate::play::PluginExplosionSource, [f64; 3], Option<(i32, [u8; 16], &'a str)>),
    Creeper(&'a controls::CreeperSource),
    Tnt(crate::play::TntSource, Option<(i32, [u8; 16], &'a str)>),
    Crystal(controls::CrystalSource, Option<(i32, [u8; 16], &'a str)>),
    Falling(controls::FallingSource),
    Mob(&'a crate::mobs::Strike, roster::MobContact),
    Fangs(
        &'a crate::mobs::Strike,
        (i32, [u8; 16], crate::auxiliary::EntityPose),
    ),
    Bullet(&'a world::BulletHit),
    Fireball(&'a world::FireballHit),
    Wind(&'a crate::play::WindContact, Option<&'a str>),
    Arrow(&'a crate::play::ArrowSource, Option<&'a str>),
    Lightning(crate::play::LightningSource),
    Dragon(&'a strikes::DragonHit),
    Potion(&'a roster::Splash),
    Pearl(i32, [u8; 16]),
    Firework(&'a FireworkSource, Option<(i32, &'a str)>),
    Player(&'a roster::combat::Request, &'a attack::weapon::Weapon),
}

impl Impact<'_> {
    fn event_source(self) -> Option<crate::play::CommandDamageSource> {
        match self {
            Self::Command(hit) => Some(hit.event()),
            Self::PluginBlast(source, ..) => Some(crate::play::CommandDamageSource {
                direct: Some(source.actor?),
                cause: source.cause_actor,
                at: None,
            }),
            _ => None,
        }
    }

    fn player_source(self, victim: i32) -> Option<i32> {
        match self {
            Self::Command(hit) => hit.cause_player().map(|target| target.actor.id),
            Self::Player(request, _) => Some(request.hit.player),
            Self::Crystal(_, owner) | Self::Tnt(_, owner) | Self::PluginBlast(_, _, owner) => owner.map(|(id, ..)| id),
            Self::Arrow(hit, _) if hit.player => Some(hit.owner),
            Self::Fireball(hit) if hit.player() => Some(hit.owner),
            Self::Wind(hit, _) if hit.shooter_mob.is_none() && hit.owner > 0 => Some(hit.owner),
            Self::Firework(rocket, owner) => owner
                .map(|(id, _)| id)
                .or_else(|| rocket.attached.then_some(victim)),
            Self::Potion(hit) => hit.shooter.as_ref().map(|player| player.id),
            _ => None,
        }
    }
}

fn criterion_actor(
    session: &Session<'_>,
    id: i32,
    kind: &'static str,
    pos: [f64; 3],
) -> CriterionEntity {
    let players = session.slot.roster.entities_for(session.world.dimension());
    if let Some(player) = players
        .plugin_player_uuid(id)
        .and_then(|uuid| players.loot_player(uuid))
    {
        return CriterionEntity::Player(Arc::new(player));
    }
    if let Some(mob) = session
        .world
        .mob_snapshot(session.view.center)
        .iter()
        .flat_map(|group| group.iter())
        .find(|mob| mob.id == id)
    {
        return CriterionEntity::mob(mob);
    }
    CriterionEntity::identity(id, kind, pos)
}

fn criterion_source(
    session: &Session<'_>,
    cause: &'static str,
    impact: Option<Impact<'_>>,
    origin: Option<[f64; 3]>,
    breath: Option<i32>,
) -> CriterionSource {
    let actor = |id, kind, pos| criterion_actor(session, id, kind, pos);
    let mob = |id, data: &crate::play::HitMob| actor(id, data.kind, data.pose.pos);
    let player = |id| actor(id, "minecraft:player", origin.unwrap_or_default());
    let identity = CriterionEntity::identity;
    let command = |(id, _, kind, pos): crate::play::CommandDamageActor| actor(id, kind, pos);
    let (attacker, projectile, direct) = match impact {
        Some(Impact::Command(hit)) => {
            let source = hit.event();
            let direct = source.cause.map(|(id, ..)| id) == source.direct.map(|(id, ..)| id);
            (
                source.cause.map(command),
                source.direct.filter(|_| !direct).map(command),
                direct,
            )
        }
        Some(Impact::Player(request, _)) => (Some(player(request.hit.player)), None, true),
        Some(Impact::Mob(hit, roster::MobContact::Spit(id, _, pose))) => (
            Some(actor(hit.source, hit.kind.id(), hit.pose.pos)),
            Some(identity(id, "minecraft:llama_spit", pose.pos)),
            false,
        ),
        Some(Impact::Mob(hit, _)) => (
            Some(actor(hit.source, hit.kind.id(), hit.pose.pos)),
            None,
            true,
        ),
        Some(Impact::Dragon(hit)) => (
            Some(actor(hit.source, "minecraft:ender_dragon", hit.origin)),
            None,
            true,
        ),
        Some(Impact::Creeper(hit)) => (
            Some(actor(hit.id, "minecraft:creeper", hit.pose.pos)),
            None,
            true,
        ),
        Some(Impact::Arrow(hit, _)) => {
            let kind = match hit.ammo.id.as_str() {
                "minecraft:trident" => "minecraft:trident",
                "minecraft:spectral_arrow" => "minecraft:spectral_arrow",
                _ => "minecraft:arrow",
            };
            let owner = hit
                .shooter_mob
                .as_ref()
                .map(|data| mob(hit.owner, data))
                .or_else(|| (hit.player && hit.owner > 0).then(|| player(hit.owner)));
            (owner, Some(identity(hit.id, kind, hit.pose.pos)), false)
        }
        Some(Impact::Fireball(hit)) => {
            let kind = if hit.wither.is_some() {
                "minecraft:wither_skull"
            } else if hit.power.is_some() {
                "minecraft:fireball"
            } else {
                "minecraft:small_fireball"
            };
            let owner = hit
                .shooter_mob
                .as_ref()
                .map(|data| mob(hit.owner, data))
                .or_else(|| hit.player().then(|| player(hit.owner)));
            (owner, Some(identity(hit.id, kind, hit.pose.pos)), false)
        }
        Some(Impact::Wind(hit, _)) => {
            let kind = if hit.breeze {
                "minecraft:breeze_wind_charge"
            } else {
                "minecraft:wind_charge"
            };
            let owner = hit
                .shooter_mob
                .as_ref()
                .map(|data| mob(hit.owner, data))
                .or_else(|| (hit.owner > 0).then(|| player(hit.owner)));
            (owner, Some(identity(hit.id, kind, hit.pose.pos)), false)
        }
        Some(Impact::Firework(hit, owner)) => (
            owner
                .map(|(id, _)| player(id))
                .or_else(|| hit.villager.as_ref().map(|(id, data)| mob(*id, data)))
                .or_else(|| hit.attached.then(|| player(session.slot.id))),
            Some(identity(hit.id, "minecraft:firework_rocket", hit.pose.pos)),
            false,
        ),
        Some(Impact::Tnt(hit, owner)) => (
            owner.map(|(id, ..)| player(id)),
            Some(identity(
                hit.id,
                if hit.minecart {
                    "minecraft:tnt_minecart"
                } else {
                    "minecraft:tnt"
                },
                hit.pose.pos,
            )),
            false,
        ),
        Some(Impact::Crystal((id, _, pos, _), owner)) => (
            owner.map(|(id, ..)| player(id)),
            Some(identity(id, "minecraft:end_crystal", pos)),
            false,
        ),
        Some(Impact::Falling((id, _, pose, _, _))) => {
            let entity = identity(id, "minecraft:falling_block", pose.pos);
            (Some(entity), None, true)
        }
        Some(Impact::Fangs(hit, (id, _, pose))) => (
            (hit.source > 0).then(|| actor(hit.source, hit.kind.id(), hit.pose.pos)),
            Some(identity(id, "minecraft:evoker_fangs", pose.pos)),
            false,
        ),
        Some(Impact::Bullet(hit)) => (
            hit.owner
                .map(|(id, ..)| actor(id, "minecraft:shulker", hit.pose.pos)),
            Some(identity(hit.id, "minecraft:shulker_bullet", hit.pose.pos)),
            false,
        ),
        Some(Impact::Potion(hit)) => (
            hit.shooter
                .as_ref()
                .map(|p| player(p.id))
                .or_else(|| breath.map(|id| actor(id, "minecraft:ender_dragon", hit.point))),
            Some(identity(
                hit.projectile,
                match hit.cause {
                    crate::play::EffectCause::AreaEffectCloud { .. } => {
                        "minecraft:area_effect_cloud"
                    }
                    _ => "minecraft:splash_potion",
                },
                hit.point,
            )),
            false,
        ),
        Some(Impact::PluginBlast(hit, pos, owner)) => (
            owner
                .map(|(id, ..)| player(id))
                .or_else(|| hit.cause_actor.map(command)),
            hit.actor
                .map(command)
                .or_else(|| hit.tnt.then(|| identity(hit.id, "minecraft:tnt", pos))),
            hit.causing.is_some_and(|(id, _)| id == hit.id),
        ),
        Some(Impact::Pearl(..) | Impact::BlockBlast(..) | Impact::Lightning(_)) | None => {
            (None, None, true)
        }
    };
    CriterionSource {
        cause,
        attacker,
        projectile,
        direct,
    }
}

/// ServerExplosion checks lastDamageCancelled independently of the
/// hurtServer result. Cooldown and shield blocks still permit a push.
enum DamageResult {
    Cancelled,
    Ignored,
    Hurt { fresh: bool },
}

/// ServerPlayer.damageCooldownTime and invulnerableDuration are signed
/// integers. A stronger hit replaces lastHurt without restarting the timer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PlayerCooldown {
    pub(super) remaining: i32,
    maximum: i32,
    last: f32,
}

impl Default for PlayerCooldown {
    fn default() -> Self {
        Self {
            remaining: 0,
            maximum: 20,
            last: 0.,
        }
    }
}

impl PlayerCooldown {
    pub(super) fn tick(&mut self) {
        if self.remaining > 0 {
            self.remaining -= 1;
        }
    }

    fn protected(&self) -> bool {
        self.remaining as f32 > self.maximum as f32 / 2.
    }

    pub(super) fn blocked(&self, amount: f32) -> bool {
        self.protected() && amount <= self.last
    }

    pub(super) fn apply_for(&mut self, amount: f32, bypass: bool) -> Option<(f32, bool)> {
        if !bypass && self.blocked(amount) {
            return None;
        }
        let fresh = bypass || !self.protected();
        let cost = if fresh {
            self.remaining = self.maximum;
            amount
        } else {
            amount - self.last
        };
        self.last = amount;
        Some((cost, fresh))
    }

    #[cfg(test)]
    pub(super) fn apply(&mut self, amount: f32) -> Option<(f32, bool)> {
        self.apply_for(amount, false)
    }

    fn reset(&mut self) {
        self.remaining = 0;
        self.last = 0.;
    }
}

#[derive(Default)]
pub(super) struct Life {
    pub state: Vitals,
    pub(super) environment_flags: u8,
    pub controls: crate::play::roster::player_state::Controls,
    pub(super) food_saturation: std::cell::Cell<Option<f32>>,
    pub(super) death_component: std::cell::RefCell<Option<(crate::nbt::Tag, bool)>>,
    pub respawn: Option<crate::player_data::RespawnConfig>,
    pub sleeping: Option<crate::chunk::Bed>,
    pub sleep_ticks: i32,
    pub respawn_experience: crate::player_data::RespawnExperience,
    pub effects: ActiveEffects,
    pub transient_modifiers: crate::mobs::TransientModifiers,
    pub glowing_tag: bool,
    pub effect_invisible: Option<bool>,
    pub(super) rockets: Vec<super::boost::Rocket>,
    // ServerPlayer.reset reuses the player and leaves this field intact.
    pub raid_omen_position: Option<[i32; 3]>,
    pub portal_cooldown: i32,
    pub portal: Option<super::portal::Processor>,
    pub portal_path: super::portal::Movements,
    pub pending_portal: Option<[i32; 3]>,
    pub end_credits: end::Credits,
    pub pending_end: Option<[i32; 3]>,
    pub pending_gateway: Option<(BuiltinDimension, PlayerLocation, bool)>,
    pub changing_dimension: bool,
    pub item_cooldowns: std::collections::BTreeMap<String, i32>,
    pub dismount_correction: Option<(u32, [f64; 3])>,
    pub arrow_count: i32,
    pub(super) arrow_decay: i32,
    pub stinger_count: i32,
    pub(super) stinger_decay: i32,
    pub exposure: Exposure,
    pub frost: f32,
    pub(super) last_jump: Option<Instant>,
    pub(super) air_before_hazards: Option<i32>,
    pub cooldown: PlayerCooldown,
    pub invulnerable: bool,
    pub last_hurt_by_mob: Option<([u8; 16], i32)>,
    pub last_hurt_by_player: Option<([u8; 16], i32)>,
    pub combat: combat_tracker::Tracker,
    pub age: u32,
    pub last_mob_hurt: u32,
    pub last_level_up: u32,
    pub active: Option<(eating::Active, Instant)>,
    pub clicked_item: Option<eating::ClickedItem>,
    pub quiet_use: bool,
    pub flags: u8,
    pub previous_death: Option<(String, [i32; 3])>,
    pub sent: Option<(f32, i32, bool)>,
    pub sent_max_health: Option<f32>,
    pub(super) health_scale: Option<f64>,
    pub(super) health_scaled: bool,
    pub(super) applying_plugin_attack: bool,
    pub scores: Option<[i32; 6]>,
    pub old_level: Option<i32>,
    pub tick: Option<i64>,
    pub metadata: roster::Metadata,
    pub armor: crate::armor::ArmorStats,
    pub passives: crate::enchantments::Passives,
    pub(super) definitions: Option<crate::enchantment_system::EnchantmentRegistry>,
    pub(super) equipped_levels: [Option<crate::nbt::Tag>; 6],
}

/// Entity.handlePortal decrements after collecting inside-block contacts
/// and before testing a pending transition. Negative saved values persist.
pub(super) fn process_portal_cooldown(cooldown: &mut i32) {
    if *cooldown > 0 {
        *cooldown -= 1;
    }
}

impl Player {
    pub(super) fn refresh_enchantments(&mut self, session: &Session<'_>) -> io::Result<()> {
        let levels = crate::enchantments::Passives::equipped_levels(&self.inventory, self.selected);
        if levels == self.life.equipped_levels.each_ref().map(Option::as_ref) {
            return Ok(());
        }
        if self.life.definitions.is_none() {
            self.life.definitions = Some(session.registry.enchantment_definitions()?);
        }
        self.attributes.equip_enchantments(
            &self.inventory,
            self.selected,
            self.life.definitions.as_ref().unwrap(),
        )?;
        self.life.equipped_levels = levels.map(|level| level.cloned());
        self.attribute_packet = None;
        self.attributes.cap_absorption(&mut self.life.effects);
        self.life.state.health = self.life.state.health.min(self.max_health());
        session.slot.remember_attributes(&self.attributes);
        Ok(())
    }

    pub(super) fn passives(&self) -> crate::enchantments::Passives {
        crate::enchantments::Passives::from_inventory(&self.inventory, self.selected)
    }

    pub(super) fn dead(&self) -> bool {
        self.life.state.health <= 0.
    }

    pub(super) fn vulnerable(&self) -> bool {
        matches!(
            self.abilities.mode,
            GameMode::Survival | GameMode::Adventure
        ) && !self.dead()
    }

    fn can_take_damage(&self, bypass: bool, creative_source: bool) -> bool {
        !self.dead()
            && (bypass || self.vulnerable() && (!self.life.invulnerable || creative_source))
    }

    pub(super) fn sync_health(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if let Some(saturation) = self.life.food_saturation.take() {
            self.life.state.saturation = saturation;
        }
        let mut v = self.life.state;
        if self.life.health_scaled {
            v.health = (f64::from(v.health) * self.life.health_scale.unwrap_or(20.) / f64::from(self.max_health())) as f32;
        }
        let indicator = (v.health, v.food, v.saturation == 0.);
        if self.life.sent != Some(indicator) {
            session.conn.send(106, &v.packet())?;
            self.life.sent = Some(indicator);
        }
        Ok(())
    }

    /// Several passive updates can run between socket reads. Each listener
    /// must observe the completed changes preceding its own event.
    pub(super) fn life_event(
        &self,
        session: &mut Session<'_>,
        action: PlayerControl,
    ) -> io::Result<ControlReply> {
        if session.player_details {
            session.slot.refresh_details(self.details());
            let flags = self.metadata(&session.world.visual_settings()).flags;
            session
                .slot
                .refresh_plugin_state(self.plugin_snapshot(flags));
        }
        let death = matches!(action, PlayerControl::Death(_));
        let food = matches!(action, PlayerControl::Food { .. });
        let reply = session.control(action)?;
        if food && !reply.cancelled {
            self.life
                .food_saturation
                .set(reply.food_saturation.filter(|value| value.is_finite()));
        }
        if death {
            let component = reply.death_component.clone().map(|tag| {
                let default_screen = reply
                    .death
                    .as_ref()
                    .is_none_or(|death| death.screen_override.is_none());
                (tag, default_screen)
            });
            self.life.death_component.replace(component);
        }
        Ok(reply)
    }

    pub(super) fn exhaust(
        &mut self,
        session: &mut Session<'_>,
        reason: &'static str,
        mut amount: f32,
    ) -> io::Result<()> {
        if session.controls.is_some() {
            let result = self.life_event(session, PlayerControl::Exhaust { reason, amount })?;
            if result.cancelled {
                return Ok(());
            }
            if let Some(LifeChange::Exhaust(replacement)) = result.life {
                amount = replacement;
            }
        }
        self.life.state.exhaust(amount);
        Ok(())
    }

    fn tick_peaceful_regeneration(
        &mut self,
        session: &mut Session<'_>,
        natural_regen: bool,
    ) -> io::Result<()> {
        if session.difficulty.0 == crate::properties::Difficulty::Peaceful && natural_regen {
            let age = self.life.age;
            if age.is_multiple_of(20) && self.life.state.health < self.max_health() {
                self.heal(session, 1., "REGEN")?;
            }
            self.life.state.restore_peaceful_food(age);
        }
        Ok(())
    }

    fn tick_food(
        &mut self,
        session: &mut Session<'_>,
        difficulty: crate::properties::Difficulty,
        regen: bool,
    ) -> io::Result<bool> {
        let max_health = self.max_health();
        let rates = self.life.controls.food_rates;
        if session.controls.is_none() {
            return self.life.state.tick_food_at(difficulty, regen, max_health, rates, |_, event| {
                Ok(Some(event))
            });
        }
        let mut state = self.life.state;
        let mut saturation = None;
        let starve = state.tick_food_at(difficulty, regen, max_health, rates, |previous, event| {
            self.life.state = previous;
            let action = match event {
                FoodChange::Exhaust(amount) => PlayerControl::Exhaust {
                    reason: "REGEN",
                    amount,
                },
                FoodChange::Level(level) => {
                    // FoodData sends the resulting value even after a veto.
                    self.life.sent = None;
                    PlayerControl::Food { level, item: None }
                }
                FoodChange::Heal { amount, fast } => PlayerControl::Heal {
                    amount: amount as f32,
                    reason: "SATIATED",
                    fast,
                },
            };
            let response = self.life_event(session, action)?;
            if response.cancelled {
                return Ok(None);
            }
            if matches!(event, FoodChange::Level(_)) {
                saturation = self.life.food_saturation.take();
            }
            Ok(match (response.life, event) {
                (None, _) => Some(event),
                (Some(LifeChange::Exhaust(amount)), FoodChange::Exhaust(_)) => {
                    Some(FoodChange::Exhaust(amount))
                }
                (Some(LifeChange::Food(level)), FoodChange::Level(_)) => {
                    Some(FoodChange::Level(level))
                }
                (Some(LifeChange::Heal(amount)), FoodChange::Heal { fast, .. }) => {
                    Some(FoodChange::Heal { amount, fast })
                }
                _ => None,
            })
        })?;
        if let Some(saturation) = saturation {
            state.saturation = saturation;
        }
        self.life.state = state;
        Ok(starve)
    }

    fn tick_plugin_combat(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        use crate::commands::data::Selector;
        use command::{mailbox::harm::Hit, targets::Target};

        if self.dead() {
            session.slot.take_plugin_combat();
            return Ok(());
        }
        if !self.client_load.ready() {
            return Ok(());
        }
        // A listener may queue another hit while this batch is being applied.
        for damage in session.slot.take_plugin_combat() {
            let cause = damage.kind.trim_start_matches("minecraft:");
            if crate::armor::tags::DamageTags::new(session.registry, cause)
                .id
                .is_none()
            {
                continue;
            }
            let actor = (damage.source > 0)
                .then(|| {
                    let dimension = session.world.dimension();
                    let (uuid, kind, pos, name) = if let Some(player) =
                        session.slot.roster.snapshots().into_iter().find(|player| {
                            player.id == damage.source && player.dimension == dimension
                        }) {
                        (
                            player.uuid,
                            "minecraft:player",
                            player.pos,
                            Some(player.name),
                        )
                    } else {
                        let entity = session
                            .world
                            .access()
                            .plugin_entities(damage.source)
                            .into_iter()
                            .next()?;
                        (entity.uuid, entity.kind, entity.pose.pos, None)
                    };
                    let mut actor = None;
                    Selector::Uuid(uuid).consider(
                        &mut actor,
                        pos,
                        pos,
                        damage.source,
                        uuid,
                        kind,
                        name.as_deref(),
                    );
                    Some(Target {
                        actor: actor?,
                        dimension,
                        player: name,
                    })
                })
                .flatten();
            let hit = Hit {
                kind: damage.kind,
                amount: damage.amount(),
                kill: damage.kill,
                direct: actor.clone(),
                cause: actor,
                at: None,
            };
            self.damage_result_with_kill(
                session,
                cause,
                hit.amount,
                Some(Impact::Command(&hit)),
                damage.kill,
            )?;
            if self.dead() {
                session.slot.take_plugin_combat();
                break;
            }
        }
        Ok(())
    }

    pub(super) fn tick_life(
        &mut self,
        session: &mut Session<'_>,
        settings: &PlaySettings,
    ) -> io::Result<()> {
        self.refresh_enchantments(session)?;
        self.apply_plugin_living(session)?;
        self.tick_plugin_combat(session)?;
        self.block_lifts(session)?;
        let tick = session.slot.tick();
        let first_tick = self.life.tick.is_none();
        let elapsed = self
            .life
            .tick
            .replace(tick)
            .map_or(0, |n| tick.wrapping_sub(n));
        if elapsed > 0 {
            self.tick_movement(session, elapsed)?;
        }
        self.attack.impulse.advance(elapsed);
        if elapsed > 0 && !self.life.changing_dimension {
            self.warden.lock().unwrap().advance(elapsed);
        }
        if elapsed > 0 && !self.life.changing_dimension && self.confirmed.is_some() {
            let n = elapsed.min(i64::from(i32::MAX)) as i32;
            self.stats.custom(session, "minecraft:play_time", n);
            self.stats.custom(session, "minecraft:total_world_time", n);
            if !self.dead() {
                self.stats.custom(session, "minecraft:time_since_death", n);
            }
            if self.motion.shift {
                self.stats.custom(session, "minecraft:sneak_time", n);
            }
            if self.life.sleeping.is_none() {
                self.stats.custom(session, "minecraft:time_since_rest", n);
            }
        }
        if self.life.sleeping.is_none() && self.life.sleep_ticks > 0 && elapsed > 0 {
            let counter = i64::from(self.life.sleep_ticks).saturating_add(elapsed);
            self.life.sleep_ticks = if counter >= 110 { 0 } else { counter as i32 };
        }
        if self.waiting || self.dead() {
            self.life.portal_path.clear();
            self.end_riptide(session)?;
            // ServerPlayer pauses only between a dimension change (including
            // respawn) and its accepted teleport. Other waits have no contact
            // scan, but still advance the live entity's cooldown.
            if !self.life.changing_dimension && self.life.portal_cooldown > 0 && elapsed > 0 {
                self.life.portal_cooldown -=
                    elapsed.min(i64::from(self.life.portal_cooldown)) as i32;
            }
            self.tick_item_cooldowns(session, elapsed)?;
            self.life.advance_credit(elapsed);
            self.client_load.advance(elapsed);
            if self.confirmed.is_some() {
                self.client_load.notify(session.slot)?;
            }
        } else if elapsed > 0 {
            let regen = session.level_time.rules().natural_health_regeneration;
            let mut cooldown_ticks = elapsed;
            for _ in 0..elapsed {
                self.client_load.advance(1);
                self.client_load.notify(session.slot)?;
                if self.xp_delay > 0 {
                    self.xp_delay -= 1;
                }
                self.tick_arrows(session)?;
                if self.life.stinger_count > 0 {
                    if self.life.stinger_decay <= 0 {
                        self.life.stinger_decay =
                            20_i32.wrapping_mul(30_i32.wrapping_sub(self.life.stinger_count));
                    }
                    self.life.stinger_decay = self.life.stinger_decay.wrapping_sub(1);
                    if self.life.stinger_decay <= 0 {
                        self.life.stinger_count -= 1;
                    }
                }
                if session.world.air_change_events.is_some() {
                    self.life.air_before_hazards = Some(self.life.exposure.air);
                }
                let was_swimming = self.motion.swimming;
                let eyes_in_water = self.tick_hazards(session, settings.optimize_suffocation)?;
                self.publish_cooldown(session);
                self.review_air(session)?;
                self.review_swimming(session, was_swimming)?;
                if self.life.age.is_multiple_of(20) {
                    let dead = self.dead();
                    self.life.combat.recheck(session, self.life.age, dead)?;
                }
                self.life.advance_credit(1);
                if self.dead()
                    || self.waiting
                    || self.life.pending_end.is_some()
                    || self.life.pending_gateway.is_some()
                    || self.life.pending_portal.is_some()
                {
                    break;
                }
                self.update_boots(session, None)?;
                if self.effect_invisible()
                    || !self.life.effects.is_empty()
                    || session.slot.effects.pending_effects()
                {
                    self.tick_effects(session)?;
                    // LivingEntity.aiStep resets the accumulated distance each
                    // tick. The player's subsequent movement packet still
                    // contributes its own descent to checkFallDamage.
                    if self.life.effects.level(Kind::Levitation) > 0 {
                        self.life.state.fall_distance = 0.;
                    }
                    if self.dead() {
                        break;
                    }
                }
                self.refresh_turtle_helmet(session, eyes_in_water)?;
                self.tick_impulse_velocity(session, settings.mc136249)?;
                self.tick_glide(session, settings.mc136249)?;
                if self.dead() {
                    break;
                }
                if self.spinning() {
                    self.tick_riptide(session, settings.mc136249)?;
                    if self.dead() || self.waiting {
                        break;
                    }
                }
                self.tick_rockets(session, &settings.vanilla_fixes)?;
                if self.dead() || self.waiting {
                    break;
                }
                if self.life.active.is_some() {
                    self.tick_use(session)?;
                    if self.dead() {
                        break;
                    }
                }
                self.tick_item_cooldowns(session, 1)?;
                cooldown_ticks -= 1;
                if self.waiting {
                    break;
                }
                self.tick_peaceful_regeneration(session, regen)?;
                if self.vulnerable() && self.tick_food(session, session.difficulty.0, regen)? {
                    self.hurt(session, "starve", 1.)?;
                    if self.dead() {
                        break;
                    }
                }
            }
            self.tick_item_cooldowns(session, cooldown_ticks)?;
        }
        if session.armor.is_some()
            || !self.attributes.empty()
            || !self.equipment_attribute_keys.is_empty()
            || self
                .equipped_stacks()
                .iter()
                .flatten()
                .any(|item| crate::armor::overrides_attributes(item))
        {
            let stats = self.resolve_armor_attributes(self.equipment_attribute_stats(session)?);
            if self.life.armor != stats {
                self.attribute_packet = None;
            }
            tracking::sync_armor(
                session.conn,
                session.registry,
                session.slot.id,
                &mut self.life.armor,
                stats,
            )?;
        }
        self.refresh_enchantments(session)?;
        if self
            .equipment_attribute_keys
            .contains(&crate::attributes::Key::MaxHealth)
            || self.equipment_affected(crate::attributes::Key::MaxHealth)
        {
            self.life.state.health = self.life.state.health.min(self.max_health());
            self.sync_max_health(session)?;
        }
        self.cap_equipped_absorption();
        let effects = self.passives();
        if self.life.passives != effects {
            self.attribute_packet = None;
        }
        tracking::sync_passives(
            session.conn,
            session.registry,
            session.slot.id,
            &mut self.life.passives,
            effects,
        )?;
        self.tick_splashes(session)?;
        // Active-use transitions are sent immediately by the use handler.
        self.life.metadata.living = self.life.flags;
        let next = self.metadata(&session.world.visual_settings());
        if next != self.life.metadata {
            self.life
                .metadata
                .sync(session.conn, session.slot.id, next)?;
            if !self.waiting {
                session.refresh(self)?;
            }
        }
        self.sync_health(session)?;
        // ServerPlayer.doTick updates these criteria independently of
        // health packet suppression. Mth.ceil promotes int inputs to float.
        let scores = [
            (self.life.state.health + self.life.effects.absorption()).ceil() as i32,
            self.life.state.food,
            self.life.exposure.air,
            self.life.armor.armor,
            self.experience.total,
            self.experience.level,
        ]
        .map(|n| n as f32 as i32);
        if self.life.scores != Some(scores) {
            session.slot.selector_level(self.experience.level);
            session.time.score_vitals(&session.slot.name, scores);
            session.sync_scoreboard()?;
            self.life.scores = Some(scores);
        }
        // ServerPlayer.lastSentExp starts negative and is invalidated again
        // after placement, including when the actual total is zero. The
        // placement packet itself does not satisfy this first-tick sync.
        if first_tick {
            session
                .conn
                .send(crate::experience::SET_EXPERIENCE, &self.experience.packet())?;
        }
        // ServerPlayer.doTick samples once after the score and XP packets.
        // The first observation is silent. ServerPlayer.reset retains the
        // previous observation, so the first tick after placement can fire.
        if session.controls.is_some() && (first_tick || elapsed > 0) {
            let new = self.experience.level;
            if let Some(old) = self.life.old_level.replace(new)
                && old != new
            {
                self.life_event(session, PlayerControl::LevelChanged { old, new })?;
            }
        }
        Ok(())
    }

    pub(super) fn fall(&mut self, session: &mut Session<'_>, old: Pose) -> io::Result<()> {
        // Record accepted movement before flight bypasses fall processing.
        // Spectators have no inside-block effects.
        if !self.waiting && !self.dead() && self.abilities.mode != GameMode::Spectator {
            self.life.portal_path.record(old.pos, self.pose.pos);
        }
        // A grounded creative player can still trample soil. Flight and
        // spectator movement have no landing to process.
        if self.dead()
            || self.abilities.mode == GameMode::Spectator
            || self.waiting
            || self.life.controls.no_physics
            || (self.abilities.flying && self.life.controls.flying_fall_damage != Some(true))
        {
            if self.pose.grounded || self.abilities.mode == GameMode::Spectator {
                self.attack.impulse.try_reset();
            }
            self.life.state.fall_distance = 0.;
            return Ok(());
        }
        self.refresh_enchantments(session)?;
        let pose = self.pose;
        let collision = self.motion.landing_collision.take();
        let contact = hazards::Contact::at(session, self, false)?;
        self.life
            .combat
            .contact(&session.view, self.pose, contact.water);
        self.fall_on(session, old, &contact)?;
        if !self.dead()
            && !self.waiting
            && let Some((displacement, horizontal)) = collision
        {
            self.restitute_slime(session, old, displacement, horizontal)?;
        }
        if self.pose.grounded {
            self.life.combat.landed();
        }
        if self.gliding() || self.spinning() {
            self.attack.impulse.try_reset();
        }
        self.attack
            .impulse
            .after_move(&session.view, pose, pose.pos[1] - old.pos[1], &contact);
        Ok(())
    }

    fn landing_support<'a>(
        &self,
        session: &Session<'a>,
        old: Pose,
    ) -> ([i32; 3], Option<&'a crate::registry::BlockState>) {
        let pos = self.supporting_pos(session, self.pose, old.pos, 0.2);
        let [x, y, z] = pos;
        let state = session
            .view
            .chunk(ChunkPos::new(x >> 4, z >> 4))
            .and_then(|chunk| session.registry.block_id(chunk.block(x, y, z)?))
            .and_then(|id| session.registry.block_state(id));
        (pos, state)
    }

    pub(super) fn slime_surface(&self, session: &Session<'_>, pose: Pose, old: Pose) -> bool {
        let support = self.supporting_pos(session, pose, old.pos, 0.2);
        session
            .view
            .block(support)
            .is_some_and(|state| *state.name() == "minecraft:slime_block")
    }

    pub(super) fn slime_restitution(
        &self,
        registry: &RegistrySnapshot,
        incoming: [f64; 3],
        moved_y: f64,
        [x_collision, z_collision]: [bool; 2],
    ) -> [f64; 3] {
        use crate::attributes::Key;

        let gravity = self.command_value(Key::Gravity, 0.08);
        let gravity = if self.life.effects.level(Kind::SlowFalling) > 0 {
            gravity.min(0.01)
        } else {
            gravity
        };
        let entity_bounce = if self.motion.shift {
            0.
        } else {
            self.command_value(Key::Bounce, 0.)
        };
        let [x, y, z] = incoming;
        let suppressed = self.motion.shift
            || registry
                .tag_ids("minecraft:block", "minecraft:suppresses_bounce")
                .ok()
                .flatten()
                .is_some_and(|ids| {
                    registry
                        .id("minecraft:block", "minecraft:slime_block")
                        .is_some_and(|id| ids.contains(&id))
                });
        let up = if suppressed || -y <= gravity {
            0.
        } else {
            let portion = moved_y / y;
            let drag = f64::from(self.equipped_friction(Key::Drag, 0.98));
            (portion * gravity - y) * (1. + portion * (drag - 1.)) * entity_bounce.max(1.)
        };
        [
            if x_collision { -x * entity_bounce } else { x },
            up,
            if z_collision { -z * entity_bounce } else { z },
        ]
    }

    fn restitute_slime(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
        displacement: [f64; 3],
        horizontal: [bool; 2],
    ) -> io::Result<()> {
        let contact = Pose {
            pos: std::array::from_fn(|axis| old.pos[axis] + displacement[axis]),
            grounded: true,
            ..old
        };
        let incoming = self.flight_motion();
        if incoming[1] > 0. || !self.slime_surface(session, contact, old) {
            return Ok(());
        }
        let velocity =
            self.slime_restitution(session.registry, incoming, displacement[1], horizontal);
        self.set_flight_motion(velocity);
        if velocity[1] > 0. {
            session
                .world
                .player_game_event(session.slot.id, contact.pos, "minecraft:bounce")?;
            session.tracked_motion(velocity, false)?;
        }
        Ok(())
    }

    fn rebound(&self, dy: f64, restitution: f64) -> Option<f64> {
        use crate::attributes::Key;
        if self.motion.shift || dy >= 0. || restitution <= 0. {
            return None;
        }
        let mut gravity = self.command_value(Key::Gravity, 0.08);
        if self.life.effects.level(Kind::SlowFalling) > 0 {
            gravity = gravity.min(0.01);
        }
        // The final packet may cover only a fraction of the incoming motion.
        let incoming = self.velocity[1].min(dy);
        if -incoming <= gravity {
            return None;
        }
        let portion = dy / incoming;
        let drag = f64::from(self.equipped_friction(Key::Drag, 0.98));
        let bounce = restitution.max(self.command_value(Key::Bounce, 0.));
        Some((portion * gravity - incoming) * (1. + portion * (drag - 1.)) * bounce)
    }

    fn jump_from_ground(&mut self, session: &Session<'_>, old: Pose) {
        // The packet's new feet and yaw are already installed. Jumping
        // samples the takeoff block and rotation before that move.
        let factor = |pos| {
            session
                .view
                .block(pos)
                .and_then(|state| session.registry.chunk_metadata(&state))
                .map_or(1., |meta| meta.jump_factor)
        };
        let mut block = factor(old.pos.map(|v| v.floor() as i32));
        if block == 1. {
            block = factor(self.supporting_pos(session, old, old.pos, 0.500001));
        }
        let strength = self.command_value(crate::attributes::Key::Jump, f64::from(0.42f32)) as f32;
        let power = strength * block + 0.1 * self.life.effects.level(Kind::JumpBoost) as f32;
        if power <= 1.0e-5 {
            return;
        }
        self.velocity[1] = self.velocity[1].max(f64::from(power));
        // Paper throttles only the sprint impulse, including after a
        // non-sprinting jump within the last quarter second.
        let now = Instant::now();
        if self
            .life
            .last_jump
            .is_none_or(|last| now.duration_since(last) > Duration::from_millis(250))
        {
            self.life.last_jump = Some(now);
            if self.motion.sprint {
                let (sin, cos) = crate::physics::sin_cos_degrees(old.rotation[0]);
                self.velocity[0] -= f64::from(sin) * 0.2;
                self.velocity[2] += f64::from(cos) * 0.2;
            }
        }
    }

    fn fall_on(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
        contact: &hazards::Contact,
    ) -> io::Result<()> {
        let y = self.pose.pos[1];
        let vulnerable = self.vulnerable();
        let dy = y - old.pos[1];
        if dy > 0. || contact.resets_fall() {
            self.life.state.fall_distance = 0.;
        }
        if old.grounded && dy > 0. && !self.pose.grounded {
            self.jump_from_ground(session, old);
            self.stats.custom(session, "minecraft:jump", 1);
            if vulnerable {
                if self.motion.sprint {
                    self.exhaust(session, "JUMP_SPRINT", 0.2)?;
                } else {
                    self.exhaust(session, "JUMP", 0.05)?;
                }
            }
        }
        self.travel_exhaustion(session, old, contact)?;
        self.smash_landing(session, old)?;
        if self.pose.grounded && self.life.state.fall_distance > 0. {
            self.update_boots(session, Some(old))?;
        }
        let proposed = self.life.state.fall_distance + f64::from((-dy).max(0.) as f32);
        let landing = if self.pose.grounded
            && proposed > 0.
            && !contact.resets_fall()
            && contact.honey_slide.is_none()
        {
            let (pos, block) = self.landing_support(session, old);
            let reply = if session.controls.is_some() {
                self.life_event(
                    session,
                    PlayerControl::Land {
                        pos,
                        distance: proposed,
                    },
                )?
            } else {
                ControlReply::default()
            };
            let distance = match reply.life {
                Some(LifeChange::Landing(distance)) => distance,
                _ => proposed,
            };
            (!reply.cancelled && distance.is_finite() && distance > 0.)
                .then_some((pos, block, distance))
        } else {
            None
        };
        if self.pose.grounded
            && old.pos != self.pose.pos
            && self.abilities.mode != GameMode::Spectator
        {
            let [px, py, pz] = self.pose.pos;
            let pos = [
                px.floor() as i32,
                (py - f64::from(0.2_f32)).floor() as i32,
                pz.floor() as i32,
            ];
            if session
                .view
                .block(pos)
                .is_some_and(|s| *s.name() == "minecraft:sculk_shrieker")
            {
                session
                    .world
                    .step_shrieker(&session.view, session.slot, pos)?;
            } else {
                let fall = landing.is_some();
                if (fall || !self.motion.shift)
                    && let Some(pos) = crate::play::world::farming::turtle::support(
                        session.registry,
                        self.geometry().body(self.pose.pos),
                        self.pose.pos,
                        old.pos,
                        &|x, y, z| {
                            let chunk = session.view.chunk(ChunkPos::new(x >> 4, z >> 4))?;
                            session.registry.block_id(chunk.block(x, y, z)?)
                        },
                    )
                    && !session.spawn_protected(pos)
                {
                    session.world.step_turtle_eggs(
                        &session.view,
                        session.slot,
                        pos,
                        [fall, !self.motion.shift],
                    )?;
                }
            }
        }
        if vulnerable
            && contact.damaging_berry
            && [0, 2]
                .into_iter()
                .any(|axis| (old.pos[axis] - self.pose.pos[axis]).abs() >= f64::from(0.003_f32))
        {
            self.hurt(session, "sweet_berry_bush", 1.)?;
        }
        if contact.resets_fall() {
            return Ok(());
        }
        if let Some(velocity) = contact.honey_slide {
            self.life.state.fall_distance = 0.;
            self.set_flight_motion(velocity);
            session.entity_event(
                crate::drops::wire::SET_ENTITY_MOTION,
                &crate::drops::wire::motion(session.slot.id, velocity),
            )?;
            return Ok(());
        }
        if !self.pose.grounded {
            self.life.state.fall_distance = if self.life.effects.level(Kind::SlowFalling) > 0 {
                0.
            } else {
                proposed
            };
            return Ok(());
        }
        self.life.state.fall_distance = 0.;
        let Some((pos, block, distance)) = landing else {
            return Ok(());
        };
        let origin = self.pose.pos;
        self.land_on(session, old, block, distance)?;
        session
            .world
            .player_landing_game_event(session.slot.id, origin, pos)
    }

    fn land_on(
        &mut self,
        session: &mut Session<'_>,
        old: Pose,
        block: Option<&crate::registry::BlockState>,
        distance: f64,
    ) -> io::Result<()> {
        let y = self.pose.pos[1];
        let dy = y - old.pos[1];
        let vulnerable = self.vulnerable();
        let farmland = self.landing_farmland(session, old, distance);
        if block.is_some_and(|state| state.name == "minecraft:powder_snow") {
            if !self.life.controls.silent
                && let Some(key) = powder_fall_sound(distance)
                && let Some(id) = session.registry.id("minecraft:sound_event", key)
            {
                session.world.effects.sound_at(
                    self.pose.pos,
                    id,
                    crate::protocol::sound::PLAYERS,
                    1.,
                    1.,
                    Some(session.slot.id),
                );
            }
            return Ok(());
        }
        if self.motion.shift && block.is_some_and(|state| state.name == "minecraft:slime_block") {
            return Ok(());
        }
        if !old.grounded
            && let Some(state) = block.filter(|state| state.name != "minecraft:slime_block")
            && let Some(up) = self.rebound(dy, state.bounce_restitution())
            && !session
                .registry
                .tag_ids("minecraft:block", "minecraft:suppresses_bounce")?
                .is_some_and(|ids| {
                    session
                        .registry
                        .id("minecraft:block", &state.name)
                        .is_some_and(|id| ids.contains(&id))
                })
        {
            let velocity = [
                self.pose.pos[0] - old.pos[0],
                up,
                self.pose.pos[2] - old.pos[2],
            ];
            self.set_flight_motion(velocity);
            session.entity_event(
                crate::drops::wire::SET_ENTITY_MOTION,
                &crate::drops::wire::motion(session.slot.id, velocity),
            )?;
        }
        if self.life.effects.level(Kind::SlowFalling) > 0 {
            return Ok(());
        }
        let effective = if vulnerable {
            self.attack.impulse.land(distance, y)
        } else {
            distance
        };
        if vulnerable && effective >= 2. {
            self.stats.custom(
                session,
                "minecraft:fall_one_cm",
                (effective * 100.).round() as i32,
            );
        }
        let safe = self.command_value(
            crate::attributes::Key::SafeFall,
            3. + f64::from(self.life.effects.level(Kind::JumpBoost)),
        );
        let landing = crate::registry::BlockState::landing(effective, block);
        let amount = Vitals::fall_damage(
            landing.distance,
            safe,
            landing.modifier,
            self.command_value(crate::attributes::Key::FallDamage, 1.),
        );
        let takes_fall_damage =
            !self.allows_flight() || self.life.controls.flying_fall_damage == Some(true);
        if vulnerable && takes_fall_damage && amount > 0 {
            // CombatTracker sees the listener's distance before the impulse cap.
            self.life.combat.landing = Some(distance as f32);
            let cause = landing.cause.trim_start_matches("minecraft:");
            let result = self.hurt_from(session, cause, amount as f32, None);
            self.life.combat.landing = None;
            if result? {
                self.attack.impulse.clear();
                if !self.life.controls.silent {
                    self.landing_sounds(session, amount > 4);
                }
            }
        }
        if let Some(landing) = farmland {
            self.trample(session, landing, distance)?;
        }
        Ok(())
    }

    fn damage_impact(&mut self, session: &mut Session<'_>, origin: [f64; 3]) -> io::Result<()> {
        if !self.gameplay_impact(session, origin, None, true)? {
            self.radial_impact(session, origin)?;
        } else {
            self.impact_sound(session);
        }
        Ok(())
    }

    fn review_air(&mut self, session: &Session<'_>) -> io::Result<bool> {
        let Some(previous) = self.life.air_before_hazards.take() else {
            return Ok(true);
        };
        let proposed = self.life.exposure.air;
        if proposed == previous {
            return Ok(true);
        }
        let Some(handler) = session.world.air_change_events.clone() else {
            return Ok(true);
        };
        let actor = session.slot.actor();
        let approved = session
            .slot
            .on_owner(&session.world.live, move || handler(actor, proposed))?;
        self.life.exposure.air = approved.unwrap_or(previous);
        Ok(approved.is_some())
    }

    pub(super) fn hurt(
        &mut self,
        session: &mut Session<'_>,
        cause: &'static str,
        amount: f32,
    ) -> io::Result<()> {
        // The exposure simulation resets spent air to zero immediately
        // before a drowning pulse. Resolve that change before applying damage.
        if crate::armor::tags::DamageTags::new(session.registry, cause).has("minecraft:is_drowning")
            && self.life.air_before_hazards.is_some()
            && (!self.review_air(session)? || self.life.exposure.air > 0)
        {
            return Ok(());
        }
        self.hurt_from(session, cause, amount, None).map(|_| ())
    }

    pub(super) fn hurt_firework(
        &mut self,
        session: &mut Session<'_>,
        source: &FireworkSource,
        damage: f32,
        attacker: Option<(i32, &str)>,
    ) -> io::Result<()> {
        // ServerPlayer.canHarmPlayer applies even to the attached player.
        let owner = attacker.map_or(session.slot.name.as_str(), |(_, name)| name);
        let teams = session.time.teams();
        let team = teams.by_member(owner);
        if (!source.attached && attacker.is_none())
            || players::allowed_by_team(
                session.level_time.rules().pvp,
                team.map(|t| t.friendly_fire),
                team.is_some_and(|t| t.players.contains(&session.slot.name)),
            )
        {
            self.hurt_from(
                session,
                "fireworks",
                damage,
                Some(Impact::Firework(source, attacker)),
            )?;
        }
        Ok(())
    }

    fn receive_lightning(
        &mut self,
        session: &mut Session<'_>,
        bolt: crate::play::LightningSource,
    ) -> io::Result<()> {
        // Entity.thunderHit increments even a negative fire immunity
        // counter. Combust fires only when that increment reaches zero.
        let fire = self
            .life
            .exposure
            .fire
            .saturating_add(1)
            .min(i16::MAX.into());
        self.life.exposure.fire = fire;
        if fire == 0 {
            let mut duration = 8.;
            if session.controls.is_some() {
                let result = self.life_event(session, PlayerControl::LightningCombust(bolt))?;
                if result.cancelled {
                    self.life.exposure.fire = -1;
                    duration = 0.;
                } else if let Some(LifeChange::FireballCombust(seconds)) = result.life {
                    duration = seconds;
                }
            }
            if duration.is_finite() && duration > 0. {
                let ticks = (duration * 20.).floor().min(f32::from(i16::MAX)) as i32;
                self.life.exposure.fire = self.ignite_ticks(ticks);
            }
        }
        self.hurt_from(session, "lightning_bolt", 5., Some(Impact::Lightning(bolt)))?;
        Ok(())
    }

    pub(super) fn hurt_ender_pearl(
        &mut self,
        session: &mut Session<'_>,
        projectile: i32,
        uuid: [u8; 16],
    ) -> io::Result<()> {
        self.hurt_from(
            session,
            "ender_pearl",
            5.,
            Some(Impact::Pearl(projectile, uuid)),
        )
        .map(|_| ())
    }

    pub(in crate::play::game) fn command_damage(
        &mut self,
        session: &mut Session<'_>,
        source: &command::mailbox::harm::Hit,
    ) -> io::Result<bool> {
        let cause = source.kind.trim_start_matches("minecraft:");
        let scaling = crate::armor::tags::DamageTags::new(session.registry, cause)
            .id
            .and_then(|id| session.registry.damage_definition(id))
            .map(|ty| ty.scaling.as_str());
        let scale = match scaling {
            Some("always") => true,
            Some("never") => false,
            _ => source.cause.as_ref().is_some_and(|t| {
                crate::mobs::Kind::from_id(t.actor.kind).is_some()
                    || matches!(
                        t.actor.kind,
                        "minecraft:ender_dragon" | "minecraft:armor_stand"
                    )
            }),
        };
        let amount = if scale {
            strikes::scaled_damage(session.difficulty.0, source.amount)
        } else {
            source.amount
        };
        self.hurt_from(session, cause, amount, Some(Impact::Command(source)))
    }

    fn hurt_from(
        &mut self,
        session: &mut Session<'_>,
        cause: &'static str,
        amount: f32,
        strike: Option<Impact<'_>>,
    ) -> io::Result<bool> {
        Ok(matches!(
            self.damage_result(session, cause, amount, strike)?,
            DamageResult::Hurt { .. }
        ))
    }

    fn damage_result(
        &mut self,
        session: &mut Session<'_>,
        cause: &'static str,
        amount: f32,
        strike: Option<Impact<'_>>,
    ) -> io::Result<DamageResult> {
        self.damage_result_with_kill(session, cause, amount, strike, false)
    }

    fn damage_result_with_kill(
        &mut self,
        session: &mut Session<'_>,
        cause: &'static str,
        amount: f32,
        strike: Option<Impact<'_>>,
        kill: bool,
    ) -> io::Result<DamageResult> {
        let tags = crate::armor::tags::DamageTags::new(session.registry, cause);
        let bypass = kill || tags.has("minecraft:bypasses_invulnerability");
        let creative_source = !bypass
            && self.life.invulnerable
            && strike
                .and_then(|hit| hit.player_source(session.slot.id))
                .is_some_and(|id| {
                    if id == session.slot.id {
                        self.abilities.mode == GameMode::Creative
                    } else {
                        session
                            .slot
                            .roster
                            .entities()
                            .state(id)
                            .is_some_and(|player| player.mode == GameMode::Creative)
                    }
                });
        if !self.client_load.ready() || !self.can_take_damage(bypass, creative_source) {
            return Ok(DamageResult::Ignored);
        }
        let weapon = match strike {
            Some(Impact::Player(_, weapon)) => Some(weapon),
            _ => None,
        };
        let breach = weapon.map_or(0, |weapon| weapon.breach);
        let anchor = match strike {
            Some(Impact::BlockBlast(center, Some(prior))) => {
                Some((center.map(|v| v.floor() as i32), prior))
            }
            _ => None,
        };
        let spit = match strike {
            Some(Impact::Mob(_, roster::MobContact::Spit(id, uuid, pose))) => {
                Some((id, uuid, pose))
            }
            _ => None,
        };
        let fangs = match strike {
            Some(Impact::Fangs(_, source)) => Some(source),
            _ => None,
        };
        let bee = match strike {
            Some(Impact::Mob(hit, _) | Impact::Fangs(hit, _))
                if hit.source > 0
                    && (matches!(
                        hit.kind,
                        crate::mobs::Kind::Bee
                            | crate::mobs::Kind::Warden
                            | crate::mobs::Kind::Pufferfish
                            | crate::mobs::Kind::Goat
                    ) || hit.kind.guardian()
                        || fangs.is_some()
                        || spit.is_some()
                        || hit.kind.nautilus()) =>
            {
                Some((
                    hit.source,
                    crate::play::HitMob {
                        uuid: hit.uuid,
                        kind: hit.kind.id(),
                        pose: hit.pose,
                        health: hit.health,
                    },
                ))
            }
            _ => None,
        };
        let lightning = match strike {
            Some(Impact::Lightning(source)) => Some(source),
            _ => None,
        };
        let falling = match strike {
            Some(Impact::Falling(source)) => Some(source),
            _ => None,
        };
        let creeper = match strike {
            Some(Impact::Creeper(source)) => Some(*source),
            _ => None,
        };
        let tnt = match strike {
            Some(Impact::Tnt(source, _)) => Some(source),
            _ => None,
        };
        let crystal = match strike {
            Some(Impact::Crystal(source, _)) => Some(source),
            _ => None,
        };
        let arrow = match strike {
            Some(Impact::Arrow(hit, _)) => Some(hit),
            _ => None,
        };
        let wind = match strike {
            Some(Impact::Wind(hit, _)) => Some(hit),
            _ => None,
        };
        let fireball = match strike {
            Some(Impact::Fireball(hit)) => Some(hit),
            _ => None,
        };
        let firework = match strike {
            Some(Impact::Firework(source, _)) => Some(source),
            _ => None,
        };
        let breath = match strike {
            Some(Impact::Potion(hit)) if hit.shooter.is_none() => match hit.cause {
                crate::play::EffectCause::AreaEffectCloud {
                    owner: Some(uuid), ..
                } => session
                    .world
                    .dragon()
                    .filter(|dragon| dragon.uuid == uuid)
                    .map(|dragon| dragon.id),
                _ => None,
            },
            _ => None,
        };
        let attacker = match strike {
            Some(Impact::Command(hit)) => hit
                .cause_player()
                .and_then(|t| Some((t.actor.id, t.player.as_deref()?))),
            Some(Impact::Crystal(_, Some((id, _, name))) | Impact::Tnt(_, Some((id, _, name))) | Impact::PluginBlast(_, _, Some((id, _, name)))) => {
                Some((id, name))
            }
            Some(Impact::Firework(_, shooter)) => shooter.filter(|(id, _)| *id != session.slot.id),
            Some(Impact::Player(request, _)) => {
                Some((request.hit.player, request.attacker.as_str()))
            }
            Some(Impact::Arrow(hit, Some(name))) => Some((hit.owner, name)),
            Some(Impact::Fireball(hit)) => hit.player_name.as_deref().map(|name| (hit.owner, name)),
            Some(Impact::Wind(hit, Some(name))) => Some((hit.owner, name)),
            Some(Impact::Wind(hit, _)) if hit.shooter_mob.is_some() => Some((hit.owner, "Breeze")),
            Some(Impact::Dragon(hit)) => Some((hit.source, "Ender Dragon")),
            Some(Impact::Potion(hit)) => hit
                .shooter
                .as_ref()
                .map(|p| (p.id, p.name.as_str()))
                .or_else(|| breath.map(|id| (id, "Ender Dragon"))),
            _ => None,
        };
        let rules = session.level_time.rules();
        let enabled = (rules.fall_damage || !tags.has("minecraft:is_fall"))
            && (rules.drowning_damage || !tags.has("minecraft:is_drowning"))
            && (rules.freeze_damage || !tags.has("minecraft:is_freezing"))
            && (!tags.has("minecraft:is_fire")
                || (rules.fire_damage && self.life.effects.level(Kind::FireResistance) == 0));
        if !kill && !enabled {
            return Ok(DamageResult::Ignored);
        }
        if !kill
            && let Some(armor) = session.armor
            && armor.immune(&self.inventory, session.registry, cause)?
        {
            return Ok(DamageResult::Ignored);
        }
        self.leave_bed(session, beds::Wake::Forced)?;
        let origin = match strike {
            Some(Impact::Command(hit)) => hit.origin(),
            Some(Impact::BlockBlast(center, _) | Impact::Crystal((_, _, center, _), _) | Impact::PluginBlast(_, center, _)) => {
                Some(center)
            }
            Some(Impact::Tnt(source, _)) => Some(source.pose.pos),
            Some(Impact::Creeper(source)) => Some(source.pose.pos),
            Some(Impact::Falling((_, _, pose, _, _))) => Some(pose.pos),
            Some(Impact::Firework(rocket, _)) => Some(rocket.pose.pos),
            Some(Impact::Fangs(hit, _)) => Some(hit.pose.pos),
            Some(Impact::Mob(_, roster::MobContact::Spit(_, _, shot))) => {
                Some(std::array::from_fn(|i| shot.pos[i] - shot.motion[i]))
            }
            Some(Impact::Mob(hit, _)) => Some(hit.pose.pos),
            Some(Impact::Bullet(hit)) => Some(hit.pose.pos),
            Some(Impact::Fireball(hit)) => Some(hit.pose.pos),
            Some(Impact::Wind(hit, _)) => Some(hit.pose.pos),
            Some(Impact::Arrow(hit, _)) => Some(hit.pose.pos),
            Some(Impact::Dragon(hit)) => Some(hit.origin),
            Some(Impact::Player(request, _)) => Some(request.origin),
            Some(Impact::Potion(hit)) => Some(hit.point),
            Some(Impact::Lightning((_, _, pose))) => Some(pose.pos),
            Some(Impact::Pearl(..)) | None => None,
        };
        let disable = match strike {
            _ if tags.has("minecraft:is_projectile") => None,
            Some(Impact::Mob(hit, _)) if hit.kind == crate::mobs::Kind::Warden => {
                Some((hit.source, shield::DISABLE_SECONDS))
            }
            Some(Impact::Player(request, weapon)) if request.hit.disable_shield => {
                let seconds = weapon.disable_blocking_seconds;
                Some((
                    request.hit.player,
                    if seconds > 0. {
                        seconds
                    } else {
                        shield::DISABLE_SECONDS
                    },
                ))
            }
            _ => None,
        };
        let piercing = match strike {
            Some(Impact::Arrow(hit, _)) => hit.piercing,
            _ => 0,
        };
        let block = (!kill && amount > 0.)
            .then(|| self.blocking_item(session.registry, cause, origin, disable, piercing))
            .flatten();
        let blocked = block
            .as_ref()
            .is_some_and(|block| block.reduction(amount, session.registry) > 0.);
        let explosion = tags.has("minecraft:is_explosion");
        let warden = bee
            .as_ref()
            .map(|(_, mob)| mob)
            .filter(|m| m.kind == "minecraft:warden");
        let ravager =
            matches!(strike, Some(Impact::Mob(hit, _)) if hit.kind == crate::mobs::Kind::Ravager);
        // Hazards can hit during the timer tick, before the next player hit.
        self.publish_cooldown(session);
        let mut cooldown = self.life.cooldown;
        let bypass = kill || tags.has("minecraft:bypasses_cooldown");
        let Some((_, animate)) = cooldown.apply_for(amount, bypass) else {
            // Paper still wears and disables the shield during damage immunity.
            if let Some(block) = &block {
                let stopped = block.reduction(amount, session.registry);
                self.apply_block_effects(session, block, stopped, false, warden)?;
                if stopped > 0.
                    && (stopped < amount || ravager)
                    && !explosion
                    && let Some(origin) = block.origin
                {
                    self.blocked_contact(session, strike, origin, false)?;
                }
            }
            // RamTarget applies its impulse independently of hurtServer's result.
            if let Some(Impact::Mob(hit, roster::MobContact::AttackKnockback(level))) = strike
                && hit.kind == crate::mobs::Kind::Goat
                && level > 0.
            {
                let shield = blocked;
                self.melee_impulse(session, hit, false, level * if shield { 0.25 } else { 0.5 })?;
            }
            return Ok(DamageResult::Ignored);
        };
        self.refresh_enchantments(session)?;
        let mut mitigation = self.mitigation(session, cause, breach, 0., kill)?;
        let reduction = if animate { 0. } else { self.life.cooldown.last };
        let mut outcome = mitigation.resolve_with_blocking(amount, reduction, |damage| {
            -block
                .as_ref()
                .map_or(0., |guard| guard.reduction(damage, session.registry))
        });
        let cost = amount - reduction;
        let block_cost = if mitigation.helmet {
            cost - cost * 0.25
        } else {
            cost
        };
        if block_cost > 0. {
            mitigation.block_fraction = -outcome.blocking / block_cost;
        }
        if session.controls.is_some() {
            let response = self.life_event(
                session,
                PlayerControl::Damage {
                    command: strike.and_then(Impact::event_source),
                    cause,
                    anchor,
                    falling,
                    crystal,
                    creeper,
                    tnt,
                    firework: firework.cloned(),
                    fireball: fireball.cloned(),
                    wind: wind.cloned(),
                    fangs,
                    spit,
                    arrow: arrow.cloned(),
                    bee: bee.clone(),
                    lightning,
                    attacker: match strike {
                        Some(Impact::Command(hit)) => hit.cause_player().map(|t| t.actor.id),
                        Some(Impact::Crystal(_, Some((id, ..))) | Impact::Tnt(_, Some((id, ..)))) => Some(id),
                        Some(Impact::Firework(_, Some((id, _)))) => Some(id),
                        Some(Impact::Player(request, _)) => Some(request.hit.player),
                        _ => None,
                    },
                    // eventEntityDamager does not set either network source.
                    pearl: match strike {
                        Some(Impact::Pearl(id, uuid)) => Some((id, uuid)),
                        _ => None,
                    },
                    critical: matches!(strike, Some(Impact::Player(request, _)) if request.hit.critical),
                    sweep: matches!(strike, Some(Impact::Player(request, _)) if request.swept()),
                    amount,
                    reduction,
                    mitigation,
                    blocking: outcome.blocking,
                    block_reductions: block.as_ref().map_or_else(Vec::new, |block| {
                        block.reduction_terms(session.registry)
                    }),
                },
            )?;
            if response.cancelled {
                return Ok(DamageResult::Cancelled);
            }
            if let Some(change) = response.life {
                outcome = match change {
                    LifeChange::FinalDamage(edited) => edited,
                    // Native controls edit the post-shield amount. The JVM
                    // returns a fully resolved event through FinalDamage.
                    LifeChange::Damage {
                        base,
                        damage,
                        blocking,
                    } if damage.is_finite() && damage >= 0. => {
                        let mut native = mitigation;
                        native.block_fraction = 0.;
                        crate::armor::DamageOutcome {
                            last: base,
                            blocking,
                            ..native.resolve(damage, 0.)
                        }
                    }
                    _ => return Ok(DamageResult::Cancelled),
                };
            }
        }
        if !outcome.valid() {
            return Ok(DamageResult::Cancelled);
        }
        let last = outcome.last;
        let blocking = outcome.blocking;
        if (matches!(
            strike,
            Some(Impact::Potion(_) | Impact::Falling(_) | Impact::Firework(..))
        ) || cause == "magic")
            && amount == 0.
            && last == 0.
        {
            // ServerPlayer can fire the damage event at zero, but a
            // zero result must not start immunity or apply knockback.
            return Ok(DamageResult::Ignored);
        }
        cooldown.last = last;
        self.life.cooldown = cooldown;
        self.publish_cooldown(session);
        let absorption = self.life.effects.absorption();
        let incoming = amount;
        let amount = outcome.damage;
        self.life.effects.absorb(outcome.absorbed);
        if !kill && let Some(armor) = session.armor {
            let hit = self.hurt_armor(session, armor, cause, outcome)?;
            for slot in hit.broken {
                let body = crate::armor::break_packet(session.slot.id, slot)?;
                session.entity_event(crate::armor::ENTITY_EVENT, &body)?;
            }
            if !hit.changed.is_empty() {
                for slot in hit.changed {
                    self.send_slot(session.conn, session.registry, slot)?;
                }
                session.refresh(self)?;
            }
        }
        if !kill && amount > 0. && self.vulnerable() {
            let exhaustion = tags
                .id
                .and_then(|id| session.registry.damage_definition(id))
                .map_or(0., |ty| ty.exhaustion);
            self.exhaust(session, "DAMAGED", exhaustion)?;
        }
        if session.player_details && self.life.effects.absorption() != absorption {
            let flags = self.metadata(&session.world.visual_settings()).flags;
            session
                .slot
                .refresh_plugin_state(self.plugin_snapshot(flags));
        }
        // If the shield broke, the captured ItemStack no longer supplies
        // BLOCKS_ATTACKS. The server broadcasts damage instead of its sound.
        let intact = if let Some(block) = &block
            && blocking < 0.
        {
            let stopped = -blocking;
            let intact =
                self.apply_block_effects(session, block, stopped, animate && blocked, warden)?;
            if (stopped < incoming || ravager)
                && !explosion
                && let Some(origin) = block.origin
            {
                self.blocked_contact(session, strike, origin, animate && stopped < incoming)?;
            }
            intact && blocked
        } else if animate && blocked && let Some(block) = &block {
            self.play_block_sound(session, block)?;
            true
        } else {
            false
        };
        if amount > 0. && amount.is_finite() {
            self.stats.custom(
                session,
                "minecraft:damage_taken",
                (amount * 10.).round() as i32,
            );
        }
        // LivingEntity resolves the player after accepted damage, even
        // when absorption left health unchanged. Cancelled hits exit above.
        let player = match strike {
            Some(Impact::Command(hit)) => hit.cause_player().map(|t| t.actor.uuid),
            Some(Impact::Crystal(_, Some((_, uuid, _))) | Impact::Tnt(_, Some((_, uuid, _))) | Impact::PluginBlast(_, _, Some((_, uuid, _)))) => {
                Some(uuid)
            }
            Some(Impact::Player(request, _)) => Some(request.hit.uuid),
            Some(Impact::Wind(hit, Some(_))) => Some(hit.shooter),
            Some(Impact::Fireball(hit)) if hit.player() && hit.owner != session.slot.id => {
                Some(hit.shooter)
            }
            Some(Impact::Arrow(hit, Some(_))) if hit.owner != session.slot.id => Some(hit.shooter),
            Some(Impact::Firework(rocket, owner)) => {
                (rocket.attached || owner.is_some()).then_some(rocket.shooter_uuid)
            }
            Some(Impact::Potion(hit)) => hit.shooter.as_ref().map(|p| p.uuid),
            _ => None,
        };
        let source = combat_tracker::Source::of(strike, player);
        if amount > 0. {
            self.life.combat.record(
                session,
                self.life.age,
                cause,
                source,
                amount,
                self.life.state.fall_distance,
            )?;
        }
        self.life.state.health = (self.life.state.health - amount.max(0.)).max(0.);
        if amount > 0. {
            session.world.player_game_event(
                session.slot.id,
                self.pose.pos,
                "minecraft:entity_damage",
            )?;
        }
        let no_anger = if session.registry.damage_tag("minecraft:no_anger").is_some() {
            tags.has("minecraft:no_anger")
        } else {
            matches!(
                cause,
                "mob_attack_no_aggro" | "minecraft:mob_attack_no_aggro"
            )
        };
        self.life.remember_attacker(session, source, no_anger);
        if player.is_some()
            || breath.is_some()
            || creeper.is_some()
            || fireball.is_some_and(|hit| hit.shooter_mob.is_some())
            || matches!(strike, Some(Impact::Wind(hit, _)) if hit.shooter_mob.is_some())
            || matches!(strike, Some(Impact::Fangs(hit,_)) if hit.source > 0)
            || matches!(strike, Some(Impact::Firework(rocket, _)) if rocket.villager.is_some())
            || arrow.is_some_and(|hit| hit.shooter_mob.is_some())
            || matches!(
                strike,
                Some(Impact::Mob(..) | Impact::Dragon(_) | Impact::Bullet(_))
            )
        {
            self.life.last_mob_hurt = self.life.age;
        }
        // LivingEntity broadcasts the hurt before a possible totem activation.
        if animate && !intact {
            let mut body = Vec::new();
            put_varint(&mut body, session.slot.id as usize);
            let id = tags.id.ok_or_else(|| invalid("missing damage type"))?;
            put_varint(&mut body, id as usize);
            let sources = match strike {
                Some(Impact::Command(hit)) => [
                    hit.cause.as_ref().map(|t| t.actor.id),
                    hit.direct.as_ref().map(|t| t.actor.id),
                ],
                Some(Impact::Creeper(source)) => [Some(source.id); 2],
                Some(Impact::PluginBlast(source, _, _)) => [source.causing.map(|(id, _)| id), Some(source.id)],
                Some(Impact::Tnt(source, player)) => {
                    [player.map(|(cause, ..)| cause), Some(source.id)]
                }
                Some(Impact::Crystal((id, ..), player)) => {
                    [player.map(|(cause, ..)| cause), Some(id)]
                }
                Some(Impact::Firework(rocket, owner)) => [
                    owner
                        .map(|(id, _)| id)
                        .or_else(|| rocket.villager.as_ref().map(|(id, _)| *id))
                        .or_else(|| rocket.attached.then_some(session.slot.id)),
                    Some(rocket.id),
                ],
                Some(Impact::Fangs(h, (id, ..))) => [(h.source > 0).then_some(h.source), Some(id)],
                Some(Impact::Mob(h, roster::MobContact::Spit(id, ..))) => {
                    [Some(h.source), Some(id)]
                }
                Some(Impact::Mob(h, _)) => [Some(h.source); 2],
                Some(Impact::Bullet(h)) => [h.owner.map(|owner| owner.0), Some(h.id)],
                Some(Impact::Fireball(h)) => [(h.owner > 0).then_some(h.owner), Some(h.id)],
                Some(Impact::Wind(h, _)) => [(h.owner > 0).then_some(h.owner), Some(h.id)],
                Some(Impact::Arrow(h, name)) => [
                    (name.is_some() || h.shooter_mob.is_some()).then_some(h.owner),
                    Some(h.id),
                ],
                Some(Impact::Dragon(h)) => [Some(h.source); 2],
                Some(Impact::Falling((id, ..))) => [Some(id); 2],
                Some(Impact::Player(request, _)) => [Some(request.hit.player); 2],
                Some(Impact::Potion(hit)) => [
                    hit.shooter.as_ref().map(|p| p.id).or(breath),
                    Some(hit.projectile),
                ],
                None if cause == "indirect_magic" => [Some(session.slot.id); 2],
                Some(Impact::Pearl(..) | Impact::Lightning(_) | Impact::BlockBlast(..)) | None => {
                    [None; 2]
                }
            };
            for source in sources {
                put_varint(&mut body, source.map_or(0, |id| id as usize + 1));
            }
            let location = match strike {
                Some(Impact::BlockBlast(center, Some(_))) => Some(center),
                Some(Impact::Command(hit)) => hit.at,
                _ => None,
            };
            if let Some(center) = location {
                body.push(1);
                for coord in center {
                    body.extend(coord.to_be_bytes());
                }
            } else {
                body.push(0);
            }
            session.entity_event(25, &body)?;
        }
        let players = session.slot.roster.entities_for(session.world.dimension());
        let damage = CriterionDamage {
            dealt: incoming,
            taken: last,
            blocked,
        };
        let victim = (self.dead() || player.is_some()).then(|| {
            CriterionEntity::Player(Arc::new(crate::mobs::LootPlayer {
                id: session.slot.id,
                pos: self.pose.pos,
                equipment: std::array::from_fn(|i| {
                    self.inventory[self.equipment_indices()[i]].clone()
                }),
                luck: 0.,
            }))
        });
        let criterion_source = (self.advancements.is_some() || victim.is_some())
            .then(|| criterion_source(session, cause, strike, origin, breath));
        let mut credit = None;
        let mut death = if self.dead() && (kill || !self.check_death_protection(session, cause)?) {
            credit = self.life.kill_credit(session.slot, session.world);
            let message = death::message(
                session,
                &self.life.combat,
                cause,
                strike,
                attacker,
                player,
                credit.as_ref().map(credit::Killer::display),
            );
            self.resolve_death(
                session,
                cause,
                rules,
                attacker,
                anchor,
                falling,
                crystal,
                creeper,
                tnt,
                firework,
                fireball,
                wind,
                fangs,
                spit,
                arrow,
                lightning,
                bee,
                strike.and_then(Impact::event_source),
                credit.as_ref(),
                victim
                    .as_ref()
                    .zip(criterion_source.as_ref())
                    .map(|(victim, source)| OwnerEvent::Killed {
                        victim: victim.clone(),
                        source: source.clone(),
                        near_catalyst: true,
                    }),
                message,
            )?
        } else {
            None
        };
        if let Some((tag, default_screen)) = self.life.death_component.get_mut().take()
            && let Some(death) = death.as_mut()
            && let Ok(component) = crate::chat::ComponentSerialization::from_nbt(&tag)
        {
            if default_screen {
                death.screen = component.clone();
            }
            death.broadcast = (!component.get_string().is_empty()).then_some(component);
        }
        if death.is_some() {
            self.end_riptide(session)?;
            if rules.ender_pearls_vanish_on_death {
                if let Some(worlds) = session.worlds {
                    let _pause = session.slot.roster.checkpoints.pause_transfers();
                    for mounted in worlds.active_levels() {
                        mounted.world.discard_pearls(session.slot.profile_id);
                    }
                } else {
                    session.world.discard_pearls(session.slot.profile_id);
                }
            }
            while session.slot.pearls.try_recv().is_ok() {}
            if let Some(killer) = &credit {
                self.stats
                    .increment(session, statistics::KILLED_BY, killer.kind(), 1);
            }
            self.stats.custom(session, "minecraft:deaths", 1);
            self.stats.reset(session, "minecraft:time_since_death");
            self.stats.reset(session, "minecraft:time_since_rest");
            session.time.score_death(&session.slot.name);
            if let Some(killer) = &credit {
                let attacker = match killer {
                    credit::Killer::Player(uuid, _) => players
                        .loot_player(*uuid)
                        .map(|player| CriterionEntity::Player(Arc::new(player))),
                    credit::Killer::Mob(kind, _) => self
                        .life
                        .last_hurt_by_mob
                        .and_then(|(uuid, _)| {
                            credit::local_mob(
                                session.slot,
                                session.world,
                                uuid,
                                CriterionEntity::mob,
                            )
                        })
                        .or_else(|| {
                            session
                                .world
                                .dragon()
                                .filter(|_| *kind == "minecraft:ender_dragon")
                                .map(|dragon| {
                                    CriterionEntity::identity(dragon.id, kind, dragon.pose.pos)
                                })
                        }),
                };
                if let Some((attacker, source)) = attacker.zip(criterion_source.as_ref()) {
                    self.advance_killed_by(session, &attacker, source)?;
                }
            }
            if let Some(credit::Killer::Player(uuid, name)) = credit {
                if let Some((victim, source)) = victim.as_ref().zip(criterion_source.as_ref()) {
                    players.credit_gameplay(uuid, || OwnerEvent::Killed {
                        victim: victim.clone(),
                        source: source.clone(),
                        near_catalyst: false,
                    });
                }
                session.slot.credit_killer(uuid);
                session.time.score_player_kill(&name, &session.slot.name);
            }
            session.sync_scoreboard()?;
        }
        let threat = match strike {
            Some(Impact::Command(hit)) => hit
                .cause
                .as_ref()
                .filter(|t| t.player.is_some() || crate::mobs::Kind::from_id(t.actor.kind).is_some())
                .map(|t| (t.actor.id, t.actor.uuid)),
            Some(Impact::PluginBlast(source, ..)) => source.causing,
            Some(Impact::Fangs(hit, _) | Impact::Mob(hit, _)) if hit.source > 0 => {
                Some((hit.source, hit.uuid))
            }
            Some(Impact::Arrow(hit, _)) => Some((hit.owner, hit.shooter)),
            Some(Impact::Fireball(hit)) => Some((hit.owner, hit.shooter)),
            Some(Impact::Wind(hit, _)) => Some((hit.owner, hit.shooter)),
            Some(Impact::Player(request, _)) => Some((request.hit.player, request.hit.uuid)),
            Some(Impact::Firework(hit, Some((id, _)))) => Some((id, hit.shooter_uuid)),
            Some(Impact::Potion(hit)) => hit.shooter.as_ref().map(|p| (p.id, p.uuid)),
            _ => None,
        }
        .filter(|(id, _)| !no_anger && *id > 0);
        let attack = match strike {
            Some(Impact::Player(request, _)) if !request.swept() && !blocked => {
                Some((request.hit.player, request.hit.uuid))
            }
            Some(Impact::Arrow(hit, Some(_))) => Some((hit.owner, hit.shooter)),
            _ => None,
        };
        let retaliation_excluded = if session
            .registry
            .damage_tag("minecraft:no_wolf_retaliation")
            .is_some()
        {
            tags.has("minecraft:no_wolf_retaliation")
        } else {
            matches!(cause, "sulfur_cube_hot" | "minecraft:sulfur_cube_hot")
        };
        session.slot.record_owner_combat(
            threat.filter(|_| !self.dead()),
            attack,
            session.level_time.game_time(),
            (!blocked).then_some(retaliation_excluded),
        );
        match strike {
            Some(_) if tags.has("minecraft:no_knockback") => {
                if animate && !intact {
                    self.impact_sound(session);
                }
                if let Some(Impact::Mob(hit, _)) = strike
                    && !self.dead()
                    && hit.burning
                {
                    self.zombie_ignite(session);
                }
            }
            // These damage types are in #no_knockback. The explosion
            // computes its own impulse after the damage callback.
            Some(
                Impact::BlockBlast(..) | Impact::Crystal(..) | Impact::Tnt(..) | Impact::Creeper(_) | Impact::PluginBlast(..),
            ) => {
                if animate && !intact {
                    self.impact_sound(session);
                }
            }
            Some(_) if blocked => {
                if let Some(Impact::Mob(hit, roster::MobContact::AttackKnockback(level))) = strike
                    && hit.kind == crate::mobs::Kind::Goat
                    && level > 0.
                {
                    self.melee_impulse(
                        session,
                        hit,
                        false,
                        level * if blocking < 0. { 0.25 } else { 0.5 },
                    )?;
                }
                if animate {
                    self.impact_sound(session);
                }
            }
            Some(Impact::Firework(rocket, _)) => {
                if animate {
                    self.damage_impact(session, rocket.pose.pos)?;
                }
            }
            Some(Impact::Falling((_, _, pose, _, _))) => {
                if animate {
                    self.damage_impact(session, pose.pos)?;
                }
            }
            Some(Impact::Potion(hit)) => {
                if animate {
                    self.damage_impact(session, hit.point)?;
                }
            }
            Some(Impact::Bullet(hit)) if animate => {
                self.projectile_knockback(session, hit.pose.motion)?;
            }
            Some(Impact::Wind(hit, _)) => {
                if animate {
                    self.projectile_knockback(session, hit.pose.motion)?;
                }
            }
            Some(Impact::Fireball(hit)) if animate && !hit.explosion => {
                self.projectile_knockback(session, hit.pose.motion)?;
            }
            Some(Impact::Arrow(hit, _)) if animate => {
                self.arrow_impact(session, hit.pose.motion, hit.knockback)?;
            }
            Some(Impact::Bullet(_) | Impact::Fireball(_) | Impact::Arrow(..)) => {}
            Some(Impact::Fangs(hit, _)) => {
                if animate && hit.source > 0 {
                    self.damage_impact(session, hit.pose.pos)?;
                }
            }
            Some(Impact::Mob(hit, contact)) => {
                let strength = match contact {
                    roster::MobContact::AttackKnockback(level) => level,
                    roster::MobContact::Attack => match hit.kind {
                        crate::mobs::Kind::Ravager | crate::mobs::Kind::Warden => 1.5,
                        crate::mobs::Kind::Hoglin | crate::mobs::Kind::Zoglin => 1.,
                        _ => 0.,
                    },
                    _ => 0.,
                };
                if let roster::MobContact::Spit(_, _, shot) = contact {
                    if animate {
                        let origin = std::array::from_fn(|i| self.pose.pos[i] - shot.motion[i]);
                        self.damage_impact(session, origin)?;
                    }
                } else if let roster::MobContact::SonicBoom(push) = contact {
                    self.sonic_impact(session, hit.pose.pos, push, animate)?;
                } else if animate
                    && matches!(
                        hit.kind,
                        crate::mobs::Kind::Hoglin | crate::mobs::Kind::Zoglin
                    )
                {
                    let push = hit.boar_push(
                        self.pose.pos,
                        f64::from(self.life.armor.knockback_resistance),
                        strength,
                    )?;
                    self.radial_push(session, hit.pose.pos, push)?;
                } else if animate && hit.kind == crate::mobs::Kind::IronGolem {
                    let lift = knockback_after_resistance(
                        f64::from(0.4f32),
                        f64::from(self.life.armor.knockback_resistance),
                    );
                    self.radial_push(session, hit.pose.pos, [0., lift, 0.])?;
                } else if (hit.trial_knockback || strength > 0.)
                    && !matches!(
                        hit.kind,
                        crate::mobs::Kind::Hoglin | crate::mobs::Kind::Zoglin
                    )
                {
                    let level = strength as f32 + f32::from(u8::from(hit.trial_knockback));
                    self.melee_impulse(session, hit, animate, f64::from(level * 0.5))?;
                } else if animate {
                    self.damage_impact(session, hit.pose.pos)?;
                }
                if !self.dead() && hit.burning {
                    self.zombie_ignite(session);
                }
            }
            Some(Impact::Dragon(hit)) => {
                if animate {
                    self.dragon_hurt(session, hit)?;
                }
            }
            Some(Impact::Player(request, _)) => {
                if !self.gameplay_impact(session, request.origin, Some(request), animate)? {
                    self.player_impact(session, request, animate)?;
                } else if animate {
                    self.impact_sound(session);
                }
            }
            Some(Impact::Command(hit)) if animate => {
                if let Some(origin) = hit.origin() {
                    self.damage_impact(session, origin)?;
                } else {
                    self.impact_sound(session);
                }
            }
            Some(Impact::Command(_) | Impact::Pearl(..) | Impact::Lightning(_)) | None => {}
        }
        if let Some(death) = death {
            let mut payload = Vec::new();
            put_varint(&mut payload, session.slot.id as usize);
            payload.extend(crate::chat::ComponentSerialization::write_network(
                &death.screen,
            )?);
            session.conn.send(69, &payload)?;
            self.life.combat.recheck(session, self.life.age, true)?;
            if let Some(message) = death.broadcast {
                let teams = session.time.teams();
                death::broadcast(
                    session.slot,
                    &message,
                    death::recipients(&teams, &session.slot.name),
                )?;
            }
            let mut event = session.slot.id.to_be_bytes().to_vec();
            event.push(3); // EntityEvent.DEATH
            session.entity_event(34, &event)?;
        }
        // LivingEntity calls onMobHurt on successful hits after death handling,
        // including lethal damage and stronger hits during damage immunity.
        if !blocked {
            let angles = self
                .life
                .effects
                .infested_angles(&mut self.random, session.difficulty.0);
            if !angles.is_empty() {
                let height = self.geometry().body([0.; 3]).max[1];
                session.world.infested_silverfish(
                    self.pose.pos,
                    self.pose.rotation,
                    height,
                    &angles,
                )?;
            }
        }
        if let Some(source) = criterion_source {
            self.advance_hurt(session, None, &source, damage)?;
            if let Some((uuid, victim)) = player.zip(victim)
                && (uuid == session.slot.profile_id
                    || Life::local_player(session.slot, session.world, uuid).is_some())
            {
                players.credit_gameplay(uuid, || OwnerEvent::Hurt {
                    victim,
                    source,
                    damage,
                });
            }
        }
        // Paper queues the health update until hurtServer returns, after
        // any death or revival callbacks have finished.
        self.sync_health(session)?;
        if !blocked || self.dead() {
            self.release_shoulders(session)?;
        }
        // LivingEntity reports false even when only partly blocked.
        Ok(if !blocked {
            DamageResult::Hurt { fresh: animate }
        } else {
            DamageResult::Ignored
        })
    }

    pub(super) fn respawn(&mut self, session: &mut Session<'_>) -> io::Result<()> {
        if !self.dead() {
            return Ok(());
        }
        // An impact processed while the old player was dead has no
        // teleport target, even when pearls survive the death itself.
        while session.slot.pearls.try_recv().is_ok() {}
        // Folia removes the old chunk loader and adds a new one, even for
        // a respawn in the same chunk. Reuse world snapshots only, never
        // the old connection's delivery state or queued block changes.
        let detached = session.slot.detach_for_respawn(&session.world.live)?;
        self.finish_respawn(session, detached, false)
    }

    pub(super) fn finish_respawn(
        &mut self,
        session: &mut Session<'_>,
        detached: crate::entity::DetachedEntity,
        alive: bool,
    ) -> io::Result<()> {
        let old = session.view.center;
        session
            .slot
            .receive_spawnpoint(&mut self.life.respawn, false);
        let origin = session.world;
        let fallback = session
            .worlds
            .map(|m| m.primary().as_ref())
            .unwrap_or(origin);
        let mut destination = fallback;
        let mut original = fallback.spawn();
        let mut source = RespawnSource::World;
        // A missing dimension falls back without erasing the saved point.
        // Keep the proposed neighborhood pinned until the plugin has
        // resolved the destination. No view is sent to the client yet.
        let mut proposed = None;
        let mut consume_anchor = None;
        if let Some(config) = self.life.respawn.as_ref()
            && let Some(level) = session.resolve_world(&config.dimension)
        {
            let dimension = level.dimension();
            let [x, y, z] = config.pos;
            if level.section_range().contains(&(y >> 4)) && allowed(config.pos.map(f64::from)) {
                let center = ChunkPos::new(x >> 4, z >> 4);
                if center != old || !std::ptr::eq(origin, level) {
                    origin.save_chunks()?;
                }
                let ready = level.watch_player(
                    session.slot,
                    center,
                    std::ptr::eq(origin, level).then_some(&session.view),
                )?;
                // Use the same captured origin to decide eligibility, event
                // flags and delayed depletion, even across a chunk boundary.
                let origin = ready.0.block(config.pos);
                let now = level.time.as_ref().unwrap_or(session.level_time).game_time();
                let border = level.border_at(now).edges(level.border.limit);
                if let Some(mut pose) = bed_spawn::resolve(config, border, session.registry, |at| {
                    if at == config.pos {
                        origin.clone()
                    } else {
                        ready.0.block(at)
                    }
                }) && allowed(pose.pos)
                {
                    if let Some(block) = origin.as_ref() {
                        if dimension == crate::level::BuiltinDimension::Nether
                            && *block.name() == "minecraft:respawn_anchor"
                        {
                            source = RespawnSource::Anchor;
                            if !alive && !config.forced {
                                consume_anchor = Some(ready.0.anchor_charge(config.pos, block));
                            }
                        } else if dimension == crate::level::BuiltinDimension::Overworld
                            && crate::chunk::Bed::is_bed(&block.name().to_string_lossy())
                        {
                            source = RespawnSource::Bed;
                        }
                    }
                    // Canvas passes yaw and a zero pitch to the async respawn.
                    pose.rotation[1] = 0.;
                    original = pose;
                    destination = level;
                    proposed = Some(ready);
                }
            }
            if proposed.is_none() {
                session.conn.send(39, &[0, 0, 0, 0, 0])?; // NO_RESPAWN_BLOCK_AVAILABLE
                source = RespawnSource::Missing;
                session.set_spawn(&mut self.life.respawn, None)?;
            }
        }
        if proposed.is_none() {
            original = fallback.player_spawn(session.registry)?;
        }
        let initial = match proposed {
            Some(ready) if ready.0.center == original.chunk() => ready,
            other => {
                let same = std::ptr::eq(origin, destination);
                if other.is_none() && (original.chunk() != old || !same) {
                    origin.save_chunks()?;
                }
                destination.watch_player(
                    session.slot,
                    original.chunk(),
                    other
                        .as_ref()
                        .map(|v| &v.0)
                        .or(same.then_some(&session.view)),
                )?
            }
        };
        // ServerPlayer.reset precedes the detached pre-event. Make its
        // values visible to observers without committing an unplaced life
        // to disk if the destination cannot be acquired.
        let mut pending = self.life.respawn_experience;
        let experience = if alive {
            self.experience
        } else {
            self.set_arrow_count(session, 0, true)?;
            self.life.arrow_decay = 0;
            self.life.stinger_count = 0;
            self.life.stinger_decay = 0;
            pending.reset(self.experience)
        };
        let respawn_vitals = Vitals {
            health: self
                .attributes
                .max_health(20., &crate::effects::ActiveEffects::default()),
            ..Vitals::default()
        };
        if session.player_details && !alive {
            session.slot.refresh_details(roster::DetailSource {
                vitals: respawn_vitals,
                max_health: respawn_vitals.health,
                experience,
                xp_delay: 0,
                ..self.details()
            });
        }
        let anchor_world = destination;
        let (dimension, spawn) = session.respawn_target(destination, original, source, alive)?;
        if dimension != destination.dimension() {
            destination = session
                .resolve_world(dimension.id())
                .ok_or_else(|| invalid("respawn dimension unavailable"))?;
        }
        let center = spawn.chunk();
        let (view, mut chunks) =
            if std::ptr::eq(destination, anchor_world) && center == original.chunk() {
                initial
            } else {
                drop(initial);
                let same = std::ptr::eq(origin, destination);
                if std::ptr::eq(origin, anchor_world) && original.chunk() == old {
                    origin.save_chunks()?;
                }
                destination.watch_player(session.slot, center, same.then_some(&session.view))?
            };
        session.place_player(&detached, destination, spawn, view)?;
        self.debug_tracking = None;

        self.client_load = Default::default();
        if !self.life.rockets.is_empty() {
            self.life.rockets.clear();
            session.slot.publish_rockets(&[]);
        }
        let removed_effects = if alive {
            self.motion.shift = false;
            self.attack.moved([0.; 3], [0.; 3]);
            Vec::new()
        } else {
            self.life.state = respawn_vitals;
            self.life.respawn_experience = pending;
            self.experience = experience;
            let removed_effects = self.life.effects.clear();
            self.life.effects.limit_absorption(0.);
            self.refresh_effect_invisibility();
            self.xp_delay = 0;
            self.life.exposure.respawn();
            self.velocity = [0.; 3];
            self.life.last_jump = None;
            self.life.frost = 0.;
            self.motion = Default::default();
            self.life.metadata = Default::default();
            self.life.armor = Default::default();
            self.life.passives = Default::default();
            self.life.cooldown.reset();
            self.publish_cooldown(session);
            self.life.last_hurt_by_player = None;
            self.life.last_hurt_by_mob = None;
            self.life.combat = Default::default();
            self.life.item_cooldowns.clear();
            session
                .slot
                .publish_item_cooldowns(&self.life.item_cooldowns, false);
            self.life.age = 0;
            self.life.last_mob_hurt = 0;
            self.life.last_level_up = 0;
            removed_effects
        };
        self.life.portal = None;
        self.life.pending_portal = None;
        self.life.pending_end = None;
        self.life.pending_gateway = None;
        self.life.portal_path.clear();
        self.life.changing_dimension = true;
        self.life.tick = None;
        self.life.sent = None;
        self.life.scores = None;
        self.pose = spawn;
        self.begin_teleport(self.pose.pos);
        // Placement has committed on the destination owner. Keep movement
        // gated by the ACK, but save the new life and its position together
        // even if the connection breaks during the first terrain batch.
        self.confirm_pose(session.world);
        session.publish(self);
        drop(detached);

        // The transfer has committed even if this connection drops during
        // its first packet batch. Debit the source world, never a listener's
        // redirected destination. Send the current terrain after the debit.
        if let Some(charge) = consume_anchor {
            match anchor_world.deplete_anchor(charge) {
                Ok(true) if std::ptr::eq(anchor_world, destination) => {
                    for chunk in &mut chunks {
                        if let Some(fresh) = session.view.chunk(chunk.pos()) {
                            *chunk = fresh;
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => eprintln!("Respawn anchor depletion failed after placement: {error}"),
            }
        }
        // Commit the new mode before terrain delivery can fail. An alive
        // respawn after the End credits does not run the death callback.
        if !alive && fallback.hardcore() {
            use crate::gamerules::{Rule, Value};
            session.level_time.edit_rules(
                fallback,
                session.slot.id,
                vec![(Rule::SpectatorsGenerateChunks, Value::Bool(false))],
                false,
            )?;
            self.apply_game_mode(GameMode::Spectator, session, GameModeCause::HardcoreDeath)?;
        }

        self.effect_events(session, removed_effects)?;
        let mut fields = super::spawn_info(self, session.world, session.registry)?;
        fields.push(0);
        session.conn.send(84, &fields)?;
        session.send_pre_add(self.experience)?;
        if alive {
            self.send_active_effects(session)?;
        } else {
            self.send_post_effects(session)?;
        }
        session.send_level_info()?;
        session.resend_permissions()?;
        session.send_view_settings()?;
        session
            .conn
            .send(73, &position_packet(self.teleport, self.pose))?;
        self.sync_contents(session)?;
        self.refresh_self_data(session)?;
        session.conn.send(107, &[self.selected as u8])?;
        session.send_rules_after_respawn()?;
        session.conn.send(65, &self.abilities.packet())?;
        self.sync_health(session)?;
        if source == RespawnSource::Anchor {
            use crate::protocol::sound;
            use crate::random::RandomSource;
            let id = session
                .registry
                .id(
                    "minecraft:sound_event",
                    "minecraft:block.respawn_anchor.deplete",
                )
                .ok_or_else(|| invalid("missing anchor depletion sound"))?;
            session.conn.send(
                sound::SOUND,
                &sound::packet(
                    id,
                    sound::BLOCKS,
                    self.pose.pos,
                    1.,
                    1.,
                    self.random.next_long(),
                ),
            )?;
        }
        self.advance_dimension(session, origin.dimension_key(), true)?;
        session.control(PlayerControl::PostRespawn {
            dimension: anchor_world.dimension(),
            spawn: original.into(),
            source,
            alive,
        })?;
        session.relight(&chunks)
    }
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn gameplay_food_level_veto_then_replacement() -> io::Result<()> {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let settings = PlaySettings {
        food_level_change_events: Some(Arc::new(move |_, level, item| {
            assert!(item.is_none());
            assert_eq!(level, 19);
            (calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) != 0).then_some(12)
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.life.state.saturation = 0.;
        for expected in [20, 12] {
            player.life.state.exhaustion = 5.;
            player.tick_food(session, crate::properties::Difficulty::Normal, false)?;
            assert_eq!(player.life.state.food, expected);
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn gameplay_air_veto_prevents_drowning_damage() -> io::Result<()> {
    let settings = PlaySettings {
        air_change_events: Some(Arc::new(|_, amount| {
            assert_eq!(amount, 0);
            None
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.life.air_before_hazards = Some(-19);
        player.life.exposure.air = 0;
        let old = player.life.state.health;
        player.hurt(session, "drown", 2.)?;
        assert_eq!(player.life.exposure.air, -19);
        assert_eq!(player.life.state.health, old);
        Ok(())
    })
}

#[test]
#[ignore = "requires the vanilla registry and armor snapshots"]
fn datapack_damage_reaches_player_and_mob_armor_and_shields() -> io::Result<()> {
    use crate::commands::{Command, CommandSet};
    use crate::datapack::{DataPackOverlay, tests::write_pack};
    use crate::mobs::{Kind as MobKind, Mob};
    use crate::play::game::command::mailbox::harm::Hit;
    let dir = tempfile::tempdir()?;
    let definition = r#"{"message_id":"test","scaling":"never","exhaustion":0.25}"#;
    write_pack(
        dir.path(),
        "damage",
        None,
        &[
            ("demo/damage_type/plain.json", definition),
            ("demo/damage_type/pierce.json", definition),
            ("demo/damage_type/unguarded.json", definition),
            ("demo/damage_type/both.json", definition),
            (
                "minecraft/tags/damage_type/bypasses_armor.json",
                r#"{"values":["demo:pierce","demo:both"]}"#,
            ),
            (
                "minecraft/tags/damage_type/bypasses_shield.json",
                r#"{"values":["demo:unguarded","demo:both"]}"#,
            ),
            (
                "minecraft/tags/damage_type/is_fire.json",
                r#"{"replace":true,"values":[]}"#,
            ),
            (
                "minecraft/tags/damage_type/bypasses_cooldown.json",
                r#"{"values":["demo:both"]}"#,
            ),
        ],
    )?;
    let packs = DataPackOverlay::discover(dir.path(), &[], &[])?;
    assert!(packs.diagnostics.is_empty(), "{:?}", packs.diagnostics);
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?
        .with_datapacks(&packs.overlay)?;
    let armor = crate::armor::Armor::load(crate::armor::VANILLA_ARMOR, &registry)?;
    assert!(!armor.damage_type(&registry, "lava")?.fire);
    assert_eq!(armor.damage_type(&registry, "demo:both")?.exhaustion, 0.25);
    let settings = PlaySettings {
        armor: Some(Arc::new(armor)),
        ..Default::default()
    };
    let (world, executor) = World::open(dir.path(), settings.rate)?;
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let victim = roster
        .reserve(
            &world,
            &Profile {
                name: "Target".into(),
                id: [7; 16],
                properties: vec![],
            },
        )?
        .unwrap();
    let (view, _) = world.watch(world.spawn().chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(io::Cursor::default()));
    let mut session = Session::new(
        &mut conn, &registry, &world, &victim, &time, &settings, view,
    );
    for (name, shield, blocked, bypass) in [
        ("plain", false, false, false),
        ("pierce", false, false, true),
        ("plain", true, true, false),
        ("pierce", true, true, true),
        ("unguarded", true, false, false),
        ("both", true, false, true),
    ] {
        let mut player = Player {
            pose: world.spawn(),
            ..Default::default()
        };
        player.pose.rotation = [0.; 2];
        player.abilities.change_mode(GameMode::Survival, true);
        player.client_load.confirm();
        player.inventory[38] = Some(Item::new("minecraft:diamond_chestplate", 1)?);
        let mut mob = Mob::new(1, MobKind::Cow, Default::default(), false)?;
        mob.pose.pos = player.pose.pos;
        mob.plugin_equipment.get_or_insert_with(Default::default)[4] =
            Some(player.inventory[38].clone());
        if shield {
            player.inventory[40] = Some(Item::new("minecraft:shield", 1)?);
            player.life.active = Some((
                eating::Active::Block {
                    hand: crate::consumption::Hand::Off,
                    guard: shield::Guard::Native("minecraft:shield".into()),
                    elapsed: 5,
                },
                Instant::now(),
            ));
            mob.plugin_equipment.get_or_insert_with(Default::default)[1] =
                Some(player.inventory[40].clone());
        }
        let [x, y, z] = player.pose.pos;
        let origin = Some([x, y, z + 2.]);
        let Command::Harm(command) = CommandSet::all()
            .parse(
                &format!("/damage @s 5 demo:{name} at ~ ~ ~2"),
                player.pose.pos,
                &registry,
            )
            .unwrap()
        else {
            panic!("expected /damage")
        };
        let hit = Hit {
            kind: command.kind,
            amount: command.amount,
            kill: false,
            direct: None,
            cause: None,
            at: origin,
        };
        let expected = if blocked {
            0.
        } else if bypass {
            5.
        } else {
            3.8
        };
        let hp = player.life.state.health;
        player.command_damage(&mut session, &hit)?;
        mob.command_damage(&registry, hit.amount, hit.kind, origin, None);
        assert!(
            (hp - player.life.state.health - expected).abs() < 0.0001,
            "player {name} {shield} lost {}",
            hp - player.life.state.health
        );
        assert!(
            (10. - mob.health - expected).abs() < 0.0001,
            "mob {name} {shield} lost {}",
            10. - mob.health
        );
        if name == "both" {
            assert!(player.command_damage(&mut session, &hit)?);
            assert!(mob.command_damage(&registry, hit.amount, hit.kind, origin, None));
            assert_eq!(mob.health, 0.);
            assert_eq!(player.life.state.health, hp - 10.);
        }
    }
    drop(session);
    drop(victim);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn exhaustion_event_applies_signed_edits_only_when_allowed() -> io::Result<()> {
    let settings = PlaySettings {
        controls: Some(Arc::new(|_, action| match action {
            PlayerControl::Exhaust { reason, .. } => ControlReply {
                cancelled: reason == "JUMP",
                life: Some(LifeChange::Exhaust(-2.5)),
                ..Default::default()
            },
            _ => Default::default(),
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.exhaust(session, "JUMP_SPRINT", 0.2)?;
        assert_eq!(player.life.state.exhaustion, -2.5);
        player.exhaust(session, "JUMP", 0.05)?;
        assert_eq!(player.life.state.exhaustion, -2.5);
        Ok(())
    })
}

#[test]
fn powder_snow_landing_sound_thresholds() {
    assert_eq!(powder_fall_sound(3.999), None);
    assert_eq!(
        powder_fall_sound(4.),
        Some("minecraft:entity.player.small_fall")
    );
    assert_eq!(
        powder_fall_sound(6.999),
        Some("minecraft:entity.player.small_fall")
    );
    assert_eq!(
        powder_fall_sound(7.),
        Some("minecraft:entity.player.big_fall")
    );
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn powder_snow_catches_a_long_fall_without_ordinary_damage() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        session.world.set_block(
            &session.view,
            [40, 65, 40],
            BlockState::new("minecraft:powder_snow"),
        )?;
        player.pose.pos = [40.5, 66.3, 40.5];
        player.pose.grounded = false;
        player.life.state.fall_distance = 9.;
        let old = player.pose;
        let landing = Pose {
            pos: [40.5, 65. + f64::from(0.9f32), 40.5],
            grounded: true,
            ..old
        };
        assert!(!player.checked_movement(0, landing, session)?);
        player.fall(session, old)?;
        assert_eq!(player.life.state.health, 20.);
        assert_eq!(player.life.state.fall_distance, 0.);
        assert!(hazards::Contact::at(session, player, false)?.powder);
        player.inventory[36] = Some(Item::new("leather_boots", 1)?);
        player.pose.pos[1] = 66.;
        assert!(player.checked_movement(0, landing, session)?);
        Ok(())
    })
}

#[test]
#[ignore = "requires the Canvas registry and loot snapshots"]
fn ordinary_jump_uses_takeoff_attributes_and_keeps_airborne_impact_velocity() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        session.world.set_block(
            &session.view,
            [40, 69, 40],
            BlockState::new("minecraft:honey_block"),
        )?;
        player.attributes.set(crate::attributes::Key::Jump, 0.8);
        player.life.effects.give(
            Kind::JumpBoost,
            crate::effects::Details {
                duration: 100,
                amplifier: 1,
                ambient: false,
                visible: false,
                icon: false,
            },
        )?;
        player.motion.sprint = true;
        player.pose.pos = [40.5, 70., 40.5];
        player.pose.rotation = [0.; 2];
        player.pose.grounded = true;
        let old = player.pose;
        player.pose.grounded = false;
        player.pose.pos[1] += 0.6;
        player.pose.rotation[0] = 90.;
        player.fall(session, old)?;
        let power = f64::from(0.8f32 * 0.5 + 0.2);
        assert_eq!(player.flight_motion(), [0., power, 0.2]);
        player.jump_from_ground(session, old);
        assert_eq!(player.flight_motion(), [0., power, 0.2]);
        player.radial_impact(session, [39.5, 70., 40.5])?;
        assert_eq!(player.flight_motion(), [f64::from(0.4f32), power, 0.1]);
        let accepted = player.pose.pos;
        player.tick_impulse_velocity(session, false)?;
        assert_eq!(player.pose.pos, accepted);
        assert_eq!(player.velocity[1], (power - 0.08) * f64::from(0.98f32));
        assert_eq!(player.velocity[2], 0.1 * f64::from(0.91f32));
        player.velocity[1] = 1.;
        player.jump_from_ground(session, old);
        assert_eq!(player.velocity[1], 1.);
        Ok(())
    })
}

#[test]
#[ignore = "requires the registry snapshot"]
fn hardcore_login_and_death_preserve_spectator_but_credits_do_not_switch() -> io::Result<()> {
    use std::io::Cursor;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (tx, rx) = mpsc::channel();
    let settings = PlaySettings {
        controls: Some(Arc::new(move |_, action| {
            if let PlayerControl::GameMode { cause, to, .. } = action {
                tx.send((cause, to)).unwrap();
            }
            ControlReply::default()
        })),
        default_mode: GameMode::Survival,
        force_mode: true,
        ..Default::default()
    };
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.difficulty = Some(Arc::new(
        crate::difficulty::SavedDifficulty::open_disposable(
            dir.path(),
            world.difficulty(settings.difficulty),
            true,
        )?,
    ));
    let time = time::Time::start(dir.path(), &registry, &world, None)?;
    world.time = Some(time.clone());
    let roster = Roster::default();
    let profile = Profile {
        id: [7; 16],
        name: "Traveler".into(),
        properties: vec![],
    };
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry)?;
    let (view, _) = world.watch(player.pose.chunk())?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
    enter(&mut session, &player, &profile)?;
    let transport::Transport::Memory(stream) = session.conn.stream() else {
        unreachable!()
    };
    let login = Connection::new(Cursor::new(stream.get_ref().clone())).receive()?;
    assert_eq!(login.id, 50);
    assert_eq!(login.payload[4], 1);
    player.confirm_pose(&world);
    session.refresh(&player)?;
    let detached = slot.detach_for_respawn(&world.live)?;
    player.finish_respawn(&mut session, detached, true)?;
    assert_eq!(player.abilities.mode, GameMode::Survival);
    assert!(time.rules().spectators_generate_chunks);
    assert!(rx.try_recv().is_err());
    player.life.state.health = 0.;
    player.respawn(&mut session)?;
    assert_eq!(
        rx.try_recv().unwrap(),
        (GameModeCause::HardcoreDeath, GameMode::Spectator)
    );
    assert!(!time.rules().spectators_generate_chunks);
    assert!(!slot.can_generate(&world));
    player.save(&world.players, &mut data, &registry)?;
    let (restored, _) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(restored.abilities.mode, GameMode::Spectator);
    drop(session);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn peaceful_regeneration_precedes_the_food_clock() -> io::Result<()> {
    use crate::properties::Difficulty;
    use std::sync::Mutex;

    let reasons = Arc::new(Mutex::new(Vec::new()));
    let observed = reasons.clone();
    let settings = PlaySettings {
        controls: Some(Arc::new(move |_, event| {
            if let PlayerControl::Heal {
                amount,
                reason,
                fast,
            } = event
            {
                observed.lock().unwrap().push((amount, reason, fast));
                return ControlReply {
                    life: Some(LifeChange::Heal(0.5)),
                    ..Default::default()
                };
            }
            ControlReply::default()
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        session.difficulty.0 = Difficulty::Peaceful;
        player.life.state = Vitals {
            health: 8.,
            food: 2,
            saturation: 0.,
            ..Default::default()
        };
        for age in 1..20 {
            player.life.age = age;
            player.tick_peaceful_regeneration(session, true)?;
            assert!(!player.tick_food(session, Difficulty::Peaceful, true)?);
        }
        assert_eq!(player.life.state.health, 8.);
        assert_eq!(player.life.state.food, 3);
        assert_eq!(player.life.state.saturation, 0.);
        assert!(reasons.lock().unwrap().is_empty());

        player.life.age = 20;
        player.life.state.exhaustion = 5.;
        player.tick_peaceful_regeneration(session, true)?;
        assert_eq!(player.life.state.saturation, 1.);
        assert!(!player.tick_food(session, Difficulty::Peaceful, true)?);
        assert_eq!(player.life.state.health, 8.5);
        assert_eq!(player.life.state.food, 4);
        assert_eq!(player.life.state.saturation, 0.);
        assert_eq!(*reasons.lock().unwrap(), [(1., "REGEN", false)]);

        let before = player.life.state;
        player.life.age = 40;
        player.tick_peaceful_regeneration(session, false)?;
        session.difficulty.0 = Difficulty::Normal;
        player.tick_peaceful_regeneration(session, true)?;
        assert_eq!(player.life.state, before);
        Ok(())
    })
}

#[test]
fn permanent_invulnerability_has_damage_source_exceptions() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.life.invulnerable = true;
        session.player_details = true;
        session.publish(player);
        player.publish_cooldown(session);
        let properties = session
            .slot
            .roster
            .entities()
            .plugin_living_properties(session.slot.id)
            .unwrap();
        assert_eq!(properties[0] & 1, 1);
        assert!(!player.hurt_from(session, "generic", 2., None)?);
        assert_eq!(player.life.state.health, 20.);
        assert!(player.can_take_damage(false, true));
        assert!(player.hurt_from(session, "out_of_world", 2., None)?);
        assert_eq!(player.life.state.health, 18.);
        player.abilities = PlayerAbilities::new(GameMode::Creative);
        assert!(!player.can_take_damage(false, true));
        assert!(player.can_take_damage(true, false));
        Ok(())
    })
}

#[test]
fn death_reset_clears_embedded_projectile_counters_and_timers() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        player.life.state.health = 0.;
        player.life.arrow_count = 2;
        player.life.arrow_decay = 480;
        player.life.stinger_count = 3;
        player.life.stinger_decay = 540;
        player.respawn(session)?;
        assert_eq!(player.life.arrow_count, 0);
        assert_eq!(player.life.arrow_decay, 0);
        assert_eq!(player.life.stinger_count, 0);
        assert_eq!(player.life.stinger_decay, 0);
        Ok(())
    })
}

#[test]
fn entity_land_veto_and_distance_edits_change_player_landing() -> io::Result<()> {
    use std::sync::Mutex;

    let seen = Arc::new(Mutex::new(Vec::new()));
    let observed = seen.clone();
    let settings = PlaySettings {
        controls: Some(Arc::new(move |_, event| {
            if let PlayerControl::Land { pos, distance } = event {
                observed.lock().unwrap().push((pos, distance));
                return ControlReply {
                    cancelled: pos[0] == 38,
                    life: match pos[0] {
                        40 => Some(LifeChange::Landing(0.)),
                        42 => Some(LifeChange::Landing(4.)),
                        _ => None,
                    },
                    ..Default::default()
                };
            }
            ControlReply::default()
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        for (x, health) in [(38, 20.), (40, 20.), (42, 19.), (44, 15.)] {
            let pos = [x, 70, 40];
            assert!(session.world.set_block(
                &session.view,
                pos,
                BlockState::new("minecraft:stone")
            )?);
            player.pose = Pose {
                pos: [f64::from(x) + 0.5, 71., 40.5],
                grounded: true,
                ..Default::default()
            };
            let mut old = player.pose;
            old.pos[1] += 0.5;
            old.grounded = false;
            player.life.cooldown.reset();
            player.life.state.health = 20.;
            player.life.state.fall_distance = 7.5;
            player.fall(session, old)?;
            assert_eq!(player.life.state.health, health);
            assert_eq!(player.life.state.fall_distance, 0.);
        }
        assert_eq!(
            *seen.lock().unwrap(),
            [
                ([38, 70, 40], 8.),
                ([40, 70, 40], 8.),
                ([42, 70, 40], 8.),
                ([44, 70, 40], 8.),
            ]
        );
        Ok(())
    })
}

#[test]
fn partial_support_beds_honey_and_suppressed_rebound() -> io::Result<()> {
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        for (x, name, height, shift, damage, bounces) in [
            (38, "red_bed", 9. / 16., false, 2., true),
            (40, "red_bed", 9. / 16., true, 2., false),
            (42, "straw_bed", 4. / 16., false, 7., false),
            (44, "honey_block", 15. / 16., false, 1., false),
        ] {
            let pos = [x, 70, 40];
            let block = BlockState::new(format!("minecraft:{name}").as_str());
            assert!(session.world.set_block(
                &session.view,
                [x, 69, 40],
                BlockState::new("minecraft:stone")
            )?);
            assert!(session.world.set_block(&session.view, pos, block)?);
            player.pose = Pose {
                pos: [f64::from(x) + 1.05, 70. + height, 40.5],
                grounded: true,
                ..Default::default()
            };
            player.motion.shift = shift;
            player.life.cooldown.reset();
            player.life.state.health = 20.;
            player.life.state.fall_distance = 9.5;
            player.velocity = [0., -1., 0.];
            let mut old = player.pose;
            old.pos[1] += 0.5;
            old.grounded = false;
            assert_eq!(
                player.landing_support(session, old).1.unwrap().name,
                format!("minecraft:{name}")
            );
            player.fall(session, old)?;
            assert_eq!(
                player.life.state.health,
                20. - damage,
                "{name} shift={shift}"
            );
            assert_eq!(player.life.state.fall_distance, 0.);
            if bounces {
                let expected = (1. + 0.5 * 0.08) * (1. + 0.5 * (f64::from(0.98_f32) - 1.)) * 0.75;
                assert_eq!(player.velocity[1], expected);
            } else {
                assert!(player.velocity[1] <= 0.);
            }
        }
        player.motion.shift = false;
        player.velocity[1] = -0.08;
        assert_eq!(player.rebound(-0.04, 0.75), None);
        Ok(())
    })
}

#[test]
fn upward_tip_adds_two_and_a_half_before_safe_distance_and_protection() -> io::Result<()> {
    use crate::attributes::Key;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let settings = PlaySettings {
        armor: Some(Arc::new(crate::armor::Armor::load(
            crate::armor::VANILLA_ARMOR,
            &registry,
        )?)),
        controls: Some(Arc::new(|_, action| {
            if let PlayerControl::Damage { cause, amount, .. } = action {
                assert_eq!(cause, "stalagmite");
                assert!(amount == 7. || amount == 10.);
            }
            ControlReply::default()
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        let state = BlockState::new("minecraft:pointed_dripstone")
            .with_property("vertical_direction", "up")
            .with_property("thickness", "tip")
            .with_property("waterlogged", "false");
        session
            .world
            .set_block(&session.view, [40, 70, 40], state)?;
        player.pose = Pose {
            pos: [40.5, 70. + 11. / 16., 40.5],
            grounded: true,
            ..Default::default()
        };
        let mut old = player.pose;
        old.pos[1] += 0.5;
        old.grounded = false;
        player.life.state.fall_distance = 3.5;
        player.fall(session, old)?;
        assert_eq!(player.life.state.health, 13.);
        player.life.cooldown.reset();
        player.attributes.set(Key::SafeFall, 4.);
        player.attributes.set(Key::FallDamage, 2.);
        let mut boots = Item::new("diamond_boots", 1)?;
        boots.set_enchantment("feather_falling", 2, session.registry)?;
        player.inventory[36] = Some(boots);
        player.life.state.fall_distance = 3.5;
        player.fall(session, old)?;
        assert!((player.life.state.health - (13. - 10. * 0.76)).abs() < 1e-5);
        Ok(())
    })
}

#[test]
fn damage_event_commits_edited_cost_absorption_and_wear_once() -> io::Result<()> {
    use crate::armor::{Armor, VANILLA_ARMOR};
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let settings = PlaySettings {
        armor: Some(Arc::new(Armor::load(VANILLA_ARMOR, &registry)?)),
        controls: Some(Arc::new(|_, action| {
            let mut reply = ControlReply::default();
            if let PlayerControl::Damage {
                mitigation,
                amount,
                reduction,
                ..
            } = action
            {
                let mut outcome = mitigation.resolve(amount, reduction);
                assert_eq!(reduction, 0.);
                let [hat, blocking, armor, resistance, magic, absorption] =
                    mitigation.modifiers(amount);
                assert_eq!(hat, -amount * 0.25);
                assert_eq!(blocking, 0.);
                assert!(armor < 0. && resistance < 0. && magic < 0.);
                assert_eq!(absorption, -2.);
                if amount == 12. {
                    reply.cancelled = true;
                } else {
                    outcome.damage = 6.75;
                    outcome.absorbed = 0.5;
                    outcome.helmet_wear = 8.;
                    outcome.armor_wear = 4.;
                    reply.life = Some(LifeChange::FinalDamage(outcome));
                }
            }
            reply
        })),
        ..Default::default()
    };
    mining::tests::with_event_session(settings, |player, session, _| {
        player.abilities = PlayerAbilities::new(GameMode::Survival);
        let mut helmet = Item::new("diamond_helmet", 1)?;
        helmet.set_enchantment("protection", 3, session.registry)?;
        player.inventory[39] = Some(helmet);
        player.life.effects.plugin_absorption(2.)?;
        player.life.effects.give(
            Kind::Resistance,
            crate::effects::Details {
                duration: 100,
                amplifier: 0,
                ambient: false,
                visible: false,
                icon: false,
            },
        )?;
        player.hurt(session, "falling_anvil", 12.)?;
        assert_eq!(player.life.state.health, 20.);
        assert_eq!(player.life.cooldown.remaining, 0);
        assert_eq!(player.life.effects.absorption(), 2.);
        assert_eq!(player.inventory[39].as_ref().unwrap().damage(), 0);
        player.hurt(session, "falling_anvil", 16.)?;
        assert_eq!(player.life.state.health, 13.25);
        assert_eq!(player.life.cooldown.last, 12.);
        assert_eq!(player.life.effects.absorption(), 1.5);
        assert_eq!(player.inventory[39].as_ref().unwrap().damage(), 3);
        Ok(())
    })
}

#[test]
fn live_equipment_refresh_combines_enchantments_with_base_and_resets_on_switch() -> io::Result<()> {
    use crate::attributes::Key;
    mining::tests::with_event_session(Default::default(), |player, session, _| {
        let mut pick = Item::new("diamond_pickaxe", 1)?;
        pick.set_enchantment("efficiency", 3, session.registry)?;
        player.inventory[0] = Some(pick);
        player.attributes.set(Key::Efficiency, 2.);
        player.refresh_enchantments(session)?;
        assert_eq!(player.command_value(Key::Efficiency, 0.), 12.);
        let native = player.live_attribute(Key::Efficiency, session)?;
        assert_eq!(
            player.attributes.names(Key::Efficiency, &native),
            ["minecraft:enchantment.efficiency/mainhand"]
        );
        player.select_hotbar(session, 1)?;
        player.refresh_enchantments(session)?;
        assert_eq!(player.command_value(Key::Efficiency, 0.), 2.);
        Ok(())
    })
}

#[test]
fn slime_landing_suppresses_damage_and_rebounds_from_clipped_travel_and_velocity() -> io::Result<()>
{
    use crate::registry::CollisionBox;
    use std::io::Cursor;

    let dir = tempfile::tempdir()?;
    let mut registry = crate::registry::terrain_registry(&["minecraft:slime_block"]);
    registry.set_test_clocks();
    registry.test_block_shape(
        1,
        &[CollisionBox {
            min: [0.; 3],
            max: [1.; 3],
        }],
    );
    let registry = Arc::new(registry);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::configured(dir.path(), &settings)?;
    world.registry = Some(registry.clone());
    let clock = time::Time::start(dir.path(), &registry, &world, None)?;
    let roster = Roster::default();
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Slime".into(),
                id: [19; 16],
                properties: Vec::new(),
            },
        )?
        .unwrap();
    let (view, _) = world.watch(CENTER)?;
    let mut conn = Connection::new(transport::Transport::Memory(Cursor::default()));
    let mut session = Session::new(&mut conn, &registry, &world, &slot, &clock, &settings, view);
    assert!(world.set_block(
        &session.view,
        [40, 80, 40],
        BlockState::new("minecraft:slime_block")
    )?);

    let old = Pose {
        pos: [40.5, 81.5, 40.5],
        grounded: false,
        ..Default::default()
    };
    let landing = Pose {
        pos: [40.5, 81., 40.5],
        grounded: true,
        ..old
    };
    let mut player = Player {
        waiting: false,
        abilities: PlayerAbilities::new(GameMode::Survival),
        ..Default::default()
    };
    player.client_load.confirm();
    for shift in [false, true] {
        player.pose = old;
        player.motion.shift = shift;
        player.life.state.fall_distance = 18.;
        player.velocity = [0.1, -1.5, -0.2];
        let mut packet = landing;
        packet.pos[1] = 81. - 1e-6;
        assert!(!player.checked_movement(0, packet, &session)?);
        assert!(player.motion.collision_below);
        player.fall(&mut session, old)?;
        assert_eq!(player.life.state.health, 20.);
        assert_eq!(player.life.state.fall_distance, 0.);
        let portion = 0.5 / 1.5;
        let expected = if shift {
            0.
        } else {
            (1.5 + portion * 0.08) * (1. + portion * (f64::from(0.98f32) - 1.))
        };
        assert_eq!(player.velocity, [0.1, expected, -0.2]);
    }
    player.motion.shift = false;
    assert_eq!(
        player.slime_restitution(&registry, [0.1, -0.05, -0.2], -0.01, [true, false]),
        [0., 0., -0.2],
    );
    drop(session);
    executor.shutdown().unwrap();
    Ok(())
}
