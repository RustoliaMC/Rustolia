//! Entity.interact handles one or more player-held leads; cutting a
//! connection releases each approved link once, for one use of the shears.
use super::*;

type Edits = Vec<(Candidate, Option<Leash>)>;

impl Leash {
    pub(super) fn animal_holder(&self) -> bool {
        self.post.is_none()
            && self
                .holder
                .is_some_and(|id| (FIRST_ID..END_ID).contains(&id))
    }
}

/// A leash endpoint needs no equipment, inventory or brain copy. Resolve
/// callbacks from this snapshot, then compare the holder again on commit.
#[derive(Clone, Copy)]
pub(super) struct Endpoint {
    pub(super) id: i32,
    pub(super) uuid: [u8; 16],
    pub(super) pose: EntityPose,
    pub(super) leash: Option<Leash>,
    pub(super) dimensions: [f64; 2],
    pub(super) can_tie: bool,
    pub(super) can_hold: bool,
    body: crate::registry::CollisionBox,
    boat: bool,
    kind: &'static str,
    health: f32,
}

impl Endpoint {
    pub(super) fn quad(&self) -> bool {
        self.boat || Kind::from_id(self.kind).is_some_and(|kind| kind.equine())
    }

    pub(super) fn slack(&self) -> f64 {
        match self.kind {
            "minecraft:happy_ghast" | "minecraft:ghast" => 10.,
            _ => 6.,
        }
    }

    pub(super) fn snap(&self) -> f64 {
        self.slack() + 6.
    }

    pub(super) fn animal(m: &Mob) -> Self {
        let can_tie = m.kind.supports_lead()
            && (m.sulfur_cube.is_none() || m.filled_sulfur_cube())
            && !(m.kind == Kind::Wolf && m.wolf.anger_end > 0)
            && !(m.kind.nautilus() && (m.nautilus.anger.is_some() || m.brain.prey.is_some()))
            && !(m.mob_passenger().is_some()
                && (matches!(m.kind, Kind::CamelHusk | Kind::ZombieNautilus)
                    || m.kind == Kind::ZombieHorse && !m.horse.tamed));
        Self {
            id: m.id,
            uuid: m.uuid,
            pose: m.pose,
            leash: m.leash,
            dimensions: m.dimensions(),
            can_tie,
            can_hold: can_tie && !m.baby(),
            body: m.body(m.pose.pos),
            boat: false,
            kind: m.kind.id(),
            health: m.health,
        }
    }

    pub(super) fn boat(b: &Boat) -> Self {
        let body = b.body();
        Self {
            id: b.id,
            uuid: b.uuid,
            pose: b.pose,
            leash: b.leash,
            dimensions: [body.max[0] - body.min[0], body.max[1] - body.min[1]],
            can_tie: !b.is_cart(),
            can_hold: !b.is_cart(),
            body,
            boat: true,
            kind: b.kind,
            health: 0.,
        }
    }

    pub(super) fn event(self) -> HitMob {
        HitMob {
            uuid: self.uuid,
            kind: self.kind,
            pose: self.pose,
            health: self.health,
        }
    }

    pub(super) fn target(self) -> Target {
        Target {
            id: self.id,
            pos: self.pose.pos,
            vulnerable: false,
            lures: 0,
            tempt_range: 0.,
            eye: self.body.max[1],
            body: self.body,
        }
    }

    pub(super) fn leash_holder(self) -> Option<i32> {
        self.leash.and_then(|l| l.holder)
    }

    fn in_area(self, origin: Point) -> bool {
        (0..3).all(|i| self.body.max[i] > origin[i] - 16. && self.body.min[i] < origin[i] + 16.)
    }

