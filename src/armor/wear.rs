//! ItemStack.hurtAndBreak for the player's damageable equipment.
use super::{Item, RandomSource, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Damage { damage: i32, original: i32 },
    Break,
}

#[derive(Clone, Copy)]
pub(crate) struct Wear {
    pub slot: usize,
    pub amount: u32,
    pub max_damage: u32,
    pub armor: bool,
}

impl Wear {
    /// A damage listener can replace the amount. Cancellation is equivalent
    /// to zero. The break event runs after clamping but before removal.
    pub fn apply<const N: usize>(
        self,
        inventory: &mut [Option<Item>; N],
        random: &mut impl RandomSource,
        mut event: impl FnMut(&[Option<Item>; N], usize, Event) -> io::Result<Option<i32>>,
    ) -> io::Result<bool> {
        let slot = self.slot;
        let Some(item) = &inventory[slot] else {
            return Ok(false);
        };
        let max_damage = item.durability(self.max_damage);
        if max_damage == 0 || self.amount == 0 || item.count != 1 || item.unbreakable() {
            return Ok(false);
        }
        let original = self.amount.min(i32::MAX as u32);
        let damage = crate::enchantments::wear(item, original, self.armor, random) as i32;
        if damage == 0 {
            return Ok(false);
        }
        let proposal = Event::Damage {
            damage,
            original: original as i32,
        };
        let damage = event(inventory, slot, proposal)?.unwrap_or(damage);
        if damage == 0 {
            return Ok(false);
        }
        // ItemStack adds signed Java ints before setDamageValue clamps the
        // result. An override may repair a damaged stack.
        let before = item.damage().min(max_damage);
        let next = ((before as i32).wrapping_add(damage).max(0) as u32).min(max_damage);
        inventory[slot].as_mut().unwrap().set_damage(next)?;
        if next == max_damage {
            let notification = event(inventory, slot, Event::Break);
            inventory[slot] = None;
            notification?;
            Ok(true)
        } else {
            Ok(before != next)
        }
    }
}

#[test]
fn wear_events_follow_unbreaking_and_precede_removal() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::player_data::Item;
    use crate::random::LegacyRandomSource;

    let mut inventory: crate::menu::Inventory = std::array::from_fn(|_| None);
    let mut axe = Item::new("iron_axe", 1)?;
    axe.set_damage(248)?;
    axe.set_exact_levels(
        crate::enchantments::ACTIVE,
        [("minecraft:unbreaking", Tag::Int(3))]
            .into_iter()
            .collect(),
    );
    inventory[0] = Some(axe.clone());
    let wear = Wear {
        slot: 0,
        amount: 2,
        max_damage: 250,
        armor: false,
    };
    // Legacy seed 0 spares the first point and consumes the second.
    let mut random = LegacyRandomSource::new(0);
    let one = Wear { amount: 1, ..wear };
    assert!(!one.apply(&mut inventory, &mut random, |_, _, _| {
        panic!("fully negated wear reached the listener")
    })?);
    assert!(!one.apply(&mut inventory, &mut random, |_, _, _| Ok(Some(0)))?);
    assert_eq!(inventory[0].as_ref(), Some(&axe));

    random.set_seed(0);
    let mut trace = Vec::new();
    assert!(
        wear.apply(&mut inventory, &mut random, |items, slot, event| {
            trace.push((event, items[slot].as_ref().unwrap().damage()));
            Ok(Some(3))
        })?
    );
    assert_eq!(
        trace,
        [
            (
                Event::Damage {
                    damage: 1,
                    original: 2
                },
                248
            ),
            (Event::Break, 250),
        ]
    );
    assert!(inventory[0].is_none());

    inventory[0] = Some(axe);
    random.set_seed(0);
    assert!(wear.apply(&mut inventory, &mut random, |_, _, _| Ok(Some(-300)))?);
    assert_eq!(inventory[0].as_ref().unwrap().damage(), 0);
    Ok(())
}
