//! A sweep is part of the successful primary hit. Only the owner may
//! select targets and publish the resulting group of mob changes.
use super::*;
use crate::random::RandomSource;

#[derive(Clone)]
pub(in crate::play) struct Sweep {
    pub origin: [f64; 3],
    pub direction: [f32; 2],
    pub damage: f32,
    pub attacker: String,
}

pub(super) struct Impact {
    pub pos: ChunkPos,
    pub index: usize,
    pub mob: Mob,
    pub sequence: u32,
}

impl Sweep {
    pub(super) fn collect(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        center: ChunkPos,
        hit: &Hit,
        mut area: crate::registry::CollisionBox,
        impacts: &mut Vec<Impact>,
    ) {
        // A mob primary is already staged. For a player primary the
        // receiving connection dispatches from the victim's chunk.
        let primary = impacts.first().map_or(center, |impact| impact.pos);
        for (i, extra) in [1., 0.25, 1.].into_iter().enumerate() {
            area.min[i] -= extra;
            area.max[i] += extra;
        }
        let teams = sim.clock.teams();
        let allied = teams.by_member(&self.attacker);
        // Retain only immutable slices from this owner. Release them before
        // committing edits so the writer can update unshared groups in place.
        let groups: Vec<_> = {
            let state = sim.state.lock().unwrap();
            grid(center)
                .filter(|p| p.x.abs_diff(primary.x) <= 1 && p.z.abs_diff(primary.z) <= 1)
                .filter(|p| chunks.get(p).is_some_and(|c| c.editable))
                .filter_map(|p| Some((p, state.by_chunk.get(&p)?.clone())))
                .collect()
        };
        for (pos, group) in groups {
            for (index, source) in group.iter().enumerate() {
                if source.id == hit.entity
                    || source.likes(hit.uuid)
                    || source.health <= 0.
                    || !area.intersects_entity(&source.body(source.pose.pos))
                {
                    continue;
                }
                let delta: [f64; 3] = std::array::from_fn(|i| source.pose.pos[i] - self.origin[i]);
                if !(0.0..9.).contains(&delta.iter().map(|v| v * v).sum::<f64>()) {
                    continue;
                }
                if let Some(team) = allied
                    && teams
                        .by_member(&crate::play::operators::format_uuid(source.uuid))
                        .is_some_and(|other| std::ptr::eq(other, team))
                {
                    continue;
                }
                if source.kind.guardian() && !source.brain.guardian.moving {
                    sim.players.mob_contact(
                        crate::play::roster::MobContact::Thorns,
                        source.guardian_strike(hit.player),
                    );
                }
                let mut mob = source.clone();
                // LivingEntity applies ordinary radial knockback on a fresh
                // hit. Player.doSweepAttack then knocks in the yaw direction,
                // even on a stronger hit within the damage cooldown.
                let radial = push(&mut mob, [delta[0], delta[2]]);
                if !sim.player_damage(&mut mob, self.damage, radial, hit.player) {
                    continue;
                }
                let [x, z] = push(&mut mob, self.direction.map(f64::from));
                let [vx, vy, vz] = mob.pose.motion;
                let y = if mob.pose.grounded {
                    (vy * 0.5 + f64::from(0.4f32)).min(0.4)
                } else {
                    vy
                };
                if !matches!(mob.kind, Kind::Shulker | Kind::IronGolem) {
                    mob.pose.motion = [vx * 0.5, y, vz * 0.5];
                    crate::drops::motion::push(&mut mob.pose.motion, [x, 0., z]);
                }
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: source.damage_sequence,
                });
            }
        }
    }
}

pub(super) fn push(mob: &mut Mob, [mut x, mut z]: [f64; 2]) -> [f64; 2] {
    let threshold = f64::from(1e-5f32);
    if !x.is_finite() || !z.is_finite() || x * x + z * z < threshold {
        let mut random = mob.brain.rng();
        for _ in 0..32 {
            x = (random.next_double() - random.next_double()) * 0.01;
            z = (random.next_double() - random.next_double()) * 0.01;
            if x * x + z * z >= threshold {
                break;
            }
        }
        mob.brain.random = random.state().seed;
        if x * x + z * z < threshold {
            return [f64::from(0.4f32), 0.];
        }
    }
    let length = x.hypot(z);
    [
        x / length * f64::from(0.4f32),
        z / length * f64::from(0.4f32),
    ]
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn player_primary_sweep_uses_the_accepted_body_and_publishes_once() -> io::Result<()> {
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let root = tempfile::tempdir()?;
    let (mut world, executor) = World::open(root.path(), TickRate::new(50.).unwrap())?;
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
    world.install_mobs(
        root.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let clock = world.live.control(CENTER).unwrap();
    clock.post(crate::tick::Action::Pause).unwrap();
    let across = world.summon(&view, "minecraft:pig", [48.5, 64., 42.5])?;
    let chicken = world.summon(&view, "minecraft:chicken", [46.5, 64., 42.5])?;
    let limit = world.summon(&view, "minecraft:pig", [47.5, 64., 43.5])?;
    let outside = world.summon(&view, "minecraft:pig", [45.6, 64., 42.])?;
    assert!(clock.is_frozen());

    let body = crate::registry::CollisionBox::standing([47.5, 64., 42.5]);
    let hit = Hit {
        critical: false,
        cooled: 1.,
        disable_shield: false,
        entity: 2,
        player: 1,
        uuid: [7; 16],
        eye: [47.5, 65.62, 40.5],
        reach: 3.,
        damage: 8.,
        knockback: [0.; 2],
        sweep: Some(Sweep {
            origin: [47.5, 64., 40.5],
            direction: [0., 1.],
            damage: 7.25,
            attacker: "Alex".into(),
        }),
    };
    assert_eq!(world.sweep_mobs(&view, &hit, body)?, 1);
    assert_eq!(world.sweep_mobs(&view, &hit, body)?, 0);
    let groups = world.mob_snapshot(CENTER);
    let mob = |id| {
        groups
            .iter()
            .flat_map(|group| group.iter())
            .find(|m| m.id == id)
            .unwrap()
    };
    assert_eq!(mob(across).health, 2.75);
    assert!(mob(across).pose.motion[2] > 0.);
    assert_eq!(mob(chicken).health, 0.);
    assert_eq!(mob(chicken).kill_credit, Some((hit.uuid, 100)));
    assert_eq!(mob(limit).health, 10.);
    assert_eq!(mob(outside).health, 10.);
    executor.shutdown().unwrap();
    Ok(())
}
