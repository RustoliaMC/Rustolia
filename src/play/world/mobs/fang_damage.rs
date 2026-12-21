//! EvokerFangs.dealDamageTo runs once, eight ticks into the attack animation.
use super::fangs::Fang;
use super::*;
use crate::play::operators::format_uuid;
use crate::play::roster::MobContact;

impl Simulation {
    // The tick holds the checkpoint read guard, but no entity or group locks.
    pub(super) fn fang_damage(
        &self,
        fang: &Fang,
        chunks: &Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let center = fang.pose.chunk();
        let bounds = crate::mobs::fang_bounds(fang.pose.pos);
        let groups = self.mob_snapshot(center);
        let find = |uuid| {
            groups
                .iter()
                .flat_map(|g| g.iter())
                .find(|m| m.uuid == uuid && m.health > 0. && live.owns(m.pose.chunk()))
        };
        let owner = find(fang.owner).filter(|m| m.kind == Kind::Evoker);
        let teams = self.clock.teams();
        let team = owner.and_then(|m| teams.by_member(&format_uuid(m.uuid)));
        let allied = |name: &str| {
            team.is_some_and(|a| teams.by_member(name).is_some_and(|b| std::ptr::eq(a, b)))
        };
        // AbstractIllager also considers unteamed members of #illager_friends
        // allied. Evoker extends that check to the root owner of a Vex.
        let ally = |m: &Mob| {
            let name = format_uuid(m.uuid);
            m.uuid == fang.owner
                || allied(&name)
                || (team.is_none()
                    && teams.by_member(&name).is_none()
                    && matches!(m.kind, Kind::Evoker | Kind::Vindicator | Kind::Pillager))
        };
        let mut impacts = Vec::new();
        self.area_targets(chunks, live, center, |pos, index, source| {
            if source.health <= 0. || !bounds.intersects_entity(&source.body(source.pose.pos)) {
                return;
            }
            let mut mob = source.clone();
            let accepted = if let Some(caster) = owner {
                if ally(source)
                    || (source.kind == Kind::Vex
                        && source.brain.vex.owner.and_then(find).is_some_and(ally))
                {
                    return;
                }
                let [x, _, z] = caster.pose.pos;
                mob.hurt_magic(&self.registry, 6., fang.id, Some(caster.id), |m| {
                    let [mx, _, mz] = m.pose.pos;
                    sweep::push(m, [x - mx, z - mz]).map(|v| -v)
                })
            } else {
                mob.hurt_unowned_fangs(&self.registry, fang.id)
            };
            if accepted {
                mob.record_direct(fang.id, "minecraft:evoker_fangs", fang.pose.pos);
                impacts.push(Impact {
                    pos,
                    index,
                    mob,
                    sequence: source.damage_sequence,
                });
            }
        });
        self.publish_area_impacts(chunks, ground, impacts)?;
        for player in self.players.mob_targets() {
            if !player.vulnerable
                || !bounds.intersects_entity(&player.body)
                || self.players.shot_player(player.id, live).is_none()
                || (team.is_some()
                    && self
                        .players
                        .mob_target_name(player.id)
                        .is_none_or(|name| allied(&name)))
            {
                continue;
            }
            self.players.mob_contact(
                MobContact::Fangs(fang.id, fang.uuid, fang.pose),
                crate::mobs::Strike {
                    dimensions: owner.map_or([0.; 2], |mob| mob.dimensions()),
                    kind: Kind::Evoker,
                    damage: 6.,
                    source: owner.map_or(0, |m| m.id),
                    target: player.id,
                    uuid: fang.owner,
                    pose: owner.map_or(fang.pose, |m| m.pose),
                    health: owner.map_or(0., |m| m.health),
                    burning: false,
                    armed: false,
                    trial_knockback: false,
                    baby_zombie: false,
                },
            );
        }
        Ok(())
    }
}
