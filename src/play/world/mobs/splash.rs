//! Splash and lingering potions for owner-local living mobs.
use super::*;
use crate::brewing::Effect;
use crate::effects::{ActiveEffects, Delivery, cloud, splash_intensity, water_bottle_contact};
use crate::thrown::Thrown;

impl Simulation {
    // Snapshot groups in the same order for both delivery modes. Release
    // every group before publishing, even if hits cross a chunk seam.
    pub(super) fn area_targets(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        center: ChunkPos,
        visit: impl FnMut(ChunkPos, usize, &Mob),
    ) {
        self.area_targets_in(chunks, live, center, 1, visit);
    }

    pub(super) fn area_targets_in(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        center: ChunkPos,
        reach: u32,
        mut visit: impl FnMut(ChunkPos, usize, &Mob),
    ) {
        let groups = if reach > u32::from(VIEW_RADIUS) {
            let mut keys: Vec<_> = chunks
                .keys()
                .copied()
                .filter(|key| {
                    center.x.abs_diff(key.x) <= reach && center.z.abs_diff(key.z) <= reach
                })
                .collect();
            keys.sort_unstable_by_key(|key| (key.z, key.x));
            let state = self.state.lock().unwrap();
            keys.iter()
                .filter_map(|key| state.by_chunk.get(key).cloned())
                .collect()
        } else {
            self.mob_snapshot(center)
        };
        for group in groups {
            let Some(first) = group.first() else { continue };
            let pos = first.pose.chunk();
            if pos.x.abs_diff(center.x) > reach
                || pos.z.abs_diff(center.z) > reach
                || !chunks.get(&pos).is_some_and(|c| c.editable && !c.copied)
                || !live.owns(pos)
            {
                continue;
            }
            for (index, mob) in group.iter().enumerate() {
                if mob.health > 0. {
                    visit(pos, index, mob);
                }
            }
        }
    }

    // Snapshot by chunk in the same order for discovery and delivery.
    pub(super) fn cloud_mob_groups(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        point: [f64; 3],
        radius: f32,
        padding: i32,
    ) -> Vec<(ChunkPos, Arc<Vec<Mob>>)> {
        let chunk = |pos| {
            EntityPose {
                pos,
                ..Default::default()
            }
            .chunk()
        };
        let local =
            |key| live.owns(key) && chunks.get(&key).is_some_and(|c| c.editable && !c.copied);
        if !live.owns(chunk(point)) {
            return Vec::new();
        }
        let bounds = cloud::bounds(point, radius);
        let (min, max) = (chunk(bounds.min), chunk(bounds.max));
        let keys: Vec<_> = (min.z - padding..=max.z + padding)
            .flat_map(|z| (min.x - padding..=max.x + padding).map(move |x| ChunkPos::new(x, z)))
            .filter(|&key| local(key))
            .collect();
        let state = self.state.lock().unwrap();
        keys.into_iter()
            .filter_map(|key| Some((key, state.by_chunk.get(&key)?.clone())))
            .collect()
    }

    pub(in crate::play::world) fn cloud_mobs(
        &self,
        chunks: &Chunks,
        cloud: &cloud::Cloud,
        point: [f64; 3],
    ) -> Vec<i32> {
        let Some(live) = self.owner.upgrade() else {
            return Vec::new();
        };
        let mut targets = Vec::new();
        for (_, group) in self.cloud_mob_groups(chunks, &live, point, cloud.radius, 0) {
            for mob in group.iter().filter(|mob| mob.health > 0.) {
                let pos = mob.pose.pos;
                if cloud.eligible(mob.id, point, mob.body(pos), pos) {
                    targets.push(mob.id);
                }
            }
        }
        targets
    }

