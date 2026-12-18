//! Projectile policies and thrown item projectiles.

use super::Vec3;

pub mod throwableitemprojectile;

pub mod arrow {
    //! Arrow projectile package.
}

pub mod hurtingprojectile {
    //! Damaging projectile package.

    pub mod windcharge {
        //! Wind charge projectile package.
    }
}

pub trait ItemSupplier {
    type Item;
    fn item(&self) -> &Self::Item;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProjectileMotion {
    pub velocity: Vec3,
    pub yaw: f32,
    pub previous_yaw: f32,
    pub needs_sync: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deflector {
    pub look: Vec3,
    pub known_speed: Vec3,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProjectileDeflection {
    #[default]
    None,
    Reverse,
    MomentumDeflect,
    AimDeflect,
}

impl ProjectileDeflection {
    pub fn deflect(
        self,
        projectile: &mut ProjectileMotion,
        deflector: Option<Deflector>,
        random_float: impl FnOnce() -> f32,
        power: Vec3,
    ) {
        projectile.velocity = match self {
            Self::None => return,
            Self::Reverse => {
                let rotation = 170. + random_float() * 20.;
                projectile.yaw += rotation;
                projectile.previous_yaw += rotation;
                projectile.velocity.multiply(power * -0.5)
            }
            Self::MomentumDeflect => {
                let Some(entity) = deflector else { return };
                entity.known_speed.normalized().multiply(power)
            }
            Self::AimDeflect => {
                let Some(entity) = deflector else { return };
                entity.look.multiply(power)
            }
        };
        projectile.needs_sync = true;
    }
}
