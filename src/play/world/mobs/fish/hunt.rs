//! Commit aquatic mob contacts after movement, using the shared death,
//! hurt and loot paths. No actor can damage a target on a different owner.
use super::*;
use crate::play::operators::format_uuid;
use crate::play::roster::MobContact;
use crate::play::time::teams::Teams;

// TargetingConditions tests alliance even when the team allows friendly fire.
// Resolve the source once per search, against the same snapshot as all candidates.
pub(super) fn opponents<'a>(teams: &'a Teams, source: &Mob) -> impl Fn(&Mob) -> bool + use<'a> {
    let team = teams.by_member(&format_uuid(source.uuid));
    let id = source.id;
    move |target: &Mob| {
        target.id != id
            && !target.invulnerable
            && !team.is_some_and(|ours| {
                teams.by_member(&format_uuid(target.uuid))
                    .is_some_and(|theirs| std::ptr::eq(ours, theirs))
            })
    }
}

fn guardian_targets<'a>(
    teams: &Teams,
    mob: &Mob,
    nearby: impl Iterator<Item = &'a Mob>,
) -> impl Iterator<Item = Target> {
    let enemy = opponents(teams, mob);
    nearby
        .filter(move |m| {
            (m.kind.squid() || m.kind == Kind::Axolotl && m.fish.playing_dead == 0)
                && enemy(m)
        })
        .map(illagers::target)
}

impl Schools<'_> {
    pub(in crate::play::world::mobs) fn guardian(
        &mut self,
        mob: &mut Mob,
    ) -> ([f32; 2], bool, Option<Strike>) {
        // GuardianAttackSelector includes squid, glow squid and live
        // axolotls. Keep the existing goal's chance and beam warmup.
        let teams = self.sim.clock.teams();
        let mut targets = self.players.to_vec();
        if let Some(ours) = teams.by_member(&format_uuid(mob.uuid)) {
            targets.retain(|p| {
                self.sim.players.mob_target_name(p.id).is_some_and(|name| {
                    teams
                        .by_member(&name)
                        .is_none_or(|team| !std::ptr::eq(team, ours))
                })
            });
        }
        targets.extend(guardian_targets(&teams, mob, self.nearby(mob.pose.chunk())));
        let (input, jump, hit) = mob.guardian_attack(&self.sim.registry, self.block, &targets);
        if let Some(strike) = hit
            && !self.players.iter().any(|p| p.id == strike.target)
        {
            self.attacks.push(strike);
            return (input, jump, None);
        }
        (input, jump, hit)
    }

    pub(super) fn resolve_hunts(
        &self,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        let mut locations = HashMap::new();
        let charges = self.attacks.iter().any(|hit| hit.kind.nautilus());
        for (&key, group) in next.iter_mut() {
            if !self.active(key) {
                continue;
            }
            for (index, mob) in group.iter_mut().enumerate() {
                if mob.health <= 0. {
                    continue;
                }
                if mob.kind == Kind::Axolotl
                    && std::mem::take(&mut mob.fish.play_dead_regen)
                    && !mob.no_ai
                    && mob.fish.playing_dead != 0
                    && mob.fish.in_water
                {
                    mob.effects.give(
                        crate::effects::Kind::Regeneration,
                        crate::effects::Details {
                            duration: 200,
                            amplifier: 0,
                            ambient: false,
                            visible: true,
                            icon: true,
                        },
                    )?;
                }
                if !self.attacks.is_empty()
                    && (charges
                        || mob.kind.aquatic()
                        || mob.kind.guardian()
                        || mob.kind == Kind::Drowned)
                {
                    locations.insert(mob.id, (key, index));
                }
            }
        }
        if !self.attacks.is_empty() {
            let teams = self.sim.clock.teams();
            for hit in &self.attacks {
                let (Some(&(from, i)), Some(&(to, j))) =
                    (locations.get(&hit.source), locations.get(&hit.target))
                else {
                    continue;
                };
                let source = &next[&from][i];
                let target = &next[&to][j];
                if source.health <= 0.
                    || target.health <= 0.
                    || hit.damage <= 0.
                    || target.fish.playing_dead > 0
                    || (!hit.kind.nautilus() && !hit.in_reach(&target.body(target.pose.pos)))
                {
                    continue;
                }
                if let Some(team) = teams.by_member(&format_uuid(source.uuid))
                    && teams
                        .by_member(&format_uuid(target.uuid))
                        .is_some_and(|t| std::ptr::eq(t, team))
                {
                    continue;
                }
                let [sx, _, sz] = source.pose.pos;
                let charge = hit.kind.nautilus().then(|| super::nautilus::power(source));
                let [tx, _, tz] = target.pose.pos;
                if target.kind.guardian() && !target.brain.guardian.moving {
                    let source = &mut next.get_mut(&from).unwrap()[i];
                    let prev = source.damage_sequence;
                    let push = sweep::push(source, [sx - tx, sz - tz]);
                    if source.hurt_by_thorns(&self.sim.registry, push, hit.target) {
                        self.sim.hurt_effects(chunks, source, prev, silverfish)?;
                        if source.health <= 0. {
                            deaths.push(source.clone());
                        }
                    }
                }
                let target = &mut next.get_mut(&to).unwrap()[j];
                let prev = target.damage_sequence;
                if hit.kind.guardian() {
                    let mut magic = 1.;
                    if hit.kind == Kind::ElderGuardian {
                        magic += 2.;
                    }
                    if self.sim.difficulty() == Difficulty::Hard {
                        magic += 2.;
                    }
                    target.hurt_magic(
                        &self.sim.registry,
                        magic,
                        hit.source,
                        Some(hit.source),
                        |m| sweep::push(m, [tx - sx, tz - sz]),
                    );
                }
                if target.health > 0. {
                    let push = sweep::push(target, [tx - sx, tz - sz]);
                    if target.hurt_by_mob(&self.sim.registry, hit.damage, push, hit.source)
                        && hit.kind == Kind::Axolotl
                    {
                        self.sim.play_sound(
                            "minecraft:entity.axolotl.attack",
                            6,
                            hit.pose.pos,
                            1.,
                            1.,
                        );
                    }
                }
                if let Some(force) = charge {
                    let [vx, _, vz] = hit.pose.motion;
                    let power = force * 0.5 * target.knockback_scale() / vx.hypot(vz).max(1e-6);
                    target.pose.motion[0] = target.pose.motion[0] * 0.5 + power * vx;
                    target.pose.motion[2] = target.pose.motion[2] * 0.5 + power * vz;
                    target.brain.impulse_revision = target.brain.impulse_revision.wrapping_add(1);
                }
                self.sim.hurt_effects(chunks, target, prev, silverfish)?;
                if target.health <= 0. {
                    deaths.push(target.clone());
                }
            }
        }
        for &(hit, range) in &self.aid {
            self.sim
                .players
                .mob_contact(MobContact::Axolotl(range), hit);
        }
        Ok(())
    }
}

