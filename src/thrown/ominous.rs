//! OminousItemSpawner calls Projectile.shoot directly, even for a fire
//! charge whose ProjectileItem.shoot would have kept its initial delta.
use super::*;

impl Thrown {
    pub(crate) fn ominous(
        id: i32,
        owner: i32,
        pos: Point,
        item: Item,
        level: &mut impl RandomSource,
    ) -> io::Result<Self> {
        let down = [0., -1., 0.];
        if item.id == "minecraft:wind_charge" {
            return Self::wind_charge(id, owner, pos, down, level);
        }
        // Use ProjectileItem's dispensing config for speed, spread, arrow
        // coating and rocket lifetime. The spawner supplies its own origin.
        let mut shot = Self::dispense(id, pos.map(|n| n.floor() as i32), 0, down, item, level)?;
        shot.pose.pos = pos;
        shot.owner = owner;
        Ok(shot)
    }
}
