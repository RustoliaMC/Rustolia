//! Illager goals only traverse active, local groups. Spells stage new
//! entities and sheep colour changes until every existing mob has ticked.
use super::*;
mod nether;
use crate::mobs::{Strike, Target};
use crate::play::operators::format_uuid;
use crate::random::RandomSource;

type Point = [f64; 3];
type Steering = ([f32; 2], bool, Option<Strike>);
const IDLE: Steering = ([0.; 2], false, None);

fn distance(a: Point, b: Point) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn eye(t: Target) -> Point {
    [t.pos[0], t.eye, t.pos[2]]
}

pub(super) fn target(m: &Mob) -> Target {
    Target {
        id: m.id,
        pos: m.pose.pos,
        eye: m.eyes()[1],
        body: m.body(m.pose.pos),
        vulnerable: true,
        lures: 0,
        tempt_range: 0.,
    }
}

fn select(m: &Mob) -> bool {
    m.ticks <= 1 || m.ticks.wrapping_add(m.id) & 1 == 0
}

pub(super) struct Goals<'a> {
    sim: &'a Simulation,
    live: &'a TickWorld,
    groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
    players: &'a [Target],
    block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    summons: Vec<Mob>,
    rides: Vec<(i32, i32)>,
    red: HashSet<i32>,
    blinded: HashMap<i32, crate::effects::Details>,
    orders: HashMap<i32, [i32; 3]>,
    pub(super) doors: doors::Changes,
}