    /// Called under the cloud tick's rewards guard. The contact radius is
    /// the one sampled before this pulse's first target consumed a dose.
    pub(in crate::play::world) fn dose_cloud_mob<'a>(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        id: i32,
        pulse: impl Into<CloudPulse<'a>>,
        shooter: [u8; 16],
        effects: &[Effect],
    ) -> io::Result<bool> {
        let CloudPulse {
            source,
            duration_scale,
            approved,
            ..
        } = pulse.into();
        if !(FIRST_ID..END_ID).contains(&id) || !ActiveEffects::supports(effects) {
            return Ok(false);
        }
        let Some(live) = self.owner.upgrade() else {
            return Ok(false);
        };
        let groups = if approved {
            let key = self.plugin_entity(id).map(|(key, _)| key);
            let state = self.state.lock().unwrap();
            key.filter(|key| live.owns(*key))
                .and_then(|key| Some((key, state.by_chunk.get(&key)?.clone())))
                .into_iter().collect()
        } else {
            self.cloud_mob_groups(chunks, &live, source.pos, source.radius, 0)
        };
        let target = groups.into_iter()
            .find_map(|(pos, group)| {
                let (index, mob) = group.iter().enumerate().find(|(_, mob)| mob.id == id)?;
                let at = mob.pose.pos;
                (mob.health > 0.
                    && game::allowed(at)
                    && (approved || cloud::contact(source.pos, source.radius, mob.body(at), at))
                    && effects.iter().any(|effect| accepts_dose(mob.kind, effect)))
                .then(|| (pos, index, mob.clone()))
            });
        let Some((pos, index, mut mob)) = target else {
            return Ok(false);
        };
        // A resisted hit or weaker timed effect still costs one dose.
        let owner = if effects.iter().any(|e| e.instant) {
            self.players
                .cloud_shooter(shooter, &live)
                .map(|id| (id, shooter))
        } else {
            None
        };
        let sequence = mob.damage_sequence;
        let mut changed = false;
        for effect in effects {
            changed |= apply_dose(
                &self.registry,
                &mut mob,
                effect,
                Delivery::Cloud(duration_scale),
                source.id,
                source.pos,
                owner,
            );
            // A totem takes effect during the fatal damage call, before
            // applying the next effect in the same potion.
            self.check_mob_protection(chunks, &mut mob);
            if mob.health <= 0. {
                break;
            }
        }
        if changed {
            if mob.health <= 0. || mob.damage_projectile == Some(source.id) {
                mob.record_direct(source.id, "minecraft:area_effect_cloud", source.pos);
            }
            let hit = Impact {
                pos,
                index,
                mob,
                sequence,
            };
            self.publish_area_impacts(chunks, ground, vec![hit])?;
        }
        Ok(true)
    }

    /// The flight pass already holds the entity checkpoint barrier. Never
    /// take it recursively when an instant effect kills a mob.
    pub(super) fn splash_mobs(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        shot: &Thrown,
        water: bool,
        effects: &[Effect],
    ) -> io::Result<()> {
        if shot.hit.is_none() || !shot.kind.is_potion() {
            return Ok(());
        }
        let splash = shot.kind == crate::thrown::Kind::Splash
            && !effects.is_empty()
            && ActiveEffects::supports(effects);
        let duration_scale = crate::consumption::drink::Bottle::duration_scale(&shot.item);
        if !water && !splash {
            return Ok(());
        }
        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let owner = self
            .players
            .shot_player(shot.owner, &live)
            .map(|uuid| (shot.owner, uuid));
        let mut impacts = Vec::new();
        self.area_targets(chunks, &live, shot.pose.chunk(), |pos, index, source| {
            let at = shot.pose.pos;
            let body = source.body(source.pose.pos);
            let contact = water
                && (source.fire_ticks > 0 || source.kind.sensitive_to_water())
                && water_bottle_contact(at, body, source.pose.pos);
            let scale = splash
                .then(|| splash_intensity(at, shot.ticks, body))
                .flatten();
            if !contact && scale.is_none() {
                return;
            }
            let mut mob = source.clone();
            // AbstractThrownPotion applies exactly one indirect magic point
            // before extinguishing. This includes lingering water impacts.
            let mut changed = contact
                && mob.kind.sensitive_to_water()
                && harm(&self.registry, &mut mob, 1., shot.id, at, owner);
            self.check_mob_protection(chunks, &mut mob);
            if contact && mob.kind == Kind::Enderman {
                mob.brain.enderman.escape = Some("INDIRECT");
                changed = true;
            }
            if contact && mob.fire_ticks > 0 {
                mob.fire_ticks = 0;
                changed = true;
            }
            if let Some(scale) = scale {
                for effect in effects {
                    if mob.health <= 0. {
                        break;
                    }
                    if shot.witch
                        && shot.owner == mob.id
                        && effect.effect == "minecraft:instant_damage"
                    {
                        // Witch.getDamageAfterMagicAbsorb zeros its own hit.
                        continue;
                    }
                    changed |= apply_dose(
                        &self.registry,
                        &mut mob,
                        effect,
                        Delivery::Splash(scale, duration_scale),
                        shot.id,
                        at,
                        owner,
                    );
                    self.check_mob_protection(chunks, &mut mob);
                }
            }
            if changed {
                if mob.health <= 0. || mob.damage_projectile == Some(shot.id) {
                    mob.record_direct(shot.id, shot.kind.id(), at);
                }
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: source.damage_sequence,
                });
            }
        });
        self.publish_area_impacts(chunks, ground, impacts)
    }

    pub(super) fn publish_area_impacts(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        impacts: Vec<Impact>,
    ) -> io::Result<()> {
        self.publish_area_deaths(chunks, ground, impacts, |_| ())
    }

    pub(super) fn publish_area_deaths(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        mut impacts: Vec<Impact>,
        mut on_death: impl FnMut(&Mob),
    ) -> io::Result<()> {
        if !impacts.is_empty() {
            let silverfish = self.prepare_impacts(chunks, &mut impacts)?;
            let mut deaths = impacts
                .iter_mut()
                .map(|i| &mut i.mob)
                .filter(|mob| mob.health <= 0.)
                .peekable();
            if deaths.peek().is_some() {
                self.loot(chunks, ground, deaths)?;
                for impact in impacts.iter().filter(|impact| impact.mob.health <= 0.) {
                    on_death(&impact.mob);
                }
            }
            self.publish_witnessed(chunks, impacts, silverfish);
        }
        Ok(())
    }
}

