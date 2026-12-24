//! AbstractArrow. Reuse region flights, hit callbacks and saved
//! projectile identities. Damage to a player is resolved by its owning loop.
mod pickup;
use super::*;
use crate::crafting::fireworks::{FIREWORKS, Fireworks, ROCKET};
use crate::item_behaviors_inventory::charged;
use crate::play::{ArrowEvent, FireworkSource, HitMob};
use crate::player_data::Item;
use crate::random::{LegacyRandomSource, RandomSource};
use crate::thrown::{Hit, Kind as Projectile, Thrown};

#[derive(Clone, Debug, PartialEq)]
pub struct ArrowSource {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub owner: i32,
    pub shooter: [u8; 16],
    pub shooter_mob: Option<HitMob>,
    pub player: bool,
    pub pickup: u8,
    pub embedded: bool,
    pub shake: u8,
    pub ammo: crate::thrown::coating::Ammunition,
    pub stray: bool,
    pub bogged: bool,
    pub parched: bool,
    pub pillager: bool,
    pub ticks: i32,
    pub left_shooter: bool,
    pub damage: f32,
    pub base_damage: f64,
    pub critical: bool,
    pub knockback: u8,
    pub(crate) piercing: u8,
    pub burning: bool,
}

impl ArrowSource {
    pub(in crate::play) fn impact_damage(&self, registry: &RegistrySnapshot, target: &str) -> f32 {
        if self.ammo.id == "minecraft:trident" {
            self.damage + Mob::impaling_bonus(registry, &self.ammo, target)
        } else {
            self.damage
        }
    }

    pub(crate) fn player(shot: &Thrown, shooter: [u8; 16]) -> Self {
        Self::from_shot(shot, shooter, None)
    }

    fn from_shot(shot: &Thrown, shooter: [u8; 16], mob: Option<&Mob>) -> Self {
        let Projectile::Arrow(arrow) = shot.kind else {
            unreachable!()
        };
        Self {
            id: shot.id,
            uuid: shot.uuid,
            pose: shot.pose,
            owner: if shot.player_arrow() {
                shot.owner
            } else {
                mob.map_or(0, |m| m.id)
            },
            shooter,
            shooter_mob: mob.map(|m| HitMob {
                uuid: m.uuid,
                kind: m.kind.id(),
                pose: m.pose,
                health: m.health,
            }),
            player: shot.player_arrow(),
            pickup: arrow.pickup,
            embedded: arrow.embedded,
            piercing: arrow.pierce,
            shake: arrow.shake,
            ammo: crate::thrown::coating::Ammunition::new(shot.item.clone(), arrow.duration),
            stray: arrow.stray,
            bogged: arrow.bogged,
            parched: arrow.parched,
            pillager: arrow.pillager(),
            ticks: shot.ticks,
            left_shooter: shot.left_owner,
            damage: arrow.damage(
                shot.pose.motion,
                shot.bow
                    .as_deref()
                    .map_or(arrow.mob_power(), |bow| bow.enchantment("power")),
            ),
            base_damage: arrow.base_damage(),
            critical: arrow.critical,
            knockback: shot
                .bow
                .as_deref()
                .map_or(arrow.mob_punch(), |bow| bow.enchantment("punch")),
            burning: arrow.fire > 0,
        }
    }
}

// A player can leave the region while the impact is in the inbox. Never
// hold region locks waiting for its decision. Dropping an unhandled request
// has the same effect as an unsuccessful hurtServer call.
#[derive(Clone)]
pub(in crate::play) struct ArrowReply(Arc<Pending>);

type ArrowResult = (bool, Option<CriterionEntity>);

struct Pending(Arc<std::sync::OnceLock<ArrowResult>>);

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self.0.set((false, None));
    }
}

impl std::fmt::Debug for ArrowReply {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("ArrowReply")
            .field("resolved", &self.0.0.get().is_some())
            .finish()
    }
}

impl ArrowReply {
    pub(in crate::play) fn finish(&self, accepted: bool) {
        self.finish_with_victim(accepted, None);
    }

    pub(in crate::play) fn finish_with_victim(
        &self,
        accepted: bool,
        victim: Option<CriterionEntity>,
    ) {
        let _ = self.0.0.set((accepted, victim));
    }
}