    fn matches(self, id: i32, uuid: [u8; 16], link: Option<Leash>) -> bool {
        let identity = |l: Leash| (l.holder, l.uuid, l.post);
        id == self.id && uuid == self.uuid && link.map(identity) == self.leash.map(identity)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Candidate {
    pub(super) key: ChunkPos,
    pub(super) index: usize,
    pub(super) mob: Endpoint,
}

pub(in crate::play::world) struct DispensedShear<'a> {
    pub(in crate::play::world) origin: Point,
    pub(in crate::play::world) drops: Vec<GroundItem>,
    // Keep the coat or leash change and its drops in the same checkpoint.
    _checkpoint: std::sync::RwLockReadGuard<'a, ()>,
}

impl Simulation {
    pub(super) fn leash_target(
        &self,
        chunks: &Chunks,
        center: ChunkPos,
        entity: i32,
        eye: Point,
        reach: f64,
    ) -> Option<Candidate> {
        if !(FIRST_ID..END_ID).contains(&entity) || !eye.into_iter().all(f64::is_finite) {
            return None;
        }
        let editable = |key: &ChunkPos| chunks.get(key).is_some_and(|c| self.gameplay_editable(c));
        let state = self.state.lock().unwrap();
        let animal = grid(center).filter(&editable).find_map(|key| {
            let group = state.by_chunk.get(&key)?;
            let (index, mob) = group
                .iter()
                .enumerate()
                .find(|(_, m)| m.id == entity && m.health > 0. && m.kind.supports_lead())?;
            Some(Candidate {
                key,
                index,
                mob: Endpoint::animal(mob),
            })
        });
        drop(state);
        let candidate = animal.or_else(|| {
            let boats = self.boats.lock().unwrap();
            grid(center).filter(editable).find_map(|key| {
                let group = boats.get(&key)?;
                let (index, boat) = group
                    .iter()
                    .enumerate()
                    .find(|(_, b)| b.id == entity && !b.is_cart())?;
                Some(Candidate {
                    key,
                    index,
                    mob: Endpoint::boat(boat),
                })
            })
        })?;
        let bounds = candidate.mob.body;
        let distance_squared = (0..3)
            .map(|i| (eye[i] - eye[i].clamp(bounds.min[i], bounds.max[i])).powi(2))
            .sum::<f64>();
        (game::allowed(candidate.mob.pose.pos) && distance_squared < reach * reach)
            .then_some(candidate)
    }

    pub(super) fn tied_animals(
        &self,
        chunks: &Chunks,
        center: ChunkPos,
        holder: i32,
        at: Point,
    ) -> Vec<Candidate> {
        let mut candidates = Vec::new();
        let editable = |key: &ChunkPos| chunks.get(key).is_some_and(|c| self.gameplay_editable(c));
        {
            let state = self.state.lock().unwrap();
            for key in grid(center).filter(&editable) {
                if let Some(group) = state.by_chunk.get(&key) {
                    for (index, mob) in group.iter().enumerate() {
                        if mob.health > 0. && mob.leash_holder() == Some(holder) {
                            let mob = Endpoint::animal(mob);
                            if mob.in_area(at) {
                                candidates.push(Candidate { key, index, mob });
                            }
                        }
                    }
                }
            }
        }
        let boats = self.boats.lock().unwrap();
        if !boats.is_empty() {
            for key in grid(center).filter(editable) {
                if let Some(group) = boats.get(&key) {
                    for (index, boat) in group.iter().enumerate() {
                        if boat.leash.and_then(|l| l.holder) == Some(holder) {
                            let mob = Endpoint::boat(boat);
                            if mob.in_area(at) {
                                candidates.push(Candidate { key, index, mob });
                            }
                        }
                    }
                }
            }
            candidates.sort_unstable_by_key(|c| c.mob.id);
        }
        candidates
    }
}

impl Simulation {
    /// UUID lookup on reload. A live link additionally checks the session ID.
    /// Resolve a fixed holder snapshot without recursively following chains.
    pub(in crate::play::world::mobs) fn holder_mob<T>(
        &self,
        at: ChunkPos,
        link: Leash,
        read: impl FnOnce(&Mob) -> T,
    ) -> Option<T> {
        let (group, index) = {
            let state = self.state.lock().unwrap();
            grid(at).find_map(|key| {
                let group = state.by_chunk.get(&key)?;
                let index = group.iter().position(|m| {
                    m.uuid == link.uuid
                        && link.holder.is_none_or(|id| id == m.id)
                        && (m.kind.supports_lead() || m.kind == Kind::WanderingTrader)
                })?;
                Some((group.clone(), index))
            })?
        };
        Some(read(&group[index]))
    }

