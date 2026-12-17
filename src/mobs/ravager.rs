//! Persistent Ravager.aiStep timers and transient animation counters.
use super::*;
use crate::nbt::{Compound, Tag};

#[derive(Clone, Debug)]
pub(crate) struct Ravager {
    pub speed: f64,
    pub attack: u8,
    pub stun: u8,
    pub roar: u8,
    pub events: [u32; 3],
    pub collided: bool,
    pub rider: Option<i32>,
}

impl Default for Ravager {
    fn default() -> Self {
        Self {
            speed: 0.3,
            attack: 0,
            stun: 0,
            roar: 0,
            events: [0; 3],
            collided: false,
            rider: None,
        }
    }
}

impl Ravager {
    pub fn immobile(&self) -> bool {
        self.attack > 0 || self.stun > 0 || self.roar > 0
    }

    pub fn load(&mut self, tag: &Compound) -> io::Result<()> {
        let timer = |key: &str, max| match tag.get(key) {
            None => Ok(0),
            Some(Tag::Int(v)) if (0..=max).contains(v) => Ok(*v as u8),
            _ => Err(invalid("invalid ravager timer")),
        };
        self.attack = timer("AttackTick", 10)?;
        self.stun = timer("StunTick", 40)?;
        self.roar = timer("RoarTick", 20)?;
        Ok(())
    }

    pub fn save(&self, tag: &mut Compound) {
        tag.insert("AttackTick", Tag::Int(i32::from(self.attack)));
        tag.insert("StunTick", Tag::Int(i32::from(self.stun)));
        tag.insert("RoarTick", Tag::Int(i32::from(self.roar)));
    }
}

pub(crate) fn roar_area(at: [f64; 3]) -> crate::registry::CollisionBox {
    let mut bounds = Kind::Ravager.body(at);
    for d in 0..3 {
        bounds.min[d] -= 4.;
        bounds.max[d] += 4.;
    }
    bounds
}

impl Mob {
    pub fn mount_raider(&mut self, rider: &mut Mob) -> bool {
        let Some(ravager) = self.ravager.as_mut() else {
            return false;
        };
        if !matches!(rider.kind, Kind::Pillager | Kind::Vindicator | Kind::Evoker)
            || self.health <= 0.
            || rider.health <= 0.
            || self.brain.cart.is_some()
            || rider.brain.cart.is_some()
            || self.uuid == rider.uuid
            || self.id == rider.id
            || ravager.rider.is_some()
            || rider.brain.mob_mount.is_some()
        {
            return false;
        }
        ravager.rider = Some(rider.id);
        rider.brain.mob_mount = Some(self.id);
        rider.ride_ravager(self.pose);
        true
    }

    /// EntityTypes.RAVAGER passenger point minus the illager's VEHICLE offset.
    pub fn ride_ravager(&mut self, mount: EntityPose) {
        let (s, c) = crate::physics::sin_cos_degrees(-mount.rotation[0]);
        self.pose.pos = mount.pos;
        self.pose.pos[1] += 2.2625 - f64::from(0.6f32);
        self.pose.pos[0] -= f64::from(s) * 0.0625;
        self.pose.pos[2] -= f64::from(c) * 0.0625;
        // Keep a vehicle and its passenger on the same chunk owner even at
        // an exact edge. The client computes the visual offset from the link.
        if self.pose.chunk() != mount.chunk() {
            self.pose.pos[0] = mount.pos[0];
            self.pose.pos[2] = mount.pos[2];
        }
        self.pose.motion = [0.; 3];
        self.pose.grounded = false;
        self.fall_distance = 0.;
    }