#[derive(Clone)]
pub(super) struct Waiting(Arc<std::sync::OnceLock<ArrowResult>>);

impl Waiting {
    pub(super) fn result(&self) -> Option<ArrowResult> {
        self.0.get().cloned()
    }
}

fn crossbow_payload(weapon: &Item, offhand: Option<&Item>) -> io::Result<(Vec<Item>, bool)> {
    let mut ammo: Vec<_> = charged::read(weapon)?
        .into_iter()
        .map(|(item, _)| item)
        .collect();
    let rocket = offhand.filter(|item| item.id == ROCKET && item.count > 0);
    let use_offhand = ammo.is_empty() && rocket.is_some();
    if ammo.is_empty() {
        let mut center = match rocket {
            Some(item) => item.clone(),
            None => Item::new("minecraft:arrow", 1)?,
        };
        center.count = 1;
        ammo.push(center);
    }
    if weapon.enchantment("multishot") > 0 {
        ammo.resize(3, ammo[0].clone());
    }
    Ok((ammo, use_offhand))
}

fn aim_crossbow([x, y, z]: [f64; 3], angle: f32) -> [f64; 3] {
    let (sin, cos) = f64::from(angle).to_radians().sin_cos();
    [x * cos + z * sin, y, z * cos - x * sin]
}

fn crossbow_projectile(
    mut shot: Thrown,
    weapon: &Item,
    ammo: Item,
    angle: f32,
) -> io::Result<Thrown> {
    shot.pose.motion = aim_crossbow(shot.pose.motion, angle);
    shot.pose.rotation = crate::thrown::rotation(shot.pose.motion);
    if ammo.id == ROCKET {
        let duration = ammo
            .components()
            .get(FIREWORKS)
            .and_then(Fireworks::parse)
            .map_or(1, |fireworks| fireworks.flight_duration);
        let (uuid, _, lifetime) = Thrown::rocket_trajectory(shot.pose.pos, duration)?;
        let mut rocket = Thrown::firework(shot.id, uuid, shot.owner, ammo, shot.pose, lifetime)?;
        rocket.shot_at_angle = true;
        return Ok(rocket);
    }
    if let Projectile::Arrow(arrow) = &mut shot.kind {
        arrow.fired_from_mob_bow(weapon);
        if ammo.id == "minecraft:spectral_arrow" {
            arrow.spectral = true;
            shot.item = ammo;
        }
        // Mob-fired arrows are never collectible, including the side bolts.
        arrow.pickup = 0;
    }
    Ok(shot)
}

fn equip_mob_projectile(shot: &mut Thrown, mob: &Mob) {
    if let Some(trident) = mob.drowned_trident() {
        shot.item = trident;
    } else if let Projectile::Arrow(arrow) = &mut shot.kind
        && !arrow.trident
        && let Some(bow) = mob.bow_hand().and_then(|slot| mob.equipped_item(slot))
    {
        arrow.fired_from_mob_bow(&bow);
        if mob.kind == Kind::WitherSkeleton || bow.enchantment("flame") > 0 {
            arrow.fire = 2000;
        }
    }
}

