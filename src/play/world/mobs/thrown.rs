//! A projectile belongs to its current chunk. Region ticks take immutable
//! groups and publish source and destination together after all impacts.
//! Keeping the final sample for a few ticks lets a viewer see a short throw
//! even if its first poll happens after collision.
use super::*;
use crate::play::world::farming::dripleaf;
use crate::random::XoroshiroRandomSource;
use crate::thrown::{Hit as Contact, Kind as ProjectileKind, Thrown};

// None means a suspended owner. A genuinely ownerless pearl flies with ID zero.
fn pearl_owner(
    shooter: [u8; 16],
    players: &HashMap<[u8; 16], i32>,
    mob: impl FnOnce() -> Option<i32>,
) -> Option<i32> {
    if shooter == [0; 16] {
        Some(0)
    } else {
        players.get(&shooter).copied().or_else(mob)
    }
}

mod ignite;
mod loading;
mod pot;
pub(super) mod wind;
pub(super) use loading::Loading;

#[derive(Clone)]
pub(super) struct Flight {
    pub(super) shot: Thrown,
    pub(super) shooter: [u8; 16],
    pub(super) pending_launch: bool,
    approved_pearl: Option<Contact>,
    arrow_reply: Option<arrows::Waiting>,
    arrow_victims: Vec<CriterionEntity>,
    retired: u8,
    // The player loop owns live boosts. These copies only participate in saves.
    boost_snapshot: bool,
    redirected_contact: Option<i32>,
    // WindCharge.noDeflectTicks resets at construction, including load.
    deflect_at: i32,
    // Projectile.loadedLifetime and the ticket timer reset on entity load.
    denied: i32,
    ticket: Option<loading::Ticket>,
}

impl Flight {
    pub(super) fn detached(&self) -> Self {
        Self {
            ticket: None,
            ..self.clone()
        }
    }

    // A hit sample is retained only for observers. A pearl whose approved
    // contact awaits the player's inbox must retry that unmodified step.
    pub(super) fn can_push(&self, online: impl FnOnce([u8; 16]) -> bool) -> bool {
        !self.boost_snapshot
            && self.shot.hit.is_none()
            && self.approved_pearl.is_none()
            && (self.shot.kind != ProjectileKind::Pearl
                || self.shooter == [0; 16]
                || self.shot.explicit_owner.is_some()
                || online(self.shooter))
    }

    pub(super) fn new(mut shot: Thrown, shooter: [u8; 16]) -> Self {
        let shooter = shot.explicit_owner.unwrap_or(shooter);
        if shot.kind != ProjectileKind::Pearl {
            shot.explicit_owner = None;
        }
        Self {
            deflect_at: if shot.kind == ProjectileKind::WindCharge {
                shot.ticks.saturating_add(5)
            } else {
                0
            },
            shot,
            shooter,
            pending_launch: false,
            approved_pearl: None,
            arrow_reply: None,
            arrow_victims: Vec::new(),
            retired: 0,
            boost_snapshot: false,
            redirected_contact: None,
            denied: 0,
            ticket: None,
        }
    }
}

#[test]
fn wind_charge_preserves_pearl_owners_and_pending_contacts() -> io::Result<()> {
    let shot = Thrown::launch(
        2,
        1,
        crate::player_data::Item::new("ender_pearl", 1)?,
        EntityPose::default(),
        1.62,
        &mut XoroshiroRandomSource::new(19),
    )?;
    let mut flight = Flight::new(shot, [7; 16]);
    assert!(!flight.can_push(|_| false));
    assert!(flight.can_push(|id| id == [7; 16]));
    let before = flight.shot.pose.motion;
    flight.shot.push_from_explosion([0.5, 0., 0.]);
    let after = flight.shot.pose.motion;
    assert_eq!(after, [before[0] + 0.5, before[1], before[2]]);
    assert_eq!(flight.shot.impulse_revision, 1);
    assert_eq!(flight.shot.owner, 1);
    let (restored, shooter) = Thrown::load(3, &flight.shot.save(flight.shooter)?)?;
    assert_eq!(shooter, flight.shooter);
    assert_eq!(restored.pose.motion, after);
    assert_eq!(restored.impulse_revision, 0);
    let contact = Contact::Block([1, 64, 2], 2);
    flight.approved_pearl = Some(contact);
    assert!(!flight.can_push(|_| true));
    flight.shot.hit = flight.approved_pearl.take();
    assert!(!flight.can_push(|_| true));
    Ok(())
}

pub(super) type Shots = HashMap<ChunkPos, Arc<Vec<Flight>>>;

// Runtime ids change on load. Keep the original dragon's UUID, even
// after removal, and never bind an older flight to a respawned dragon.
#[derive(Default)]
struct DragonOwner(std::cell::OnceCell<Option<([u8; 16], i32)>>);

impl DragonOwner {
    fn resolve(&self, sim: &Simulation, shooter: [u8; 16]) -> i32 {
        self.0
            .get_or_init(|| {
                let dragon = sim.dragon.upgrade()?.active_dragon()?;
                Some((dragon.uuid, dragon.id))
            })
            .as_ref()
            .filter(|(uuid, _)| *uuid == shooter)
            .map_or(0, |(_, id)| *id)
    }
}

impl World {
    pub(in crate::play) fn allocate_shot(&self) -> io::Result<Option<i32>> {
        // All living and thrown entities use the same allocator. A stale
        // client attack cannot accidentally pick up a newly launched egg.
        self.mobs.get().map(Simulation::allocate).transpose()
    }

    pub(in crate::play) fn launch_shot(
        &self,
        view: &View,
        mut shot: Thrown,
        shooter: [u8; 16],
    ) -> io::Result<bool> {
        shot.dimension = self.dimension();
        let pos = shot.pose.chunk();
        let firework = matches!(shot.kind, ProjectileKind::Firework { .. });
        if (pos != view.center
            && (!firework
                || pos.x.abs_diff(view.center.x) > 1
                || pos.z.abs_diff(view.center.z) > 1))
            || shot.hit.is_some()
            || shot.ticks != 0
        {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let live = self.live.clone();
        self.call(view.center, move |chunks| {
            if !live.owns(pos) {
                return false;
            }
            let Some(sim) = simulation.get() else {
                return false;
            };
            if !chunks.get(&pos).is_some_and(|c| sim.gameplay_editable(c)) {
                return false;
            }
            let origin = shot.pose.pos;
            let uuid = shot.uuid;
            let mut shots = sim.shots.lock().unwrap();
            Arc::make_mut(shots.entry(pos).or_default()).push(Flight::new(shot, shooter));
            drop(shots);
            if let Some(circuit) = sim.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                power.projectile_event(chunks, sim, origin, uuid, shooter, true, None);
            }
            true
        })
    }

    pub(in crate::play) fn discard_pearls(&self, shooter: [u8; 16]) {
        let Some(sim) = self.mobs.get() else {
            return;
        };
        // Serialize against a tick that could otherwise republish the
        // removed flight from its snapshot, including across a chunk seam.
        let _publication = sim.rewards.write().unwrap();
        sim.portals.discard_pearls(shooter);
        let owned = |f: &Flight| f.shot.kind == ProjectileKind::Pearl && f.shooter == shooter;
        sim.shots.lock().unwrap().retain(|_, group| {
            if group.iter().any(owned) {
                Arc::make_mut(group).retain(|f| !owned(f));
            }
            !group.is_empty()
        });
    }