// LivingEntity.canBeAffected and the default Paper spider poison immunity.
pub(super) fn can_affect(kind: Kind, effect: &str) -> bool {
    if kind == Kind::Wither {
        return false;
    }
    match effect {
        "minecraft:poison" => !kind.undead() && !kind.spider() && !kind.nautilus(),
        "minecraft:regeneration" => !kind.undead(),
        "minecraft:infested" => kind != Kind::Silverfish,
        "minecraft:weakness" => kind != Kind::Parched,
        "minecraft:wither" => kind != Kind::WitherSkeleton,
        "minecraft:oozing" => !matches!(kind, Kind::Slime(_)),
        _ => true,
    }
}

fn accepts_dose(kind: Kind, effect: &Effect) -> bool {
    effect.instant || can_affect(kind, &effect.effect)
}

fn apply_dose(
    registry: &RegistrySnapshot,
    mob: &mut Mob,
    effect: &Effect,
    dose: Delivery,
    source: i32,
    point: [f64; 3],
    owner: Option<(i32, [u8; 16])>,
) -> bool {
    if mob.health <= 0. || !accepts_dose(mob.kind, effect) {
        return false;
    }
    if !effect.instant {
        // A hidden layer may change without an Added or Updated event.
        return mob
            .effects
            .apply(std::slice::from_ref(effect), dose)
            .is_ok();
    }
    // Instant effects bypass ActiveEffects. Undead invert the effect
    // before selecting the four or six point base and scaling it.
    let damaging = match effect.effect.as_str() {
        "minecraft:instant_health" => false,
        "minecraft:instant_damage" => true,
        _ => return false,
    };
    let heal = damaging == mob.kind.undead();
    let base = if heal { 4i32 } else { 6i32 };
    let value = base.wrapping_shl(u32::from(effect.amplifier));
    let amount = dose.instant(value) as f32;
    if heal {
        let previous = mob.health;
        mob.health = (previous + amount).min(mob.max_health());
        previous != mob.health
    } else if mob.kind == Kind::Enderman && matches!(dose, Delivery::Splash(..)) {
        mob.brain.enderman.escape = Some("INDIRECT");
        true
    } else {
        harm(registry, mob, amount, source, point, owner)
    }
}