impl Simulation {
    pub(super) fn mob_projectile(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &mut Mob,
        target: crate::mobs::Target,
    ) -> io::Result<bool> {
        let key = mob.pose.chunk();
        let Some(cell) = chunks
            .get(&key)
            .filter(|cell| self.gameplay_editable(cell) && live.owns(key))
        else {
            return Ok(false);
        };
        let crossbow = if matches!(mob.kind, Kind::Pillager | Kind::Piglin) {
            let Some(weapon) = mob
                .equipped_item(0)
                .filter(|weapon| weapon.id == "minecraft:crossbow")
            else {
                return Ok(false);
            };
            Some(weapon)
        } else {
            None
        };
        let (ammo, use_offhand) = match &crossbow {
            Some(weapon) => crossbow_payload(weapon, mob.equipped_item(1).as_ref())?,
            None => (Vec::new(), false),
        };
        let cleared = crossbow
            .as_ref()
            .filter(|weapon| weapon.components().get(Item::CHARGED_ARROW).is_some())
            .map(|weapon| charged::write(weapon, &[]))
            .transpose()?;
        let mut random =
            LegacyRandomSource::new(getrandom::u64().map_err(io::Error::other)? as i64);
        let difficulty = self.difficulty() as i32;
        let uncertainty = self.reload.get(self.uncertainty, |s| {
            s.ranged_attack_mob_uncertainty_base_value
        });
        let mut launch = || {
            Thrown::mob_projectile(
                self.allocate()?,
                mob.id,
                mob.eyes(),
                target,
                mob.kind,
                (difficulty, uncertainty),
                &mut random,
            )
        };
        let mut staged = Vec::with_capacity(ammo.len().max(1));
        if let Some(weapon) = &crossbow {
            let angles = charged::angles(ammo.len());
            let mut center = None;
            for (item, &angle) in ammo.into_iter().zip(angles) {
                let mut shot = launch()?;
                shot.pose.motion = *center.get_or_insert(shot.pose.motion);
                staged.push(crossbow_projectile(shot, weapon, item, angle)?);
            }
        } else {
            let mut shot = launch()?;
            equip_mob_projectile(&mut shot, mob);
            staged.push(shot);
        }
        let mut flights = Vec::with_capacity(staged.len());
        for mut shot in staged {
            if self.allow_mob_projectile(cell, mob, &mut shot) {
                let mut flight = thrown::Flight::new(shot, mob.uuid);
                flight.pending_launch = true;
                flights.push(flight);
            }
        }
        if flights.is_empty() {
            return Ok(false);
        }
        if let Some(cleared) = cleared {
            if let Some(weapon) = mob
                .plugin_equipment
                .as_mut()
                .and_then(|slots| slots[0].as_mut())
            {
                *weapon = Some(cleared);
            } else if let Some(weapon) = mob.protectors.as_mut().and_then(|hands| hands[0].as_mut())
            {
                *weapon = cleared;
            } else if let Some(weapon) = mob.nether.as_mut().and_then(|state| state.weapon.as_mut())
            {
                *weapon = cleared;
            }
        }
        if use_offhand {
            super::piglin::consume_crossbow_rocket(mob);
        }
        let mut shots = self.shots.lock().unwrap();
        Arc::make_mut(shots.entry(key).or_default()).extend(flights);
        Ok(true)
    }

    fn allow_mob_projectile(&self, cell: &Loaded, mob: &Mob, shot: &mut Thrown) -> bool {
        if let Projectile::Firework { lifetime, .. } = shot.kind {
            let Some(callback) = &self.firework_events else {
                return true;
            };
            let Some(owner) = self.owner.upgrade() else {
                return false;
            };
            let chunk = cell.chunk.read().unwrap().clone();
            return callback(FireworkEvent {
                launch: true,
                rocket: FireworkSource {
                    villager: None,
                    attached: false,
                    shooter_uuid: mob.uuid,
                    id: shot.id,
                    uuid: shot.uuid,
                    pose: shot.pose,
                    item: shot.item.clone(),
                    lifetime,
                    age: 0,
                },
                shooter: mob.id,
                chunk,
                owner,
            })
            .is_some_and(|edit| shot.apply_launch(edit));
        }
        if let Some(callback) = &self.arrow_events {
            let Some(owner) = self.owner.upgrade() else {
                return false;
            };
            let chunk = cell.chunk.read().unwrap().clone();
            let Some(edit) = callback(ArrowEvent {
                arrow: ArrowSource::from_shot(shot, mob.uuid, Some(mob)),
                chunk,
                owner,
            }) else {
                return false;
            };
            return shot.apply_launch(edit);
        }
        true
    }

    pub(super) fn arrow_source(&self, shot: &Thrown, shooter: [u8; 16]) -> Option<ArrowSource> {
        let Projectile::Arrow(_) = shot.kind else {
            return None;
        };
        if shot.player_arrow() {
            return Some(ArrowSource::player(shot, shooter));
        }
        let owner = self.owner.upgrade()?;
        let residents = self.mob_snapshot(shot.pose.chunk());
        let mob = residents.iter().flat_map(|group| group.iter()).find(|m| {
            m.id == shot.owner && m.uuid == shooter && m.health > 0. && owner.owns(m.pose.chunk())
        });
        Some(ArrowSource::from_shot(shot, shooter, mob))
    }

