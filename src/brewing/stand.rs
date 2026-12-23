use super::*;

impl Brewing {
    pub(crate) fn registry_arc<'a>(
        &'a self,
        fallback: &'a Arc<RegistrySnapshot>,
    ) -> &'a Arc<RegistrySnapshot> {
        self.registry.as_ref().map_or(fallback, |registry| &registry.0)
    }
}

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
        let active = tables.active();
        let tables = active.as_deref().unwrap_or(tables);
        let registry = tables.registry(registry);
        for (i, slot) in slots.iter().enumerate() {
            let Some(item) = slot else {
                continue;
            };
            menu::metadata(registry, item)?;
            if slot == &self.slots[i]
                || self.slots[i].as_ref().is_some_and(|old| {
                    old.id == item.id
                        && old.components() == item.components()
                        && old.count > item.count
                })
            {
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
        let remainder = tables.remainders.get(&stack.id).cloned()
            .or_else(|| crate::furnace::fuel_remainder(stack));
        stack.count -= 1;
        if stack.count == 0 {
            self.slots[slot] = remainder;
        } else {
            dropped.extend(remainder);
        }
    }

    pub fn tick(&mut self, tables: &Brewing) -> Tick {
        self.tick_with_event(tables, |_, _, _| true)
    }

    pub(crate) fn tick_with_event(
        &mut self,
        tables: &Brewing,
        allow: impl FnMut(
            crate::play::ContainerAction,
            &str,
            &mut crate::furnace::MachineChange,
        ) -> bool,
    ) -> Tick {
        self.tick_at(tables, None, allow)
    }

    pub(crate) fn tick_at(
        &mut self,
        tables: &Brewing,
        site: Option<&crate::furnace::FuelSite<'_>>,
        mut allow: impl FnMut(
            crate::play::ContainerAction,
            &str,
            &mut crate::furnace::MachineChange,
        ) -> bool,
    ) -> Tick {
        use crate::{furnace::MachineChange, play::ContainerAction};
        let active = tables.active();
        let tables = active.as_deref().unwrap_or(tables);
        let mut step = Tick::default();
        if self.data[1] == 0
            && let Some(fuel) = self.slots[4].as_ref()
            && let Some((uses, speed)) = tables.fuel(fuel, site, &self.slots)
        {
            let mut change = MachineChange::new(uses, &self.slots[4..]);
            if !allow(ContainerAction::BrewingFuel, &fuel.id, &mut change) {
                return step;
            }
            self.data[1] = change.value.max(0);
            self.data[3] = self.data[1];
            self.speed = speed;
            if self.data[1] > 0 && change.consuming {
                self.consume(4, tables, &mut step.dropped);
            }
            step.changed = true;
        }
        let ingredient = self.slots[3].as_ref();
        let reagent = ingredient.filter(|item| tables.is_reagent(item));
        let results: [Option<&Item>; 3] =
            std::array::from_fn(|i| tables.resolve(self.slots[i].as_ref()?, reagent?));
        let brewable = results.iter().any(Option::is_some);
        if self.data[0] > 0 {
            self.data[0] -= 1;
            step.changed = true;
            // The finishing tick checks matching recipes before testing for
            // an ingredient change. An interrupted batch never refunds fuel.
            if self.data[0] == 0 && brewable {
                let mut change = MachineChange::new(self.data[1], &self.slots);
                change.results = results
                    .iter()
                    .enumerate()
                    .map(|(i, result)| result.cloned().or_else(|| self.slots[i].clone()))
                    .collect();
                if allow(ContainerAction::Brew, &ingredient.unwrap().id, &mut change) {
                    let mut results = change.results.into_iter();
                    for slot in &mut self.slots[..3] {
                        *slot = results.next().flatten();
                    }
                    self.consume(3, tables, &mut step.dropped);
                    step.completed = true;
                }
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
            let mut start = MachineChange::new(duration, &self.slots[3..4]);
            if allow(
                ContainerAction::BrewingStart,
                &ingredient.unwrap().id,
                &mut start,
            ) {
                self.data[0] = start.value.max(0);
                self.data[2] = start.total.max(1);
            } else {
                self.data[0] = duration;
                self.data[2] = duration;
            }
            self.ingredient = ingredient.map(|i| i.id.clone());
            step.changed = true;
        }
        step.sleeping = !step.changed;
        step
    }
}

#[test]
fn patched_brewing_fuel_controls_charges_and_batch_duration() -> io::Result<()> {
    let registry = crate::registry::component_test_registry();
    let item = Item::new("stone", 1)?;
    let input = PotionIngredient {
        choice: None,
        items: vec![item.id.clone()],
        predicate: None,
    };
    let mut tables = Brewing {
        bottles: HashSet::from([item.id.clone()]),
        reagents: HashSet::from([item.id.clone()]),
        rules: Some(vec![BrewingRule {
            input: input.clone(),
            reagent: input,
            output: item.clone(),
        }]),
        mixes: Default::default(),
        providers: Default::default(),
        fuels: Default::default(),
        remainders: Default::default(),
        potions: Default::default(),
        live: None,
        registry: None,
    };
    assert!(!tables.is_fuel(&item));
    let fuel = crate::crafting::recipe_result(&serde_json::json!({
        "id": "stone",
        "components": {"minecraft:brewing_fuel": {"uses": 3, "speed_multiplier": 4.0}}
    }), &registry)?;
    for has_default in [false, true] {
        if has_default {
            tables.fuels.insert(item.id.clone(), Fuel {
                item: item.id.clone(),
                uses: 20,
                speed: 1.,
            });
        }
        let mut stand = BrewingStand::default();
        let slots = [Some(item.clone()), None, None, Some(item.clone()), Some(fuel.clone())];
        stand.set_slots(&slots, &tables, &registry)?;
        assert!(stand.tick(&tables).changed);
        assert_eq!(stand.data(), [100, 2, 100, 3]);
        assert!(stand.slots()[4].is_none());
        let saved = stand.to_nbt([0, 64, 0], &registry)?;
        let restored = BrewingStand::from_nbt(&saved, &registry)?;
        assert!(restored.compatible_copy(&tables));
        assert_eq!(restored.data(), stand.data());
    }
    Ok(())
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
    let step = stand.tick_with_event(&tables, |action, item, change| {
        assert_eq!(action, crate::play::ContainerAction::Brew);
        assert_eq!((item, change.value), (ingredient.id.as_str(), 4));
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

#[test]
#[ignore = "requires the vanilla brewing and registry snapshots"]
fn brewing_edits_fuel_start_and_all_result_slots() -> io::Result<()> {
    use crate::play::ContainerAction::*;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let tables = Brewing::load(VANILLA_BREWING, &registry)?;
    let mut potion = Item::new("potion", 1)?;
    potion.set_potion("awkward", &registry)?;
    let fuel = Item::new("blaze_powder", 3)?;
    let mut stand = BrewingStand {
        slots: [
            Some(potion.clone()),
            None,
            Some(potion),
            Some(Item::new("sugar", 2)?),
            Some(fuel.clone()),
        ],
        ..Default::default()
    };
    let before = stand.clone();
    stand.tick_with_event(&tables, |action, _, _| action != BrewingFuel);
    assert_eq!(stand, before);
    stand.tick_with_event(&tables, |action, _, change| {
        match action {
            BrewingFuel => {
                change.value = 5;
                change.consuming = false;
            }
            BrewingStart => {
                change.value = 1;
                change.total = 90;
            }
            _ => unreachable!(),
        }
        true
    });
    assert_eq!(stand.data(), [1, 4, 90, 5]);
    let result = Item::new("glass_bottle", 3)?;
    let step = stand.tick_with_event(&tables, |action, _, change| {
        assert_eq!(action, Brew);
        assert_eq!(change.inputs, before.slots());
        assert_eq!(
            change.results[0].as_ref().unwrap().base_potion().as_deref(),
            Some("minecraft:swiftness")
        );
        assert_eq!(change.results[1], None);
        change.results = vec![None, Some(result.clone())];
        true
    });
    assert!(step.completed);
    assert_eq!(
        stand.slots(),
        &[
            None,
            Some(result),
            None,
            Some(Item::new("sugar", 1)?),
            Some(fuel)
        ]
    );
    let saved = stand.to_nbt([0, 64, 0], &registry)?;
    let mut restored = BrewingStand::from_nbt(&saved, &registry)?;
    assert_eq!(restored, stand);
    let mut slots = restored.slots().clone();
    slots[1].as_mut().unwrap().count = 2;
    assert!(restored.set_slots(&slots, &tables, &registry)?);
    assert!(
        restored
            .set_slots(stand.slots(), &tables, &registry)
            .is_err()
    );
    Ok(())
}