    pub(super) fn holder_endpoint(&self, at: ChunkPos, link: Leash) -> Option<Endpoint> {
        self.holder_mob(at, link, Endpoint::animal)
            .filter(|m| m.health > 0.)
            .or_else(|| {
                let boats = self.boats.lock().unwrap();
                grid(at).find_map(|key| {
                    boats
                        .get(&key)?
                        .iter()
                        .find(|b| {
                            !b.is_cart()
                                && b.uuid == link.uuid
                                && link.holder.is_none_or(|id| id == b.id)
                        })
                        .map(Endpoint::boat)
                })
            })
    }

    pub(in crate::play::world) fn dispense_shears(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        source: [i32; 3],
        at: [i32; 3],
        tool: &Item,
        current: impl Fn() -> bool,
    ) -> io::Result<Option<DispensedShear<'_>>> {
        use crate::play::world::mobs::husbandry::Shearer;

        let Some(owner) = self.owner.upgrade() else {
            return Ok(None);
        };
        let center = ChunkPos::new(at[0] >> 4, at[2] >> 4);
        let min = at.map(f64::from);
        let bounds = crate::registry::CollisionBox {
            min,
            max: min.map(|v| v + 1.),
        };
        let editable = |key| {
            owner.owns(key)
                && ground.writable_entities(key)
                && chunks.get(&key).is_some_and(|c| self.gameplay_editable(c))
        };
        let mut targets = Vec::new();
        {
            let state = self.state.lock().unwrap();
            for key in grid(center).filter(|&key| editable(key)) {
                if let Some(group) = state.by_chunk.get(&key) {
                    for (index, mob) in group.iter().enumerate() {
                        let mob = Endpoint::animal(mob);
                        if mob.health > 0. && bounds.intersects(&mob.body) {
                            targets.push((mob.target(), Some(Candidate { key, index, mob })));
                        }
                    }
                }
            }
        }
        {
            let boats = self.boats.lock().unwrap();
            for key in grid(center).filter(|&key| editable(key)) {
                if let Some(group) = boats.get(&key) {
                    for (index, boat) in group.iter().enumerate() {
                        let mob = Endpoint::boat(boat);
                        if bounds.intersects(&mob.body) {
                            targets.push((mob.target(), Some(Candidate { key, index, mob })));
                        }
                    }
                }
            }
        }
        if let Some(knot) = self.known_knot(center, KnotAction::Bind(at)) {
            targets.push((knot.target(), None));
        }
        for (id, _, pose, crouching) in self.players.vibration_players() {
            let [x, y, z] = pose.pos;
            let body = crate::registry::CollisionBox {
                min: [x - 0.3, y, z - 0.3],
                max: [x + 0.3, y + if crouching { 1.5 } else { 1.8 }, z + 0.3],
            };
            if bounds.intersects(&body) {
                targets.push((
                    Target {
                        id,
                        pos: pose.pos,
                        vulnerable: false,
                        lures: 0,
                        tempt_range: 0.,
                        eye: body.max[1],
                        body,
                    },
                    None,
                ));
            }
        }
        targets.sort_unstable_by_key(|(target, _)| target.id);