    /// ButtonBlock.checkPressed queries AbstractArrow against the button's
    /// current outline. The powered shape is thinner than the resting one.
    pub(in crate::play::world) fn button_arrow(
        &self,
        chunks: &Chunks,
        pos @ [x, _, z]: [i32; 3],
        state: u32,
    ) -> Option<ArrowSource> {
        let bounds = self.targeting.as_ref()?.outline_bounds(pos, state)?;
        let live = self.owner.upgrade()?;
        let candidates = ((z - 1) >> 4..=(z + 1) >> 4)
            .flat_map(|cz| ((x - 1) >> 4..=(x + 1) >> 4).map(move |cx| ChunkPos::new(cx, cz)));
        let keys = candidates
            .filter(|k| chunks.contains_key(k) && live.owns(*k))
            .collect::<Vec<_>>();
        let (shot, shooter) = {
            let shots = self.shots.lock().unwrap();
            let flight = keys
                .iter()
                .filter_map(|k| shots.get(k))
                .flat_map(|group| group.iter())
                .find(|f| {
                    !f.pending_launch
                        && f.shot.hit.is_none()
                        && matches!(f.shot.kind, Projectile::Arrow(_))
                        && bounds.intersects_entity(&f.shot.body())
                })?;
            (flight.shot.clone(), flight.shooter)
        };
        self.arrow_source(&shot, shooter)
    }

