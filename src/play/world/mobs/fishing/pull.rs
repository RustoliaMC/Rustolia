//! Flying hooks use ProjectileUtil's age-dependent collision margin.
//! Only handles into this region's live snapshots may be followed or pulled.
use super::*;
use crate::drops::GroundItem;
use crate::registry::CollisionBox;

enum Caught {
    Player(crate::mobs::Target),
    Entity(i32, HitMob, f64),
    Mob(Arc<Vec<Mob>>, usize),
    Item(Arc<Vec<GroundItem>>, usize),
}

impl Caught {
    fn vehicle(boat: &Boat) -> Self {
        let body = boat.body();
        Self::Entity(
            boat.id,
            HitMob {
                uuid: boat.uuid,
                kind: boat.kind,
                pose: boat.pose,
                health: 0.,
            },
            body.max[1] - body.min[1],
        )
    }

    fn id(&self) -> i32 {
        match self {
            Self::Entity(id, ..) => *id,
            Self::Player(target) => target.id,
            Self::Mob(group, i) => group[*i].id,
            Self::Item(group, i) => group[*i].id(),
        }
    }

    fn attachment(&self) -> Point {
        let (mut pos, height) = match self {
            Self::Entity(_, entity, height) => (entity.pose.pos, *height),
            Self::Player(target) => (target.pos, target.body.max[1] - target.body.min[1]),
            Self::Mob(group, i) => (group[*i].pose.pos, group[*i].dimensions()[1]),
            Self::Item(group, i) => (group[*i].pos(), 0.25),
        };
        pos[1] += height * 0.8;
        pos
    }

