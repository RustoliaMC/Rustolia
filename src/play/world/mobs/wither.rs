//! WitherBoss AI runs against the current region's immutable resident set.
//! Explosions and terrain edits run once the new entity groups are visible.
use super::*;
use crate::mobs::{Target, TargetFilter};

pub(super) enum Action {
    Spawn(Box<Mob>),
    Break(Box<Mob>),
}

// WitherBoss.LIVING_ENTITY_SELECTOR excludes #wither_friends (#undead).
fn wither_target(boss: &Mob, candidate: &Mob, range: f64) -> bool {
    candidate.id != boss.id
        && !candidate.invulnerable
        && !candidate.kind.undead()
        && candidate.health > 0.
        && (0..3).all(|i| (candidate.pose.pos[i] - boss.pose.pos[i]).abs() <= range)
}

impl Simulation {
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    pub(super) fn tick_wither(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &mut Mob,
        players: &[Target],
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        filter: &TargetFilter<'_>,
        actions: &mut Vec<Action>,
    ) -> io::Result<()> {
        let active = !mob.no_ai && mob.wither.as_ref().is_some_and(|w| w.invulnerable <= 0);
        let mut targets = Vec::new();
        if active {
            targets.extend(
                players
                    .iter()
                    .copied()
                    .filter(|p| p.vulnerable && self.players.shot_player(p.id, live).is_some()),
            );
            let range = mob.follow_range().max(30.);
            for (pos, residents) in groups {
                if !live.owns(*pos) {
                    continue;
                }
                targets.extend(
                    residents
                        .iter()
                        .filter(|m| wither_target(mob, m, range))
                        .map(illagers::target),
                );
            }
        }
        let idle_fire = matches!(self.difficulty(), Difficulty::Normal | Difficulty::Hard);
        let shots = mob.wither_goals(&self.registry, block, &targets, filter, idle_fire);
        if mob.no_ai {
            return Ok(());
        }
        if !active {
            let state = mob.wither.as_mut().unwrap();
            state.invulnerable -= 1;
            if state.invulnerable == 0 {
                actions.push(Action::Spawn(Box::new(mob.clone())));
            }
            if mob.ticks % 10 == 0 {
                self.regain(chunks, mob, 10., "WITHER_SPAWN");
            }
            return Ok(());
        }
        for (volley, dangerous) in shots {
            if !mob.silent
                && let Some(cell) = chunks.get(&mob.pose.chunk())
            {
                cell.effects
                    .level_event_data(mob.pose.pos.map(|n| n.floor() as i32), 1024, 0);
            }
            self.launch_hurting_projectile(chunks, live, mob, volley, Some(dangerous))?;
        }
        let state = mob.wither.as_mut().unwrap();
        if state.destroy > 0 {
            state.destroy -= 1;
            if state.destroy == 0 && self.clock.rules().mob_griefing {
                actions.push(Action::Break(Box::new(mob.clone())));
            }
        }
        if mob.ticks % 20 == 0 {
            self.regain(chunks, mob, 1., "REGEN");
        }
        Ok(())
    }

    pub(super) fn wither_action(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        action: Action,
    ) -> io::Result<()> {
        match action {
            Action::Break(mob) => self.wither_break(chunks, live, ground, flow, &mob),
            Action::Spawn(mob) => {
                let mut pose = mob.pose;
                pose.pos = mob.eyes();
                let hit = blaze::FireballHit {
                    id: mob.id,
                    uuid: mob.uuid,
                    owner: mob.id,
                    shooter: mob.uuid,
                    pose,
                    ticks: mob.ticks,
                    left_shooter: true,
                    incendiary: false,
                    power: Some(7),
                    yield_override: None,
                    explosion: false,
                    wither: None,
                    spawn: true,
                    player_name: None,
                    shooter_mob: Some(crate::play::HitMob {
                        uuid: mob.uuid,
                        kind: mob.kind.id(),
                        pose: mob.pose,
                        health: mob.health,
                    }),
                };
                self.explode_fireball(chunks, ground, flow, hit)?;
                if !mob.silent {
                    self.players.projected_sound(
                        mob.pose.pos.map(|v| v.floor() as i32),
                        self.clock.rules().global_sound_events,
                        1023,
                    );
                }
                Ok(())
            }
        }
    }

    pub(super) fn heal_skull_owner(&self, chunks: &Chunks, hit: &blaze::FireballHit) {
        let Some(owner) = &hit.shooter_mob else {
            return;
        };
        let pos = owner.pose.chunk();
        if !chunks
            .get(&pos)
            .is_some_and(|cell| cell.editable && !cell.copied)
        {
            return;
        }
        let mut mob = {
            let state = self.state.lock().unwrap();
            let Some(mob) = state.by_chunk.get(&pos).and_then(|group| {
                group.iter().find(|m| {
                    m.id == hit.owner
                        && m.uuid == hit.shooter
                        && m.kind == Kind::Wither
                        && m.health > 0.
                })
            }) else {
                return;
            };
            mob.clone()
        };
        let health = mob.health;
        self.regain(chunks, &mut mob, 5., "WITHER");
        let mut state = self.state.lock().unwrap();
        if let Some(group) = state.by_chunk.get_mut(&pos)
            && let Some(target) = Arc::make_mut(group)
                .iter_mut()
                .find(|m| m.id == mob.id && m.uuid == mob.uuid && m.health == health)
        {
            target.health = mob.health;
        }
    }
}

impl World {
    pub(in crate::play) fn heal_skull_owner(&self, hit: &blaze::FireballHit) -> io::Result<()> {
        let Some(owner) = &hit.shooter_mob else {
            return Ok(());
        };
        let simulation = self.mobs.clone();
        let hit = hit.clone();
        self.call(owner.pose.chunk(), move |chunks| {
            if let Some(sim) = simulation.get() {
                sim.heal_skull_owner(chunks, &hit);
            }
        })
    }
}

// Boss attacks from outside the ordinary mob tick need the same owner,
// checkpoint and death publication rules as resident area attacks.
impl Simulation {
    pub(in crate::play::world) fn boss_contacts(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        center: ChunkPos,
        mut apply: impl FnMut(&Mob) -> Option<Mob>,
    ) -> io::Result<()> {
        let _checkpoint = self.rewards.read().unwrap();
        let mut impacts = Vec::new();
        self.area_targets(chunks, live, center, |pos, index, source| {
            if let Some(mob) = apply(source) {
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: source.damage_sequence,
                });
            }
        });
        self.publish_area_impacts(chunks, ground, impacts)
    }
}

#[test]
fn wither_targets_live_non_undead_residents() -> io::Result<()> {
    let boss = Mob::new(1, Kind::Wither, EntityPose::default(), false)?;
    for kind in [
        Kind::Zombie,
        Kind::Skeleton,
        Kind::WitherSkeleton,
        Kind::Wither,
        Kind::Cow,
        Kind::Villager,
    ] {
        let mut mob = Mob::new(2, kind, EntityPose::default(), false)?;
        assert_eq!(
            wither_target(&boss, &mob, 30.),
            matches!(kind, Kind::Cow | Kind::Villager)
        );
        mob.invulnerable = true;
        assert!(!wither_target(&boss, &mob, 30.));
        mob.invulnerable = false;
        mob.health = 0.;
        assert!(!wither_target(&boss, &mob, 30.));
    }
    Ok(())
}
