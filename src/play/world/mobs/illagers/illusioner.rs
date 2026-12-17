use super::*;
use crate::effects::{Details, Kind as Effect};
use crate::entity_combat_vehicles::monster::illager::{Spell, SpellAction};

const MIRROR: u8 = 4;
const BLINDNESS: u8 = 5;

fn spell_details(ticks: u16) -> Details {
    Details {
        duration: i32::from(ticks),
        amplifier: 0,
        ambient: false,
        visible: true,
        icon: true,
    }
}

fn tick_spells(
    mob: &mut Mob,
    enemy: Option<i32>,
    difficulty: f32,
    allow_cast: impl FnOnce(&Mob) -> bool,
    mut emit: impl FnMut(SpellAction),
) -> bool {
    let full = select(mob);
    let mut goals = mob.brain.illusioner.take().unwrap_or_default();
    if full && mob.brain.casting.ticks <= 0 {
        mob.brain.casting.spell = 0;
        if let Some(action @ SpellAction::Prepare(spell)) = goals.try_start_spell(
            mob.ticks,
            enemy,
            mob.effects.get(Effect::Invisibility).is_some(),
            difficulty,
        ) {
            mob.brain.casting.spell = match spell {
                Spell::Mirror => MIRROR,
                Spell::Blindness => BLINDNESS,
            };
            mob.brain.casting.ticks = 20;
            emit(action);
        }
    }
    if full || enemy.is_none() {
        goals.tick_spell_goal(enemy, |_| allow_cast(mob), &mut emit);
    }
    goals.tick_casting();
    mob.brain.illusioner = Some(goals);
    let casting = mob.brain.casting.ticks > 0;
    mob.brain.casting.ticks = (mob.brain.casting.ticks - 1).max(0);
    casting
}

impl Goals<'_> {
    pub(super) fn illusioner(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        enemy: Option<Target>,
    ) -> io::Result<Steering> {
        let mut actions = Vec::new();
        let casting = tick_spells(
            mob,
            enemy.map(|target| target.id),
            self.sim.clock.effective_difficulty(self.sim.difficulty()),
            |mob| self.approve(mob, chunks),
            |action| actions.push(action),
        );
        for action in actions {
            let cue = match action {
                SpellAction::Prepare(Spell::Mirror) => "minecraft:entity.illusioner.prepare_mirror",
                SpellAction::Prepare(Spell::Blindness) => {
                    "minecraft:entity.illusioner.prepare_blindness"
                }
                SpellAction::CastSound => "minecraft:entity.illusioner.cast_spell",
                SpellAction::Invisibility { ticks } => {
                    mob.effects
                        .give(Effect::Invisibility, spell_details(ticks))?;
                    continue;
                }
                SpellAction::Blindness { target_id, ticks } => {
                    let details = spell_details(ticks);
                    if (FIRST_ID..END_ID).contains(&target_id) {
                        self.blinded.insert(target_id, details);
                    } else if self.sim.players.shot_player(target_id, self.live).is_some() {
                        let _ = self.sim.players.plugin_change_effect(
                            target_id,
                            Effect::Blindness,
                            Some(details),
                            |_, would_override| Some(would_override),
                        );
                    }
                    continue;
                }
            };
            if !mob.silent {
                self.sim.play_sound(cue, 5, mob.pose.pos, 1., 1.);
            }
        }
        if casting {
            mob.reset_bow();
            mob.brain.path.clear();
            mob.brain.target = None;
            if let Some(enemy) = enemy {
                mob.face_player(enemy, false);
            }
            return Ok(IDLE);
        }
        let creaking = self
            .nearby(mob.pose.chunk())
            .filter(|other| {
                other.kind == Kind::Creaking
                    && distance(mob.pose.pos, other.pose.pos) < 64.
                    && self.visible(mob, other.eyes())
            })
            .min_by(|a, b| {
                distance(mob.pose.pos, a.pose.pos).total_cmp(&distance(mob.pose.pos, b.pose.pos))
            });
        if let Some(creaking) = creaking {
            if !mob.brain.avoiding {
                mob.brain.path.clear();
                mob.brain.target = None;
            }
            mob.brain.avoid_target = Some(creaking.pose.pos);
            mob.reset_bow();
            return Ok(mob.steer(&self.sim.registry, self.block, self.players, None));
        }
        if mob.brain.avoid_target.take().is_some() {
            mob.brain.avoiding = false;
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        let target = enemy
            .filter(|_| mob.armed_archer())
            .map(|target| (target, self.visible(mob, eye(target))));
        let (step, release) =
            mob.bow_attack_target(&self.sim.registry, self.block, self.players, target, false);
        if let Some(target) = release
            && self.sim.mob_projectile(chunks, self.live, mob, target)?
            && !mob.silent
        {
            self.sim.play_sound(
                "minecraft:entity.skeleton.shoot",
                5,
                mob.pose.pos,
                1.,
                mob.bow_pitch(),
            );
        }
        Ok(step)
    }
}

#[test]
fn illusioner_alternates_mirror_and_blindness_before_bow_goal() -> io::Result<()> {
    let mut mob = Mob::new(2, Kind::Illusioner, EntityPose::default(), false)?;
    let mut actions = Vec::new();
    for tick in 1..=42 {
        mob.ticks = tick;
        let casting = tick_spells(&mut mob, Some(10), 3., |_| true, |a| actions.push(a));
        if actions.contains(&SpellAction::Invisibility { ticks: 1200 }) {
            mob.effects
                .give(Effect::Invisibility, spell_details(1200))?;
        }
        assert_eq!(
            casting,
            (1..=20).contains(&tick) || (22..=41).contains(&tick)
        );
    }
    assert_eq!(
        actions,
        [
            SpellAction::Prepare(Spell::Mirror),
            SpellAction::Invisibility { ticks: 1200 },
            SpellAction::CastSound,
            SpellAction::Prepare(Spell::Blindness),
            SpellAction::Blindness {
                target_id: 10,
                ticks: 400
            },
            SpellAction::CastSound,
        ]
    );
    assert!(mob.armed_archer());
    assert_eq!(mob.main_hand().unwrap().id, "minecraft:bow");
    Ok(())
}
