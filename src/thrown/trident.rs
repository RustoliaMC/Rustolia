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
    pub(crate) fn fly_back(
        &mut self,
        eye: Point,
        owns_sweep: impl FnOnce(EntityPose) -> bool,
    ) -> bool {
        let strength = f64::from(self.loyalty());
        let Kind::Arrow(arrow) = &mut self.kind else {
            return false;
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
        if !owns_sweep(EntityPose {
            pos,
            motion: velocity,
            ..self.pose
        }) {
            return false;
        }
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
        true
    }
}

#[test]
fn deferred_trident_return_preserves_pose_age_and_flags() -> io::Result<()> {
    let pose = EntityPose {
        pos: [8., 64., 15.5],
        motion: [0., 0., 1.],
        ..Default::default()
    };
    let mut shot = Thrown::player_trident(2, 1, pose, Item::new("trident", 1)?)?;
    let kind = shot.kind;
    let impulse = shot.impulse_revision;
    assert!(!shot.fly_back([8., 65., 17.], |sweep| {
        assert_eq!(sweep.chunk(), pose.chunk());
        assert!(sweep.pos[2] + sweep.motion[2] >= 16.);
        false
    }));
    assert_eq!(shot.pose, pose);
    assert_eq!(shot.kind, kind);
    assert_eq!(shot.ticks, 0);
    assert_eq!(shot.impulse_revision, impulse);
    assert!(!shot.left_owner);
    Ok(())
}
