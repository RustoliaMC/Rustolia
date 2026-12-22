//! ThrownTrident uses AbstractArrow until it starts returning. While
//! returning it travels through blocks, ignoring gravity and entity hits.
use super::*;

pub(crate) enum ReturnOwner {
    Unavailable,
    DeadOrSpectator,
    Eye(Point),
}

impl Thrown {
    pub(crate) fn player_arrow(&self) -> bool {
        self.bow.is_some()
            || matches!(self.kind, Kind::Arrow(a) if a.trident && a.source_pickup() != 0)
    }

    pub(crate) fn player_trident(
        id: i32,
        owner: i32,
        pose: EntityPose,
        item: Item,
    ) -> io::Result<Self> {
        let arrow = Arrow::player_trident();
        if id <= 0
            || owner <= 0
            || id == owner
            || !Kind::Arrow(arrow).matches_stack(&item)
            || !crate::menu::supported(&item)
        {
            return Err(invalid("invalid player trident"));
        }
        Self::fresh(id, owner, Kind::Arrow(arrow), item, pose)
    }

    pub(crate) fn loyalty(&self) -> u8 {
        if matches!(self.kind, Kind::Arrow(a) if a.trident && a.source_pickup() != 0) {
            self.item.enchantment("loyalty").min(127)
        } else {
            0
        }
    }

    pub(crate) fn returning(&self) -> bool {
        matches!(self.kind, Kind::Arrow(a) if a.trident && (a.dealt_damage || a.rested()))
            && self.loyalty() > 0
    }

    // Staging this move does not require a terrain read. Its owner must
    // still validate the destination and publish under the region barrier.
    pub(crate) fn fly_back(&mut self, eye: Point) {
        let strength = f64::from(self.loyalty());
        let Kind::Arrow(arrow) = &mut self.kind else {
            return;
        };
        let mut pos = self.pose.pos;
        let delta: Point = std::array::from_fn(|i| eye[i] - pos[i]);
        let length = delta.iter().map(|x| x * x).sum::<f64>().sqrt();
        let velocity: Point = std::array::from_fn(|i| {
            let unit = if length < 1e-5 { 0. } else { delta[i] / length };
            (self.pose.motion[i] * 0.95 + unit * (0.05 * strength))
                .clamp(-MAX_COMPONENT, MAX_COMPONENT)
        });
        let [x, y, z] = velocity;
        // The pre-translation of the raw position precedes the arrow tick.
        pos[1] += (delta[1] * 0.015 * strength).clamp(-MAX_COMPONENT, MAX_COMPONENT);
        self.pose.pos = std::array::from_fn(|i| pos[i] + velocity[i]);
        let aim = rotation([-x, y, -z]);
        self.pose.rotation = std::array::from_fn(|i| turn(self.pose.rotation[i], aim[i]));
        self.pose.motion = velocity.map(|v| v * f64::from(0.99f32));
        if !arrow.returning {
            self.impulse_revision = self.impulse_revision.wrapping_add(1);
        }
        arrow.shake = arrow.shake.saturating_sub(1);
        arrow.dealt_damage = true;
        arrow.returning = true;
        self.left_owner = true;
        self.ticks = self.ticks.saturating_add(1);
    }
}
