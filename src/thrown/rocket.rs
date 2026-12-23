//! Unattached FireworkRocketEntity uses Entity.move for the body while
//! ProjectileUtil independently traces the ray along its intended motion.
use super::*;
use crate::crafting::fireworks::{FIREWORKS, Fireworks, ROCKET};

impl Kind {
    pub(super) fn rocket(item: &Item, lifetime: i32, horizontal: bool) -> Option<Self> {
        if item.id != ROCKET || !(1..=99).contains(&item.count) {
            return None;
        }
        let stars = match item.components().get(FIREWORKS) {
            None => 0,
            Some(tag) => {
                let data = Fireworks::parse(tag)?;
                data.explosions.len() as u16
            }
        };
        // Commands and Java records can set a fuse independently of the item.
        (0..i32::MAX).contains(&lifetime).then_some(Self::Firework {
            lifetime,
            stars,
            horizontal,
        })
    }
}

impl Thrown {
    pub(crate) fn rocket_trajectory(
        pos: [f64; 3],
        duration: u8,
    ) -> io::Result<([u8; 16], EntityPose, i32)> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let (pose, lifetime) = Self::rocket_launch(uuid, pos, duration);
        Ok((uuid, pose, lifetime))
    }

    fn rocket_launch(uuid: [u8; 16], pos: Point, duration: u8) -> (EntityPose, i32) {
        use crate::random::XoroshiroRandomSource;
        // A projectile owns its random stream independently of the player.
        let mut random =
            XoroshiroRandomSource::new(i64::from_be_bytes(uuid[..8].try_into().unwrap()));
        let motion = [
            random.triangle(0., 0.002297),
            0.05,
            random.triangle(0., 0.002297),
        ];
        let lifetime =
            10 * (1 + i32::from(duration)) + random.next_bounded(6) + random.next_bounded(7);
        (
            EntityPose {
                pos,
                motion,
                rotation: [0.; 2],
                grounded: false,
            },
            lifetime,
        )
    }

    pub(crate) fn boost_lifetime(uuid: [u8; 16], item: &Item) -> i32 {
        let duration = item
            .components()
            .get(FIREWORKS)
            .and_then(Fireworks::parse)
            .map_or(1, |data| data.flight_duration);
        Self::rocket_launch(uuid, [0.; 3], duration).1
    }

    pub(crate) fn player_firework(
        id: i32,
        uuid: [u8; 16],
        owner: i32,
        item: Item,
        pos: Point,
    ) -> io::Result<Self> {
        let duration = item.components().get(FIREWORKS)
            .and_then(Fireworks::parse).map_or(1, |data| data.flight_duration);
        let (pose, lifetime) = Self::rocket_launch(uuid, pos, duration);
        Self::firework(id, uuid, owner, item, pose, lifetime)
    }

    pub(crate) fn firework(
        id: i32,
        uuid: [u8; 16],
        owner: i32,
        item: Item,
        pose: EntityPose,
        lifetime: i32,
    ) -> io::Result<Self> {
        pose.validate()?;
        let kind =
            Kind::rocket(&item, lifetime, false).ok_or_else(|| invalid("invalid rocket launch"))?;
        let duration = item
            .components()
            .get(FIREWORKS)
            .and_then(Fireworks::parse)
            .map_or(1, |data| data.flight_duration);
        let minimum = 10 * (1 + i32::from(duration));
        if !(minimum..=minimum + 11).contains(&lifetime)
            || id <= 0
            || owner <= 0
            || id == owner
            || pose.motion.iter().any(|v| v.abs() > MAX_COMPONENT)
        {
            return Err(invalid("invalid rocket trajectory"));
        }
        Ok(Self::with_uuid(id, uuid, owner, kind, item, pose))
    }

    // A repeatedly vetoed explosion can leave a rocket accelerating
    // indefinitely. Never let it escape the bounded projectile sweep.
    pub(crate) fn excessive_flight(&self) -> bool {
        let Kind::Firework { horizontal, .. } = self.kind else {
            return false;
        };
        !self.shot_at_angle
            && accelerate(self.pose.motion, horizontal)
                .into_iter()
                .any(|d| d.abs() > MAX_COMPONENT)
    }
}

pub(super) fn accelerate([x, y, z]: Point, horizontal: bool) -> Point {
    let gain = if horizontal { 1.0 } else { 1.15 };
    [x * gain, y + 0.04, z * gain]
}

pub(super) fn travel(
    registry: &RegistrySnapshot,
    body: CollisionBox,
    motion: Point,
    read: &mut impl FnMut(Pos) -> Option<u32>,
) -> Option<Point> {
    let sweep = body.swept(motion);
    let [x0, y0, z0] = sweep.min.map(|v| (v + 1e-7).floor() as i32);
    let [x1, y1, z1] = sweep.max.map(|v| (v - 1e-7).floor() as i32);
    let mut shapes = Vec::new();
    for z in z0..=z1 {
        for y in (y0 - 1)..=y1 {
            for x in x0..=x1 {
                let id = read([x, y, z])?;
                let offset = [x, y, z].map(f64::from);
                shapes.extend(
                    registry
                        .collision_boxes(id)?
                        .iter()
                        .map(|shape| shape.translated(offset)),
                );
            }
        }
    }
    Some(crate::physics::collide(body, motion, &shapes))
}