    pub(in crate::play) fn shot_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<Thrown> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let groups = {
            let shots = sim.shots.lock().unwrap();
            if shots.is_empty() {
                return Vec::new();
            }
            // Level events travel up to 64 blocks independently of
            // tracker distance and the client's delivered terrain.
            shots
                .iter()
                .filter_map(|(&p, group)| {
                    let tracked = view.visible(p);
                    (tracked || p.x.abs_diff(view.center.x).max(p.z.abs_diff(view.center.z)) <= 4)
                        .then(|| (tracked, group.clone()))
                })
                .collect::<Vec<_>>()
        };
        let owners = std::cell::OnceCell::new();
        let pearl_owners = std::cell::OnceCell::new();
        let dragon = DragonOwner::default();
        groups
            .iter()
            .flat_map(|(tracked, g)| {
                g.iter()
                    .filter(move |flight| {
                        !flight.boost_snapshot
                            && (*tracked
                                || (flight.shot.kind.has_level_event()
                                    && flight.shot.hit.is_some()))
                    })
                    .filter_map(|flight| {
                        let mut shot = flight.shot.clone();
                        if flight.arrow_reply.is_some() {
                            // Retain the visible flight while hurtServer resolves.
                            // Never checkpoint the pending contact as a fresh shot.
                            shot.hit = None;
                        }
                        if shot.player_arrow()
                            || (shot.kind == ProjectileKind::BreezeWindCharge
                                && !shot.breeze_owner())
                            || matches!(
                                shot.kind,
                                ProjectileKind::Firework { .. }
                                    | ProjectileKind::WindCharge
                                    | ProjectileKind::LargeFireball {
                                        reflected: true,
                                        ..
                                    }
                            )
                        {
                            shot.owner = owners
                                .get_or_init(|| sim.players.shot_owners())
                                .get(&flight.shooter)
                                .copied()
                                .or_else(|| {
                                    (shot.kind.redirectable()
                                        && (FIRST_ID..END_ID).contains(&shot.owner))
                                    .then_some(shot.owner)
                                })
                                .unwrap_or(0);
                        } else if shot.kind == ProjectileKind::Pearl {
                            // Canvas removes disconnected owners' pearls and
                            // adds them back with the login's current id.
                            shot.owner = pearl_owner(
                                flight.shooter,
                                pearl_owners.get_or_init(|| sim.players.pearl_owners()),
                                || sim.mob_projectile_owner(flight.shooter).map(|(id, _)| id),
                            )?;
                        } else if shot.kind == ProjectileKind::DragonFireball {
                            shot.owner = dragon.resolve(sim, flight.shooter);
                        }
                        Some(shot)
                    })
            })
            .collect()
    }
}

impl Simulation {
    fn strike_dripleaf(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        shot: &Thrown,
        shooter: [u8; 16],
        contact: Contact,
    ) -> io::Result<Option<crate::chunk::BlockState>> {
        let Contact::Block(pos @ [x, y, z], _) = contact else {
            return Ok(None);
        };
        let Some(circuit) = self.circuit.upgrade() else {
            return Ok(None);
        };
        let Some(power) = circuit.get() else {
            return Ok(None);
        };
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(loaded) = chunks
            .get(&key)
            .filter(|c| self.gameplay_editable(c) && c.writing.strong_count() == 0)
        else {
            return Ok(None);
        };
        let old = loaded.chunk.read().unwrap().block(x, y, z).cloned();
        let source = if self.entity_change_block_events.is_some() {
            let Some(hit) = self.projectile_snapshot(chunks, shot, shooter, contact) else {
                return Ok(None);
            };
            Some(crate::play::EntityChangeSource::Projectile(Box::new(hit)))
        } else {
            None
        };
        if dripleaf::press(chunks, ground, self, power, pos, source, true)? {
            Ok(old)
        } else {
            Ok(None)
        }
    }

    pub(in crate::play::world) fn dispense_shot(
        &self,
        pos: [i32; 3],
        face: usize,
        direction: [f64; 3],
        mut item: crate::player_data::Item,
    ) -> io::Result<Option<Thrown>> {
        if direction
            .into_iter()
            .any(|d| !d.is_finite() || d.abs() > 16.)
        {
            return Ok(None);
        }
        item.count = 1;
        let id = self.allocate()?;
        let shot = farming::precipitation::with_level_random(|level| {
            Thrown::dispense(id, pos, face, direction, item, level)
        })?;
        Ok((shot.kind.supports(&shot.item, self.potions.as_deref())
            && self
                .registry
                .id("minecraft:entity_type", shot.kind.id())
                .is_some()
            && self
                .dimension
                .build_range()
                .contains(&(shot.pose.pos[1].floor() as i32)))
        .then_some(shot))
    }

    pub(in crate::play::world) fn publish_dispensed_shot(&self, shot: Thrown) {
        let mut flight = Flight::new(shot, [0; 16]);
        flight.pending_launch = true;
        let mut groups = self.shots.lock().unwrap();
        Arc::make_mut(groups.entry(flight.shot.pose.chunk()).or_default()).push(flight);
    }

    fn try_deflect(&self, shot: &mut Thrown, residents: &[Arc<Vec<Mob>>]) -> io::Result<()> {
        let Some(Contact::Entity(id)) = shot.hit else {
            return Ok(());
        };
        if shot.kind.wind() {
            return Ok(());
        }
        let Some(breeze) = residents
            .iter()
            .flat_map(|g| g.iter())
            .find(|m| m.id == id && m.kind == Kind::Breeze)
        else {
            return Ok(());
        };
        shot.hit = None;
        if self.deflect_breeze(
            breeze,
            &mut shot.pose,
            &mut shot.last_deflector,
            &mut shot.impulse_revision,
            &mut reward_random()?,
        ) && shot.kind.fireball()
        {
            shot.acceleration_power *= 0.5;
        }
        Ok(())
    }