fn harm(
    registry: &RegistrySnapshot,
    mob: &mut Mob,
    amount: f32,
    source: i32,
    [x, _, z]: [f64; 3],
    owner: Option<(i32, [u8; 16])>,
) -> bool {
    if owner.is_some_and(|(_, player)| mob.likes(player)) {
        return false;
    }
    if !mob.hurt_magic(registry, amount, source, owner.map(|p| p.0), |mob| {
        let [mx, _, mz] = mob.pose.pos;
        sweep::push(mob, [x - mx, z - mz]).map(|v| -v)
    }) {
        return false;
    }
    if let Some((_, uuid)) = owner {
        mob.credit_player_hit(uuid);
    }
    true
}

#[test]
#[ignore = "requires the vanilla registry and brewing snapshots"]
fn splash_mobs_apply_across_owner_edge_and_reward_once() -> io::Result<()> {
    use crate::brewing::{Brewing, VANILLA_BREWING};
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let brewing = Brewing::load(VANILLA_BREWING, &registry)?;
    let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let slot = roster
        .reserve(
            &world,
            &Profile {
                name: "Alex".into(),
                id: [9; 16],
                properties: vec![],
            },
        )?
        .unwrap();
    let owner = slot.id;
    slot.stage(
        Default::default(),
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    let (done, ready) = mpsc::channel();
    assert!(slot.entity_handle().execute(
        2,
        move |_| {
            let _ = done.send(());
        },
        None
    ));
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let simulation = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = simulation.get().unwrap();
        let ground = ground.get().unwrap();
        let spawn = |kind: Kind, x, z, health| -> io::Result<_> {
            let mut mob = sim.spawn(kind, [x, 64., z], false)?;
            mob.pose.grounded = true;
            mob.health = health;
            mob.fire_ticks = 120;
            let id = mob.id;
            sim.state.lock().unwrap().insert(mob);
            Ok(id)
        };
        let resident = |id| {
            sim.state
                .lock()
                .unwrap()
                .by_chunk
                .values()
                .flat_map(|g| g.iter())
                .find(|m| m.id == id)
                .unwrap()
                .clone()
        };
        let cow = spawn(Kind::Cow, 48.125, 40.5, 3.)?;
        let zombie = spawn(Kind::Zombie, 48.125, 40.5, 20.)?;
        let witch = spawn(Kind::Witch, 48.125, 40.5, 26.)?;
        let pig = spawn(Kind::Pig, 45.375, 40.5, 10.)?;
        let edge = spawn(Kind::Pig, 47.875, 44.5, 10.)?;

        let throw = |id, potion: &str, item: &str| -> io::Result<()> {
            let mut item = Item::new(item, 1)?;
            item.set_potion(potion, &sim.registry)?;
            let mut shot = Thrown::launch(
                id,
                owner,
                item,
                EntityPose::default(),
                1.62,
                &mut LegacyRandomSource::new(6),
            )?;
            shot.pose.pos = [47.875, 64., 40.5];
            shot.ticks = 2;
            shot.hit = Some(crate::thrown::Hit::Entity(cow));
            let _checkpoint = sim.rewards.read().unwrap();
            sim.splash_mobs(
                chunks,
                ground,
                &shot,
                potion == "minecraft:water",
                brewing.effects(potion).unwrap(),
            )
        };

        let splash = |id, potion: &str| throw(id, potion, "minecraft:splash_potion");
        splash(70, "minecraft:water")?;
        assert_eq!(
            (resident(cow).fire_ticks, resident(edge).fire_ticks),
            (0, 120)
        );
        splash(71, "minecraft:healing")?;
        assert_eq!(
            (resident(cow).health, resident(cow).kill_credit),
            (7., None)
        );
        let undead = resident(zombie);
        assert_eq!(undead.health, 14.);
        assert_eq!(undead.damage_type, "minecraft:indirect_magic");
        assert_eq!(undead.kill_credit, Some(([9; 16], 100)));
        assert_eq!(
            (undead.attacker, undead.damage_projectile),
            (Some(owner), Some(71))
        );
        assert_eq!(undead.pose.motion, [f64::from(0.4f32), 0.4, 0.]);
        splash(72, "minecraft:harming")?;
        assert_eq!((resident(zombie).health, resident(cow).health), (18., 1.));
        assert_eq!((resident(pig).health, resident(edge).health), (7., 9.));
        assert!((resident(witch).health - 25.1).abs() < 1e-5);
        // Only the increase above the preceding six-point hit applies.
        splash(73, "minecraft:strong_harming")?;
        assert_eq!((resident(zombie).health, resident(cow).health), (20., 0.));
        // The cooldown suppresses a new hurt packet, but the lethal dose
        // still supplies the direct entity for death loot.
        assert_eq!(resident(cow).damage_projectile, Some(72));
        assert_eq!(resident(cow).direct_hit.unwrap().id, 73);
        assert!((resident(witch).health - 24.2).abs() < 1e-5);
        splash(74, "minecraft:healing")?;
        assert_eq!(resident(cow).health, 0.);

        // A lingering potion only douses water targets on impact. Effects
        // use the cloud ID and a fixed half dose on subsequent pulses.
        let sheep = spawn(Kind::Sheep, 48.125, 40.5, 8.)?;
        let skeleton = spawn(Kind::Skeleton, 48.125, 40.5, 12.)?;
        throw(75, "minecraft:water", "minecraft:lingering_potion")?;
        assert_eq!(resident(sheep).fire_ticks, 0);
        throw(76, "minecraft:harming", "minecraft:lingering_potion")?;
        assert_eq!(resident(sheep).health, 8.);
        use crate::effects::Kind as Buff;
        splash(78, "minecraft:poison")?;
        assert_eq!(
            resident(sheep)
                .effects
                .get(Buff::Poison)
                .unwrap()
                .current()
                .duration,
            900
        );
        assert!(resident(skeleton).effects.is_empty());
        let _checkpoint = sim.rewards.read().unwrap();
        let mut cloud = cloud::Cloud::default();
        for _ in 0..10 {
            cloud.tick();
        }
        let source = CloudSnapshot {
            id: 77,
            uuid: [8; 16],
            pos: [47.875, 64., 40.5],
            radius: cloud.radius,
            age: cloud.age,
            waiting: false,
            color: 0,
        };
        let candidates = sim.cloud_mobs(chunks, &cloud, source.pos);
        assert!(candidates.contains(&sheep) && candidates.contains(&skeleton));
        assert!(!candidates.contains(&edge) && !candidates.contains(&cow));
        let dose = |id, name: &str| {
            sim.dose_cloud_mob(
                chunks,
                ground,
                id,
                &source,
                [9; 16],
                brewing.effects(name).unwrap(),
            )
        };
        assert!(!dose(skeleton, "minecraft:poison")?);
        assert!(dose(skeleton, "minecraft:harming")?);
        assert_eq!(resident(skeleton).health, 14.);
        assert!(dose(sheep, "minecraft:harming")?);
        let hit = resident(sheep);
        assert_eq!(hit.health, 5.);
        assert_eq!(
            (hit.attacker, hit.damage_projectile),
            (Some(owner), Some(77))
        );
        assert_eq!(hit.kill_credit, Some(([9; 16], 100)));
        cloud.applied(sheep);
        assert!(!sim.cloud_mobs(chunks, &cloud, source.pos).contains(&sheep));
        assert!(dose(pig, "minecraft:swiftness")?);
        assert_eq!(
            resident(pig)
                .effects
                .get(Buff::Speed)
                .unwrap()
                .current()
                .duration,
            900
        );
        Ok(())
    })??;
    let drops = world.drops(CENTER, 0);
    assert!(!drops.orbs.is_empty());
    assert_eq!(
        drops
            .items
            .values()
            .filter_map(|drop| drop.item())
            .filter(|item| item.id == "minecraft:beef")
            .count(),
        1
    );
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(name: &str, instant: bool) -> Effect {
        Effect {
            effect: format!("minecraft:{name}"),
            duration: 100,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
            instant,
        }
    }

    #[test]
    fn large_cloud_discovers_and_doses_mobs_two_chunks_away() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let (mut world, executor) = World::open(dir.path(), TickRate::new(50.).unwrap())?;
        let roster = Roster::default();
        world.registry = Some(registry.clone());
        world.install_ground(
            dir.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
        world.install_mobs(
            dir.path(),
            registry,
            roster.entities(),
            &PlaySettings::default(),
            false,
        )?;
        let (view, _) = world.watch(CENTER)?;
        let simulation = world.mobs.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let sim = simulation.get().unwrap();
            let ground = ground.get().unwrap();
            let _checkpoint = sim.rewards.read().unwrap();
            let point = [47.5, 64., 40.5];
            let mut cloud = cloud::Cloud::default();
            for _ in 0..10 {
                cloud.tick();
            }
            cloud.radius = 20.;
            let spawn = |pos| -> io::Result<i32> {
                let mut mob = sim.spawn(Kind::Pig, pos, false)?;
                mob.health = 5.;
                let id = mob.id;
                sim.state.lock().unwrap().insert(mob);
                Ok(id)
            };
            let far = spawn([65.5, 64., 40.5])?;
            let corner = spawn([65.5, 64., 55.5])?;
            let above = spawn([65.5, 64.5, 40.5])?;
            let mut source = CloudSnapshot {
                id: 77,
                uuid: [8; 16],
                pos: point,
                radius: cloud.radius,
                age: cloud.age,
                waiting: false,
                color: 0,
            };
            assert_eq!(sim.cloud_mobs(chunks, &cloud, point), [far]);
            let dose = |source: &CloudSnapshot, id| {
                sim.dose_cloud_mob(
                    chunks,
                    ground,
                    id,
                    source,
                    [0; 16],
                    &[effect("instant_health", true)],
                )
            };
            assert!(!dose(&source, corner)?);
            assert!(!dose(&source, above)?);
            cloud.applied(far);
            assert!(dose(&source, far)?);
            let group = sim.state.lock().unwrap().by_chunk[&ChunkPos::new(4, 2)].clone();
            assert_eq!(group.iter().find(|mob| mob.id == far).unwrap().health, 7.);
            assert!(sim.cloud_mobs(chunks, &cloud, point).is_empty());
            let live = sim.owner.upgrade().unwrap();
            assert!(sim.cloud_overlap(chunks, &live, &source));
            for _ in 0..20 {
                cloud.tick();
            }
            assert_eq!(sim.cloud_mobs(chunks, &cloud, point), [far]);
            source.radius = 17.;
            assert!(!dose(&source, far)?);
            Ok(())
        })??;
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn wither_inverts_instant_potions_and_keeps_damage_immunity() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let healing = effect("instant_health", true);
        let harming = effect("instant_damage", true);
        let speed = effect("speed", false);
        for (delivery, heal, damage) in [
            (Delivery::Splash(1., 1.), 4., 6.),
            (Delivery::Cloud(0.25), 2., 3.),
        ] {
            let mut wither = Mob::new(1, Kind::Wither, EntityPose::default(), false)?;
            wither.health = 200.;
            let dose = |wither: &mut Mob, effect| {
                apply_dose(&registry, wither, effect, delivery, 77, [1., 0., 0.], None)
            };
            assert!(!dose(&mut wither, &speed));
            assert!(wither.effects.is_empty());
            assert!(dose(&mut wither, &harming));
            assert_eq!(wither.health, 200. + heal);
            wither.wither.as_mut().unwrap().invulnerable = 10;
            assert!(!dose(&mut wither, &healing));
            assert_eq!(wither.health, 200. + heal);
            wither.wither.as_mut().unwrap().invulnerable = 0;
            assert!(dose(&mut wither, &healing));
            assert_eq!(wither.health, 200. + heal - damage);
        }
        Ok(())
    }
}
