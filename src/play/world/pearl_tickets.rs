//! One holder per session. Dropping it on disconnect releases even dormant
//! pearls' tickets. Restored flights reacquire their window on shooter login.
use super::*;

// TicketType.ENDER_PEARL and ServerPlayer.registerAndUpdateEnderPearlTicket.
// The level-31 window supplies the same two-chunk radius as addTicketWithRadius.
const TIMEOUT: i64 = 40;
type Uuid = [u8; 16];
// A pearl requests its current center continuously. Configured non-pearls
// submit one renewal per Projectile.tick ticket request, marked by shot age.
pub(super) type TicketRequest = (Uuid, ChunkPos, Option<i32>);

#[derive(Clone, Copy)]
struct Active {
    center: ChunkPos,
    renewed: i64,
    stamp: Option<i32>,
}

struct Lease {
    window: Arc<Window>,
    renewed: i64,
}

#[derive(Default)]
pub(in crate::play) struct PearlTickets {
    polled: Option<i64>,
    active: HashMap<Uuid, Active>,
    held: HashMap<ChunkPos, Lease>,
    cursor: Option<ChunkPos>,
}

impl PearlTickets {
    pub(in crate::play) fn acquired(&self, id: Uuid) -> bool {
        self.active.get(&id).is_some_and(|v| v.stamp.is_none())
    }

    pub(in crate::play) fn refresh(
        &mut self,
        world: &World,
        shooter: Uuid,
        owner: i32,
        tick: i64,
        discard: bool,
    ) -> io::Result<()> {
        if discard || world.staged_copy() || world.live.is_stopped() {
            *self = Self::default();
            return Ok(());
        }
        if self.polled.replace(tick) == Some(tick) {
            return Ok(());
        }
        if let Some(sim) = world.mobs.get() {
            self.renew(world, tick, sim.ticket_centers(shooter, owner))?;
        }
        Ok(())
    }

    fn renew(&mut self, world: &World, tick: i64, shots: Vec<TicketRequest>) -> io::Result<()> {
        // At most one new window per connection tick. Rotate among pending
        // centers so a moving pearl cannot starve others after a relog.
        // A suspended projectile can remain in the world indefinitely.
        // Do not renew a stale request or reacquire its expired window.
        let consumed = |id: &Uuid, stamp: Option<i32>| {
            stamp.is_some() && self.active.get(id).is_some_and(|a| a.stamp == stamp)
        };
        let next = shots
            .iter()
            .filter(|(id, _, stamp)| !consumed(id, *stamp))
            .map(|&(_, p, _)| p)
            .filter(|p| !self.held.contains_key(p))
            .min_by_key(|p| (self.cursor.is_some_and(|last| *p <= last), *p));
        if let Some(center) = next {
            let old = self
                .held
                .values()
                .map(|l| l.window.as_ref())
                .min_by_key(|w| {
                    w.center
                        .x
                        .abs_diff(center.x)
                        .max(w.center.z.abs_diff(center.z))
                });
            let window = world.window(center, old)?;
            self.held.insert(
                center,
                Lease {
                    window,
                    renewed: tick,
                },
            );
            self.cursor = Some(center);
        }

        // Renew on each crossing and each projectile's own 39-tick timer.
        // A vacated center remains valid until its last 40-tick lease expires.
        let mut active = HashMap::with_capacity(shots.len());
        for (id, center, stamp) in shots {
            if consumed(&id, stamp) {
                active.insert(id, self.active[&id]);
                continue;
            }
            let Some(lease) = self.held.get_mut(&center) else {
                continue;
            };
            let renewed = match self.active.get(&id) {
                Some(previous)
                    if stamp.is_none()
                        && previous.center == center
                        && (0..TIMEOUT - 1).contains(&tick.wrapping_sub(previous.renewed)) =>
                {
                    previous.renewed
                }
                _ => {
                    lease.renewed = tick;
                    tick
                }
            };
            active.insert(
                id,
                Active {
                    center,
                    renewed,
                    stamp,
                },
            );
        }
        self.active = active;
        self.held
            .retain(|_, held| (0..TIMEOUT).contains(&tick.wrapping_sub(held.renewed)));
        Ok(())
    }
}