    pub(in crate::play::world) fn tick_shots(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        // Hold across snapshot and publication. In addition to entity
        // checkpoints, a death can retire pearls outside the ticking area.
        let _checkpoint = self.rewards.read().unwrap();
        let mut groups = {
            let mut shots = self.shots.lock().unwrap();
            self.portals.restore_flights(&mut shots, chunks, live);
            chunks.entity_groups(live, &shots)
        };
        let mut next = HashMap::<ChunkPos, Vec<Flight>>::new();
        let mut boosts = HashSet::new();
        for (owner, uuid, rockets) in self.players.active_boosts() {
            for rocket in rockets.iter() {
                if let Some(shot) =
                    rocket.checkpoint(owner, uuid, |key| chunks.ticks_entities(live, key))
                {
                    boosts.insert(shot.uuid);
                    let mut flight = Flight::new(shot, uuid);
                    flight.boost_snapshot = true;
                    next.entry(flight.shot.pose.chunk())
                        .or_default()
                        .push(flight);
                }
            }
        }
        if groups.is_empty() && next.is_empty() {
            return Ok(());
        }
        groups.sort_unstable_by_key(|(pos, _)| *pos);
        let mut terrain = HashMap::new();
        // tick_shots runs once per region tick, across all source chunks.
        let mut requests = 0_i64;
        let projectiles = self.projectiles.read().unwrap().clone();
        let combat = self.combat_settings();
        let fluids = flow.map(|f| f.tables.as_ref());
        let border = self.border.at(self.clock.game_time()).edges(self.border.limit);
        let players = self.players.mob_targets();
        let owners = self.players.shot_owners();
        let pearl_owners = std::cell::OnceCell::new();
        let dragon = DragonOwner::default();
        let redirectable: std::collections::BTreeMap<_, _> = groups
            .iter()
            .filter(|(pos, _)| live.owns(*pos) && self.gameplay_editable(&chunks[pos]))
            .flat_map(|(_, group)| group.iter())
            .filter(|f| f.can_redirect())
            .map(|f| (f.shot.id, f.shot.body()))
            .collect();
        let dragon_runtime = self.dragon.upgrade();
        let mut redirects = HashMap::<i32, wind::Redirect>::new();
        let mut bursts = Vec::new();
        let mut fixture_blasts = Vec::new();
        let mut fireball_blasts = Vec::new();
        let mut projectile_drops = Vec::new();
        let mut departures = Vec::new();
        let drop_item = |chunks: &Chunks, shot: &Thrown| {
            let mut at = shot.pose.pos;
            at[1] += f64::from(0.1f32);
            ground.prepare(chunks, ground::Source::Mob(at), vec![shot.item.clone()])
        };
        for (pos, group) in &groups {
            let pos = *pos;
            debug_assert!(live.owns(pos));
            next.entry(pos).or_default();
            let residents = self.mob_snapshot(pos);
            let mut fixtures = self.stationary_targets(chunks, live, pos);
            let mut refresh_fixtures = false;
            let targets = players
                .iter()
                .filter(|p| {
                    chunks.contains_key(&ChunkPos::new(
                        (p.pos[0].floor() as i32) >> 4,
                        (p.pos[2].floor() as i32) >> 4,
                    ))
                })
                .map(|p| (p.id, p.body))
                .chain(
                    residents
                        .iter()
                        .flat_map(|mobs| mobs.iter())
                        .filter(|m| m.health > 0. && chunks.contains_key(&m.pose.chunk()))
                        .map(|m| (m.id, m.body(m.pose.pos))),
                )
                .collect::<Vec<_>>();
            // Resume a piercing arrow before processing the next flight.
            // Each continuation consumes a distinct ID from a bounded budget.
            let owns_sweep = |pose| loading::owns_sweep(pose, |min, max| live.owns_area(min, max));
            let mut flights = group.iter();
            let mut continuation = None;
            loop {
                let resumed = continuation.take();
                let Some(original) = resumed.as_ref().or_else(|| flights.next()) else {
                    break;
                };
                if original.boost_snapshot {
                    continue;
                }
                let pos = original.shot.pose.chunk();
                let mut redirected;
                let original = if let Some(redirect) = redirects.remove(&original.shot.id) {
                    redirected = original.clone();
                    redirected.redirect(redirect);
                    &redirected
                } else {
                    original
                };
                let mut flight = original.clone();
                let shot = &mut flight.shot;
                if let Some(reply) = &flight.arrow_reply {
                    if let Some((accepted, victim)) = reply.result() {
                        if accepted
                            && shot.player_arrow()
                            && self.players.shot_player(shot.owner, live) == Some(flight.shooter)
                        {
                            self.arrow_kill_criterion(
                                shot,
                                flight.shooter,
                                &mut flight.arrow_victims,
                                victim,
                            );
                        }
                        self.resolve_arrow(shot, accepted);
                        flight.arrow_reply = None;
                        if matches!(shot.kind, ProjectileKind::Arrow(a) if a.drop_on_rejection) {
                            projectile_drops.extend(drop_item(chunks, shot)?);
                        }
                        if shot.continuing_arrow() {
                            continuation = Some(flight);
                            continue;
                        }
                    }
                    next.entry(pos).or_default().push(flight);
                    continue;
                }
                if shot.hit.is_some() {
                    flight.retired += 1;
                    if flight.retired >= 6 {
                        continue;
                    }
                } else if flight.pending_launch {
                    flight.pending_launch = false;
                    if let Some(circuit) = self.circuit.upgrade()
                        && let Some(power) = circuit.get()
                    {
                        power.projectile_event(
                            chunks,
                            self,
                            shot.pose.pos,
                            shot.uuid,
                            flight.shooter,
                            true,
                            None,
                        );
                    }
                } else {
                    if shot.kind.buffered_sweep()
                        && !shot.returning()
                        && !owns_sweep(shot.pose)
                    {
                        next.entry(pos).or_default().push(flight);
                        continue;
                    }
                    shot.owner = if shot.kind == ProjectileKind::DragonFireball {
                        dragon.resolve(self, flight.shooter)
                    } else if shot.kind == ProjectileKind::Pearl {
                        shot.dimension = self.dimension;
                        let Some(owner) = pearl_owner(
                            flight.shooter,
                            pearl_owners.get_or_init(|| self.players.pearl_owners()),
                            || self.mob_projectile_owner(flight.shooter).map(|(id, _)| id),
                        ) else {
                            // Keep the UUID while a player is offline or transferring.
                            shot.owner = 0;
                            next.entry(pos).or_default().push(flight);
                            continue;
                        };
                        shot.explicit_owner = (FIRST_ID..END_ID)
                            .contains(&owner)
                            .then_some(flight.shooter);
                        owner
                    } else if shot.mob_owned() {
                        // Mob ids are stable until restart. The save loader
                        // relinks them by UUID before publishing the flight.
                        shot.owner
                    } else {
                        owners.get(&flight.shooter).copied().unwrap_or_else(|| {
                            if shot.kind.redirectable() && flight.shooter != [0; 16] {
                                self.mob_projectile_owner(flight.shooter)
                                    .map_or(0, |(id, _)| id)
                            } else {
                                0
                            }
                        })
                    };
                    if shot.returning() {
                        use crate::thrown::ReturnOwner;
                        match self.players.return_owner(shot.owner, flight.shooter) {
                            ReturnOwner::DeadOrSpectator => {
                                if matches!(shot.kind, ProjectileKind::Arrow(a) if a.pickup == 1) {
                                    projectile_drops.extend(drop_item(chunks, shot)?);
                                }
                                continue;
                            }
                            ReturnOwner::Eye(eye) => {
                                let started =
                                    matches!(shot.kind, ProjectileKind::Arrow(a) if !a.returning);
                                if !shot.fly_back(eye, owns_sweep) {
                                    next.entry(pos).or_default().push(original.clone());
                                    continue;
                                }
                                let to = shot.pose.chunk();
                                if !live.owns(to)
                                    || !chunks
                                        .get(&to)
                                        .is_some_and(|cell| self.gameplay_editable(cell))
                                {
                                    next.entry(pos).or_default().push(original.clone());
                                    continue;
                                }
                                if started {
                                    self.play_sound(
                                        "minecraft:item.trident.return",
                                        6,
                                        shot.pose.pos,
                                        10.,
                                        1.,
                                    );
                                }
                                next.entry(to).or_default().push(flight);
                                continue;
                            }
                            // Retain a returning trident while its owner's login or
                            // transfer is pending. Never assign it to a different player.
                            ReturnOwner::Unavailable if matches!(shot.kind, ProjectileKind::Arrow(a) if a.returning) =>
                            {
                                next.entry(pos).or_default().push(flight);
                                continue;
                            }
                            ReturnOwner::Unavailable => {
                                if !owns_sweep(shot.pose) {
                                    next.entry(pos).or_default().push(original.clone());
                                    continue;
                                }
                            }
                        }
                    }
                    if let Some(uuid) = shot.attached_to {
                        let target = owners
                            .get(&uuid)
                            .and_then(|id| players.iter().find(|p| p.id == *id))
                            .map(|p| (p.id, p.pos))
                            .or_else(|| {
                                residents
                                    .iter()
                                    .flat_map(|g| g.iter())
                                    .find(|m| m.uuid == uuid && m.health > 0.)
                                    .map(|m| (m.id, m.pose.pos))
                            });
                        if let Some((id, position)) = target {
                            let mut pose = EntityPose {
                                pos: position,
                                grounded: false,
                                ..shot.pose
                            };
                            if live.owns(pose.chunk())
                                && chunks
                                    .get(&pose.chunk())
                                    .is_some_and(|c| self.gameplay_editable(c))
                            {
                                if let Some(motion) = self.players.plugin_player_velocity(id)
                                    && self.players.shot_player(id, live) == Some(uuid)
                                {
                                    pose.motion = motion;
                                    if self
                                        .players
                                        .plugin_player_state(id, 11)
                                        .is_some_and(|flags| flags & 0x80 != 0)
                                        && self
                                            .players
                                            .plugin_player_health(id)
                                            .is_some_and(|hp| hp > 0.)
                                        && let Some(state) = self.players.state(id)
                                        && state.mode != GameMode::Spectator
                                    {
                                        let look = crate::targeting::view_vector(state.location.rotation);
                                        let boost = std::array::from_fn(|axis| {
                                            motion[axis]
                                                + (look[axis] * 0.1
                                                    + (look[axis] * 1.5 - motion[axis]) * 0.5)
                                        });
                                        if self.players.plugin_set_player_velocity(id, boost).is_ok()
                                        {
                                            pose.motion = boost;
                                        }
                                    }
                                }
                                shot.attached_id = id;
                                shot.pose = pose;
                                shot.ticks = shot.ticks.saturating_add(1);
                                self.finish_firework(chunks, live, ground, shot, flight.shooter)?;
                                next.entry(shot.pose.chunk()).or_default().push(flight);
                                continue;
                            }
                        }
                        // Do not follow a stale runtime ID across a transfer.
                        shot.attached_id = 0;
                    }
                    if shot.excessive_flight() {
                        continue;
                    }
                    // AbstractWindCharge checks build height before moving.
                    if shot.kind.wind()
                        && let Some(cell) = chunks.get(&pos)
                    {
                        let ceiling = {
                            let column = cell.chunk.read().unwrap();
                            (column.min_section_y() + column.sections().len() as i32) * 16 - 1
                        };
                        if shot.pose.pos[1].floor() > f64::from(ceiling + 30) {
                            shot.hit = Some(Contact::Fuse);
                            if let Some(burst) =
                                self.wind_burst(chunks, live, ground, shot, flight.shooter)?
                            {
                                bursts.push(burst);
                            }
                            next.entry(pos).or_default().push(flight);
                            continue;
                        }
                    }
                    let continuing = shot.continuing_arrow();
                    let before = shot.pose.pos;
                    let mut read = |[x, y, z]: [i32; 3]| {
                        let pos = ChunkPos::new(x >> 4, z >> 4);
                        let chunk = terrain
                            .entry(pos)
                            .or_insert_with(|| {
                                chunks
                                    .get(&pos)
                                    .filter(|c| self.gameplay_editable(c))
                                    .map(|c| c.chunk.read().unwrap().clone())
                            })
                            .as_ref()?;
                        let lowest = chunk.min_section_y() * 16;
                        if y < lowest || y >= lowest + 16 * chunk.sections().len() as i32 {
                            return self.registry.default_block_state("minecraft:air");
                        }
                        self.registry.block_id(chunk.block(x, y, z)?)
                    };
                    let mut unavailable = None;
                    let mut touches = crate::thrown::PortalTouches::default();
                    if refresh_fixtures {
                        fixtures = self.stationary_targets(chunks, live, pos);
                        refresh_fixtures = false;
                    }
                    let vehicles = self.projectile_vehicles(chunks, live, pos);
                    let crystals = self.projectile_crystals(chunks, live, pos);
                    let same_vehicle = (!shot.left_owner && shot.owner != 0)
                        .then(|| {
                            vehicles.iter().find_map(|vehicle| {
                                let passengers = vehicle.passengers();
                                passengers.contains(&shot.owner).then_some((
                                    vehicle.id,
                                    vehicle.body(),
                                    passengers,
                                ))
                            })
                        })
                        .flatten();
                    let redirect_targets = redirectable.iter().filter_map(|(&id, &body)| {
                        (Some(id) != flight.redirected_contact).then_some((id, body))
                    });
                    let dragons = dragon_runtime
                        .as_ref()
                        .map(|runtime| runtime.local_bodies(live))
                        .unwrap_or_default();
                    let owner = shot.owner;
                    let dragon_parts = dragons
                        .into_iter()
                        .flat_map(|body| body.projectile_parts(owner));
                    if !shot.step_with_border(
                        &self.registry,
                        fluids,
                        &mut read,
                        targets
                            .iter()
                            .chain(&fixtures)
                            .copied()
                            .filter(|(id, _)| {
                                same_vehicle.as_ref().is_none_or(|(_, _, riders)| {
                                    *id == owner || !riders.contains(id)
                                })
                            })
                            .chain(vehicles.iter().filter_map(|vehicle| {
                                (same_vehicle.as_ref().map(|(id, _, _)| *id) != Some(vehicle.id))
                                    .then(|| (vehicle.id, vehicle.body()))
                            }))
                            // Include the shared vehicle in the departure check as
                            // part of the owner's bounds, without making it hittable.
                            .chain(same_vehicle.as_ref().map(|(_, hull, _)| {
                                let bounds = targets.iter().find(|(id, _)| *id == owner).map_or(
                                    *hull,
                                    |(_, body)| crate::registry::CollisionBox {
                                        min: std::array::from_fn(|i| hull.min[i].min(body.min[i])),
                                        max: std::array::from_fn(|i| hull.max[i].max(body.max[i])),
                                    },
                                );
                                (owner, bounds)
                            }))
                            .chain(crystals.iter().map(|c| (c.id, c.bounds())))
                            .chain(redirect_targets)
                            .chain(dragon_parts),
                        |p| unavailable = Some(p),
                        (Some(&mut touches), Some(border)),
                    ) {
                        if shot.unsupported_portal() {
                            continue;
                        }
                        if let Some(dest) = unavailable
                            && loading::local_miss(
                                shot.pose,
                                dest,
                                |p| {
                                    chunks.contains_key(&p)
                                        || live.chunk_state(p).is_some_and(|s| {
                                            s.status != FullChunkStatus::Inaccessible
                                        })
                                },
                            )
                            && (shot.kind.buffered_sweep()
                                || owns_sweep(shot.pose))
                            && projectiles.discard(&mut requests, &mut flight.denied)
                        {
                            continue;
                        }
                        // Even a budgeted move waits for a real loaded cell.
                        // Tick owners never load terrain synchronously.
                        next.entry(pos).or_default().push(flight);
                        continue;
                    }
                    let to = shot.pose.chunk();
                    if matches!(
                        shot.kind,
                        ProjectileKind::Firework { .. }
                            | ProjectileKind::Arrow(_)
                            | ProjectileKind::WindCharge
                            | ProjectileKind::BreezeWindCharge
                    ) && !live.owns(to)
                    {
                        next.entry(pos).or_default().push(original.clone());
                        continue;
                    }
                    projectiles.renew(&mut flight.ticket, shot, || {
                        self.players.shot_player(shot.owner, live) == Some(flight.shooter)
                    });
                    let Some(cell) = chunks.get(&to).filter(|c| self.gameplay_editable(c)) else {
                        continue;
                    };
                    if self.outside_world(shot.pose.pos[1]) {
                        continue;
                    }
                    let rocket = matches!(shot.kind, ProjectileKind::Firework { .. });
                    let deferred_drag = touches
                        .arrow_motion
                        .map(|motion| std::mem::replace(&mut shot.pose.motion, motion));
                    if !rocket
                        && live.owns(to)
                        && flight.approved_pearl.is_none()
                        && let Some(request) =
                            self.shot_portal(shot, flight.shooter, chunks, &touches.portals)
                    {
                        // AbstractArrow handles the portal before it dispatches
                        // a block/entity hit in the very same step.
                        let retry = shot.hit.take().map(|_| {
                            let mut old = Box::new(original.clone());
                            old.shot.portal_cooldown = shot.portal_cooldown;
                            old
                        });
                        departures.push((request, flight, retry));
                        continue;
                    }
                    if let Some(motion) = deferred_drag {
                        shot.pose.motion = motion;
                    }
                    if let Some(Contact::Entity(id)) = shot.hit
                        && redirectable.contains_key(&id)
                    {
                        if self.pre_hit(chunks, shot, flight.shooter, &residents)
                            && let Some(redirect) = self.projectile_redirect(live, flight.shooter)
                        {
                            if let Some(target) =
                                next.values_mut().flatten().find(|f| f.shot.id == id)
                            {
                                target.redirect(redirect);
                            } else {
                                redirects.insert(id, redirect);
                            }
                        }
                        shot.hit = None;
                        flight.redirected_contact = Some(id);
                        next.entry(to).or_default().push(flight);
                        continue;
                    }
                    let vehicle = vehicles
                        .iter()
                        .find(|v| shot.hit == Some(Contact::Entity(v.id)));
                    let crystal = crystals
                        .iter()
                        .find(|c| shot.hit == Some(Contact::Entity(c.id)));
                    if rocket {
                        let block = if let Some(contact @ Contact::Block(at, face)) = shot.hit
                            && let Some(
                                name @ ("minecraft:bell"
                                | "minecraft:target"
                                | dripleaf::BIG
                                | "minecraft:chorus_flower"
                                | crate::chunk::pot::ID),
                            ) = read(at)
                                .and_then(|id| self.registry.block_state(id))
                                .map(|state| state.name.as_str())
                        {
                            let key = ChunkPos::new(at[0] >> 4, at[2] >> 4);
                            if !live.owns(key) || chunks[&key].writing.strong_count() != 0 {
                                next.entry(pos).or_default().push(original.clone());
                                continue;
                            }
                            // The rocket body stops short of the ray's impact point.
                            // Only reactive blocks need the precise contact coordinates.
                            let from = original.shot.pose.pos;
                            let end = std::array::from_fn(|i| from[i] + shot.pose.motion[i]);
                            let point =
                                crate::targeting::clip_path(&self.registry, from, end, &mut read)
                                    .flatten()
                                    .map_or(shot.pose.pos, |hit| hit.location);
                            Some((name, at, face, contact, point))
                        } else {
                            None
                        };
                        // A veto suppresses an entity contact, or just the superclass
                        // block callback. The rocket's own block/fuse checks still run.
                        let approved = shot.hit.is_some()
                            && self.pre_hit_with_vehicle(
                                chunks,
                                shot,
                                flight.shooter,
                                &residents,
                                vehicle,
                            );
                        if approved {
                            self.try_deflect(shot, &residents)?;
                        }
                        self.finish_firework(chunks, live, ground, shot, flight.shooter)?;
                        if approved && let Some((name, at, face, contact, point)) = block {
                            let changed = match name {
                                "minecraft:bell" => {
                                    let player = self
                                        .players
                                        .shot_player(shot.owner, live)
                                        .filter(|uuid| *uuid == flight.shooter)
                                        .map(|uuid| (shot.owner, uuid));
                                    self.ring_bell(
                                        chunks,
                                        at,
                                        face,
                                        Some(point[1] - f64::from(at[1])),
                                        player,
                                    );
                                    false
                                }
                                dripleaf::BIG => self
                                    .strike_dripleaf(chunks, ground, shot, flight.shooter, contact)?
                                    .is_some(),
                                crate::chunk::pot::ID | "minecraft:chorus_flower" => self
                                    .shatter_block(
                                        chunks,
                                        ground,
                                        flow,
                                        shot,
                                        flight.shooter,
                                        contact,
                                    )?
                                    .is_some(),
                                _ => self.target_hit(
                                    chunks,
                                    ground,
                                    shot,
                                    flight.shooter,
                                    contact,
                                    point,
                                )?,
                            };
                            if changed {
                                terrain.clear();
                            }
                        }
                        if let Some(request) =
                            self.shot_portal(shot, flight.shooter, chunks, &touches.portals)
                        {
                            departures.push((request, flight, None));
                        } else {
                            next.entry(to).or_default().push(flight);
                        }
                        continue;
                    }
                    if let ProjectileKind::Arrow(arrow) = &mut shot.kind {
                        if arrow.life >= 1200 {
                            continue;
                        }
                        let at = shot.pose.pos.map(|d| d.floor() as i32);
                        if arrow.fire > 0
                            && (shot.in_water
                                || self.is_raining()
                                    && self.raining_at(
                                        &HashMap::from([(to, cell.chunk.read().unwrap().clone())]),
                                        at,
                                    ))
                        {
                            arrow.fire = 0;
                        }
                        if let Some(block) = read(at).and_then(|id| self.registry.block_state(id)) {
                            match block.name.as_str() {
                                "minecraft:lava" => arrow.fire = arrow.fire.max(300),
                                "minecraft:fire" | "minecraft:soul_fire" => {
                                    arrow.fire = arrow.fire.max(160)
                                }
                                _ => {}
                            }
                        }
                        if !continuing && !arrow.embedded {
                            arrow.fire = (arrow.fire - 1).max(0);
                        }
                        if matches!(shot.hit, Some(Contact::Block(..))) {
                            let key = shot.embedding_chunk();
                            if !live.owns(key)
                                || !chunks.get(&key).is_some_and(|c| self.gameplay_editable(c))
                            {
                                next.entry(pos).or_default().push(original.clone());
                                continue;
                            }
                        }
                    }
                    let previous = flight.approved_pearl.take();
                    if shot.kind == ProjectileKind::Spit && shot.hit.is_none() && shot.in_water {
                        continue;
                    }
                    if shot.hit.is_none() {
                        next.entry(to).or_default().push(flight);
                        continue;
                    }
                    if let Some(contact) = shot.hit {
                        if let Contact::Entity(id) = contact {
                            refresh_fixtures = fixtures.iter().any(|&(target, _)| target == id);
                        }
                        if shot.kind == ProjectileKind::DragonFireball {
                            // DragonFireball.onHit creates the breath cloud on
                            // this owner, bypassing throwable item callbacks.
                            self.try_deflect(shot, &residents)?;
                            if shot.hit.is_some() {
                                self.dragon_splash(chunks, live, shot, flight.shooter)?;
                            }
                            next.entry(to).or_default().push(flight);
                            continue;
                        }
                        let xp_direction = if shot.kind == ProjectileKind::Experience {
                            let Some(direction) = Self::xp_direction(chunks, live, shot)? else {
                                next.entry(pos).or_default().push(original.clone());
                                continue;
                            };
                            Some(direction)
                        } else {
                            None
                        };
                        if let ProjectileKind::SmallFireball { incendiary: true } = shot.kind
                            && let Contact::Block(at, face) = contact
                        {
                            let [x, _, z] = crate::redstone::offset(at, face);
                            let key = ChunkPos::new(x >> 4, z >> 4);
                            if !live.owns(key)
                                || chunks
                                    .get(&key)
                                    .is_some_and(|c| c.writing.strong_count() != 0)
                            {
                                next.entry(pos).or_default().push(original.clone());
                                continue;
                            }
                        }
                        if previous != Some(contact) {
                            let reactive = if let Contact::Block(at, face) = contact
                                && let Some(name) = read(at)
                                    .and_then(|id| self.registry.block_state(id))
                                    .map(|s| s.name.as_str())
                                && (matches!(
                                    name,
                                    "minecraft:bell"
                                        | "minecraft:target"
                                        | "minecraft:tnt"
                                        | dripleaf::BIG
                                        | "minecraft:chorus_flower"
                                        | crate::chunk::pot::ID
                                ) || ignite::can_light(shot, name))
                            {
                                let key = ChunkPos::new(at[0] >> 4, at[2] >> 4);
                                // Defer the whole sample before either event if
                                // the impacted chunk is pinned by another edit.
                                if !live.owns(key) || chunks[&key].writing.strong_count() != 0 {
                                    next.entry(pos).or_default().push(original.clone());
                                    continue;
                                }
                                Some((name, at, face))
                            } else {
                                None
                            };
                            let approved = self.pre_hit_with_vehicle(
                                chunks,
                                shot,
                                flight.shooter,
                                &residents,
                                vehicle,
                            );
                            if approved {
                                self.try_deflect(shot, &residents)?;
                            }
                            if shot.hit.is_some()
                                && (approved || matches!(contact, Contact::Block(..)))
                                && let Some(circuit) = self.circuit.upgrade()
                                && let Some(power) = circuit.get()
                            {
                                let hit = match contact {
                                    Contact::Block(at, _) => Some(at),
                                    _ => None,
                                };
                                power.projectile_event(
                                    chunks,
                                    self,
                                    shot.pose.pos,
                                    shot.uuid,
                                    flight.shooter,
                                    false,
                                    hit,
                                );
                            }
                            if approved && let Some((name, at, face)) = reactive {
                                if name == "minecraft:bell" {
                                    let player = self
                                        .players
                                        .shot_player(shot.owner, live)
                                        .filter(|uuid| *uuid == flight.shooter)
                                        .map(|uuid| (shot.owner, uuid));
                                    let height = shot.pose.pos[1] - f64::from(at[1]);
                                    self.ring_bell(chunks, at, face, Some(height), player);
                                } else if name != "minecraft:target" {
                                    let changed = if name == dripleaf::BIG {
                                        self.strike_dripleaf(
                                            chunks,
                                            ground,
                                            shot,
                                            flight.shooter,
                                            contact,
                                        )?
                                    } else if name == "minecraft:tnt" {
                                        self.ignite_projectile(
                                            chunks,
                                            ground,
                                            flow,
                                            shot,
                                            flight.shooter,
                                            contact,
                                        )?
                                    } else if ignite::can_light(shot, name) {
                                        self.light_projectile(
                                            chunks,
                                            ground,
                                            shot,
                                            flight.shooter,
                                            contact,
                                        )?
                                    } else {
                                        self.shatter_block(
                                            chunks,
                                            ground,
                                            flow,
                                            shot,
                                            flight.shooter,
                                            contact,
                                        )?
                                    };
                                    if let Some(old) = changed {
                                        terrain.clear();
                                        // AbstractArrow captures lastState before super.onHitBlock.
                                        // On removal storing air would pin the arrow in midair.
                                        if matches!(shot.kind, ProjectileKind::Arrow(_)) {
                                            shot.embed(old);
                                            self.resolve_arrow(shot, true);
                                            next.entry(shot.pose.chunk()).or_default().push(flight);
                                            continue;
                                        }
                                    }
                                } else if self.target_hit(
                                    chunks,
                                    ground,
                                    shot,
                                    flight.shooter,
                                    contact,
                                    shot.pose.pos,
                                )? {
                                    terrain.clear();
                                }
                            }
                            if shot.kind == ProjectileKind::Spit {
                                if approved
                                    && let Some(Contact::Entity(id)) = shot.hit
                                    && let Some(llama) =
                                        residents.iter().flat_map(|g| g.iter()).find(|m| {
                                            m.id == shot.owner
                                                && m.uuid == flight.shooter
                                                && m.kind.llama()
                                                && live.owns(m.pose.chunk())
                                        })
                                {
                                    if vehicle.is_some() || crystal.is_some() {
                                        self.hit_projectile_fixture(
                                            chunks,
                                            live,
                                            ground,
                                            shot,
                                            flight.shooter,
                                            1.,
                                            vehicle,
                                            crystal.copied(),
                                            &mut fixture_blasts,
                                        )?;
                                    } else if refresh_fixtures {
                                        self.hit_decoration(
                                            chunks,
                                            live,
                                            ground,
                                            shot,
                                            flight.shooter,
                                            1.,
                                        )?;
                                    } else {
                                        self.spit_hit(chunks, live, ground, shot, llama, id)?;
                                    }
                                }
                                if !shot.in_water
                                    && !matches!(shot.hit, Some(Contact::Block(..) | Contact::Border(..)))
                                {
                                    shot.hit = None;
                                    next.entry(to).or_default().push(flight);
                                }
                                continue;
                            }
                            if matches!(shot.kind, ProjectileKind::Arrow(_)) {
                                flight.arrow_reply = self.finish_arrow(
                                    chunks,
                                    live,
                                    ground,
                                    shot,
                                    flight.shooter,
                                    &mut flight.arrow_victims,
                                    |chunks, shot, damage| {
                                        self.hit_projectile_fixture(
                                            chunks,
                                            live,
                                            ground,
                                            shot,
                                            flight.shooter,
                                            damage,
                                            vehicle,
                                            crystal.copied(),
                                            &mut fixture_blasts,
                                        )
                                    },
                                )?;
                                if matches!(shot.kind, ProjectileKind::Arrow(a) if a.drop_on_rejection)
                                {
                                    projectile_drops.extend(drop_item(chunks, shot)?);
                                }
                                if shot.continuing_arrow() {
                                    continuation = Some(flight);
                                } else {
                                    next.entry(shot.pose.chunk()).or_default().push(flight);
                                }
                                continue;
                            }
                            if shot.hit.is_none() {
                                next.entry(to).or_default().push(flight);
                                continue;
                            }
                        }
                        // Direct damage occurs before wind burst, pearl
                        // teleport and hatching. Decoration impacts still
                        // leave the projectile's normal end-of-flight effect.
                        let fireball = self.fireball_hit(shot, flight.shooter);
                        let direct_damage = match shot.kind {
                            ProjectileKind::SmallFireball { .. } => Some(5.),
                            ProjectileKind::LargeFireball { .. } => Some(6.),
                            ProjectileKind::WitherSkull { .. } => Some(
                                if fireball
                                    .as_ref()
                                    .is_some_and(|hit| hit.shooter_mob.is_some())
                                {
                                    8.
                                } else {
                                    5.
                                },
                            ),
                            ProjectileKind::WindCharge | ProjectileKind::BreezeWindCharge => {
                                Some(1.)
                            }
                            ProjectileKind::Egg
                            | ProjectileKind::Snowball
                            | ProjectileKind::Pearl => Some(0.),
                            _ => None,
                        };
                        if let Some(damage) = direct_damage {
                            if vehicle.is_some() || crystal.is_some() {
                                if previous != Some(contact) {
                                    self.hit_projectile_fixture(
                                        chunks,
                                        live,
                                        ground,
                                        shot,
                                        flight.shooter,
                                        damage,
                                        vehicle,
                                        crystal.copied(),
                                        &mut fixture_blasts,
                                    )?;
                                }
                            } else if refresh_fixtures {
                                self.hit_decoration(
                                    chunks,
                                    live,
                                    ground,
                                    shot,
                                    flight.shooter,
                                    damage,
                                )?;
                            }
                        }
                        if let Some(runtime) = &dragon_runtime
                            && let Some(raw) = direct_damage
                        {
                            let credit = self
                                .players
                                .shot_player(shot.owner, live)
                                .filter(|uuid| *uuid == flight.shooter);
                            let cause = match shot.kind {
                                ProjectileKind::WindCharge | ProjectileKind::BreezeWindCharge => {
                                    "minecraft:wind_charge"
                                }
                                ProjectileKind::SmallFireball { .. }
                                | ProjectileKind::LargeFireball { .. } => "minecraft:fireball",
                                ProjectileKind::WitherSkull { .. } => "minecraft:wither_skull",
                                _ => "minecraft:thrown",
                            };
                            runtime.projectile_hit(
                                &self.registry,
                                live,
                                shot,
                                raw,
                                cause,
                                credit.is_some(),
                                credit,
                            );
                        }
                        if shot.kind.wind() {
                            if let Some(burst) =
                                self.wind_burst(chunks, live, ground, shot, flight.shooter)?
                            {
                                bursts.push(burst);
                            }
                            next.entry(to).or_default().push(flight);
                            continue;
                        }
                        if let Some(hit) = fireball {
                            if hit.power.is_some() || hit.wither.is_some() {
                                fireball_blasts.push(hit.clone());
                            }
                            self.finish_fireball(chunks, live, ground, flow, contact, hit)?;
                            terrain.clear();
                            next.entry(to).or_default().push(flight);
                            continue;
                        }
                        if shot.kind == ProjectileKind::Pearl {
                            // ThrownEnderpearl uses oldPosition(), even for
                            // an entity contact before the end of this step.
                            let impact = roster::PearlImpact {
                                projectile: shot.id,
                                uuid: shot.uuid,
                                destination: before,
                            };
                            if (FIRST_ID..END_ID).contains(&shot.owner) {
                                self.land_mob_pearl(
                                    chunks,
                                    live,
                                    shot.owner,
                                    flight.shooter,
                                    before,
                                );
                            } else if shot.owner != 0
                                && !self.players.land_pearl(shot.owner, flight.shooter, impact)
                            {
                                // Disconnect or full player inbox. Retry the
                                // previous sample without notifying twice
                                // if it leads to the same approved collision.
                                let mut retry = original.clone();
                                retry.approved_pearl = Some(contact);
                                next.entry(pos).or_default().push(retry);
                                continue;
                            }
                        }
                        if shot.kind.is_potion() {
                            let bottle = crate::consumption::drink::Bottle::from_item(&shot.item)
                                .ok_or_else(|| invalid("invalid potion impact"))?;
                            let water = bottle.water();
                            let contents = bottle
                                .raw_effects(self.potions.as_deref())
                                .ok_or_else(|| invalid("unsupported potion impact"))?;
                            let effects = contents.as_slice();
                            // An entity hit centers the cloud on the target's feet,
                            // while a block hit uses the projectile's position.
                            let cloud = if shot.kind == ProjectileKind::Lingering {
                                let pos = match contact {
                                    Contact::Entity(id) => players
                                        .iter()
                                        .find(|p| p.id == id)
                                        .map(|p| p.pos)
                                        .or_else(|| {
                                            residents
                                                .iter()
                                                .flat_map(|g| g.iter())
                                                .find(|m| m.id == id)
                                                .map(|m| m.pose.pos)
                                        })
                                        .or_else(|| self.stand(to, id).map(|s| s.pose.pos))
                                        .or_else(|| self.decoration(id, to).map(|d| d.pose().pos))
                                        .or_else(|| vehicle.map(|v| v.pose.pos))
                                        .or_else(|| crystal.map(|c| c.pose.pos))
                                        .ok_or_else(|| {
                                            invalid("cloud target disappeared from impact snapshot")
                                        })?,
                                    Contact::Block(..) | Contact::Border(..) | Contact::Fuse => shot.pose.pos,
                                };
                                Some(self.cloud_proposal(pos)?)
                            } else {
                                None
                            };
                            let separate = water
                                && matches!(contact, Contact::Block(..))
                                && self.water_bottle_events.is_some();
                            let (allow_water, mut allow_potion, mut create_cloud, mut tuning, mut particle) =
                                self.players.splash(
                                    shot,
                                    if separate { &[] } else { effects },
                                    live,
                                    water,
                                    self.splash_hook(chunks, shot, flight.shooter, separate),
                                    cloud,
                                );
                            // AbstractThrownPotion.affectEntitiesAround gates both
                            // bottles on WaterBottleSplashEvent alone. Cancelling
                            // the separate potion or cloud event cannot veto it.
                            let douse = water && allow_water;
                            if douse
                                && farming::douse_water(
                                    self,
                                    chunks,
                                    live,
                                    ground,
                                    flow,
                                    shot,
                                    flight.shooter,
                                )?
                            {
                                terrain.clear();
                            }
                            if separate {
                                if douse {
                                    self.splash_mobs(chunks, ground, shot, true, &[])?;
                                }
                                // Rebuild both the owner snapshot and live player
                                // candidates, even after a water veto. A second
                                // pass must never enqueue another extinguish.
                                (_, allow_potion, create_cloud, tuning, particle) = self.players.splash(
                                    shot,
                                    effects,
                                    live,
                                    false,
                                    self.splash_hook(chunks, shot, flight.shooter, false),
                                    cloud,
                                );
                            }
                            if create_cloud && let Some(cloud) = cloud {
                                self.start_cloud(live, shot, cloud, tuning, particle)?;
                            }
                            if !allow_water && !allow_potion {
                                // A vetoed impact removes the tracked entity without
                                // leaving a splash event for players outside its range.
                                continue;
                            }
                            self.splash_mobs(
                                chunks,
                                ground,
                                shot,
                                douse && !separate,
                                if allow_potion && shot.kind == ProjectileKind::Splash {
                                    effects
                                } else {
                                    &[]
                                },
                            )?;
                        } else if let Some(direction) = xp_direction {
                            shot.show_effect = self.xp_bottle(
                                chunks,
                                live,
                                ground,
                                shot,
                                flight.shooter,
                                direction,
                            )?;
                        } else if let Contact::Entity(id) = contact {
                            if (FIRST_ID..END_ID).contains(&id) {
                                if shot.kind == ProjectileKind::Snowball {
                                    self.hit_with_snowball(chunks, ground, shot, id)?;
                                } else {
                                    self.hit_with_shot(chunks, shot, id)?;
                                }
                            } else if shot.kind.knocks_back(&combat) {
                                self.players.thrown_impact(id, shot.pose.pos);
                            }
                        }
                        if shot.kind == ProjectileKind::Egg {
                            let seed = i64::from_be_bytes(shot.uuid[..8].try_into().unwrap());
                            self.hatch(
                                chunks,
                                live,
                                shot,
                                flight.shooter,
                                &mut XoroshiroRandomSource::new(seed),
                            )?;
                        }
                    }
                }
                next.entry(shot.pose.chunk()).or_default().push(flight);
            }
        }
        let mut shots = self.shots.lock().unwrap();
        for (request, flight, retry) in departures {
            self.detach_flight(request, flight, retry, &mut next);
        }
        // The previous boost column may have gone dormant or moved to a
        // different owner. Replace its save-only copy in the same publication.
        if !boosts.is_empty() {
            shots.retain(|_, group| {
                let stale = |f: &Flight| f.boost_snapshot && boosts.contains(&f.shot.uuid);
                if group.iter().any(stale) {
                    Arc::make_mut(group).retain(|f| !stale(f));
                }
                !group.is_empty()
            });
        }
        publish_groups(&mut shots, groups.iter().map(|(pos, _)| *pos), next);
        drop(shots);
        if !projectile_drops.is_empty() {
            ground.publish(projectile_drops);
        }
        drop(_checkpoint);
        // A gust can move other projectiles. Publish the new positions before
        // taking the immutable flight snapshot used by the explosion.
        for burst in bursts {
            self.apply_wind(chunks, live, ground, flow, burst)?;
        }
        for (center, blast) in fixture_blasts {
            let result = farming::blast::explode(self, chunks, ground, flow, center, blast);
            if let farming::blast::BlastSource::Crystal {
                entity, attacker, ..
            } = blast
            {
                self.dragon_crystal_destroyed(entity, center, attacker);
            }
            result?;
        }
        for hit in fireball_blasts {
            self.explode_fireball(chunks, ground, flow, hit)?;
        }
        Ok(())
    }
}