        for (target, candidate) in targets {
            if !current() {
                break;
            }
            let own = candidate.filter(|c| c.mob.leash_holder().is_some());
            let links: Edits = own
                .into_iter()
                .chain(self.tied_animals(chunks, center, target.id, self::center(&target)))
                .filter(|c| editable(c.key))
                .map(|c| (c, None))
                .collect();
            if !links.is_empty() {
                let mut drops = Vec::new();
                for (c, _) in &links {
                    drops.extend(lead_drop(chunks, ground, &c.mob)?);
                }
                let checkpoint = self.rewards.read().unwrap();
                if self.commit_links(links) {
                    self.lead_sound(
                        "minecraft:item.shears.snip",
                        target.pos.map(|v| v.floor() + 0.5),
                        7,
                    );
                    return Ok(Some(DispensedShear {
                        origin: target.pos,
                        drops,
                        _checkpoint: checkpoint,
                    }));
                }
                continue;
            }
            let Some(c) = candidate.filter(|c| !c.mob.boat) else {
                continue;
            };
            let group = self.state.lock().unwrap().by_chunk.get(&c.key).cloned();
            let Some(group) = group else { continue };
            let Some(mut mob) = group
                .get(c.index)
                .filter(|mob| {
                    mob.id == c.mob.id && mob.uuid == c.mob.uuid && Self::ready_to_shear(mob)
                })
                .cloned()
            else {
                continue;
            };
            let current = || {
                current()
                    && self
                        .state
                        .lock()
                        .unwrap()
                        .by_chunk
                        .get(&c.key)
                        .is_some_and(|live| Arc::ptr_eq(live, &group))
            };
            let checkpoint = self.rewards.read().unwrap();
            if let Some(drops) = self.shear(
                chunks,
                ground,
                &mut mob,
                Shearer::Dispenser(source, &current),
                tool.clone(),
            )? {
                let mut state = self.state.lock().unwrap();
                Arc::make_mut(state.by_chunk.get_mut(&c.key).unwrap())[c.index] = mob;
                return Ok(Some(DispensedShear {
                    origin: at.map(|v| f64::from(v) + 0.5),
                    drops,
                    _checkpoint: checkpoint,
                }));
            }
        }
        Ok(None)
    }

    pub(super) fn gather_leads(
        &self,
        chunks: &Chunks,
        player: i32,
        offhand: bool,
        mob: &Endpoint,
    ) -> Edits {
        let destination = Leash::new(mob.uuid, Some(mob.id));
        let holder = mob.target();
        self.tied_animals(chunks, mob.pose.chunk(), player, center(&holder))
            .into_iter()
            .filter(|c| {
                c.mob.id != mob.id && c.mob.can_tie && distance(&c.mob, &holder) <= c.mob.snap()
            })
            .filter_map(|c| {
                self.lead_event(
                    chunks,
                    &c.mob,
                    Change::Transfer {
                        player,
                        offhand,
                        destination,
                    },
                    false,
                )?;
                Some((c, Some(destination)))
            })
            .collect()
    }

    pub(super) fn cut_links(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        player: i32,
        offhand: bool,
        clicked: Candidate,
    ) -> io::Result<(Edits, Vec<GroundItem>)> {
        let nearby = self.tied_animals(
            chunks,
            clicked.key,
            clicked.mob.id,
            center(&clicked.mob.target()),
        );
        let mut drops = Vec::new();
        let mut edits = Vec::new();
        for c in clicked
            .mob
            .leash_holder()
            .is_some()
            .then_some(clicked)
            .into_iter()
            .chain(nearby)
        {
            let Some(drop) = self.lead_event(
                chunks,
                &c.mob,
                Change::Hand {
                    player,
                    offhand,
                    attach: false,
                },
                true,
            ) else {
                continue;
            };
            if drop {
                drops.extend(lead_drop(chunks, ground, &c.mob)?);
            }
            edits.push((c, None));
        }
        Ok((edits, drops))
    }

