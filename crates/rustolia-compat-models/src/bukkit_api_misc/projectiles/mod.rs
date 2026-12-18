//! `org.bukkit.projectiles` projectile-source contracts.

/// Something that can launch a projectile (`ProjectileSource`).
///
/// In Paper the launched projectile is an entity handle; the type-erased
/// projectile id and optional initial velocity are modelled as data here.
pub trait ProjectileSource {
    /// Launch a projectile of `projectile` with an optional velocity.
    /// `velocity` is `[x, y, z]`.
    fn launch_projectile(&self, projectile: &str, velocity: Option<[f64; 3]>) -> Option<String>;
}

/// A `ProjectileSource` backed by a block (`BlockProjectileSource`).
pub trait BlockProjectileSource: ProjectileSource {
    /// The source block as `(world, x, y, z)`.
    fn block(&self) -> (String, i32, i32, i32);
}
