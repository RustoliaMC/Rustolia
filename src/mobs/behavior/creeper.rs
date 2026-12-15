//! SwellGoal stops navigation before the lower-priority avoidance and
//! melee goals. Creeper.tick advances the previous direction before AI.
use super::*;

impl Mob {
    pub(super) fn creeper_goal(
        &mut self,
        terrain: &Terrain<'_>,
        selected: Option<(Target, bool)>,
        select: bool,
        random: &mut LegacyRandomSource,
    ) -> bool {
        let pos = self.pose.pos;
        let eyes = self.eyes();
        let brain = &mut self.brain;
        if self.swell_dir > 0 || selected.is_some_and(|(p, _)| distance_sq(pos, p.pos) < 9.) {
            if brain.swell_target.is_none() {
                brain.swell_target = selected.map(|(p, _)| p.id);
            }
            self.swell_dir = if selected.is_some_and(|(p, seen)| {
                Some(p.id) == brain.swell_target && seen && distance_sq(pos, p.pos) <= 49.
            }) {
                1
            } else {
                -1
            };
            brain.path.clear();
            brain.target = None;
            brain.pursuing = true;
            brain.avoiding_cat = false;
            return true;
        }
        brain.swell_target = None;
        if brain.avoiding_cat && !brain.path.is_empty() {
            return true;
        }
        brain.avoiding_cat = false;
        let Some(cat) = brain.nearby_cat else {
            return false;
        };
        if !select || !terrain.visible(eyes, [cat[0], cat[1] + 0.35, cat[2]]) {
            return false;
        }
        brain.avoiding_cat = terrain.flee(brain, pos, cat, random);
        brain.avoiding_cat
    }
}

impl Terrain<'_> {
    // Bounded DefaultRandomPos.getPosAway search in the local loaded
    // terrain. Require a more distant endpoint and a real path.
    pub(super) fn flee(
        &self,
        brain: &mut crate::mobs::Brain,
        pos: Point,
        threat: Point,
        random: &mut LegacyRandomSource,
    ) -> bool {
        let start = pos.map(|v| v.floor() as i32);
        for _ in 0..10 {
            let candidate = [
                start[0] + random.next_bounded(33) - 16,
                start[1] + random.next_bounded(15) - 7,
                start[2] + random.next_bounded(33) - 16,
            ];
            let end = self.waypoint(candidate);
            if distance_sq(end, threat) <= distance_sq(pos, threat)
                || !self.support(candidate)
                || !self.clear(candidate)
            {
                continue;
            }
            let path = self.path(start, candidate);
            if !path.is_empty() {
                brain.path = path;
                brain.cooldown = 100;
                brain.target = Some(end);
                brain.pursuing = false;
                return true;
            }
        }
        false
    }
}
