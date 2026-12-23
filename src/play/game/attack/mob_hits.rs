//! Resolve weapon enchantments and the smash impulse on the mob owner.
use super::super::*;
use crate::effects::{Details, Kind as Effect};
use crate::random::RandomSource;

impl Mob {
    pub(in crate::play) fn bane_sensitive(kind: Kind) -> bool {
        matches!(
            kind,
            Kind::Spider | Kind::CaveSpider | Kind::Silverfish | Kind::Endermite | Kind::Bee
        )
    }

    fn apply_bane(&mut self, level: u8) -> io::Result<()> {
        if level == 0 || self.health <= 0. || !Self::bane_sensitive(self.kind) {
            return Ok(());
        }
        let mut random = self.brain.rng();
        // ApplyMobEffect samples the singleton effect, then rounds the
        // uniformly sampled duration from seconds to ticks.
        random.next_bounded(1);
        let max = 1.5 + (f32::from(level) - 1.) * 0.5;
        let seconds = 1.5 + random.next_float() * (max - 1.5);
        random.next_float(); // Amplifier range is fixed at 3.
        self.brain.random = random.state().seed;
        self.effects.give(
            Effect::Slowness,
            Details {
                duration: (seconds * 20.).round() as i32,
                amplifier: 3,
                ambient: false,
                visible: true,
                icon: true,
            },
        )?;
        Ok(())
    }
}

impl World {
    #[cfg(test)]
    pub(in crate::play) fn hit_mob_with_weapon(
        &self,
        view: &View,
        hit: Hit,
        cause: &'static str,
        breach: u8,
        fire_aspect: u8,
    ) -> io::Result<Option<(HitOutcome, usize)>> {
        self.hit_mob_with_enchanted_weapon(view, hit, cause, breach, fire_aspect, 0)
    }

    pub(in crate::play) fn hit_mob_with_enchanted_weapon(
        &self,
        view: &View,
        hit: Hit,
        cause: &'static str,
        breach: u8,
        fire_aspect: u8,
        bane: u8,
    ) -> io::Result<Option<(HitOutcome, usize)>> {
        let center = view.center;
        let simulation = self.mobs.clone();
        let ground = self.ground.clone();
        self.call(center, move |chunks| {
            let Some(sim) = simulation.get() else {
                return Ok(None);
            };
            let Some((pos, index, mut mob)) = sim.melee_target(chunks, center, &hit) else {
                return Ok(None);
            };
            if mob.likes(hit.uuid) {
                return Ok(None);
            }
            let Some(damage) =
                chunks[&pos].mob_damage(mob.uuid, hit.damage, cause, Some(hit.uuid), None)
            else {
                return Ok(None);
            };
            let bounds = mob.body(mob.pose.pos);
            let [x, _, z] = mob.pose.pos;
            let (dx, dz) = (x - hit.eye[0], z - hit.eye[2]);
            let norm = dx.hypot(dz);
            let mut kb = hit.knockback;
            if norm > 1e-5 {
                kb[0] += 0.4 * dx / norm;
                kb[1] += 0.4 * dz / norm;
            }
            let before = mob.health;
            let sequence = mob.damage_sequence;
            if damage > 0. && mob.kind.guardian() && !mob.brain.guardian.moving {
                // Reflected damage precedes the guardian's own immunity check.
                sim.players.mob_contact(
                    crate::play::roster::MobContact::Thorns,
                    mob.guardian_strike(hit.player),
                );
            }
            let creative = mob.invulnerable && sim.creative_damage(hit.player);
            let hurt = damage > 0.
                && mob.hurt_by_weapon(
                    &sim.registry,
                    damage,
                    kb,
                    hit.player,
                    cause,
                    breach,
                    fire_aspect,
                    creative,
                );
            let result = HitOutcome {
                keep_charge: false,
                hurt,
                lost: before - mob.health,
                center: [x, (bounds.min[1] + bounds.max[1]) * 0.5, z],
                bounds,
                grounded: mob.pose.grounded,
            };
            let kills = if hurt {
                if let Some(criterion) = &mut mob.criterion_hit {
                    criterion.dealt = hit.damage;
                }
                mob.apply_bane(bane)?;
                let mut impacts = vec![Impact {
                    pos,
                    index,
                    mob,
                    sequence,
                }];
                if let Some(sweep) = &hit.sweep {
                    sweep.collect(sim, chunks, center, &hit, bounds, &mut impacts);
                }
                sim.commit_impacts(chunks, ground.get(), Some(hit.uuid), impacts)?
            } else {
                0
            };
            Ok(Some((result, kills)))
        })?
    }

