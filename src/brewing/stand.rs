use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct BrewingStand {
    pub(super) slots: [Option<Item>; 5],
    pub(super) data: [i32; 4],
    pub(super) speed: f32,
    pub(super) ingredient: Option<String>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Tick {
    pub completed: bool,
    pub changed: bool,
    pub sleeping: bool,
    pub dropped: Vec<Item>,
}

impl Default for BrewingStand {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            data: [0; 4],
            speed: 1.,
            ingredient: None,
        }
    }
}

impl BrewingStand {
    /// An inventory commit is not a world reload. Retain the original
    /// ingredient so the next tick can detect a change and cancel the batch.
    pub(crate) fn retain_ingredient(&mut self, previous: &Self) {
        if self.data[0] > 0 && self.data[0] == previous.data[0] {
            self.ingredient.clone_from(&previous.ingredient);
        }
    }

    pub fn slots(&self) -> &[Option<Item>; 5] {
        &self.slots
    }
    /// Menu data slots are time left, fuel left, total time and total fuel.
    pub fn data(&self) -> [i32; 4] {
        self.data
    }
    pub fn bottles(&self) -> [bool; 3] {
        std::array::from_fn(|i| self.slots[i].is_some())
    }
    pub fn set_slots(
        &mut self,
        slots: &[Option<Item>],
        tables: &Brewing,
        registry: &RegistrySnapshot,
    ) -> io::Result<bool> {
        let slots: &[Option<Item>; 5] = slots
            .try_into()
            .map_err(|_| invalid("expected five brewing slots"))?;
        if slots == &self.slots {
            return Ok(false);
        }
        for (i, slot) in slots.iter().enumerate() {
            let Some(item) = slot else {
                continue;
            };
            menu::metadata(registry, item)?;
            if slot == &self.slots[i] {
                continue;
            }
            let accepted = match i {
                0..=2 => item.count == 1 && tables.is_bottle(item),
                3 => tables.is_reagent(item),
                _ => tables.is_fuel(item),
            };
            if !accepted {
                return Err(invalid("invalid brewing slot item"));
            }
        }
        self.slots.clone_from(slots);
        Ok(true)
    }

    fn consume(&mut self, slot: usize, tables: &Brewing, dropped: &mut Vec<Item>) {
        let stack = self.slots[slot]
            .as_mut()
            .expect("nonempty brewing ingredient");
        let remainder = tables.remainders.get(&stack.id).cloned();
        stack.count -= 1;
        if stack.count == 0 {
            self.slots[slot] = remainder;
        } else {
            dropped.extend(remainder);
        }
    }

    pub fn tick(&mut self, tables: &Brewing) -> Tick {
        self.tick_with_event(tables, |_, _| true)
    }

    pub(crate) fn tick_with_event(
        &mut self,
        tables: &Brewing,
        allow: impl FnOnce(&Item, i32) -> bool,
    ) -> Tick {
        let mut step = Tick::default();
        if self.data[1] == 0
            && let Some(fuel) = self.slots[4].as_ref().and_then(|i| tables.fuels.get(&i.id))
        {
            self.data[1] = fuel.uses;
            self.data[3] = fuel.uses;
            self.speed = fuel.speed;
            self.consume(4, tables, &mut step.dropped);
            step.changed = true;
        }
        let ingredient = self.slots[3].as_ref();
        let results: [Option<&Item>; 3] =
            std::array::from_fn(|i| tables.resolve(self.slots[i].as_ref()?, ingredient?));
        let brewable = results.iter().any(Option::is_some);
        if self.data[0] > 0 {
            self.data[0] -= 1;
            step.changed = true;
            // The finishing tick checks matching recipes before testing for
            // an ingredient change. An interrupted batch never refunds fuel.
            if self.data[0] == 0
                && brewable
                && ingredient.is_some_and(|item| allow(item, self.data[1]))
            {
                for (slot, result) in self.slots[..3].iter_mut().zip(results) {
                    if let Some(stack) = result {
                        *slot = Some(stack.clone());
                    }
                }
                self.consume(3, tables, &mut step.dropped);
                step.completed = true;
            } else if !brewable || ingredient.map(|i| &i.id) != self.ingredient.as_ref() {
                self.data[0] = 0;
            }
            if self.data[0] == 0 {
                self.ingredient = None;
            }
        } else if brewable && self.data[1] > 0 {
            self.data[1] -= 1;
            let speed = if self.speed > 0. { self.speed } else { 1. };
            let duration = (400.0_f32 / speed).ceil() as i32;
            self.data[0] = duration;
            self.data[2] = duration;
            self.ingredient = ingredient.map(|i| i.id.clone());
            step.changed = true;
        }
        step.sleeping = !step.changed;
        step
    }
}

#[test]
#[ignore = "requires the vanilla brewing and registry snapshots"]
fn container_events_veto_completed_brewing() -> io::Result<()> {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let tables = Brewing::load(VANILLA_BREWING, &registry)?;
    let mut potion = Item::new("potion", 1)?;
    potion.set_potion("awkward", &registry)?;
    let ingredient = Item::new("sugar", 1)?;
    let before = BrewingStand {
        slots: [Some(potion), None, None, Some(ingredient.clone()), None],
        data: [1, 4, 400, 20],
        ingredient: Some(ingredient.id.clone()),
        ..Default::default()
    };
    let mut stand = before.clone();
    let mut called = false;
    let step = stand.tick_with_event(&tables, |item, fuel| {
        assert_eq!((item, fuel), (&ingredient, 4));
        called = true;
        false
    });
    assert!(called);
    assert!(!step.completed);
    assert!(step.dropped.is_empty());
    assert_eq!(stand.slots(), before.slots());
    assert_eq!(stand.data()[0], 0);
    assert!(before.clone().tick(&tables).completed);
    Ok(())
}