    pub(super) fn resolve_arrow(&self, shot: &mut Thrown, accepted: bool) {
        if matches!(shot.kind, Projectile::Arrow(a) if a.trident && !a.embedded) {
            self.play_sound("minecraft:item.trident.hit", 6, shot.pose.pos, 1., 1.);
            shot.recoil_trident(&mut *self.sound_seed.lock().unwrap());
            return;
        }
        let mut random = self.sound_seed.lock().unwrap();
        if accepted {
            shot.pierce_victim();
            let pitch = 1.2 / (random.next_float() * 0.2 + 0.9);
            drop(random);
            if let Projectile::Arrow(arrow) = shot.kind {
                self.play_sound(arrow.impact_sound(), 6, shot.pose.pos, 1., pitch);
            }
        } else {
            shot.reverse_arrow(&mut *random);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_arrow(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &mut Thrown,
        shooter: [u8; 16],
        victims: &mut Vec<CriterionEntity>,
        fixture: impl FnOnce(&mut Chunks, &Thrown, f32) -> io::Result<Option<bool>>,
    ) -> io::Result<Option<Waiting>> {
        let Some(contact) = shot.hit else {
            // An entity veto skips the hit callback, but not inertia/gravity.
            shot.arrow_drag();
            return Ok(None);
        };
        let id = match contact {
            Hit::Block([x, y, z], _) => {
                let Some(cell) = chunks.get(&ChunkPos::new(x >> 4, z >> 4)) else {
                    shot.hit = None;
                    shot.arrow_drag();
                    return Ok(None);
                };
                let chunk = cell.chunk.read().unwrap().clone();
                if let Some(block) = chunk.block(x, y, z) {
                    let rod = *block.name() == "minecraft:lightning_rod";
                    shot.embed(block.clone());
                    self.resolve_arrow(shot, true);
                    if rod {
                        self.channel_trident(
                            chunks,
                            &shot.item,
                            [x, y + 1, z],
                            Some((shot.owner, shooter)),
                        );
                    }
                }
                return Ok(None);
            }
            Hit::Entity(id) => id,
            Hit::Border(..) => {
                shot.bounce_at_border(&mut *self.sound_seed.lock().unwrap());
                return Ok(None);
            }
            Hit::Fuse => return Ok(None),
        };
        // A trident stops looking for entity contacts after its first hit,
        // even on blocked damage. It continues moving and can lodge in terrain.
        if let Projectile::Arrow(arrow) = &mut shot.kind {
            arrow.dealt_damage = arrow.trident;
        }
        let Some(mut hit) = self.arrow_source(shot, shooter) else {
            return Ok(None);
        };
        if hit.critical {
            // Roll once per onHitEntity, not while forming plugin snapshots.
            let damage = hit.damage as i32;
            let extra = self.sound_seed.lock().unwrap().next_bounded(damage / 2 + 2);
            hit.damage = damage.saturating_add(extra) as f32;
        }
        if let Some(accepted) = fixture(chunks, shot, hit.damage)? {
            self.resolve_arrow(shot, accepted);
            return Ok(None);
        }
        let cause = if hit.ammo.id == "minecraft:trident" {
            "minecraft:trident"
        } else {
            "minecraft:arrow"
        };
        if let Some(runtime) = self.dragon.upgrade()
            && let Some(accepted) = runtime.projectile_hit(
                self,
                live,
                shot,
                hit.impact_damage(&self.registry, "minecraft:ender_dragon"),
                cause,
                hit.player && hit.owner > 0,
                (hit.player && hit.owner > 0).then_some(shooter),
            )
        {
            self.resolve_arrow(shot, accepted);
            return Ok(None);
        }
        if !(FIRST_ID..END_ID).contains(&id) {
            let status = Arc::new(std::sync::OnceLock::new());
            let reply = ArrowReply(Arc::new(Pending(status.clone())));
            self.players.arrow_hit(live, id, hit, reply);
            return Ok(Some(Waiting(status)));
        }
        if let Some(accepted) =
            self.hit_decoration(chunks, live, ground, shot, shooter, hit.damage)?
        {
            self.resolve_arrow(shot, accepted);
            return Ok(None);
        }
        if let Some(accepted) = self.hit_stand(
            chunks,
            live,
            ground,
            id,
            crate::play::StandCause::Arrow(&hit),
        )? {
            self.resolve_arrow(shot, accepted);
            return Ok(None);
        }
        let Some((pos, index, mut mob)) =
            self.target(chunks, shot.pose.chunk(), id, shot.pose.pos, 1.)
        else {
            self.resolve_arrow(shot, false);
            return Ok(None);
        };
        if !live.owns(pos) || (chunks[&pos].copied && !self.in_place_java) {
            self.resolve_arrow(shot, false);
            return Ok(None);
        }
        let sequence = mob.damage_sequence;
        if mob.rejects_projectile(&self.registry, cause) {
            self.publish_impacts(
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
                Vec::new(),
            );
            shot.hit = None;
            shot.arrow_drag();
            return Ok(None);
        }
        if hit.player && mob.likes(shooter) {
            self.resolve_arrow(shot, false);
            return Ok(None);
        }
        let trident = hit.ammo.id == "minecraft:trident";
        let Some(damage) = chunks[&pos].mob_damage(
            mob.uuid,
            hit.impact_damage(&self.registry, mob.kind.id()),
            cause,
            (shooter != [0; 16]).then_some(shooter),
            Some((shot.uuid, shot.kind.id())),
        ) else {
            self.resolve_arrow(shot, false);
            return Ok(None);
        };
        let [x, _, z] = shot.pose.motion;
        let creative = mob.invulnerable && hit.player && self.creative_damage(hit.owner);
        let owner_kind = hit
            .shooter_mob
            .as_ref()
            .map(|source| source.kind)
            .or_else(|| {
                // The arrow can cross a region while its owner remains behind.
                if mob.kind != Kind::Wither || hit.player || shot.owner <= 0 {
                    return None;
                }
                let state = self.state.lock().unwrap();
                state
                    .by_chunk
                    .values()
                    .flat_map(|group| group.iter())
                    .find(|source| source.id == shot.owner && source.uuid == shooter)
                    .map(|source| source.kind.id())
            });
        if hit.burning && !trident {
            mob.prime_sulfur_cube(false);
        }
        let accepted = mob.hurt_arrow(
            &self.registry,
            damage,
            (hit.owner > 0).then_some(hit.owner),
            owner_kind,
            shot.id,
            trident,
            creative,
            |mob| sweep::push(mob, [x, z]),
        );
        if accepted {
            mob.record_direct(shot.id, shot.kind.id(), shot.pose.pos);
            let strike_at = mob.pose.pos;
            if hit.burning && !trident {
                mob.ignite(100);
            }
            if hit.knockback > 0
                && !crate::armor::tags::DamageTags::new(&self.registry, cause)
                    .has("minecraft:no_knockback")
            {
                let length = x.hypot(z);
                if length.is_finite() && length >= 1e-5 {
                    let force = f64::from(hit.knockback) * 0.6 * mob.knockback_scale();
                    if force > 0. {
                        crate::drops::motion::push(
                            &mut mob.pose.motion,
                            [x / length * force, 0.1, z / length * force],
                        );
                    }
                }
            }
            self.check_mob_protection(chunks, &mut mob);
            if mob.health > 0.
                && let Some(effects) = crate::thrown::coating::effects(
                    &hit.ammo,
                    hit.stray,
                    hit.bogged,
                    hit.parched,
                    self.potions.as_deref(),
                )
            {
                for (kind, details) in effects {
                    if super::splash::can_affect(mob.kind, kind.name()) {
                        mob.effects.give(kind, details)?;
                    }
                }
            }
            let credited = hit.player && self.players.shot_player(hit.owner, live) == Some(shooter);
            if credited {
                mob.credit_player_hit(shooter);
                if let Some(criterion) = &mut mob.criterion_hit {
                    criterion.dealt = hit.impact_damage(&self.registry, mob.kind.id());
                }
            }
            let mut killed = false;
            let mut criterion_victim = None;
            self.publish_area_deaths(
                chunks,
                ground,
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
                |pet| {
                    killed = true;
                    if credited && !trident {
                        criterion_victim = Some(CriterionEntity::mob(pet));
                    }
                    if pet.pet_owner().is_some() {
                        let residents = self.mob_snapshot(pos);
                        let attacker =
                            residents.iter().flat_map(|group| group.iter()).find(|mob| {
                                Some(mob.id) == pet.attacker && live.owns(mob.pose.chunk())
                            });
                        self.players
                            .notify_pet_death(pet, &self.clock.rules(), attacker);
                    }
                },
            )?;
            if killed
                && credited
                && let Some(name) = self.players.shooter_name(hit.owner, shooter)
            {
                self.clock.score_mob_kill(&name);
            }
            if credited {
                self.arrow_kill_criterion(shot, shooter, victims, criterion_victim);
            }
            self.channel_trident(
                chunks,
                &shot.item,
                strike_at.map(|v| v.floor() as i32),
                Some((shot.owner, shooter)),
            );
        }
        self.resolve_arrow(shot, accepted);
        Ok(None)
    }

    pub(super) fn arrow_kill_criterion(
        &self,
        shot: &Thrown,
        shooter: [u8; 16],
        victims: &mut Vec<CriterionEntity>,
        victim: Option<CriterionEntity>,
    ) {
        let Projectile::Arrow(arrow) = shot.kind else {
            return;
        };
        if arrow.trident || (arrow.pierce == 0 && victim.is_none()) {
            return;
        }
        victims.extend(victim);
        self.players
            .credit_gameplay(shooter, || OwnerEvent::ArrowKilled {
                victims: victims.clone(),
                weapon: shot.bow.clone(),
            });
    }

    /// ThrownTrident Channeling: during a thunderstorm a hit on an entity or a
    /// lightning rod calls down lightning when the position sees the sky.
    fn channel_trident(
        &self,
        chunks: &Chunks,
        item: &Item,
        cell: [i32; 3],
        shooter: Option<(i32, [u8; 16])>,
    ) {
        if !channeling(item) || self.dimension != crate::level::BuiltinDimension::Overworld {
            return;
        }
        let (_, weather) = self.clock.climate();
        if !(weather.is_raining() && weather.is_thundering()) {
            return;
        }
        let [x, y, z] = cell;
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks
            .get(&key)
            .filter(|_| self.owner.upgrade().is_some_and(|owner| owner.owns(key)))
        else {
            return;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let sky = chunk.sky_light(x, y, z).map_or_else(
            || point_light::direct_sky(&chunk, &self.registry, x, y, z).sky <= y,
            |light| light == 15,
        );
        if !sky {
            return;
        }
        let pos = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        let cause = shooter.filter(|&(id, uuid)| self.players.plugin_player_uuid(id) == Some(uuid));
        if self
            .publish_lightning_with_cause(chunks, pos, LightningAction::Command, false, cause)
            .is_ok()
        {
            self.play_sound("minecraft:item.trident.thunder", 3, pos, 5., 1.);
        }
    }
}

fn channeling(item: &Item) -> bool {
    item.id == "minecraft:trident" && item.enchantment("channeling") > 0
}

impl World {
    pub(in crate::play) fn channel_trident_at_player(
        &self,
        item: &Item,
        pos: [f64; 3],
        shooter: Option<(i32, [u8; 16])>,
    ) {
        if !channeling(item) {
            return;
        }
        let cell @ [x, _, z] = pos.map(|v| v.floor() as i32);
        let mobs = self.mobs.clone();
        let item = item.clone();
        let _ = self.dispatch(
            ChunkPos::new(x >> 4, z >> 4),
            RequestMode::Resident,
            move |chunks| {
                if let Some(sim) = mobs.get() {
                    sim.channel_trident(chunks, &item, cell, shooter);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_shot(kind: Kind) -> io::Result<Thrown> {
        let target = crate::mobs::Target {
            id: 3,
            pos: [0., 0., 8.],
            vulnerable: true,
            lures: 0,
            tempt_range: 0.,
            eye: 1.6,
            body: Kind::Cow.body([0., 0., 8.]),
        };
        Thrown::mob_projectile(
            2,
            1,
            [0., 1.6, 0.],
            target,
            kind,
            (0, 0),
            &mut LegacyRandomSource::new(1),
        )
    }

    #[test]
    fn piercing_crossbows_keep_level_and_spectral_ammo() -> io::Result<()> {
        for n in 1..=4 {
            let mut weapon = Item::new("minecraft:crossbow", 1)?;
            weapon.set_levels(
                "minecraft:enchantments",
                [("minecraft:piercing", crate::nbt::Tag::Int(n))]
                    .into_iter()
                    .collect(),
            );
            let ammo = Item::new("minecraft:spectral_arrow", 1)?;
            let bolt = crossbow_projectile(test_shot(Kind::Pillager)?, &weapon, ammo.clone(), 0.)?;
            let player = Thrown::bow(2, 1, bolt.pose, weapon, false, true, ammo)?;
            for shot in [bolt, player] {
                let (loaded, _) = Thrown::load(4, &shot.save([5; 16])?)?;
                assert!(
                    matches!(loaded.kind, Projectile::Arrow(a) if a.pierce == n as u8 && a.spectral)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn multishot_mob_crossbows_keep_three_exact_yaw_offsets() -> io::Result<()> {
        let mut weapon = Item::new("minecraft:crossbow", 1)?;
        weapon.set_levels(
            "minecraft:enchantments",
            [("minecraft:multishot", crate::nbt::Tag::Int(1))]
                .into_iter()
                .collect(),
        );
        for kind in [Kind::Pillager, Kind::Piglin] {
            let (ammo, use_offhand) = crossbow_payload(&weapon, None)?;
            assert_eq!(ammo.len(), 3);
            assert!(!use_offhand);
            let center = test_shot(kind)?;
            for ((ammo, &angle), expected) in ammo
                .into_iter()
                .zip(charged::angles(3))
                .zip([0., -10., 10.])
            {
                let shot = crossbow_projectile(center.clone(), &weapon, ammo, angle)?;
                let [x, y, z] = shot.pose.motion;
                assert!((x.atan2(z).to_degrees() - expected).abs() < 1e-9);
                assert_eq!(y, center.pose.motion[1]);
                assert!(matches!(shot.kind, Projectile::Arrow(a) if a.pickup == 0));
            }
        }
        Ok(())
    }

    #[test]
    fn mob_crossbows_dispatch_loaded_and_offhand_rockets() -> io::Result<()> {
        let weapon = Item::new("minecraft:crossbow", 1)?;
        let mut rocket = Item::new(ROCKET, 1)?;
        rocket.set_fireworks(&Fireworks {
            flight_duration: 3,
            explosions: vec![crate::crafting::fireworks::Explosion {
                colors: vec![0xff0000],
                ..Default::default()
            }],
        })?;
        let loaded = charged::write(&weapon, &[(rocket.clone(), false)])?;
        for kind in [Kind::Pillager, Kind::Piglin] {
            for (weapon, use_offhand) in [(&loaded, false), (&weapon, true)] {
                let (mut ammo, used_offhand) = crossbow_payload(weapon, Some(&rocket))?;
                assert_eq!(use_offhand, used_offhand);
                let source = test_shot(kind)?;
                let pose = source.pose;
                let shot = crossbow_projectile(source, weapon, ammo.remove(0), 0.)?;
                assert!(matches!(
                    shot.kind,
                    Projectile::Firework {
                        stars: 1,
                        lifetime: 40..=51,
                        ..
                    }
                ));
                assert!(shot.shot_at_angle);
                assert_eq!(shot.item, rocket);
                assert_eq!(shot.pose, pose);
            }
        }
        Ok(())
    }

    #[test]
    fn drowned_projectile_preserves_the_held_enchantments() -> io::Result<()> {
        let mut drowned = Mob::new(1, Kind::Drowned, EntityPose::default(), false)?;
        let levels = [
            ("minecraft:impaling", 3),
            ("minecraft:channeling", 1),
            ("minecraft:loyalty", 2),
            ("minecraft:unbreaking", 3),
        ];
        let mut trident = Item::new("minecraft:trident", 1)?;
        trident.set_levels(
            "minecraft:enchantments",
            levels
                .into_iter()
                .map(|(id, level)| (id, crate::nbt::Tag::Int(level)))
                .collect(),
        );
        let mut slots = crate::mobs::PluginEquipment::default();
        slots[0] = Some(Some(trident.clone()));
        drowned.plugin_equipment = Some(Box::new(slots));
        let mut shot = test_shot(Kind::Drowned)?;
        equip_mob_projectile(&mut shot, &drowned);
        assert_eq!(shot.item, trident);
        assert_eq!(drowned.equipped_item(0).as_ref(), Some(&trident));
        assert!(channeling(&shot.item));
        assert!(matches!(shot.kind, Projectile::Arrow(a) if a.trident && a.pickup == 0));
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn thrown_impaling_uses_the_java_entity_tag_for_each_shooter() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut item = Item::new("minecraft:trident", 1)?;
        item.set_levels(
            "minecraft:enchantments",
            [("minecraft:impaling", crate::nbt::Tag::Int(2))]
                .into_iter()
                .collect(),
        );
        let mut drowned = test_shot(Kind::Drowned)?;
        drowned.item = item.clone();
        let player = Thrown::player_trident(2, 1, drowned.pose, item)?;
        for shot in [drowned, player] {
            let hit = ArrowSource::from_shot(&shot, [1; 16], None);
            for target in [Kind::Turtle, Kind::Tadpole, Kind::Nautilus, Kind::Guardian] {
                assert_eq!(hit.impact_damage(&registry, target.id()), 13.);
            }
            for target in ["minecraft:drowned", "minecraft:frog", "minecraft:player"] {
                assert_eq!(hit.impact_damage(&registry, target), 8.);
            }
        }
        Ok(())
    }
}

#[test]
fn wither_skeleton_reassesses_saved_bow_and_ignites_arrows() -> io::Result<()> {
    let mut mob = Mob::new(1, Kind::WitherSkeleton, Default::default(), false)?;
    assert!(!mob.armed_archer());
    let mut tag = mob.save();
    let Some(crate::nbt::Tag::Compound(slots)) = tag.get_mut("equipment") else {
        unreachable!()
    };
    let mut bow = Item::new("bow", 1)?;
    bow.set_levels(
        "minecraft:enchantments",
        [
            ("minecraft:power", crate::nbt::Tag::Int(3)),
            ("minecraft:punch", crate::nbt::Tag::Int(2)),
        ]
        .into_iter()
        .collect(),
    );
    slots.insert("mainhand", bow.compound(None));
    mob = Mob::load(2, &tag)?;
    assert!(mob.armed_archer());
    let victim = Mob::new(
        3,
        Kind::Zombie,
        EntityPose {
            pos: [5., 0., 0.],
            ..Default::default()
        },
        false,
    )?;
    let mut shot = Thrown::mob_projectile(
        4,
        mob.id,
        mob.eyes(),
        illagers::target(&victim),
        mob.kind,
        (3, 14),
        &mut LegacyRandomSource::new(1),
    )?;
    equip_mob_projectile(&mut shot, &mob);
    let Projectile::Arrow(arrow) = shot.kind else {
        unreachable!()
    };
    assert_eq!(arrow.fire, 2000);
    let (loaded, _) = Thrown::load(5, &shot.save([5; 16])?)?;
    let Projectile::Arrow(restored) = loaded.kind else {
        unreachable!()
    };
    assert_eq!(
        (restored.mob_power(), restored.mob_punch(), restored.fire),
        (3, 2, 2000)
    );
    mob.acquired_gear(0, Kind::wither_sword());
    assert!(!mob.armed_archer());
    mob.acquired_gear(1, bow);
    assert_eq!(Mob::load(6, &mob.save())?.bow_hand(), Some(1));
    Ok(())
}
