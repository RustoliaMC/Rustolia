//! IglooPieces places the laboratory with finalizeEntities disabled. The
//! template already has a transformed Pos but stores the original yaw.
use super::*;

use super::template::flag;

pub(super) fn load(mob: &mut Mob, fields: &Compound) -> io::Result<()> {
    mob.gear.left = flag(fields, "LeftHanded")?;
    mob.villager.xp = match fields.get("Xp") {
        None => 0,
        Some(&Tag::Int(xp)) if xp >= 0 => xp,
        _ => return Err(invalid("invalid igloo villager experience")),
    };
    if mob.kind == Kind::ZombieVillager {
        mob.baby_zombie = flag(fields, "IsBaby")?;
        return Ok(());
    }
    mob.villager.food = match fields.get("FoodLevel") {
        None => 0,
        Some(&Tag::Byte(food)) => i32::from(food),
        _ => return Err(invalid("invalid igloo villager food")),
    };
    if let Some(items) = fields.get("Inventory") {
        let Tag::List(items) = items else {
            return Err(invalid("invalid igloo inventory"));
        };
        if items.len() > 8 {
            return Err(invalid("oversized igloo inventory"));
        }
        for item in items {
            let Tag::Compound(stack) = item else {
                return Err(invalid("invalid igloo inventory item"));
            };
            if !mob
                .villager
                .restore_item(crate::player_data::Item::parse(stack)?)
            {
                return Err(invalid("igloo inventory overflow"));
            }
        }
    }
    Ok(())
}
