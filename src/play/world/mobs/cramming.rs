//! Active mob pairs are already handled in push_groups. Index only
//! additional contacts (players, vehicles and non-ticking neighbors).
use super::*;
use crate::registry::CollisionBox;

#[derive(Default)]
pub(super) struct Contacts {
    bins: HashMap<[i32; 2], Vec<(ChunkPos, i32, CollisionBox)>>,
    radius: f64,
}

fn cell(x: f64) -> i32 {
    (x * 0.5).floor() as i32
}

impl Contacts {
    pub(super) fn insert(&mut self, chunk: ChunkPos, id: i32, body: CollisionBox) {
        let bin = [0, 2].map(|axis| {
            let center = (body.min[axis] + body.max[axis]) * 0.5;
            self.radius = self
                .radius
                .max(center - body.min[axis])
                .max(body.max[axis] - center);
            cell(center)
        });
        self.bins.entry(bin).or_default().push((chunk, id, body));
    }

    pub(super) fn overlaps(
        &self,
        key: ChunkPos,
        bounds: CollisionBox,
        exclude: Option<i32>,
        limit: usize,
    ) -> usize {
        if self.bins.is_empty() {
            return 0;
        }
        // Store each body once. Include wide bodies crossing a seam, and
        // retain the original chunk window for unusually scaled entities.
        let range = |axis: usize| {
            cell(bounds.min[axis] - self.radius)..=cell(bounds.max[axis] + self.radius)
        };
        range(2)
            .flat_map(|z| range(0).map(move |x| [x, z]))
            .filter_map(|bin| self.bins.get(&bin))
            .flatten()
            .filter(|(chunk, id, body)| {
                Some(*id) != exclude && visible(key, *chunk) && bounds.intersects_entity(body)
            })
            .take(limit)
            .count()
    }
}

#[test]
fn wide_contacts_across_negative_seams_count_once_and_stop_at_limit() {
    let mut contacts = Contacts::default();
    let key = ChunkPos::new(-1, -1);
    let probe = CollisionBox {
        min: [-0.3, 0., -0.3],
        max: [0.3, 1., 0.3],
    };
    for id in 0..500 {
        let body = CollisionBox {
            min: [-0.2, 0., -0.2],
            max: [6., 1., 6.],
        };
        contacts.insert(ChunkPos::new(0, 0), id, body);
    }
    contacts.insert(key, 500, probe.translated([0., 1., 0.]));
    assert_eq!(contacts.overlaps(key, probe, None, 24), 24);
    assert_eq!(contacts.overlaps(key, probe, Some(1), 1000), 499);
}

pub(super) struct PlayerSettings {
    pub(super) only_players: bool,
    pub(super) allow_vehicles: bool,
    pub(super) collision_limit: i32,
    pub(super) damage: bool,
    pub(super) player_collisions: bool,
    pub(super) ignore_climbing: bool,
}

impl PlayerSettings {
    pub(super) fn load(
        settings: &PlaySettings,
        directory: &Path,
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<Self> {
        use crate::paper_config_runtime::{
            configuration::{WORLD_CONFIG_FILE, WorldContext},
            mapping::ConfigurationPart,
        };
        let defaults;
        let paper = match settings.paper.as_deref() {
            Some(paper) => paper,
            None if directory.join(WORLD_CONFIG_FILE).try_exists()? => {
                defaults = crate::config::PaperConfig::default();
                &defaults
            }
            None => {
                return Ok(Self {
                    only_players: false,
                    allow_vehicles: true,
                    collision_limit: 8,
                    damage: false,
                    player_collisions: true,
                    ignore_climbing: false,
                });
            }
        };
        let world = paper.resolve_world(&WorldContext {
            directory: directory.to_owned(),
            key: dimension
                .id()
                .parse()
                .expect("built-in dimension identifier"),
            spigot: Default::default(),
        })?;
        let setting = |name: &str| {
            world
                .loaded
                .configuration
                .setting(&["collisions", name])
                .and_then(|v| v.as_bool())
        };
        Ok(Self {
            only_players: setting("only-players-collide").unwrap_or(false),
            allow_vehicles: setting("allow-vehicle-collisions").unwrap_or(true),
            collision_limit: world
                .loaded
                .configuration
                .setting(&["collisions", "max-entity-collisions"])
                .and_then(|v| v.as_i64())
                .unwrap_or(8)
                .clamp(0, i64::from(i32::MAX)) as i32,
            damage: setting("allow-player-cramming-damage").unwrap_or(false),
            ignore_climbing: setting("fix-climbing-bypassing-cramming-rule").unwrap_or(false),
            player_collisions: paper
                .global
                .loaded
                .configuration
                .setting(&["collisions", "enable-player-collisions"])
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
        })
    }
}

#[derive(Default)]
pub(super) struct Count {
    eligible: usize,
    non_passengers: usize,
}

impl Count {
    pub(super) fn add(&mut self, passenger: bool) {
        self.eligible += 1;
        self.non_passengers += usize::from(!passenger);
    }