#[test]
fn pearl_owner_distinguishes_disconnection_relogin_and_mob() {
    let uuid = [5; 16];
    let mut players = HashMap::new();
    assert_eq!(pearl_owner([0; 16], &players, || unreachable!()), Some(0));
    assert_eq!(pearl_owner(uuid, &players, || None), None);
    assert_eq!(
        pearl_owner(uuid, &players, || Some(FIRST_ID)),
        Some(FIRST_ID)
    );
    for id in [31, 52] {
        players.insert(uuid, id);
        assert_eq!(pearl_owner(uuid, &players, || unreachable!()), Some(id));
    }
}

#[cfg(test)]
pub(super) fn projectile_region(
    check: impl FnOnce(&Simulation, &mut Chunks, &TickWorld, &ground::Ground) -> io::Result<()>
    + Send
    + 'static,
) -> io::Result<()> {
    projectile_region_with(PlaySettings::default(), |_| Ok(()), check)
}

#[cfg(test)]
pub(super) fn projectile_region_with(
    settings: PlaySettings,
    configure: impl FnOnce(&World) -> io::Result<()>,
    check: impl FnOnce(&Simulation, &mut Chunks, &TickWorld, &ground::Ground) -> io::Result<()>
    + Send
    + 'static,
) -> io::Result<()> {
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
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    configure(&world)?;
    let world = Arc::new(world);
    world.bind_projectile_gateways();
    let (view, _) = world.watch(CENTER)?;
    for x in [39, 41] {
        world.set_block(&view, [x, 69, 44], BlockState::new("minecraft:stone"))?;
    }
    let simulation = world.mobs.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        check(
            simulation.get().unwrap(),
            chunks,
            &live,
            ground.get().unwrap(),
        )
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn summoned_projectiles_resolve_contacts_in_the_region_tick() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};
    projectile_region(|sim, chunks, live, ground| {
        let mut victims = Vec::new();
        for x in [40., 38., 42.] {
            let cow = sim.spawn(Kind::Cow, [x, 70., 40.5], false)?;
            victims.push((cow.id, cow.health));
            sim.state.lock().unwrap().insert(cow);
        }
        let shooter = sim.spawn(Kind::Cow, [36., 70., 45.], false)?;
        let owner = Tag::IntArray(
            shooter
                .uuid
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(i32::from_be_bytes)
                .collect(),
        );
        let shooter_id = shooter.id;
        sim.state.lock().unwrap().insert(shooter);
        let spawn = |name, pos, motion, fields: Compound| -> io::Result<i32> {
            Ok(sim
                .summon_record(
                    chunks,
                    Some(ground),
                    name,
                    EntityPose {
                        pos,
                        motion,
                        ..Default::default()
                    },
                    fields,
                )?
                .spawned()
                .unwrap())
        };
        let arrow = spawn(
            "minecraft:spectral_arrow",
            [37., 70.5, 40.5],
            [3.5, 0., 0.],
            [("PierceLevel", Tag::Byte(1)), ("Duration", Tag::Int(71))]
                .into_iter()
                .collect(),
        )?;
        let pearl = spawn(
            "minecraft:ender_pearl",
            [39.5, 70.5, 44.5],
            [0., -1., 0.],
            Compound::new(),
        )?;
        let landing = [41.5, 70.5, 44.5];
        spawn(
            "minecraft:ender_pearl",
            landing,
            [0., -1., 0.],
            [("Owner", owner)].into_iter().collect(),
        )?;
        let rocket = spawn(
            "minecraft:firework_rocket",
            [37., 73., 44.5],
            [0.; 3],
            [("Life", Tag::Int(3)), ("LifeTime", Tag::Int(3))]
                .into_iter()
                .collect(),
        )?;
        sim.tick_shots(chunks, live, ground, None)?;
        let shots = sim.shots.lock().unwrap();
        let find = |id| {
            &shots[&CENTER]
                .iter()
                .find(|f| f.shot.id == id)
                .unwrap()
                .shot
        };
        assert_eq!(find(arrow).hit, Some(Contact::Entity(victims[0].0)));
        assert_eq!(find(arrow).ticks, 1);
        assert!(matches!(
            find(pearl).hit,
            Some(Contact::Block([39, 69, 44], _))
        ));
        assert_eq!(find(rocket).hit, Some(Contact::Fuse));
        drop(shots);
        let residents = sim.mob_snapshot(CENTER);
        let mob = |id| {
            residents
                .iter()
                .flat_map(|g| g.iter())
                .find(|m| m.id == id)
                .unwrap()
        };
        assert_eq!(mob(shooter_id).pose.pos, landing);
        for &(id, health) in &victims[..2] {
            assert!(mob(id).health < health);
            assert_eq!(
                mob(id)
                    .effects
                    .get(crate::effects::Kind::Glowing)
                    .unwrap()
                    .current()
                    .duration,
                71
            );
        }
        assert_eq!(mob(victims[2].0).health, victims[2].1);
        Ok(())
    })
}

