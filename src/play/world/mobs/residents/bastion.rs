//! SinglePoolElement finalizes each loaded mob with reason STRUCTURE.
//! Preserve the template weapon and age before the species-specific rolls.
use super::template::flag;
use super::*;
use crate::player_data::Item;

fn equipment(fields: &Compound, slot: &str) -> io::Result<Option<Item>> {
    // LivingEntity's current codec reads equipment, ignoring remnants of
    // old HandItems/ArmorItems left in some vanilla structure records.
    let equipment = match fields.get("equipment") {
        None => return Ok(None),
        Some(Tag::Compound(data)) => data,
        _ => return Err(invalid("invalid bastion equipment")),
    };
    let stack = match equipment.get(slot) {
        None => return Ok(None),
        Some(Tag::Compound(data)) if data.is_empty() => return Ok(None),
        Some(Tag::Compound(data)) => Item::parse(data)?,
        _ => return Err(invalid("invalid bastion item")),
    };
    if stack.count != 1 || stack.has_components() {
        return Err(invalid("unsupported bastion item"));
    }
    Ok(Some(stack))
}

pub(super) fn finalize(
    mob: &mut Mob,
    fields: &Compound,
    random: &mut impl RandomSource,
) -> io::Result<()> {
    let state = mob
        .nether
        .as_mut()
        .ok_or_else(|| invalid("missing Nether mob state"))?;
    state.immune = flag(fields, "IsImmuneToZombification")?;
    state.time = match fields.get("TimeInOverworld") {
        None => 0,
        Some(&Tag::Int(n)) if (0..=300).contains(&n) => n,
        _ => return Err(invalid("invalid bastion conversion time")),
    };
    match mob.kind {
        Kind::Piglin => {
            state.baby = flag(fields, "IsBaby")?;
            state.cannot_hunt = flag(fields, "CannotHunt")?;
            if let Some(weapon) = equipment(fields, "mainhand")? {
                if !matches!(
                    weapon.id.as_str(),
                    "minecraft:golden_sword" | "minecraft:crossbow" | "minecraft:golden_spear"
                ) {
                    return Err(invalid("invalid structure piglin weapon"));
                }
                state.weapon = Some(weapon);
            }
            for (slot, (name, id)) in [
                ("feet", "minecraft:golden_boots"),
                ("legs", "minecraft:golden_leggings"),
                ("chest", "minecraft:golden_chestplate"),
                ("head", "minecraft:golden_helmet"),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(item) = equipment(fields, name)? {
                    if item.id != id {
                        return Err(invalid("invalid structure piglin armor"));
                    }
                    mob.gear.wear_gold(slot);
                }
            }
        }
        Kind::PiglinBrute => {}
        Kind::Hoglin => state.cannot_hunt = flag(fields, "CannotBeHunted")?,
        _ => return Err(invalid("unexpected bastion mob")),
    }
    mob.finalize_nether(true, random)
}
