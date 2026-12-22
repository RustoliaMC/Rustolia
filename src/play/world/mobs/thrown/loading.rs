//! Canvas Projectile.setPos and Projectile.tick are independent. The former
//! counts missing chunk crossings, the latter posts a timed player ticket.
use super::*;

pub(in crate::play::world::mobs) struct Loading {
    per_tick: i64,
    before_removal: i32,
    types: HashSet<String>,
    pub(in crate::play::world::mobs) cross_region_redirect: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Ticket {
    center: ChunkPos,
    tick: i32,
    owner: i32,
}

impl Loading {
    pub(in crate::play::world::mobs) fn new(settings: &crate::config::Projectiles) -> Self {
        let types = settings
            .load_chunks
            .iter()
            .map(|key| {
                let (namespace, path) = key.split_once(':').unwrap_or(("", key));
                if namespace.is_empty() {
                    format!("minecraft:{path}")
                } else {
                    key.clone()
                }
            })
            .collect();
        Self {
            per_tick: i64::from(settings.max_projectile_chunk_loads_per_tick),
            before_removal: settings.max_projectile_chunk_loads_per_projectile_before_removal,
            types,
            cross_region_redirect: settings.cross_region_redirectable_projectile_deflection,
        }
    }

    pub(super) fn discard(&self, requests: &mut i64, denied: &mut i32) -> bool {
        // The pin checks > before incrementing the region counter. Only
        // rejected crossings increment the projectile's lifetime counter.
        if *requests > self.per_tick {
            *denied = denied.wrapping_add(1);
            *denied > self.before_removal
        } else {
            *requests += 1;
            false
        }
    }

