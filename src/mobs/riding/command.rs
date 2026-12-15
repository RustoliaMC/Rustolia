//! EntityAttachment.PASSENGER defaults to the mount's full height. A
//! passenger's VEHICLE point defaults to its feet. EntityTypes overrides
//! these independently, including for species without a use-to-ride action.
use super::{Kind, Mob};

impl Kind {
    pub(super) fn attachment(self) -> (f64, f64) {
        let height: f32 = match self {
            Self::Chicken => return (0.7, -0.1),
            Self::Llama | Self::TraderLlama => return (1.37, -0.3),
            Self::Fox => return (0.6375, -0.25),
            Self::Frog => return (0.375, -0.25),
            Self::Ravager => return (2.2625, -0.0625),
            Self::Wolf => return (0.81875, -0.0625),
            Self::Turtle => return (0.55625, -0.25),
            Self::Cat => 0.5125,
            Self::SkeletonHorse | Self::ZombieHorse => 1.31875,
            Self::Cow => 1.36875,
            Self::Zombie | Self::Drowned | Self::Piglin | Self::PiglinBrute => 2.0125,
            Self::ElderGuardian => 2.350625,
            Self::Enderman => 2.80625,
            Self::Endermite | Self::Silverfish => 0.2375,
            Self::Evoker | Self::Pillager | Self::Vindicator | Self::ZombifiedPiglin => 2.,
            Self::Ghast => 4.0625,
            Self::Goat => 1.1125,
            Self::Guardian => 0.975,
            Self::Hoglin | Self::Zoglin => 1.49375,
            Self::Husk => 2.075,
            Self::Ocelot => 0.6375,
            Self::Parrot => 0.4625,
            Self::Phantom(_) => 0.3375,
            Self::Sheep => 1.2375,
            Self::Spider => 0.765,
            Self::Vex => 0.7375,
            Self::Warden => 3.15,
            Self::Witch => 2.2625,
            Self::ZombieVillager => 2.125,
            _ => return (self.dimensions()[1], 0.),
        };
        (f64::from(height), 0.)
    }
}

impl Mob {
    pub(crate) fn passenger_anchor(&self) -> [f64; 2] {
        let scale = f64::from(self.body_scale());
        let (_, z) = self.kind.attachment();
        if self.baby() {
            let height = match self.kind {
                Kind::Chicken => 0.4,
                Kind::Nautilus => 0.5,
                Kind::SkeletonHorse | Kind::ZombieHorse => f64::from((1.6f32 - 0.25) * 0.7),
                _ => self.default_dimensions()[1],
            };
            return [height * scale, z * 0.5 * scale];
        }
        [self.kind.seat_height() * scale, z * scale]
    }

    fn riding_offset(&self) -> f64 {
        let offset: f32 = match self.kind {
            Kind::Allay | Kind::Vex => 0.04,
            Kind::ZombieVillager if self.baby() => -0.125,
            Kind::Zombie | Kind::Husk | Kind::Drowned | Kind::ZombifiedPiglin | Kind::Piglin
                if self.baby() =>
            {
                -0.1875
            }
            Kind::Zombie
            | Kind::Husk
            | Kind::ZombieVillager
            | Kind::Drowned
            | Kind::ZombifiedPiglin
            | Kind::Piglin
            | Kind::PiglinBrute
            | Kind::Skeleton
            | Kind::Bogged
            | Kind::Parched
            | Kind::Stray => -0.7,
            Kind::WitherSkeleton => -0.875,
            Kind::Evoker | Kind::Vindicator | Kind::Pillager => -0.6,
            Kind::Ghast | Kind::HappyGhast => 0.5,
            Kind::Phantom(_) => -0.125,
            _ => 0.,
        };
        f64::from(offset) * f64::from(self.body_scale())
    }

    pub(crate) fn mount_command(&mut self, rider: &mut Mob) -> bool {
        if [self as &Mob, rider as &Mob].iter().any(|m| {
            m.health <= 0.
                || m.brain.cart.is_some()
                || m.brain.mob_mount.is_some()
                || m.front_rider().is_some()
                || m.mob_passenger().is_some()
        }) || rider.kind == Kind::Wither
            || self.id == rider.id
            || self.uuid == rider.uuid
        {
            return false;
        }
        self.set_mob_passenger(Some(rider.id));
        rider.brain.mob_mount = Some(self.id);
        rider.ride_jockey(self);
        true
    }

    pub(in crate::mobs) fn command_position(&mut self, mount: &Mob) {
        let [height, offset] = mount.passenger_anchor();
        let (sin, cos) = crate::physics::sin_cos_degrees(mount.pose.rotation[0]);
        self.pose.pos = mount.pose.pos;
        self.pose.pos[1] += height + self.riding_offset();
        self.pose.pos[0] -= offset * f64::from(sin);
        self.pose.pos[2] += offset * f64::from(cos);
        if mount.kind == Kind::CamelHusk {
            let front = mount.camel.rear_mob != Some(self.id);
            let shift = mount.camel_attachment(front, mount.camel.animation_time);
            let scale = f64::from(mount.body_scale());
            self.pose.pos = std::array::from_fn(|i| mount.pose.pos[i] + shift[i] * scale);
            self.pose.pos[1] += self.riding_offset();
        }
        if self.pose.chunk() != mount.pose.chunk() {
            // Keep the linked pair in one owner publication across a seam.
            self.pose.pos[0] = mount.pose.pos[0];
            self.pose.pos[2] = mount.pose.pos[2];
        }
        self.pose.motion = [0.; 3];
        self.pose.grounded = false;
        self.fall_distance = 0.;
    }
}