    fn held_lead_releases(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        holder: (i32, [u8; 16]),
        at: Point,
        offhand: bool,
    ) -> io::Result<Vec<(Candidate, Vec<GroundItem>)>> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(Vec::new());
        };
        let (player, uuid) = holder;
        let center = ChunkPos::new((at[0].floor() as i32) >> 4, (at[2].floor() as i32) >> 4);
        let mut releases = Vec::new();
        for candidate in self.tied_animals(chunks, center, player, at) {
            if !owner.owns(candidate.key)
                || !ground.writable_entities(candidate.key)
                || !candidate
                    .mob
                    .leash
                    .is_some_and(|link| link.uuid == uuid && link.post.is_none())
            {
                continue;
            }
            let change = Change::Hand {
                player,
                offhand,
                attach: false,
            };
            if let Some(drop) = self.lead_event(chunks, &candidate.mob, change, true) {
                let drops = if drop {
                    lead_drop(chunks, ground, &candidate.mob)?
                } else {
                    Vec::new()
                };
                releases.push((candidate, drops));
            }
        }
        Ok(releases)
    }

    fn commit_held_lead_releases(
        &self,
        releases: Vec<(Candidate, Vec<GroundItem>)>,
    ) -> (bool, Vec<GroundItem>) {
        let mut changed = false;
        let mut drops = Vec::new();
        for (candidate, rewards) in releases {
            if self.commit_links(vec![(candidate, None)]) {
                changed = true;
                drops.extend(rewards);
            }
        }
        (changed, drops)
    }

    pub(super) fn commit_links(&self, edits: Edits) -> bool {
        // A mixed row of animals and boats is one edit. Never block
        // another region acquiring these two maps in the opposite order.
        let mut state = edits
            .iter()
            .any(|(c, _)| !c.mob.boat)
            .then(|| self.state.lock().unwrap());
        let mut boats = if edits.iter().any(|(c, _)| c.mob.boat) {
            Some(if state.is_some() {
                let Ok(boats) = self.boats.try_lock() else {
                    return false;
                };
                boats
            } else {
                self.boats.lock().unwrap()
            })
        } else {
            None
        };
        if !edits.iter().all(|(c, _)| {
            if c.mob.boat {
                boats
                    .as_ref()
                    .and_then(|g| g.get(&c.key))
                    .and_then(|g| g.get(c.index))
                    .is_some_and(|b| !b.is_cart() && c.mob.matches(b.id, b.uuid, b.leash))
            } else {
                state
                    .as_ref()
                    .and_then(|s| s.by_chunk.get(&c.key))
                    .and_then(|g| g.get(c.index))
                    .is_some_and(|m| m.health > 0. && c.mob.matches(m.id, m.uuid, m.leash))
            }
        }) {
            return false;
        }
        for (c, link) in edits {
            if c.mob.boat {
                boats.as_mut().unwrap().get_mut(&c.key).unwrap()[c.index].leash = link;
            } else {
                let group = state.as_mut().unwrap().by_chunk.get_mut(&c.key).unwrap();
                Arc::make_mut(group)[c.index].leash = link;
            }
        }
        true
    }
}

impl World {
    pub(in crate::play) fn release_boost_leads(
        &self,
        view: &View,
        actor: &roster::Slot,
        origin: Point,
        center: Point,
        offhand: bool,
    ) -> io::Result<()> {
        if (self.copied() && !self.in_place_java())
            || self.ground.get().is_none()
            || self.mobs.get().is_none()
        {
            return Ok(());
        }
        let simulation = self.mobs.clone();
        let circuit = self.circuit.clone();
        let holder = (actor.id, actor.profile_id);
        self.ground_call(view, Some(actor), move |ground, chunks, claim| {
            let sim = simulation.get().unwrap();
            let releases = sim.held_lead_releases(chunks, ground, holder, center, offhand)?;
            let checkpoint = sim.rewards.read().unwrap();
            let (mut changed, mut drops) = (false, Vec::new());
            claim.commit(|| {
                (changed, drops) = sim.commit_held_lead_releases(releases);
                Ok(())
            })?;
            if changed {
                ground.publish(drops);
            }
            drop(checkpoint);
            if changed {
                if let Some(power) = circuit.get() {
                    power.game_event(chunks, origin, "minecraft:shear", Some(holder.0));
                }
                sim.lead_sound("minecraft:item.lead.break", origin, 6);
            }
            Ok(())
        })
    }
}