impl<'a> Goals<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        live: &'a TickWorld,
        groups: &'a [(ChunkPos, Arc<Vec<Mob>>)],
        players: &'a [Target],
        block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Self {
        Self {
            sim,
            live,
            groups,
            players,
            block,
            summons: Vec::new(),
            rides: Vec::new(),
            red: HashSet::new(),
            blinded: HashMap::new(),
            orders: HashMap::new(),
            doors: doors::Changes::default(),
        }
    }

    fn nearby(&self, origin: ChunkPos) -> impl Iterator<Item = &Mob> {
        self.nearby_within(origin, 1)
    }

    fn nearby_within(&self, origin: ChunkPos, radius: i32) -> impl Iterator<Item = &Mob> {
        (-radius..=radius)
            .flat_map(move |dz| {
                (-radius..=radius).map(move |dx| ChunkPos::new(origin.x + dx, origin.z + dz))
            })
            .filter(move |key| {
                self.live
                    .chunk_state(*key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            })
            .filter_map(move |p| self.groups.binary_search_by_key(&p, |(k, _)| *k).ok())
            .flat_map(move |i| self.groups[i].1.iter())
            .filter(|m| m.health > 0.)
    }

    fn visible(&self, mob: &Mob, to: Point) -> bool {
        crate::targeting::clear_path(&self.sim.registry, mob.eyes(), to, |[x, y, z]| {
            (self.block)(x, y, z)
        }) == Some(true)
    }

    // AvoidEntityGoal uses a three-block vertical search margin and
    // continues along its chosen escape path after losing sight.
    fn avoid_creaking(&self, mob: &mut Mob) -> Option<Steering> {
        if !mob.brain.avoiding || mob.brain.path.is_empty() {
            mob.brain.avoid_target = None;
            mob.brain.avoiding = false;
            if !select(mob) {
                return None;
            }
            let creakings = self
                .nearby(mob.pose.chunk())
                .filter(|m| m.kind == Kind::Creaking);
            let threat = targeting::avoid_threat(self.sim, mob, creakings, self.block)?;
            if !mob.start_avoidance(&self.sim.registry, self.block, threat.pose.pos) {
                return None;
            }
        }
        let sprint = distance(mob.pose.pos, mob.brain.avoid_target?) < 49.;
        if let Some(p) = mob.pillager.as_deref_mut() {
            p.pace = if sprint { 1.2 } else { 1. };
            p.charging = 0;
            p.redirect = 0;
        }
        // Vindicator's ground steering also runs melee selection. Suppress
        // attacks while fleeing without discarding the target selector's memory.
        let memory = (
            mob.brain.prey,
            mob.brain.retaliating,
            mob.brain.unseen_ticks,
        );
        mob.brain.pursuing = false;
        let (mut input, jump, _) = mob.steer(&self.sim.registry, self.block, &[], None);
        (
            mob.brain.prey,
            mob.brain.retaliating,
            mob.brain.unseen_ticks,
        ) = memory;
        match mob.kind {
            Kind::Evoker => mob.brain.pursuing = sprint,
            Kind::Vindicator => {
                mob.brain.pursuing = true;
                if sprint {
                    input[1] *= 1.2;
                }
            }
            Kind::Illusioner if !sprint => input[1] /= 1.2,
            _ => {}
        }
        Some((input, jump, None))
    }

    pub(super) fn enemy(
        &self,
        mob: &mut Mob,
        decisions: &targeting::Decisions<'_>,
    ) -> Option<Target> {
        let vex = mob.kind == Kind::Vex;
        let spellcaster = matches!(mob.kind, Kind::Evoker | Kind::Illusioner);
        let witch = mob.kind == Kind::Witch;
        let range = mob.follow_range();
        let current = mob.brain.prey;
        // VindicatorJohnnyAttackGoal is below player, villager and golem
        // selection. It has a zero random interval and must see its prey.
        let johnny = mob.kind == Kind::Vindicator && mob.brain.johnny;
        let find_any = johnny && select(mob);
        let hurt = (mob.hurt_ticks >= 8).then_some(mob.attacker).flatten();
        let copied = mob.brain.vex.owner.and_then(|owner| {
            self.nearby_within(mob.pose.chunk(), 2)
                .find(|m| m.uuid == owner && m.kind == Kind::Evoker)
                .and_then(|m| m.brain.prey)
        });
        let mut random = mob.brain.rng();
        let find_player = mob.brain.witch.as_deref().is_none_or(|w| w.heal_delay == 0)
            && select(mob)
            && random.next_bounded(5) == 0;
        let find_villager = !vex && !witch && select(mob) && random.next_bounded(5) == 0;
        let find_golem = !vex && !witch && select(mob) && random.next_bounded(5) == 0;
        mob.brain.random = random.state().seed;
        if !find_player
            && !find_villager
            && !find_golem
            && !find_any
            && current.is_none()
            && hurt.is_none()
            && copied.is_none()
        {
            return None;
        }
        let teams = self.sim.clock.teams();
        let team = teams.by_member(&format_uuid(mob.uuid));
        let allied = |name: &str| {
            team.is_some_and(|a| teams.by_member(name).is_some_and(|b| std::ptr::eq(a, b)))
        };
        let mut best: Option<(u8, f64, Target, bool)> = None;
        let mut consider = |t: Target, kind: Option<Kind>| {
            let d = distance(mob.pose.pos, t.pos);
            if d > range * range {
                return;
            }
            let rank = if hurt == Some(t.id) {
                0
            } else if current == Some(t.id) && mob.brain.retaliating {
                1
            } else if copied == Some(t.id) {
                2
            } else if current == Some(t.id) && mob.brain.johnny_prey != current {
                3
            } else if kind.is_none() && find_player {
                4
            } else if matches!(kind, Some(Kind::Villager | Kind::WanderingTrader)) && find_villager
            {
                5
            } else if kind == Some(Kind::IronGolem) && find_golem {
                6
            } else if johnny && current == Some(t.id) {
                7
            } else if find_any {
                8
            } else {
                return;
            };
            let d = if rank == 8 {
                distance(mob.eyes(), t.pos)
            } else {
                d
            };
            if best.is_some_and(|(r, n, ..)| r < rank || (r == rank && n <= d)) {
                return;
            }
            let visible = self.visible(mob, eye(t));
            if !visible
                && !(mob.kind == Kind::Pillager
                    && matches!(kind, Some(Kind::Villager | Kind::WanderingTrader)))
                && (!spellcaster || kind.is_none())
                && (matches!(rank, 4..=6 | 8)
                    || (matches!(rank, 1 | 3 | 7)
                        && mob.brain.unseen_ticks
                            >= if spellcaster || rank == 1 { 300 } else { 60 }))
            {
                return;
            }
            best = Some((rank, d, t, visible));
        };
        for &p in self.players {
            if !p.vulnerable || distance(p.pos, mob.pose.pos) > range * range {
                continue;
            }
            let [x, y, z] = p.pos.map(|n| n.floor() as i32);
            if (self.block)(x, y, z).is_none()
                || !self.live.owns(ChunkPos::new(x >> 4, z >> 4))
                || (team.is_some()
                    && self
                        .sim
                        .players
                        .mob_target_name(p.id)
                        .is_none_or(|n| allied(&n)))
            {
                continue;
            }
            consider(p, None);
        }
        let radius = (range / 16.).ceil() as i32;
        let origin = mob.pose.chunk();
        // Johnny can attack arbitrary kinds. Other goals need only their
        // previous IDs, villagers, traders and golems.
        let all = find_any.then(|| self.nearby_within(origin, radius));
        let targets = (!find_any).then(|| {
            decisions.candidates(
                origin,
                radius,
                [hurt, copied, current],
                find_villager,
                find_golem,
            )
        });
        for m in all
            .into_iter()
            .flatten()
            .chain(targets.into_iter().flatten())
        {
            if mob.kind == Kind::Ravager && m.kind == Kind::Villager && m.baby() {
                continue;
            }
            if m.id == mob.id || m.invulnerable || (team.is_some() && allied(&format_uuid(m.uuid)))
            {
                continue;
            }
            if (m.kind.raider() || m.kind == Kind::Vex)
                && (!johnny || hurt == Some(m.id) || copied == Some(m.id))
            {
                continue;
            }
            if johnny {
                // AbstractIllager.considersEntityAsAlly checks the
                // ILLAGER_FRIENDS tag only when neither is on a team.
                if team.is_none()
                    && matches!(
                        m.kind,
                        Kind::Vindicator | Kind::Evoker | Kind::Illusioner | Kind::Pillager
                    )
                    && teams.by_member(&format_uuid(m.uuid)).is_none()
                {
                    continue;
                }
                if current != Some(m.id)
                    && m.effects.get(crate::effects::Kind::Invisibility).is_some()
                {
                    let armor = m.gear.tiers().into_iter().flatten().count();
                    let cover = (armor as f32 / 4.).max(0.1);
                    let visible = (range * 0.7 * f64::from(cover)).max(2.);
                    if distance(mob.pose.pos, m.pose.pos) > visible * visible {
                        continue;
                    }
                }
            }
            consider(target(m), Some(m.kind));
        }
        mob.brain.retaliating = matches!(best, Some((0 | 1, ..)));
        let chosen = best.map(|(_, _, t, _)| t);
        if johnny {
            mob.brain.johnny_prey = best.filter(|b| b.0 >= 7).map(|b| b.2.id);
            if mob.brain.johnny_prey.is_some() && mob.brain.johnny_prey != current {
                mob.brain.no_action_time = 0;
            }
        }
        if current != chosen.map(|t| t.id) {
            mob.brain.unseen_ticks = 0;
            mob.brain.prey = chosen.map(|t| t.id);
            mob.brain.acquisition_reason = match best.map(|b| b.0) {
                Some(0) => Some(crate::mobs::TargetReason::TargetAttackedEntity),
                Some(2) => Some(crate::mobs::TargetReason::OwnerAttackedTarget),
                _ => None,
            };
            if vex {
                mob.brain.vex.charging = false;
            }
            if !mob.brain.avoiding {
                mob.brain.target = None;
                mob.brain.pursuing = false;
                mob.brain.path.clear();
            }
        }
        if mob.kind != Kind::Vindicator {
            mob.brain.unseen_ticks = if best.is_some_and(|(_, _, _, seen)| !seen) {
                mob.brain.unseen_ticks.saturating_add(1)
            } else {
                0
            };
        }
        chosen
    }

    pub(super) fn tick(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        village: &village::Village,
        decisions: &super::targeting::Decisions<'_>,
    ) -> io::Result<Steering> {
        if mob.kind == Kind::Vindicator && self.raid_door(mob, chunks) {
            return Ok(IDLE);
        }
        if mob.brain.raid.is_none() && mob.brain.march.take().is_some_and(|m| m.pace > 0.) {
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        if mob.ravager.as_ref().is_some_and(|r| r.immobile()) {
            mob.brain.attack_delay = (mob.brain.attack_delay - 1).max(0);
            return Ok(IDLE);
        }
        let previous = mob.brain.prey;
        let prey = if mob.kind == Kind::Witch {
            self.witch_target(mob, chunks, decisions)?
        } else {
            self.enemy(mob, decisions)
        };
        let proposed = mob.brain.prey;
        let prey = decisions.opponent(mob, previous, prey);
        if proposed != mob.brain.prey {
            mob.brain.retaliating = false;
        }
        if let Some(witch) = mob.brain.witch.as_deref_mut()
            && witch.friendly != mob.brain.prey
        {
            witch.friendly = None;
        }
        if mob.brain.raid.is_some()
            && let Some(step) = self.raid_step(mob, chunks, village, prey.is_some())
        {
            return Ok(step);
        }
        match mob.kind {
            Kind::Witch => self.witch_attack(mob, chunks, prey),
            Kind::Ravager => {
                let steer = mob.steer(&self.sim.registry, self.block, prey.as_slice(), None);
                if steer.2.is_some()
                    && let Some(r) = mob.ravager.as_mut()
                {
                    r.attack = 10;
                    r.events[0] = r.events[0].wrapping_add(1);
                    self.sim
                        .play_sound("minecraft:entity.ravager.attack", 5, mob.pose.pos, 1., 1.);
                }
                Ok(steer)
            }
            Kind::Vindicator => Ok(self.avoid_creaking(mob).unwrap_or_else(|| {
                mob.steer(&self.sim.registry, self.block, prey.as_slice(), None)
            })),
            Kind::Vex => Ok(self.vex(mob, prey)),
            Kind::Evoker => self.evoker(mob, chunks, prey),
            Kind::Illusioner => self.illusioner(mob, chunks, prey),
            Kind::Pillager => self.pillager(mob, chunks, prey),
            _ => unreachable!(),
        }
    }

    pub(super) fn finish(self, next: &mut HashMap<ChunkPos, Vec<Mob>>) {
        if !self.blinded.is_empty() {
            for mob in next.values_mut().flatten().filter(|mob| mob.health > 0.) {
                if let Some(&details) = self.blinded.get(&mob.id) {
                    let _ = mob.effects.give(crate::effects::Kind::Blindness, details);
                }
            }
        }
        if !self.red.is_empty() {
            for sheep in next
                .values_mut()
                .flatten()
                .filter(|m| m.kind == Kind::Sheep && m.health > 0. && self.red.contains(&m.id))
            {
                sheep.wool_color = 14;
            }
        }
        if !self.orders.is_empty() {
            for mob in next.values_mut().flatten() {
                if let Some(&target) = self.orders.get(&mob.id)
                    && let Some(p) = mob.pillager.as_mut()
                {
                    p.patrolling = true;
                    p.target = Some(target);
                }
            }
        }
        nether::mount_babies(next, self.rides);
        for mob in self.summons {
            next.entry(mob.pose.chunk()).or_default().push(mob);
        }
    }
}

mod doors;
mod illusioner;
mod march;
mod pillager;
mod spells;
mod vex;
mod witch;

#[test]
fn evoker_and_vindicator_flee_visible_creakings_on_a_walkable_path() -> io::Result<()> {
    alerts::with_owner(|sim, live, _, key| {
        let air = sim.registry.default_block_state("minecraft:air");
        let stone = sim.registry.default_block_state("minecraft:stone");
        let groups = [(
            key,
            Arc::new(vec![sim.spawn(Kind::Creaking, [42., 64., 40.], false)?]),
        )];
        for kind in [Kind::Evoker, Kind::Vindicator] {
            for wall in [false, true] {
                let block = |x, y, _| {
                    if y < 64 || wall && x == 41 {
                        stone
                    } else {
                        air
                    }
                };
                let goals = Goals::new(sim, live, &groups, &[], &block);
                let mut mob = sim.spawn(kind, [40., 64., 40.], false)?;
                mob.brain.random = 12345;
                mob.brain.prey = Some(7);
                let step = (0..20).find_map(|_| goals.avoid_creaking(&mut mob));
                assert_eq!(step.is_some(), !wall);
                if !wall {
                    assert_eq!(mob.brain.prey, Some(7));
                    assert!(step.unwrap().2.is_none());
                    let threat = mob.brain.avoid_target.unwrap();
                    assert!(
                        distance(mob.brain.target.unwrap(), threat)
                            > distance(mob.pose.pos, threat)
                    );
                }
            }
        }
        Ok(())
    })
}

#[test]
fn vex_copies_evoker_but_keeps_its_own_attacker() -> io::Result<()> {
    alerts::with_owner(|sim, live, chunks, key| {
        let mut evoker = sim.spawn(Kind::Evoker, [40., 64., 40.], false)?;
        let target = sim.spawn(Kind::Villager, [41., 64., 40.], false)?;
        let attacker = sim.spawn(Kind::Skeleton, [42., 64., 40.], false)?;
        let mut vex = sim.spawn(Kind::Vex, [39., 64., 40.], false)?;
        vex.brain.vex.owner = Some(evoker.uuid);
        evoker.brain.prey = Some(target.id);
        let groups = [(
            key,
            Arc::new(vec![evoker, target.clone(), attacker.clone()]),
        )];
        let terrain = HashMap::from([(key, chunks[&key].chunk.read().unwrap().clone())]);
        let decisions = targeting::Decisions::new(sim, live, &terrain, &[], &groups);
        let air = sim.registry.default_block_state("minecraft:air");
        let block = |_, _, _| air;
        let goals = Goals::new(sim, live, &groups, &[], &block);
        assert_eq!(goals.enemy(&mut vex, &decisions).unwrap().id, target.id);
        assert!(!vex.brain.retaliating);
        vex.attacker = Some(attacker.id);
        for ticks in [9, 0] {
            vex.hurt_ticks = ticks;
            assert_eq!(goals.enemy(&mut vex, &decisions).unwrap().id, attacker.id);
            assert!(vex.brain.retaliating);
        }
        Ok(())
    })
}