    /// Match only the native single-seat combinations we can restore. An
    /// infected or cured baby may retain the original chicken seat.
    pub fn mount_jockey(&mut self, rider: &mut Mob) -> bool {
        if self.front_rider().is_some() || rider.front_rider().is_some() {
            return false;
        }
        if self.kind == Kind::Ravager {
            return self.mount_raider(rider);
        }
        if self.health <= 0.
            || rider.health <= 0.
            || self.uuid == rider.uuid
            || self.id == rider.id
            || self.brain.cart.is_some()
            || rider.brain.cart.is_some()
            || rider.brain.mob_mount.is_some()
            || self.brain.mob_mount.is_some()
            || rider.mob_passenger().is_some()
        {
            return false;
        }
        if let Some(first) = self.brain.jockey_rider {
            if self.kind != Kind::CamelHusk
                || self.camel.rear_mob.is_some()
                || rider.kind != Kind::Parched
                || first == rider.id
            {
                return false;
            }
            self.camel.rear_mob = Some(rider.id);
            rider.brain.mob_mount = Some(self.id);
            rider.ride_jockey(self);
            return true;
        }
        match self.kind {
            Kind::CamelHusk if matches!(rider.kind, Kind::Husk | Kind::Parched) => {}
            Kind::Chicken
                if rider.kind.zombie() && rider.baby() || rider.kind == Kind::Villager =>
            {
                self.chicken_jockey = true
            }
            Kind::Spider if matches!(rider.kind, Kind::Skeleton | Kind::Stray) => {}
            Kind::SkeletonHorse if matches!(rider.kind, Kind::Skeleton | Kind::Stray) => {}
            Kind::ZombieHorse if rider.kind == Kind::Zombie => {}
            Kind::ZombieNautilus if rider.kind == Kind::Drowned && !rider.baby() => {}
            _ => return false,
        }
        self.brain.jockey_rider = Some(rider.id);
        rider.brain.mob_mount = Some(self.id);
        rider.ride_jockey(self);
        true
    }

    pub fn ride_jockey(&mut self, mount: &Mob) {
        if mount.kind == Kind::Ravager
            && matches!(self.kind, Kind::Pillager | Kind::Vindicator | Kind::Evoker)
        {
            self.ride_ravager(mount.pose);
            return;
        }
        if !(mount.kind == Kind::Chicken
            && (self.kind == Kind::Villager || self.kind.zombie() && self.baby())
            || mount.kind == Kind::Spider && matches!(self.kind, Kind::Skeleton | Kind::Stray))
        {
            self.command_position(mount);
            return;
        }
        let (y, z) = if mount.kind == Kind::Chicken {
            self.brain.body_yaw = mount.brain.body_yaw;
            let offset = match self.kind {
                Kind::ZombieVillager => 0.125,
                Kind::Villager => 0.,
                _ => 0.1875,
            };
            (if mount.baby() { 0.4 } else { 0.7 } - offset, -0.1)
        } else {
            (f64::from(0.765f32) - f64::from(0.7f32), 0.)
        };
        let (s, c) = crate::physics::sin_cos_degrees(-mount.pose.rotation[0]);
        self.pose.pos = mount.pose.pos;
        self.pose.pos[1] += y;
        self.pose.pos[0] += f64::from(s) * z;
        self.pose.pos[2] += f64::from(c) * z;
        if self.pose.chunk() != mount.pose.chunk() {
            self.pose.pos[0] = mount.pose.pos[0];
            self.pose.pos[2] = mount.pose.pos[2];
        }
        self.pose.motion = [0.; 3];
        self.pose.grounded = false;
        self.fall_distance = 0.;
    }

    pub fn set_mob_passenger(&mut self, id: Option<i32>) {
        if let Some(ravager) = self.ravager.as_mut() {
            ravager.rider = id;
        } else {
            self.brain.jockey_rider = id;
        }
    }

    pub fn mob_passenger(&self) -> Option<i32> {
        if self.health <= 0. {
            return None;
        }
        self.ravager
            .as_ref()
            .and_then(|r| r.rider)
            .or(self.brain.jockey_rider)
    }
}

impl Mob {
    pub(crate) fn link_java_rider(&mut self, rider: &mut Mob, seat: usize) {
        if seat == 0 {
            self.set_mob_passenger(Some(rider.id));
        } else {
            self.camel.rear_mob = Some(rider.id);
        }
        rider.brain.mob_mount = Some(self.id);
    }
}