    pub(super) fn renew(
        &self,
        ticket: &mut Option<Ticket>,
        shot: &Thrown,
        local: impl FnOnce() -> bool,
    ) {
        if shot.kind == ProjectileKind::Pearl || !self.types.contains(shot.kind.id()) {
            return;
        }
        let center = shot.pose.chunk();
        // Projectile.tick reads position.x() for sectionPosZ as well. Thus
        // off the X == Z diagonal the ticket is requested on every step.
        if center.x == center.z && ticket.is_some_and(|t| shot.ticks.wrapping_sub(t.tick) < 39) {
            return;
        }
        if shot.owner != 0 && local() {
            *ticket = Some(Ticket {
                center,
                tick: shot.ticks,
                owner: shot.owner,
            });
        }
    }
}

impl Flight {
    pub(in crate::play::world::mobs) fn request(
        &self,
        owner: i32,
        center: ChunkPos,
    ) -> Option<pearl_tickets::TicketRequest> {
        if self.shot.kind == ProjectileKind::Pearl {
            return self
                .shot
                .hit
                .is_none()
                .then_some((self.shot.uuid, center, None));
        }
        let ticket = self.ticket?;
        (owner == ticket.owner).then_some((self.shot.uuid, ticket.center, Some(ticket.tick)))
    }
}

// Folia checks all region sections touched by the pre-gravity rectangle,
// with one extra chunk on every side, even if the ray would hit locally.
pub(super) fn owns_sweep(
    pose: EntityPose,
    owns_area: impl FnOnce(ChunkPos, ChunkPos) -> bool,
) -> bool {
    let start = pose.chunk();
    let end = ChunkPos::new(
        (pose.pos[0] + pose.motion[0]).floor() as i32 >> 4,
        (pose.pos[2] + pose.motion[2]).floor() as i32 >> 4,
    );
    owns_area(
        ChunkPos::new(start.x.min(end.x) - 1, start.z.min(end.z) - 1),
        ChunkPos::new(start.x.max(end.x) + 1, start.z.max(end.z) + 1),
    )
}

// Only an unavailable destination crossing counts against the load budget.
pub(super) fn local_miss(
    pose: EntityPose,
    destination: [f64; 3],
    loaded: impl FnOnce(ChunkPos) -> bool,
) -> bool {
    let to = ChunkPos::new(
        destination[0].floor() as i32 >> 4,
        destination[2].floor() as i32 >> 4,
    );
    pose.chunk() != to && !loaded(to)
}

#[test]
fn projectile_chunk_limits_charge_only_excess_attempts() {
    let settings = crate::config::Projectiles {
        max_projectile_chunk_loads_per_tick: 0,
        max_projectile_chunk_loads_per_projectile_before_removal: 1,
        ..Default::default()
    };
    let rules = Loading::new(&settings);
    let (mut first, mut second) = (0, 0);
    for pass in 1..=2 {
        let mut requests = 0;
        assert!(!rules.discard(&mut requests, &mut first));
        assert_eq!(rules.discard(&mut requests, &mut second), pass == 2);
        assert_eq!((requests, first, second), (1, 0, pass));
    }
}

#[test]
fn projectile_tickets_match_entity_id_login_and_pinned_diagonal() -> io::Result<()> {
    let rules = Loading::new(&crate::config::Projectiles {
        load_chunks: vec!["egg".into(), "minecraft:ender_pearl".into()],
        ..Default::default()
    });
    let shot = Thrown::launch(
        2,
        1,
        crate::player_data::Item::new("blue_egg", 1)?,
        EntityPose::default(),
        1.62,
        &mut XoroshiroRandomSource::new(19),
    )?;
    let mut flight = Flight::new(shot, [1; 16]);
    let center = flight.shot.pose.chunk();
    flight.shot.ticks = 1;
    rules.renew(&mut flight.ticket, &flight.shot, || false);
    assert!(flight.ticket.is_none());
    rules.renew(&mut flight.ticket, &flight.shot, || true);
    assert!(flight.request(2, center).is_none());
    let id = flight.shot.uuid;
    for (tick, stamp) in [(39, 1), (40, 40)] {
        flight.shot.ticks = tick;
        rules.renew(&mut flight.ticket, &flight.shot, || true);
        assert_eq!(flight.request(1, center), Some((id, center, Some(stamp))));
    }
    flight.shot.pose.pos[2] = -1.;
    for tick in [41, 42] {
        flight.shot.ticks = tick;
        rules.renew(&mut flight.ticket, &flight.shot, || true);
        assert_eq!(
            flight.request(1, center),
            Some((id, ChunkPos::new(0, -1), Some(tick)))
        );
    }
    for kind in [ProjectileKind::Pearl, ProjectileKind::Snowball] {
        flight.shot.kind = kind;
        rules.renew(&mut None, &flight.shot, || panic!("unexpected ticket"));
    }
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn projectile_missing_destination_excludes_loaded_chunks_and_nearer_contacts() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    let mut shot = Thrown::launch(
        2,
        1,
        crate::player_data::Item::new("snowball", 1)?,
        EntityPose::default(),
        1.62,
        &mut XoroshiroRandomSource::new(19),
    )?;
    shot.pose.pos = [8., 65., 15.];
    shot.pose.motion = [0., 0., 1.5];
    let before = shot.pose;
    let loaded = |[_, _, z]: [i32; 3]| (z < 16).then_some(air);
    let mut to = None;
    assert!(!shot.step_checked(&registry, None, loaded, [], |p| to = Some(p)));
    let to = to.unwrap();
    assert!(local_miss(before, to, |_| false));
    assert!(!owns_sweep(before, |_, max| max.z < 2));
    assert!(!local_miss(before, to, |p| p == ChunkPos::new(0, 1)));
    let target = crate::registry::CollisionBox::standing([8., 64., 15.8]);
    let mut local = None;
    assert!(!shot.step_checked(&registry, None, loaded, [(3, target)], |p| local = Some(p)));
    assert!(!local_miss(before, local.unwrap(), |_| false));
    assert_eq!(shot.pose, before);
    assert_eq!(shot.ticks, 0);
    Ok(())
}

#[test]
fn local_contact_does_not_authorize_a_foreign_buffered_sweep() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let air = registry.default_block_state("minecraft:air").unwrap();
    let mut shot = Thrown::launch(
        2,
        1,
        crate::player_data::Item::new("snowball", 1)?,
        EntityPose::default(),
        1.62,
        &mut XoroshiroRandomSource::new(19),
    )?;
    shot.pose.pos = [8., 65., 14.5];
    shot.pose.motion = [0., 0., 2.];
    assert!(shot.kind.buffered_sweep());
    // The nearby victim is in chunk zero. Chunk two belongs to another owner.
    assert!(!owns_sweep(shot.pose, |_, max| max.z < 2));
    assert_eq!(shot.ticks, 0);
    assert!(shot.hit.is_none());

    let victim = crate::registry::CollisionBox::standing([8., 64., 15.4]);
    assert!(shot.step_checked(&registry, None, |_| Some(air), [(3, victim)], |_| {
        panic!("all swept cells are loaded");
    }));
    assert_eq!(shot.hit, Some(crate::thrown::Hit::Entity(3)));
    assert_eq!(shot.pose.chunk(), ChunkPos::new(0, 0));
    Ok(())
}

#[test]
fn buffered_flight_preflight_includes_diagonal_corners_and_stationary_arrows() {
    let mut pose = EntityPose {
        pos: [-0.5, 70., 15.5],
        motion: [1., 0., 1.],
        ..Default::default()
    };
    assert!(!owns_sweep(pose, |min, max| {
        assert_eq!(min, ChunkPos::new(-2, -1));
        assert_eq!(max, ChunkPos::new(1, 2));
        max.z < 2
    }));
    pose.motion = [0.; 3];
    assert!(owns_sweep(pose, |min, max| {
        min == ChunkPos::new(-2, -1) && max == ChunkPos::new(0, 1)
    }));
}
