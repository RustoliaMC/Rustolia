//! Flying hooks use ProjectileUtil's age-dependent collision margin.
//! Only handles into this region's live snapshots may be followed or pulled.
use super::*;
use crate::drops::GroundItem;
use crate::registry::CollisionBox;

enum Caught {
    Player(crate::mobs::Target),
    Mob(Arc<Vec<Mob>>, usize),
    Item(Arc<Vec<GroundItem>>, usize),
}

impl Caught {
    fn id(&self) -> i32 {
        match self {
            Self::Player(target) => target.id,
            Self::Mob(group, i) => group[*i].id,
            Self::Item(group, i) => group[*i].id(),
        }
    }

    fn attachment(&self) -> Point {
        let (mut pos, height) = match self {
            Self::Player(target) => (target.pos, target.body.max[1] - target.body.min[1]),
            Self::Mob(group, i) => (group[*i].pose.pos, group[*i].dimensions()[1]),
            Self::Item(group, i) => (group[*i].pos(), 0.25),
        };
        pos[1] += height * 0.8;
        pos
    }

    fn action(&self, reel: bool) -> FishingAction {
        match self {
            Self::Player(target) if reel => FishingAction::CaughtPlayer(target.id),
            Self::Player(target) => FishingAction::HitPlayer(target.id),
            Self::Item(group, i) => {
                let item = Box::new(group[*i].clone());
                if reel {
                    FishingAction::CaughtItem(item)
                } else {
                    FishingAction::HitItem(item)
                }
            }
            Self::Mob(group, i) => {
                let mob = &group[*i];
                let hit = HitMob {
                    uuid: mob.uuid,
                    kind: mob.kind.id(),
                    pose: mob.pose,
                    health: mob.health,
                };
                if reel {
                    FishingAction::CaughtMob(mob.id, hit)
                } else {
                    FishingAction::HitMob(mob.id, hit)
                }
            }
        }
    }
}

fn inflated(area: CollisionBox, r: f64) -> CollisionBox {
    CollisionBox {
        min: area.min.map(|n| n - r),
        max: area.max.map(|n| n + r),
    }
}

impl Hook {
    fn target(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        mut choose: impl FnMut(i32, CollisionBox) -> bool,
    ) -> Option<Caught> {
        let mut selected = None;
        let center = self.bobber.pose.chunk();
        let local = |cell: ChunkPos| {
            chunks.get(&cell).is_some_and(|c| c.editable && !c.copied) && live.owns(cell)
        };
        for target in sim.players.mob_targets() {
            let [x, _, z] = target.pos;
            if local(ChunkPos::new(
                (x.floor() as i32) >> 4,
                (z.floor() as i32) >> 4,
            )) && sim.players.shot_player(target.id, live).is_some()
                && choose(target.id, target.body)
            {
                selected = Some(Caught::Player(target));
            }
        }
        for group in sim.mob_snapshot(center) {
            if group.first().is_none_or(|m| !local(m.pose.chunk())) {
                continue;
            }
            for (i, mob) in group.iter().enumerate() {
                if mob.health > 0. && choose(mob.id, mob.body(mob.pose.pos)) {
                    selected = Some(Caught::Mob(group.clone(), i));
                }
            }
        }
        for group in ground.hook_items(center) {
            if group.first().is_none_or(|item| !local(item.chunk())) {
                continue;
            }
            for (i, item) in group.iter().enumerate() {
                if !item.is_removed() && choose(item.id(), item.bounds()) {
                    selected = Some(Caught::Item(group.clone(), i));
                }
            }
        }
        selected
    }

    pub(super) fn intercept(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        to: Point,
    ) -> bool {
        let from @ [x, y, z] = self.bobber.pose.pos;
        let body = CollisionBox {
            min: [x - 0.125, y, z - 0.125],
            max: [x + 0.125, y + 0.25, z + 0.125],
        };
        let search = inflated(body.swept(self.bobber.pose.motion), 1.);
        let margin = f64::from(((self.bobber.ticks - 2) as f32 / 20.).clamp(0., 0.3));
        let mut nearest = f64::INFINITY;
        let mut left = true;
        let hit = self.target(sim, chunks, live, ground, |id, bounds| {
            if !search.intersects_entity(&bounds) {
                return false;
            }
            if id == self.bobber.owner && !self.left_owner {
                left = false;
                return false;
            }
            let Some(p) = crate::targeting::clip_entity(from, to, inflated(bounds, margin)) else {
                return false;
            };
            let d = (0..3).map(|i| (p[i] - from[i]).powi(2)).sum::<f64>();
            if d >= nearest {
                return false;
            }
            nearest = d;
            true
        });
        self.left_owner |= left;
        let Some(hit) = hit else { return false };
        // A vetoed entity contact still prevents the block behind it being
        // hit during the same projected step.
        if sim.fishing_events.is_none()
            || self.event(sim, chunks, None, hit.action(false)).is_some()
        {
            if let Caught::Mob(group, index) = &hit
                && group[*index].kind == Kind::Breeze
            {
                sim.deflect_breeze(
                    &group[*index],
                    &mut self.bobber.pose,
                    &mut self.last_deflector,
                    &mut self.bobber.impulse_revision,
                    &mut self.random,
                );
            } else {
                self.bobber.hooked = hit.id();
            }
        }
        true
    }

    pub(super) fn follow(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) {
        if !self.attached_to_entity {
            self.bobber.pose.motion = [0.; 3];
            self.attached_to_entity = true;
            return;
        }
        if let Some(target) =
            self.target(sim, chunks, live, ground, |id, _| id == self.bobber.hooked)
        {
            self.bobber.pose.pos = target.attachment();
            self.cell = Arc::downgrade(&chunks[&self.bobber.pose.chunk()].chunk);
        } else {
            self.bobber.hooked = 0;
            self.attached_to_entity = false;
        }
    }

    pub(super) fn pull(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        player: Point,
        hand: u32,
    ) -> Option<u32> {
        if !sim.combat_settings().allow_fishing_rods_to_pull_entities {
            return None;
        }
        let live = sim.owner.upgrade()?;
        let hit = self.target(sim, chunks, &live, ground, |id, _| id == self.bobber.hooked)?;
        if sim.fishing_events.is_some() {
            self.event(sim, chunks, Some(hand), hit.action(true))?;
        }
        let impulse = std::array::from_fn(|i| (player[i] - self.bobber.pose.pos[i]) * 0.1);
        let id = hit.id();
        let wear = match hit {
            // The local client simulates its own pull on receipt of event 31.
            // FishingHook.pullEntity does not set syncVelocity.
            Caught::Player(_) => {
                sim.players.shot_player(id, &live)?;
                if sim
                    .reload
                    .get(sim.vanilla_fixes.mc100991, |s| s.vanilla_fixes.mc100991)
                {
                    sim.players
                        .reeled_by(&live, id, self.bobber.pose.chunk(), self.player);
                }
                5
            }
            Caught::Item(group, i) => {
                let cell = group[i].chunk();
                drop(group);
                if !ground.pull_item(cell, id, impulse) {
                    return None;
                }
                3
            }
            Caught::Mob(group, i) => {
                let mut mob = group[i].clone();
                drop(group);
                crate::drops::motion::push(&mut mob.pose.motion, impulse);
                sim.publish_impacts(
                    vec![Impact {
                        pos: mob.pose.chunk(),
                        index: i,
                        sequence: mob.damage_sequence,
                        mob,
                    }],
                    Vec::new(),
                );
                5
            }
        };
        self.bobber.pulled.store(id, Ordering::Release);
        Some(wear)
    }
}