#[test]
fn ordinary_projectiles_hit_boats_minecarts_and_crystals() -> io::Result<()> {
    use crate::nbt::Compound;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let damage_events = Arc::new(AtomicUsize::new(0));
    let prime_events = Arc::new(AtomicUsize::new(0));
    let damage = damage_events.clone();
    let prime = prime_events.clone();
    let settings = PlaySettings {
        boat_damage_events: Some(Arc::new(move |event| {
            assert!(!event.pre);
            damage.fetch_add(1, Ordering::Relaxed);
            (event.pose.pos[2] != 45.5).then_some(event.damage)
        })),
        crystal_prime_events: Some(Arc::new(move |event| {
            prime.fetch_add(1, Ordering::Relaxed);
            (event.center[2] != 46.5).then_some((0., false))
        })),
        ..PlaySettings::default()
    };
    projectile_region_with(
        settings,
        |_| Ok(()),
        move |sim, chunks, live, ground| {
            let spawn = |name, pos, motion| -> io::Result<i32> {
                Ok(sim
                    .summon_record(
                        chunks,
                        Some(ground),
                        name,
                        EntityPose {
                            pos,
                            motion,
                            ..Default::default()
                        },
                        Compound::new(),
                    )?
                    .spawned()
                    .unwrap())
            };
            let boat = spawn("minecraft:oak_boat", [40.5, 70., 36.5], [0.; 3])?;
            let cart = spawn("minecraft:minecart", [40.5, 70., 39.5], [0.; 3])?;
            let crystal = spawn("minecraft:end_crystal", [40.5, 70., 42.5], [0.; 3])?;
            let vetoed_boat = spawn("minecraft:oak_boat", [40.5, 70., 45.5], [0.; 3])?;
            let vetoed_crystal = spawn("minecraft:end_crystal", [40.5, 70., 46.5], [0.; 3])?;
            let a = spawn("minecraft:arrow", [38.5, 70.25, 36.5], [1.5, 0., 0.])?;
            let b = spawn("minecraft:arrow", [38.5, 70.25, 39.5], [1.7, 0., 0.])?;
            let c = spawn("minecraft:arrow", [38.5, 70.25, 42.5], [1.5, 0., 0.])?;
            let d = spawn("minecraft:arrow", [38.5, 70.25, 45.1], [1.5, 0., 0.])?;
            let e = spawn("minecraft:snowball", [38.5, 70.25, 46.8], [1.5, 0., 0.])?;
            sim.tick_shots(chunks, live, ground, None)?;

            let boats = sim.boats.lock().unwrap();
            let damage = |id| {
                boats[&CENTER]
                    .iter()
                    .find(|boat| boat.id == id)
                    .unwrap()
                    .damage
            };
            assert!(damage(boat) > 0.);
            assert!(damage(cart) > 0.);
            assert_eq!(damage(vetoed_boat), 0.);
            drop(boats);
            let crystals = sim.all_crystals();
            assert!(!crystals.iter().any(|c| c.id == crystal));
            assert!(crystals.iter().any(|c| c.id == vetoed_crystal));
            let shots = sim.shots.lock().unwrap();
            let shot = |id| {
                &shots[&CENTER]
                    .iter()
                    .find(|flight| flight.shot.id == id)
                    .unwrap()
                    .shot
            };
            assert_eq!(shot(a).hit, Some(Contact::Entity(boat)));
            assert_eq!(shot(b).hit, Some(Contact::Entity(cart)));
            assert_eq!(shot(c).hit, Some(Contact::Entity(crystal)));
            assert!(shot(d).pose.motion[0] < 0.);
            assert_eq!(shot(e).hit, Some(Contact::Entity(vetoed_crystal)));
            assert_eq!(damage_events.load(Ordering::Relaxed), 3);
            assert_eq!(prime_events.load(Ordering::Relaxed), 2);
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn border_arrows_reverse_and_pearls_land_at_the_previous_position() -> io::Result<()> {
    use crate::nbt::{Compound, Tag};

    projectile_region(|sim, chunks, live, ground| {
        sim.border.edit(sim.clock.game_time(), |border| {
            border.center_x = 38.;
            border.center_z = 42.;
            border.size = 10.;
            border.lerp_target = 10.;
            border.lerp_time = 0;
        });
        let shooter = sim.spawn(Kind::Cow, [37., 70., 42.], false)?;
        let shooter_id = shooter.id;
        let owner = Tag::IntArray(
            shooter.uuid.as_chunks::<4>().0.iter().copied().map(i32::from_be_bytes).collect(),
        );
        sim.state.lock().unwrap().insert(shooter);
        let bystander = sim.spawn(Kind::Cow, [44., 70., 40.], false)?;
        sim.state.lock().unwrap().insert(bystander);
        let spawn = |kind, pos, speed, fields: Compound| -> io::Result<i32> {
            Ok(sim
                .summon_record(
                    chunks,
                    Some(ground),
                    kind,
                    EntityPose {
                        pos,
                        motion: [speed, 0., 0.],
                        ..Default::default()
                    },
                    fields,
                )?
                .spawned()
                .unwrap())
        };
        let arrow = spawn("minecraft:arrow", [42., 70.5, 40.], 2., Compound::new())?;
        let blocked = spawn("minecraft:arrow", [38., 69.5, 44.5], 6., Compound::new())?;
        let landing = [42., 70.5, 42.];
        let pearl = spawn(
            "minecraft:ender_pearl",
            landing,
            2.,
            [("Owner", owner)].into_iter().collect(),
        )?;
        sim.tick_shots(chunks, live, ground, None)?;
        let shots = sim.shots.lock().unwrap();
        let find = |id| {
            &shots[&CENTER].iter().find(|flight| flight.shot.id == id).unwrap().shot
        };
        assert!(matches!(find(blocked).kind, ProjectileKind::Arrow(a) if a.embedded));
        assert_eq!(find(arrow).hit, None);
        assert!(find(arrow).pose.pos[0] < 43. && find(arrow).pose.pos[0] > 42.99);
        assert!((find(arrow).pose.motion[0] - (-0.2 * f64::from(0.99f32))).abs() < 1e-9);
        assert_eq!(find(pearl).hit, Some(Contact::Border([42, 70, 42], 5)));
        drop(shots);
        let residents = sim.mob_snapshot(CENTER);
        let owner = residents
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.id == shooter_id)
            .unwrap();
        assert_eq!(owner.pose.pos, landing);
        Ok(())
    })
}
