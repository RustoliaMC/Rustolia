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

    pub(super) fn commit_links(&self, edits: Edits) -> bool {
        // A mixed row of animals and boats is one edit. Never block
        // another region acquiring these two maps in the opposite order.
        let mut state = self.state.lock().unwrap();
        let mut boats = if edits.iter().any(|(c, _)| c.mob.boat) {
            let Ok(boats) = self.boats.try_lock() else {
                return false;
            };
            Some(boats)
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
                    .by_chunk
                    .get(&c.key)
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
                Arc::make_mut(state.by_chunk.get_mut(&c.key).unwrap())[c.index].leash = link;
            }
        }
        true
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
