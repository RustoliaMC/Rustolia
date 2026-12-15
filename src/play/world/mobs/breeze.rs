//! Use the same region-local snapshot for the Breeze sensor, navigation
//! and the shoot decision. No ticket changes while an attack is planned.
use super::*;
use crate::mobs::Target;

impl Simulation {
    /// Entity contacts keep the previous shooter. Repeated touches of the
    /// last deflector suppress onHit without another bounce or sound.
    pub(super) fn deflect_breeze(
        &self,
        breeze: &Mob,
        pose: &mut EntityPose,
        last: &mut Option<[u8; 16]>,
        revision: &mut u32,
        random: &mut impl crate::random::RandomSource,
    ) -> bool {
        if *last == Some(breeze.uuid) {
            return false;
        }
        *last = Some(breeze.uuid);
        self.play_sound(
            "minecraft:entity.breeze.deflect",
            5,
            breeze.pose.pos,
            1.,
            1.,
        );
        crate::thrown::reverse(pose, 1., random);
        *revision = revision.wrapping_add(1);
        true
    }

    pub(super) fn breeze_ai(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
        players: &[Target],
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
    ) -> io::Result<([f32; 2], bool)> {
        let golems = || {
            groups
                .iter()
                .flat_map(|(_, group)| group.iter())
                .filter(|m| m.kind == Kind::IronGolem && m.health > 0.)
        };
        let targets = players.iter().copied().chain(golems().map(|golem| Target {
            id: golem.id,
            pos: golem.pose.pos,
            vulnerable: true,
            eye: golem.eyes()[1],
            body: golem.body(golem.pose.pos),
            lures: 0,
            tempt_range: 0.,
        }));
        let step = mob.breeze_step(&self.registry, block, targets, |id| {
            golems()
                .find(|m| m.id == id)
                .map(|m| m.brain.head_yaw)
                .or_else(|| self.players.mob_view(id).map(|(rotation, _)| rotation[0]))
        });
        if let Some(key) = step.sound {
            self.play_sound(key, 5, mob.pose.pos, 1., 1.);
        }
        if let Some(target) = step.shot
            && self.breeze_shot(chunks, live, mob, target)?
        {
            self.play_sound("minecraft:entity.breeze.shoot", 5, mob.pose.pos, 1.5, 1.);
        }
        Ok((step.input, step.swim_or_jump))
    }
}