#[test]
fn species_and_first_mob_rider_control_leash_eligibility() -> io::Result<()> {
    for kind in [Kind::Panda, Kind::Zoglin, Kind::Parrot] {
        let mut mob = Mob::new(1, kind, Default::default(), false)?;
        let allowed = kind != Kind::Panda;
        assert_eq!(Endpoint::animal(&mob).can_tie, allowed);
        mob.leash = Some(Leash::new([2; 16], Some(2)));
        let restored = Mob::load(3, &mob.save());
        assert_eq!(restored.is_ok(), allowed, "{kind:?} {restored:?}");
        if allowed {
            assert_eq!(restored?.leash.unwrap().uuid, [2; 16]);
        }
    }
    for kind in [
        Kind::CamelHusk,
        Kind::ZombieHorse,
        Kind::ZombieNautilus,
        Kind::Horse,
    ] {
        let mut mount = Mob::new(1, kind, Default::default(), false)?;
        assert!(Endpoint::animal(&mount).can_tie);
        mount.set_mob_passenger(Some(2));
        assert_eq!(Endpoint::animal(&mount).can_tie, kind == Kind::Horse);
        mount.horse.tamed = true;
        assert_eq!(
            Endpoint::animal(&mount).can_tie,
            matches!(kind, Kind::Horse | Kind::ZombieHorse)
        );
    }
    Ok(())
}

