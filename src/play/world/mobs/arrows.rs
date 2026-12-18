//! AbstractArrow. Reuse region flights, hit callbacks and saved
//! projectile identities. Damage to a player is resolved by its owning loop.
mod pickup;
use super::*;
use crate::play::{ArrowEvent, HitMob};
use crate::random::{LegacyRandomSource, RandomSource};
use crate::thrown::{Hit, Kind as Projectile, Thrown};
use std::sync::atomic::{AtomicU8, Ordering};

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
    pub ammo: crate::player_data::Item,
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
    pub burning: bool,
}

impl ArrowSource {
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
            shake: arrow.shake,
            ammo: shot.item.clone(),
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
#[derive(Clone, Debug)]
pub(in crate::play) struct ArrowReply(Arc<Pending>);

#[derive(Debug)]
struct Pending(Arc<AtomicU8>);

impl Pending {
    fn complete(&self, accepted: bool) {
        let _ = self.0.compare_exchange(
            0,
            if accepted { 1 } else { 2 },
            Ordering::Release,
            Ordering::Relaxed,
        );
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.complete(false);
    }
}

impl ArrowReply {
    pub(in crate::play) fn finish(&self, accepted: bool) {
        self.0.complete(accepted);
    }
}

#[derive(Clone)]
pub(super) struct Waiting(Arc<AtomicU8>);

impl Waiting {
    pub(super) fn result(&self) -> Option<bool> {
        match self.0.load(Ordering::Acquire) {
            0 => None,
            v => Some(v == 1),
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
        // Damage and spread both use the projectile's own random source.
        let mut random =
            LegacyRandomSource::new(getrandom::u64().map_err(io::Error::other)? as i64);
        let mut shot = Thrown::mob_projectile(
            self.allocate()?,
            mob.id,
            mob.eyes(),
            target,
            mob.kind,
            (
                self.difficulty() as i32,
                self.reload.get(self.uncertainty, |s| {
                    s.ranged_attack_mob_uncertainty_base_value
                }),
            ),
            &mut random,
        )?;
        if let Projectile::Arrow(arrow) = &mut shot.kind
            && !arrow.trident
            && (mob.trial_spawned || matches!(mob.kind, Kind::Pillager | Kind::Piglin))
            && let Some(bow) = mob.main_hand()
        {
            arrow.fired_from_mob_bow(&bow);
        }
        if let Some(callback) = &self.arrow_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(false);
            };
            let chunk = cell.chunk.read().unwrap().clone();
            let Some(velocity) = callback(ArrowEvent {
                arrow: ArrowSource::from_shot(&shot, mob.uuid, Some(mob)),
                chunk,
                owner,
            }) else {
                return Ok(false);
            };
            if !shot.replace_motion(velocity) {
                return Ok(false);
            }
        }
        let mut flight = thrown::Flight::new(shot, mob.uuid);
        flight.pending_launch = true;
        let mut shots = self.shots.lock().unwrap();
        Arc::make_mut(shots.entry(key).or_default()).push(flight);
        Ok(true)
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
            let pitch = 1.2 / (random.next_float() * 0.2 + 0.9);
            drop(random);
            if let Projectile::Arrow(arrow) = shot.kind {
                self.play_sound(arrow.impact_sound(), 6, shot.pose.pos, 1., pitch);
            }
        } else {
            shot.reverse_arrow(&mut *random);
        }
    }

    pub(super) fn finish_arrow(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        shot: &mut Thrown,
        shooter: [u8; 16],
    ) -> io::Result<Option<Waiting>> {
        let Some(contact) = shot.hit else {
            // An entity veto skips the hit callback, but not inertia/gravity.
            shot.arrow_drag();
            return Ok(None);
        };
        let id = match contact {
            Hit::Block([x, y, z], _) => {
                let cell = &chunks[&ChunkPos::new(x >> 4, z >> 4)];
                let chunk = cell.chunk.read().unwrap().clone();
                if let Some(block) = chunk.block(x, y, z) {
                    let rod = *block.name() == "minecraft:lightning_rod";
                    shot.embed(block.clone());
                    self.resolve_arrow(shot, true);
                    if rod {
                        self.channel_trident(chunks, shot, [x, y + 1, z], [0.5, 0., 0.5]);
                    }
                }
                return Ok(None);
            }
            Hit::Entity(id) => id,
            Hit::Fuse => unreachable!(),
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
        if !(FIRST_ID..END_ID).contains(&id) {
            let status = Arc::new(AtomicU8::new(0));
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
        if mob.kind == Kind::Enderman {
            mob.brain.enderman.escape = Some("INDIRECT");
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
        if hit.ammo.id == "minecraft:trident" && (mob.kind.guardian() || mob.kind.aquatic()) {
            hit.damage += 2.5 * f32::from(hit.ammo.enchantment("impaling"));
        }
        let [x, _, z] = shot.pose.motion;
        let creative = mob.invulnerable && hit.player && self.creative_damage(hit.owner);
        let accepted = !(hit.player && mob.likes(shooter))
            && mob.hurt_arrow(
                hit.damage,
                (hit.owner > 0).then_some(hit.owner),
                shot.id,
                hit.ammo.id == "minecraft:trident",
                creative,
                |mob| sweep::push(mob, [x, z]),
            );
        if accepted {
            let strike_at = mob.pose.pos;
            if hit.burning && hit.ammo.id != "minecraft:trident" {
                mob.ignite(100);
            }
            if hit.knockback > 0 {
                let length = (x * x + z * z).sqrt();
                if length >= 1e-5 {
                    let force = f64::from(hit.knockback) * 0.6 * mob.knockback_scale();
                    if force > 0. {
                        mob.pose.motion[0] += x / length * force;
                        mob.pose.motion[1] += 0.1;
                        mob.pose.motion[2] += z / length * force;
                    }
                }
            }
            self.check_mob_protection(chunks, &mut mob);
            if mob.health > 0.
                && let Some(effects) = crate::thrown::coating::effects(
                    &shot.item,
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
            }
            let killed = mob.health <= 0.;
            self.publish_area_impacts(
                chunks,
                ground,
                vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }],
                credited,
            )?;
            if killed
                && credited
                && let Some((name, _)) = self.players.kill_gear(hit.owner, shooter)
            {
                self.clock.score_mob_kill(&name);
            }
            let [sx, sy, sz] = strike_at.map(|v| v.floor());
            self.channel_trident(
                chunks,
                shot,
                [sx as i32, sy as i32, sz as i32],
                [0.5, 0., 0.5],
            );
        }
        self.resolve_arrow(shot, accepted);
        Ok(None)
    }

    /// ThrownTrident Channeling: during a thunderstorm a hit on an entity or a
    /// lightning rod calls down lightning when the position sees the sky.
    fn channel_trident(&self, chunks: &Chunks, shot: &Thrown, cell: [i32; 3], offset: [f64; 3]) {
        let channeling = matches!(shot.kind, Projectile::Arrow(a) if a.trident)
            && shot.item.enchantment("channeling") > 0;
        if !channeling || self.dimension != crate::level::BuiltinDimension::Overworld {
            return;
        }
        let (_, weather) = self.clock.climate();
        if !(weather.is_raining() && weather.is_thundering()) {
            return;
        }
        let [x, y, z] = cell;
        let Some(loaded) = chunks.get(&ChunkPos::new(x >> 4, z >> 4)) else {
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
        let pos = [
            f64::from(x) + offset[0],
            f64::from(y) + offset[1],
            f64::from(z) + offset[2],
        ];
        if self
            .strike_lightning(chunks, pos, LightningAction::Command)
            .is_ok()
        {
            self.play_sound("minecraft:item.trident.thunder", 3, pos, 5., 1.);
        }
    }
}
