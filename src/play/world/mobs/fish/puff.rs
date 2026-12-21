//! Pufferfish.tick changes size before the proximity goal refresh. The
//! following contact pass uses the new body and the post-travel position.
use super::*;
use crate::play::operators::format_uuid;

fn scary(sim: &Simulation, mob: &Mob) -> bool {
    !sim.registry
        .id("minecraft:entity_type", mob.kind.id())
        .is_some_and(|id| sim.puffer_safe.contains(&id))
}

impl Schools<'_> {
    pub(super) fn puff(&self, mob: &mut Mob, chunks: &Chunks, select: bool) {
        let inflating = mob.fish.inflate > 0;
        let transition = match (inflating, mob.fish.puff) {
            (true, 0) => Some(1),
            (true, 1) if mob.fish.inflate > 40 => Some(2),
            (false, 2) if mob.fish.deflate > 60 => Some(1),
            (false, 1) if mob.fish.deflate > 100 => Some(0),
            _ => None,
        };
        let advance = if let Some(next) = transition {
            if self.sim.puffer_change(chunks, mob, next) {
                self.sim
                    .voice(mob, if inflating { "blow_up" } else { "blow_out" });
                mob.fish.puff = next;
                true
            } else {
                false
            }
        } else {
            true
        };
        if advance {
            if inflating {
                mob.fish.inflate = mob.fish.inflate.saturating_add(1);
            } else if mob.fish.puff != 0 {
                mob.fish.deflate = mob.fish.deflate.saturating_add(1);
            }
        }
        if select {
            let area = inflate(mob.body(mob.pose.pos), 2.);
            let danger = self
                .players
                .iter()
                .any(|p| self.local_player(p) && area.intersects_entity(&p.body))
                || self.nearby(mob.pose.chunk()).any(|other| {
                    scary(self.sim, other) && area.intersects_entity(&other.body(other.pose.pos))
                });
            if danger && !inflating {
                mob.fish.inflate = 1;
                mob.fish.deflate = 0;
            } else if !danger {
                mob.fish.inflate = 0;
            }
        }
    }

    pub(super) fn sting(
        &self,
        chunks: &Chunks,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        strikes: &mut Vec<Strike>,
        deaths: &mut Vec<Mob>,
        silverfish: &mut Vec<Mob>,
    ) -> io::Result<()> {
        if self.puffers.is_empty() {
            return Ok(());
        }
        let teams = self.sim.clock.teams();
        for &(origin, id) in &self.puffers {
            let Some(fish) = std::iter::once(origin)
                .chain(grid(origin).filter(|key| *key != origin))
                .filter_map(|key| next.get(&key))
                .find_map(|mobs| mobs.iter().find(|m| m.id == id))
                .filter(|m| m.fish.puff > 0 && self.active(m.pose.chunk()))
            else {
                continue;
            };
            let body = fish.body(fish.pose.pos);
            let hit = Strike {
                dimensions: fish.dimensions(),
                kind: Kind::Pufferfish,
                target: 0,
                source: id,
                uuid: fish.uuid,
                pose: fish.pose,
                health: fish.health,
                damage: f32::from(fish.fish.puff + 1),
                burning: false,
                armed: false,
                trial_knockback: false,
                baby_zombie: false,
            };
            let team = teams
                .by_member(&format_uuid(hit.uuid))
                .filter(|t| !t.friendly_fire);
            let allied = |name: &str| {
                team.is_some_and(|a| teams.by_member(name).is_some_and(|b| std::ptr::eq(a, b)))
            };
            if hit.health > 0.
                || !self.sim.reload.get(self.sim.vanilla_fixes.mc155509, |s| {
                    s.vanilla_fixes.mc155509
                })
            {
                // The session rechecks its exact pickup box, including the
                // current passenger vehicle, before dealing any damage.
                let nearby = inflate(body, 3.);
                for player in self.players {
                    if self.local_player(player)
                        && nearby.intersects_entity(&player.body)
                        && !(team.is_some()
                            && self
                                .sim
                                .players
                                .mob_target_name(player.id)
                                .is_none_or(|name| allied(&name)))
                    {
                        strikes.push(Strike {
                            target: player.id,
                            ..hit
                        });
                    }
                }
            }
            if hit.health <= 0. {
                continue;
            }
            let area = inflate(body, 0.3);
            for key in grid(hit.pose.chunk()).filter(|k| self.active(*k)) {
                let Some(group) = next.get_mut(&key) else {
                    continue;
                };
                for mob in group {
                    if !scary(self.sim, mob)
                        || mob.health <= 0.
                        || !area.intersects_entity(&mob.body(mob.pose.pos))
                        || (team.is_some() && allied(&format_uuid(mob.uuid)))
                    {
                        continue;
                    }
                    let prior = mob.damage_sequence;
                    let [x, _, z] = mob.pose.pos;
                    let push = sweep::push(mob, [x - hit.pose.pos[0], z - hit.pose.pos[2]]);
                    if !mob.hurt_by_mob(&self.sim.registry, hit.damage, push, id) {
                        continue;
                    }
                    if !mob.kind.undead() && !mob.kind.spider() && mob.health > 0. {
                        mob.effects.give(
                            crate::effects::Kind::Poison,
                            crate::effects::Details {
                                duration: 60 * (hit.damage as i32 - 1),
                                amplifier: 0,
                                ambient: false,
                                visible: true,
                                icon: true,
                            },
                        )?;
                    }
                    self.sim.hurt_effects(chunks, mob, prior, silverfish)?;
                    if mob.health <= 0. {
                        deaths.push(mob.clone());
                    }
                    self.sim.play_sound(
                        "minecraft:entity.puffer_fish.sting",
                        6,
                        hit.pose.pos,
                        1.,
                        1.,
                    );
                }
            }
        }
        Ok(())
    }
}

#[test]
fn pufferfish_uses_all_not_scary_tag_members_and_still_fears_axolotls() -> io::Result<()> {
    super::super::wool::with_farm_simulation(|sim| {
        for kind in [
            Kind::Turtle,
            Kind::Guardian,
            Kind::ElderGuardian,
            Kind::Cod,
            Kind::Pufferfish,
            Kind::Salmon,
            Kind::TropicalFish,
            Kind::Dolphin,
            Kind::Squid,
            Kind::GlowSquid,
            Kind::Tadpole,
            Kind::Nautilus,
            Kind::ZombieNautilus,
            Kind::SulfurCube,
        ] {
            assert!(!scary(sim, &sim.spawn(kind, [0.; 3], false)?), "{kind:?}");
        }
        for kind in [Kind::Axolotl, Kind::Frog, Kind::Cow] {
            assert!(scary(sim, &sim.spawn(kind, [0.; 3], false)?));
        }
        Ok(())
    })
}