#[test]
fn guardian_skips_nearer_ally_and_drops_a_beam_after_team_change() -> io::Result<()> {
    use crate::play::time::teams::TeamAction::{Add, Join};
    let mut teams = Teams::default();
    let mut guardian = Mob::new(1, Kind::Guardian, Default::default(), false)?;
    let mut ally = Mob::new(2, Kind::Squid, Default::default(), false)?;
    let mut enemy = Mob::new(3, Kind::Axolotl, Default::default(), false)?;
    ally.pose.pos[0] = 4.;
    enemy.pose.pos[0] = 6.;
    teams.apply(Add("blue".into(), None))?;
    for uuid in [guardian.uuid, ally.uuid] {
        teams.apply(Join("blue".into(), format_uuid(uuid)))?;
    }
    let nearby = [&ally, &enemy];
    let targets: Vec<_> = guardian_targets(&teams, &guardian, nearby.into_iter()).collect();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].id, enemy.id);

    guardian.brain.prey = Some(enemy.id);
    guardian.brain.guardian.target = enemy.id;
    guardian.brain.guardian.attack_time = 79;
    teams.apply(Join("blue".into(), format_uuid(enemy.uuid)))?;
    let targets: Vec<_> = guardian_targets(&teams, &guardian, nearby.into_iter()).collect();
    assert!(targets.is_empty());
    let registry = crate::registry::terrain_registry(&[]);
    let (_, _, hit) = guardian.guardian_attack(&registry, &|_, _, _| Some(0), &targets);
    assert!(hit.is_none());
    assert_eq!(guardian.brain.prey, None);
    assert_eq!(guardian.brain.guardian.target, 0);
    Ok(())
}