#[test]
fn pearl_tickets_share_windows_renew_crossings_and_expire() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let (world, executor) = World::open(directory.path(), TickRate::default())?;
    let start = ChunkPos::new(2, 2);
    let far = ChunkPos::new(8, 2);
    let (player, _) = world.watch(start)?;
    let mut tickets = PearlTickets::default();
    let a = [1; 16];
    let b = [2; 16];
    tickets.renew(&world, 0, vec![(a, start, None), (b, start, None)])?;
    assert!(Arc::ptr_eq(&player.window, &tickets.held[&start].window));
    drop(player);
    tickets.renew(&world, 1, vec![(a, far, None), (b, start, None)])?;
    assert_eq!(world.loaded_view_chunks(), Some(50));
    assert!(
        tickets.held[&far]
            .window
            .subscribers
            .0
            .lock()
            .unwrap()
            .is_empty()
    );
    tickets.renew(&world, 39, vec![(a, far, None), (b, start, None)])?;
    tickets.renew(&world, 40, Vec::new())?;
    assert_eq!(tickets.held.len(), 2);
    tickets.renew(&world, 41, Vec::new())?;
    assert_eq!(world.loaded_view_chunks(), Some(25));
    assert_eq!(tickets.held[&start].renewed, 39);
    tickets.renew(&world, 79, Vec::new())?;
    assert_eq!(world.loaded_view_chunks(), Some(0));

    // A relog with multiple saved centers cannot synchronously load them all.
    let pending = vec![(a, start, None), (b, far, None)];
    tickets.renew(&world, 80, pending.clone())?;
    assert_eq!(tickets.held.len(), 1);
    tickets.renew(&world, 81, pending)?;
    assert_eq!(tickets.held.len(), 2);
    tickets.refresh(&world, [0; 16], 0, 81, true)?;
    assert_eq!(world.loaded_view_chunks(), Some(0));
    let shot = vec![(a, far, Some(1))];
    tickets.renew(&world, 82, shot.clone())?;
    assert!(!tickets.acquired(a));
    tickets.renew(&world, 121, shot.clone())?;
    assert_eq!(tickets.held[&far].renewed, 82);
    tickets.renew(&world, 122, shot.clone())?;
    tickets.renew(&world, 123, shot)?;
    assert!(tickets.held.is_empty());
    tickets.renew(&world, 124, vec![(a, far, Some(40))])?;
    assert_eq!(tickets.held[&far].renewed, 124);
    drop(tickets);
    assert_eq!(world.loaded_view_chunks(), Some(0));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn pearl_tickets_resume_by_uuid_and_land_beyond_the_player_view() -> io::Result<()> {
    use crate::auxiliary::EntityPose;
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;
    use crate::thrown::Thrown;
    use crate::tick::Action;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::new(80.).unwrap())?;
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
    let profile = Profile {
        name: "Alex".into(),
        id: [9; 16],
        properties: Vec::new(),
    };
    let (view, _) = world.watch(CENTER)?;
    let slot = roster.reserve(&world, &profile)?.unwrap();
    let stage = |slot: &roster::Slot| {
        slot.stage(
            Default::default(),
            Default::default(),
            GameMode::Survival,
            Default::default(),
        );
    };
    stage(&slot);
    let limit = Instant::now() + Duration::from_secs(10);
    while !roster.entities().shot_owners().contains_key(&profile.id) {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(2));
    }
    let control = world.live.control(CENTER).unwrap();
    control.post(Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());
    let shooter = slot.id;
    let mut shot = Thrown::launch(
        world.allocate_shot()?.unwrap(),
        shooter,
        Item::new("ender_pearl", 1)?,
        EntityPose {
            pos: SPAWN,
            ..Default::default()
        },
        1.62,
        &mut LegacyRandomSource::new(19),
    )?;
    // Isolate the flight from launch spread. This arc crosses three chunk
    // seams before reaching the flat grass at Y=64 on its 57th step.
    shot.pose.motion = [0., 0.9, 1.2];
    let (id, uuid) = (shot.id, shot.uuid);
    let far = ChunkPos::new(2, 5);
    assert!(view.chunk(far).is_none());
    assert!(world.live.ticket_level(far) > ENTITY_TICKING_LEVEL);
    assert!(world.launch_shot(&view, shot, profile.id)?);
    let mut tickets = PearlTickets::default();
    tickets.refresh(&world, profile.id, slot.id, slot.tick(), false)?;
    assert!(Arc::ptr_eq(&view.window, &tickets.held[&CENTER].window));
    drop(slot);
    drop(tickets);

    // Another view still ticks the origin, but an unpublished login is
    // not the owner. An active flight would cross its first seam in 7 ticks.
    control.post(Action::Play).unwrap();
    let slot = roster.reserve(&world, &profile)?.unwrap();
    assert_ne!(shooter, slot.id);
    let start = slot.tick();
    while slot.tick() - start < 15 {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!control.is_frozen());
    let sim = world.mobs.get().unwrap();
    assert_eq!(
        sim.ticket_centers(profile.id, slot.id),
        vec![(uuid, CENTER, None)]
    );

    stage(&slot);
    let mut tickets = PearlTickets::default();
    let impact = loop {
        tickets.refresh(&world, profile.id, slot.id, slot.tick(), false)?;
        if let Ok(impact) = slot.pearls.try_recv() {
            break impact;
        }
        assert!(Instant::now() < limit, "waiting for the distant pearl");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!((impact.projectile, impact.uuid), (id, uuid));
    // The last full sample before clipping the grass is the teleport target.
    let [x, y, z] = impact.destination;
    assert_eq!(x, SPAWN[0]);
    assert!((64.098..64.099).contains(&y) && (91.631..91.632).contains(&z));
    assert_eq!(world.live.ticket_level(far), ENTITY_TICKING_LEVEL);
    assert!(tickets.held.contains_key(&far));
    assert!(view.chunk(far).is_none());
    drop(tickets);
    while world.live.ticket_level(far) == ENTITY_TICKING_LEVEL {
        assert!(Instant::now() < limit, "pearl ticket survived its session");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(world.loaded_view_chunks(), Some(25));
    drop(slot);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