    pub(super) fn rolls_damage(
        &self,
        limit: usize,
        random: &mut impl crate::random::RandomSource,
    ) -> bool {
        self.eligible >= limit && random.next_bounded(4) == 0 && self.non_passengers >= limit
    }
}

#[test]
fn player_cramming_rolls_only_at_the_eligible_threshold_and_excludes_passengers() {
    use crate::random::{LegacyRandomSource, RandomSource};
    let mut count = Count::default();
    count.add(false);
    let mut random = LegacyRandomSource::new(12);
    let mut expected = random.clone();
    assert!(!count.rolls_damage(2, &mut random));
    assert_eq!(random.state().seed, expected.state().seed);

    count.add(true);
    assert!(!count.rolls_damage(2, &mut random));
    expected.next_bounded(4);
    assert_eq!(random.state().seed, expected.state().seed);

    count.add(false);
    let mut attempts = [false; 2];
    for _ in 0..32 {
        let expected_hit = expected.next_bounded(4) == 0;
        let hit = count.rolls_damage(2, &mut random);
        assert_eq!(hit, expected_hit);
        attempts[usize::from(hit)] = true;
    }
    assert_eq!(attempts, [true, true]);
}

#[test]
fn player_cramming_honors_paper_and_canvas_collision_modes_and_both_team_rules() -> io::Result<()> {
    use crate::play::time::teams::{TeamAction, TeamOption};
    use crate::random::{LegacyRandomSource, RandomSource};
    let root = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("paper-world.yml"),
        "collisions:\n  fix-climbing-bypassing-cramming-rule: true\n",
    )?;
    let paper = crate::config::PaperConfig::from_yaml(
        "",
        "collisions:\n  allow-player-cramming-damage: true\n",
        Default::default(),
        &mut crate::paper_config_runtime::migrations::ServerProperties::new(),
        None,
    )?;
    let settings = PlaySettings {
        paper: Some(Arc::new(paper)),
        ..Default::default()
    };
    let (world, executor, roster) = live_loot_tests::world(root.path(), &[], settings)?;
    let (_view, _) = world.watch(CENTER)?;
    let sim = world.mobs.get().unwrap();
    let pos = [40.5, 64., 40.5];
    let slot = roster
        .reserve(
            &world,
            &Profile {
                id: [1; 16],
                name: "Crammed".into(),
                properties: Vec::new(),
            },
        )?
        .unwrap();
    slot.move_to(CENTER)?;
    slot.stage(
        roster::Pose {
            pos,
            ..Default::default()
        },
        Default::default(),
        GameMode::Survival,
        Default::default(),
    );
    slot.set_mob_active(true);
    for _ in 0..60 {
        if !sim.players.mob_targets().is_empty() {
            break;
        }
        world.call(CENTER, |_| ())?;
    }
    assert_eq!(sim.players.mob_targets().len(), 1);
    assert!(sim.player_cramming.ignore_climbing);
    let mob = sim.spawn(Kind::Cow, pos, true)?;
    let member = crate::play::operators::format_uuid(mob.uuid);
    let body = mob.body(pos);
    sim.state.lock().unwrap().insert(mob);
    let seed = (0..100)
        .map(|n| n * 10_003)
        .find(|&seed| LegacyRandomSource::new(seed).next_bounded(4) == 0)
        .expect("a successful cramming roll");
    let crammed = || {
        world.player_crammed(
            slot.id,
            pos,
            body,
            1,
            |_| true,
            &mut LegacyRandomSource::new(seed),
        )
    };
    assert!(crammed());
    let team = |action| {
        assert!(sim.clock.change_team(&sim.clock.teams(), action)?.is_some());
        Ok::<_, io::Error>(())
    };
    team(TeamAction::Add("source".into(), None))?;
    team(TeamAction::Join("source".into(), "Crammed".into()))?;
    team(TeamAction::Modify(
        "source".into(),
        TeamOption::Collision(2),
    ))?;
    assert!(!crammed());
    team(TeamAction::Add("contact".into(), None))?;
    team(TeamAction::Join("contact".into(), member.clone()))?;
    team(TeamAction::Modify(
        "source".into(),
        TeamOption::Collision(0),
    ))?;
    team(TeamAction::Modify(
        "contact".into(),
        TeamOption::Collision(2),
    ))?;
    assert!(!crammed());
    team(TeamAction::Join("source".into(), member))?;
    assert!(crammed());
    team(TeamAction::Modify(
        "source".into(),
        TeamOption::Collision(3),
    ))?;
    assert!(!crammed());
    team(TeamAction::Modify(
        "source".into(),
        TeamOption::Collision(0),
    ))?;
    assert!(crammed());

    for mode in [
        crate::config::EntityCollisionMode::OnlyPushablePlayersSmall,
        crate::config::EntityCollisionMode::OnlyPushablePlayersLarge,
        crate::config::EntityCollisionMode::NoCollisions,
    ] {
        sim.reload.publish(PlaySettings {
            entity_collision_mode: mode,
            ..Default::default()
        });
        assert!(!crammed());
    }
    let passenger = roster
        .reserve(
            &world,
            &Profile {
                id: [2; 16],
                name: "Contact".into(),
                properties: Vec::new(),
            },
        )?
        .unwrap();
    passenger.move_to(CENTER)?;
    let stage = |vehicle| {
        passenger.stage(
            roster::Pose {
                pos,
                ..Default::default()
            },
            Default::default(),
            GameMode::Creative,
            roster::Metadata {
                vehicle,
                ..Default::default()
            },
        )
    };
    let wait_for_vehicle = |vehicle| -> io::Result<()> {
        for _ in 0..60 {
            if sim
                .players
                .cramming_players(&sim.clock.teams())
                .iter()
                .any(|p| p.id == passenger.id && p.vehicle == vehicle)
            {
                return Ok(());
            }
            world.call(CENTER, |_| ())?;
        }
        Err(invalid("player collision snapshot did not update"))
    };
    stage(Some(120));
    passenger.set_mob_active(true);
    wait_for_vehicle(Some(120))?;
    sim.reload.publish(PlaySettings {
        entity_collision_mode: crate::config::EntityCollisionMode::OnlyPushablePlayersSmall,
        ..Default::default()
    });
    assert!(!crammed());
    stage(None);
    wait_for_vehicle(None)?;
    assert!(crammed());

    drop(passenger);
    drop(slot);
    executor.shutdown().unwrap();
    Ok(())
}