    fn action(&self, reel: bool) -> FishingAction {
        match self {
            Self::Entity(id, hit, _) if reel => FishingAction::CaughtMob(*id, hit.clone()),
            Self::Entity(id, hit, _) => FishingAction::HitMob(*id, hit.clone()),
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
            chunks.get(&cell).is_some_and(|c| sim.gameplay_editable(c)) && live.owns(cell)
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
        // Only pickable bodies participate. Display entities have no pickable
        // body and Interaction explicitly rejects projectile hits.
        {
            let boats = sim.boats.lock().unwrap();
            for boat in grid(center).filter_map(|key| boats.get(&key)).flatten() {
                if local(boat.pose.chunk()) && choose(boat.id, boat.body()) {
                    selected = Some(Caught::vehicle(boat));
                }
            }
        }
        for (id, body) in sim.stationary_targets(chunks, live, center) {
            if !choose(id, body) {
                continue;
            }
            let hit = if let Some(stand) = sim.stand(center, id) {
                HitMob {
                    uuid: stand.uuid,
                    kind: armor_stands::ID,
                    pose: stand.pose,
                    health: stand.health,
                }
            } else if let Some(d) = sim.decoration(id, center).and_then(|d| d.target().ok()) {
                HitMob {
                    uuid: d.uuid,
                    kind: d.kind,
                    pose: d.pose,
                    health: 0.,
                }
            } else {
                continue;
            };
            selected = Some(Caught::Entity(id, hit, body.max[1] - body.min[1]));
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
        if let Some((_, false)) = self.event(sim, chunks, ground, None, hit.action(false)) {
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
                self.set_target(hit.id());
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
    ) -> bool {
        if !self.attached_to_entity {
            self.bobber.pose.motion = [0.; 3];
            self.attached_to_entity = true;
            return true;
        }
        if let Some(target) =
            self.target(sim, chunks, live, ground, |id, _| id == self.bobber.hooked)
        {
            self.bobber.pose.pos = target.attachment();
            let key = self.bobber.pose.chunk();
            let Some(loaded) = chunks
                .get(&key)
                .filter(|c| live.owns(key) && sim.gameplay_editable(c))
            else {
                return false;
            };
            self.cell = Arc::downgrade(&loaded.chunk);
        } else {
            self.bobber.hooked = 0;
            self.attached_to_entity = false;
        }
        true
    }

    pub(super) fn has_target(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        target: i32,
    ) -> bool {
        self.target(sim, chunks, live, ground, |id, _| id == target).is_some()
    }

    pub(super) fn pull(
        &mut self,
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
        let Some(hit) = self.target(sim, chunks, &live, ground, |id, _| id == self.bobber.hooked)
        else {
            // The target left this region between the last tick and reel.
            return Some(0);
        };
        if sim.fishing_events.is_some() {
            let action = hit.action(true);
            drop(hit);
            self.event(sim, chunks, ground, Some(hand), action)?;
        }
        if self.bobber.hooked == 0 {
            return Some(0);
        }
        self.pull_target(sim, chunks, &live, ground, player, self.bobber.hooked)
    }

    pub(super) fn pull_target(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        player: Point,
        target: i32,
    ) -> Option<u32> {
        let hit = self.target(sim, chunks, live, ground, |id, _| id == target)?;
        let impulse = std::array::from_fn(|i| (player[i] - self.bobber.pose.pos[i]) * 0.1);
        let id = hit.id();
        let wear = match hit {
            // The local client simulates its own pull on receipt of event 31.
            // FishingHook.pullEntity does not set syncVelocity.
            Caught::Player(_) => {
                sim.players.shot_player(id, live)?;
                if sim
                    .reload
                    .get(sim.vanilla_fixes.mc100991, |s| s.vanilla_fixes.mc100991)
                {
                    sim.players
                        .reeled_by(live, id, self.bobber.pose.chunk(), self.player);
                }
                5
            }
            Caught::Entity(_, target, _) => {
                let key = target.pose.chunk();
                if !live.owns(key) || !chunks.get(&key).is_some_and(|c| sim.gameplay_editable(c)) {
                    return Some(0);
                }
                if target.kind == armor_stands::ID {
                    let mut stands = sim.stands.lock().unwrap();
                    let Some(stand) = stands
                        .get_mut(&key)
                        .into_iter()
                        .flatten()
                        .find(|s| s.id == id && s.uuid == target.uuid)
                    else {
                        return Some(0);
                    };
                    crate::drops::motion::push(&mut stand.pose.motion, impulse);
                } else if Boat::saved_kind(target.kind).is_some() {
                    let mut boats = sim.boats.lock().unwrap();
                    let Some(boat) = boats
                        .get_mut(&key)
                        .into_iter()
                        .flatten()
                        .find(|b| b.id == id && b.uuid == target.uuid)
                    else {
                        return Some(0);
                    };
                    crate::drops::motion::push(&mut boat.pose.motion, impulse);
                }
                // Hanging decorations stay anchored.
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

#[test]
fn fishing_vehicle_attachment_and_owner_separation() {
    for kind in ["minecraft:oak_boat", "minecraft:minecart"] {
        let vehicle = Boat::new(75, [5; 16], kind, EntityPose::default());
        let hit = Caught::vehicle(&vehicle);
        assert_eq!(hit.id(), 75);
        assert_eq!(hit.attachment(), [0., vehicle.body().max[1] * 0.8, 0.]);
        assert!(
            matches!(hit.action(true), FishingAction::CaughtMob(75, target) if target.kind == kind)
        );
    }
    let hook = [0.; 3];
    assert!(active_cast(Some([32., 0., 0.]), hook, true, 32.));
    assert!(!active_cast(Some([32., 0.1, 0.]), hook, true, 32.));
    assert!(!active_cast(Some(hook), hook, false, 32.));
    assert!(!active_cast(None, hook, true, 32.));
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn fishing_intercepts_a_minecart_and_discards_a_disconnected_cast() -> io::Result<()> {
    thrown::projectile_region(|sim, chunks, live, ground| {
        let cart = Boat::new(
            sim.allocate()?,
            [5; 16],
            "minecraft:minecart",
            EntityPose {
                pos: [39., 70., 39.],
                ..Default::default()
            },
        );
        let id = cart.id;
        sim.boats
            .lock()
            .unwrap()
            .entry(CENTER)
            .or_default()
            .push(cart);
        let mut hook = Hook {
            bobber: Bobber {
                id: sim.allocate()?,
                uuid: [9; 16],
                owner: 1,
                pose: EntityPose {
                    pos: [38., 70.25, 39.],
                    motion: [2., 0., 0.],
                    ..Default::default()
                },
                ticks: 4,
                biting: false,
                hooked: 0,
                impulse_revision: 0,
                pulled: Arc::default(),
            },
            player: [8; 16],
            cell: Arc::downgrade(&chunks[&CENTER].chunk),
            random: XoroshiroRandomSource::new(5),
            luck: 0,
            lure: 0,
            bobbing: false,
            left_owner: true,
            last_deflector: None,
            attached_to_entity: false,
            life: 0,
            open_water: true,
            dry: 0,
            fishing: Default::default(),
            angle: 0.,
            nibble: 0,
            retrieved: false,
            retrieving: false,
        };
        assert!(hook.intercept(sim, chunks, live, ground, [40., 70.25, 39.]));
        assert_eq!(hook.bobber.hooked, id);
        assert!(hook.follow(sim, chunks, live, ground));
        assert!(hook.follow(sim, chunks, live, ground));
        assert_eq!(hook.bobber.pose.pos[0], 39.);
        sim.hooks.lock().unwrap().insert(1, CENTER, hook);
        sim.tick_hooks(chunks, live, ground)?;
        assert!(sim.hooks.lock().unwrap().get(&1).is_none());
        Ok(())
    })
}