#[test]
fn dispenser_shears_skip_vetoed_entities_cut_leashes_and_retain_tool_on_failure() -> io::Result<()>
{
    use crate::play::world::farming::dispense::tests::{SOURCE, activate, init, world};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let dir = tempfile::tempdir()?;
    let (world, executor, _roster, registry) = world(
        dir.path(),
        PlaySettings {
            shear_entity_events: Some(Arc::new({
                let calls = calls.clone();
                move |event| {
                    assert_eq!(event.dispenser.as_ref().unwrap().0, SOURCE);
                    assert_eq!(event.player, -1);
                    assert_eq!(event.tool.id, "minecraft:shears");
                    (calls.fetch_add(1, Ordering::Relaxed) == 1)
                        .then(|| vec![Item::new("minecraft:emerald", 1).unwrap()])
                }
            })),
            ..Default::default()
        },
    )?;
    let (view, _) = world.watch(CENTER)?;
    let (mobs, ground, flow, power, live) = (
        world.mobs.clone(),
        world.ground.clone(),
        world.liquid.clone(),
        world.circuit.clone(),
        world.live.clone(),
    );
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let run = |chunks: &mut Chunks| {
            activate(
                chunks,
                sim,
                ground.get().unwrap(),
                flow.get().unwrap(),
                power.get().unwrap(),
                &live,
            )
        };
        init(chunks, &registry, Item::new("minecraft:shears", 1)?)?;
        assert_eq!(run(chunks)?.damage(), 0);

        // Its center is outside the target block, but the sheep overlaps it.
        let new_mob = |kind, pos| {
            Mob::new(
                sim.allocate()?,
                kind,
                EntityPose {
                    pos,
                    ..Default::default()
                },
                true,
            )
        };
        let first = new_mob(Kind::Sheep, [40.9, 65., 40.5])?;
        let second = new_mob(Kind::Sheep, [41.6, 65., 40.5])?;
        let first_id = first.id;
        let second_id = second.id;
        {
            let mut state = sim.state.lock().unwrap();
            state.insert(first);
            state.insert(second);
        }
        assert_eq!(run(chunks)?.damage(), 1);
        {
            let mut state = sim.state.lock().unwrap();
            let group = Arc::make_mut(state.by_chunk.get_mut(&CENTER).unwrap());
            assert!(!group.iter().find(|mob| mob.id == first_id).unwrap().sheared);
            assert!(
                group
                    .iter()
                    .find(|mob| mob.id == second_id)
                    .unwrap()
                    .sheared
            );

            let holder = group.iter_mut().find(|mob| mob.id == first_id).unwrap();
            holder.leash = Some(Leash::new([7; 16], Some(42)));
            let mut follower = new_mob(Kind::Cow, [44.5, 65., 40.5])?;
            follower.leash = Some(Leash::new(holder.uuid, Some(first_id)));
            group.push(follower);
        }
        assert_eq!(run(chunks)?.damage(), 2);
        assert!(
            sim.state.lock().unwrap().by_chunk[&CENTER]
                .iter()
                .all(|mob| mob.leash.is_none())
        );
        assert_eq!(run(chunks)?.damage(), 2);
        Ok(())
    })??;
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    let drops = world.drops(CENTER, 0);
    let count = |name| {
        drops
            .items
            .values()
            .filter_map(|drop| drop.item())
            .filter(|item| item.id == name)
            .map(|item| usize::from(item.count))
            .sum::<usize>()
    };
    assert_eq!(count("minecraft:emerald"), 1);
    assert_eq!(count("minecraft:lead"), 2);
    assert_eq!(count("minecraft:shears"), 0);
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn boost_releases_held_mob_and_boat_leads_with_per_link_decisions() -> io::Result<()> {
    use crate::play::world::farming::dispense::tests::world;

    let dir = tempfile::tempdir()?;
    let holder = (42, [7; 16]);
    let (world, executor, _, _) = world(
        dir.path(),
        PlaySettings {
            leash_events: Some(Arc::new(move |event| {
                assert_eq!(
                    (event.player, event.holder, event.hand, event.cause),
                    (42, 42, 1, 1)
                );
                assert!(event.drop_lead);
                match event.mob.kind {
                    "minecraft:cow" => Some(true),
                    "minecraft:oak_boat" => Some(false),
                    "minecraft:sheep" => None,
                    other => panic!("unexpected release for {other}"),
                }
            })),
            ..Default::default()
        },
    )?;
    let (view, _) = world.watch(CENTER)?;
    let (mobs, ground) = (world.mobs.clone(), world.ground.clone());
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let ground = ground.get().unwrap();
        let pose = EntityPose {
            pos: [40., 67., 40.],
            ..Default::default()
        };
        let link = Leash::new(holder.1, Some(holder.0));
        let mut state = sim.state.lock().unwrap();
        for (kind, lead) in [
            (Kind::Cow, link),
            (Kind::Sheep, link),
            (Kind::Pig, Leash::new([8; 16], Some(holder.0))),
        ] {
            let mut mob = Mob::new(sim.allocate()?, kind, pose, false)?;
            mob.leash = Some(lead);
            state.insert(mob);
        }
        drop(state);
        let mut boat = Boat::new(sim.allocate()?, [6; 16], "minecraft:oak_boat", pose);
        boat.leash = Some(link);
        sim.boats
            .lock()
            .unwrap()
            .entry(CENTER)
            .or_default()
            .push(boat);

        let releases = sim.held_lead_releases(chunks, ground, holder, pose.pos, true)?;
        let (changed, drops) = sim.commit_held_lead_releases(releases);
        assert!(changed);
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].item().unwrap().id, "minecraft:lead");
        assert!(sim.boats.lock().unwrap()[&CENTER][0].leash.is_none());
        for mob in sim.state.lock().unwrap().by_chunk[&CENTER].iter() {
            assert_eq!(mob.leash.is_none(), mob.kind == Kind::Cow);
        }
        let releases = sim.held_lead_releases(chunks, ground, holder, pose.pos, true)?;
        let (changed, drops) = sim.commit_held_lead_releases(releases);
        assert!(!changed && drops.is_empty());
        Ok(())
    })??;
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