    pub(in crate::play) fn mace_smash_push(
        &self,
        center: [f64; 3],
        victim: i32,
        attacker: [u8; 16],
        heavy: bool,
    ) -> io::Result<()> {
        let Some(simulation) = self.mobs.get() else {
            return Ok(());
        };
        let key = ChunkPos::new(center[0].floor() as i32 >> 4, center[2].floor() as i32 >> 4);
        let live = &self.live;
        let mut regions = HashMap::<_, Vec<_>>::new();
        for group in simulation.mob_snapshot(key) {
            let Some(mob) = group.first() else { continue };
            let pos = mob.pose.chunk();
            if pos.x.abs_diff(key.x) <= 1
                && pos.z.abs_diff(key.z) <= 1
                && let Some(region) = live.owner(pos)
            {
                regions.entry(region).or_default().push(pos);
            }
        }
        for columns in regions.into_values() {
            let simulation = self.mobs.clone();
            let live = live.clone();
            self.dispatch(columns[0], RequestMode::Resident, move |chunks| {
                let Some(sim) = simulation.get() else { return };
                let mut impacts = Vec::new();
                sim.area_targets(chunks, &live, key, |pos, index, source| {
                    if !columns.contains(&pos)
                        || source.id == victim
                        || source.wolf.owner == Some(attacker)
                        || source.horse.owner == Some(attacker)
                    {
                        return;
                    }
                    let Some(push) = Self::mace_smash_impulse(
                        center,
                        source.pose.pos,
                        source.knockback_scale(),
                        heavy,
                    ) else {
                        return;
                    };
                    let mut mob = source.clone();
                    mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                    for (velocity, delta) in mob.pose.motion.iter_mut().zip(push) {
                        *velocity += delta;
                    }
                    impacts.push(Impact {
                        pos,
                        index,
                        mob,
                        sequence: source.damage_sequence,
                    });
                });
                sim.publish_impacts(impacts, Vec::new());
            })?;
        }
        Ok(())
    }

    pub(in crate::play) fn mace_smash_impulse(
        center: [f64; 3],
        position: [f64; 3],
        scale: f64,
        heavy: bool,
    ) -> Option<[f64; 3]> {
        let [x, y, z] = std::array::from_fn(|i| position[i] - center[i]);
        let distance_sq = x * x + y * y + z * z;
        let power = crate::living_combat::mace_smash_knockback_power(distance_sq, 3.5)
            * scale
            * if heavy { 2. } else { 1. };
        if power <= 0. {
            return None;
        }
        let distance = distance_sq.sqrt();
        let horizontal = if distance > 1e-5 {
            power / distance
        } else {
            0.
        };
        Some([x * horizontal, 0.7 * power, z * horizontal])
    }
}

#[test]
#[ignore = "requires vanilla registry snapshot"]
fn weapon_veto_precedes_impulse_and_fire_and_edits_precede_health_loss() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings {
        mob_damage_events: Some(Arc::new(|event| {
            assert_eq!(event.attacker, Some([7; 16]));
            assert_eq!(event.cause, "minecraft:player_attack");
            assert!(event.projectile.is_none());
            match event.amount as u32 {
                1 => None,
                2 => Some(f32::NAN),
                3 => Some(-1.),
                _ => Some(2.5),
            }
        })),
        ..PlaySettings::default()
    };
    let (mut world, executor) = World::configured(root.path(), &settings)?;
    let roster = Roster::default();
    world.registry = Some(registry.clone());
    world.effects.attach(roster.entities())?;
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    let entity = world.summon(&view, "minecraft:pig", [40.5, 64., 42.5])?;
    let attack = |damage| {
        world.hit_mob_with_weapon(
            &view,
            Hit {
                critical: false,
                cooled: 1.,
                disable_shield: false,
                entity,
                player: 1,
                uuid: [7; 16],
                eye: [40.5, 65.62, 40.5],
                reach: 3.,
                damage,
                knockback: [0., 1.],
                sweep: None,
            },
            "minecraft:player_attack",
            0,
            1,
        )
    };
    let snapshot = || {
        world
            .mob_snapshot(CENTER)
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == entity)
            .map(|mob| (mob.health, mob.pose.motion, mob.fire_ticks))
            .unwrap()
    };
    let before = snapshot();
    for damage in [1., 2., 3.] {
        assert!(attack(damage)?.is_none());
        assert_eq!(snapshot(), before);
    }
    let (result, _) = attack(8.)?.unwrap();
    assert_eq!(result.lost, 2.5);
    assert_eq!(snapshot().0, before.0 - 2.5);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn bane_applies_slowness_iv_with_level_dependent_duration_to_arthropods() -> io::Result<()> {
    let mut spider = Mob::new(1, Kind::Spider, Default::default(), false)?;
    spider.apply_bane(0)?;
    assert!(spider.effects.get(Effect::Slowness).is_none());

    spider.apply_bane(1)?;
    let effect = spider.effects.get(Effect::Slowness).unwrap().current();
    assert_eq!((effect.amplifier, effect.duration), (3, 30));
    spider.apply_bane(5)?;
    let effect = spider.effects.get(Effect::Slowness).unwrap().current();
    assert_eq!(effect.amplifier, 3);
    assert!((30..=70).contains(&effect.duration));

    let mut cow = Mob::new(2, Kind::Cow, Default::default(), false)?;
    cow.apply_bane(5)?;
    assert!(cow.effects.get(Effect::Slowness).is_none());
    spider.effects.remove(Effect::Slowness);
    spider.health = 0.;
    spider.apply_bane(5)?;
    assert!(spider.effects.get(Effect::Slowness).is_none());
    Ok(())
}
