use std::collections::{HashMap, HashSet};
use std::hash::Hash;

pub trait IngredientInfo<T> {
    fn accepts_item(&self, item: &T) -> bool;
}

impl<T, F: Fn(&T) -> bool> IngredientInfo<T> for F {
    fn accepts_item(&self, item: &T) -> bool {
        self(item)
    }
}

/// A multiset used for recipe-book placement. Picks leave the inventory intact.
///
/// Candidate order follows the accounting sequence, with the last entry filling
/// any gap left by a removed key. Item keys do not expose JVM hash-table order.
#[derive(Debug, Clone)]
pub struct StackedContents<T> {
    entries: Vec<(T, i32)>,
    indices: HashMap<T, usize>,
}

impl<T> Default for StackedContents<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            indices: HashMap::new(),
        }
    }
}

impl<T: Eq + Hash + Clone> StackedContents<T> {
    pub fn account(&mut self, item: T, count: i32) {
        let index = *self.indices.entry(item.clone()).or_insert_with(|| {
            let index = self.entries.len();
            self.entries.push((item, 0));
            index
        });
        self.entries[index].1 = self.entries[index].1.wrapping_add(count);
    }

    pub fn amount(&self, item: &T) -> i32 {
        self.indices
            .get(item)
            .map_or(0, |&index| self.entries[index].1)
    }

    pub fn clear(&mut self) {
        self.indices.clear();
        self.entries.clear();
    }

    fn remove_amount(&mut self, item: &T) -> Option<i32> {
        let index = self.indices.remove(item)?;
        let (_, count) = self.entries.swap_remove(index);
        if let Some((moved, _)) = self.entries.get(index) {
            self.indices.insert(moved.clone(), index);
        }
        Some(count)
    }

    pub fn result_upper_bound(&self, ingredients: &[impl IngredientInfo<T>]) -> i32 {
        ingredients
            .iter()
            .map(|ingredient| {
                self.entries
                    .iter()
                    .filter(|(item, count)| *count > 0 && ingredient.accepts_item(item))
                    .map(|(_, count)| *count)
                    .max()
                    .unwrap_or(0)
            })
            .min()
            .unwrap_or(i32::MAX)
    }

    pub fn try_pick(
        &self,
        ingredients: &[impl IngredientInfo<T>],
        amount: i32,
        output: Option<&mut dyn FnMut(&T)>,
    ) -> bool {
        if amount <= 0 {
            return true;
        }
        let picker = RecipePicker::new(&self.entries, ingredients);
        let Some(assignment) = picker.pick(amount) else {
            return false;
        };
        picker.emit(&assignment, output);
        true
    }

    pub fn try_pick_all(
        &self,
        ingredients: &[impl IngredientInfo<T>],
        max_size: i32,
        output: Option<&mut dyn FnMut(&T)>,
    ) -> i32 {
        let picker = RecipePicker::new(&self.entries, ingredients);
        let mut lo = 0_i64;
        let mut hi = i64::from(max_size.min(picker.upper_bound()).max(0));
        while lo < hi {
            let mid = lo + (hi - lo + 1) / 2;
            if picker.pick(mid as i32).is_some() {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo > 0 && output.is_some() {
            if let Some(assignment) = picker.pick(lo as i32) {
                picker.emit(&assignment, output);
            }
        }
        lo as i32
    }
}

struct RecipeItem<'a, T> {
    key: &'a T,
    amount: i32,
    connections: Vec<usize>,
}

struct RecipePicker<'a, T> {
    items: Vec<RecipeItem<'a, T>>,
    ingredients: usize,
}

struct SearchFrame {
    item: usize,
    incoming_ingredient: Option<usize>,
    next_edge: usize,
}

impl<'a, T> RecipePicker<'a, T> {
    fn new(entries: &'a [(T, i32)], ingredients: &[impl IngredientInfo<T>]) -> Self {
        let items = entries
            .iter()
            .filter(|(_, amount)| *amount > 0)
            .filter_map(|(key, amount)| {
                let connections: Vec<_> = ingredients
                    .iter()
                    .enumerate()
                    .filter_map(|(index, ingredient)| ingredient.accepts_item(key).then_some(index))
                    .collect();
                (!connections.is_empty()).then_some(RecipeItem {
                    key,
                    amount: *amount,
                    connections,
                })
            })
            .collect();
        Self {
            items,
            ingredients: ingredients.len(),
        }
    }

    fn upper_bound(&self) -> i32 {
        let mut max_counts = vec![0; self.ingredients];
        for item in &self.items {
            for &ingredient in &item.connections {
                max_counts[ingredient] = max_counts[ingredient].max(item.amount);
            }
        }
        max_counts.into_iter().min().unwrap_or(i32::MAX)
    }

    fn pick(&self, amount: i32) -> Option<Vec<usize>> {
        let mut assignment = vec![None; self.ingredients];
        let mut capacities: Vec<_> = self.items.iter().map(|item| item.amount / amount).collect();
        let mut seen_items = vec![false; self.items.len()];
        let mut seen_ingredients = vec![false; self.ingredients];
        let mut path = Vec::new();

        for _ in 0..self.ingredients {
            seen_items.fill(false);
            seen_ingredients.fill(false);
            // Canvas searches from available items and follows assigned edges backward.
            let root = (0..self.items.len()).find(|&root| {
                if capacities[root] == 0 {
                    return false;
                }
                seen_items[root] = true;
                path.clear();
                path.push(SearchFrame {
                    item: root,
                    incoming_ingredient: None,
                    next_edge: 0,
                });
                while let Some(frame) = path.last_mut() {
                    let item = frame.item;
                    let Some(&ingredient) = self.items[item].connections.get(frame.next_edge)
                    else {
                        path.pop();
                        continue;
                    };
                    frame.next_edge += 1;
                    if seen_ingredients[ingredient] || assignment[ingredient] == Some(item) {
                        continue;
                    }
                    seen_ingredients[ingredient] = true;
                    if let Some(assigned) = assignment[ingredient] {
                        if !seen_items[assigned] {
                            seen_items[assigned] = true;
                            path.push(SearchFrame {
                                item: assigned,
                                incoming_ingredient: Some(ingredient),
                                next_edge: 0,
                            });
                        }
                    } else {
                        let mut displaced = Some(ingredient);
                        for frame in path.iter().rev() {
                            if let Some(index) = displaced {
                                assignment[index] = Some(frame.item);
                            }
                            displaced = frame.incoming_ingredient;
                        }
                        return true;
                    }
                }
                false
            })?;
            capacities[root] -= 1;
        }
        assignment.into_iter().collect()
    }

    fn emit(&self, assignment: &[usize], output: Option<&mut dyn FnMut(&T)>) {
        if let Some(output) = output {
            for &item in assignment {
                output(self.items[item].key);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ItemOrExact<I, C> {
    Item(I),
    Exact {
        item: I,
        components: C,
        usable: bool,
    },
}

/// Supplies stack identity, effective components, and the inventory crafting filter.
/// The component key must include any flags that distinguish crafting usability.
pub trait CraftingStack {
    type Item: Eq + Hash + Clone;
    type Components: Eq + Hash + Clone;
    fn item(&self) -> &Self::Item;
    fn components(&self) -> &Self::Components;
    fn count(&self) -> i32;
    fn max_stack_size(&self) -> i32;
    fn components_patch_is_empty(&self) -> bool;
    fn is_damaged(&self) -> bool;
    fn is_enchanted(&self) -> bool;
    fn has_custom_name(&self) -> bool;
    fn is_empty(&self) -> bool {
        self.count() <= 0
    }
    fn usable_for_crafting(&self) -> bool {
        !self.is_damaged() && !self.is_enchanted() && !self.has_custom_name()
    }

    fn exact_key(&self) -> ItemOrExact<Self::Item, Self::Components> {
        ItemOrExact::Exact {
            item: self.item().clone(),
            components: self.components().clone(),
            usable: self.usable_for_crafting(),
        }
    }
}

pub type StackKey<S> = ItemOrExact<<S as CraftingStack>::Item, <S as CraftingStack>::Components>;
pub type StackPredicate<S> = Box<dyn Fn(&S) -> bool>;

impl<I, C> ItemOrExact<I, C> {
    pub fn accepts_regular(&self, accepts_item: impl FnOnce(&I) -> bool) -> bool {
        match self {
            Self::Item(item)
            | Self::Exact {
                item, usable: true, ..
            } => accepts_item(item),
            Self::Exact { usable: false, .. } => false,
        }
    }
}

struct Extras<S: CraftingStack> {
    exact: HashSet<StackKey<S>>,
    predicates: Vec<StackPredicate<S>>,
    regular_removed: HashMap<S::Item, i32>,
}

pub struct StackedItemContents<S: CraftingStack> {
    raw: StackedContents<StackKey<S>>,
    extras: Option<Extras<S>>,
}

impl<S: CraftingStack> Default for StackedItemContents<S> {
    fn default() -> Self {
        Self {
            raw: StackedContents::default(),
            extras: None,
        }
    }
}

impl<S: CraftingStack> StackedItemContents<S> {
    pub fn initialize_extras(
        &mut self,
        exact: &[S],
        predicates: Vec<StackPredicate<S>>,
        input: &[S],
    ) {
        let extras = self.extras.get_or_insert_with(|| Extras {
            exact: HashSet::new(),
            predicates: Vec::new(),
            regular_removed: HashMap::new(),
        });
        extras.exact = exact.iter().map(CraftingStack::exact_key).collect();
        extras.predicates = predicates;
        for stack in input.iter().filter(|stack| !stack.is_empty()) {
            if self.account_extra(stack, 1) {
                if let Some(old) = self
                    .raw
                    .remove_amount(&ItemOrExact::Item(stack.item().clone()))
                {
                    if let Some(extras) = &mut self.extras {
                        extras.regular_removed.insert(stack.item().clone(), old);
                    }
                }
            }
        }
    }

    pub fn reset_extras(&mut self) {
        if let Some(extras) = &mut self.extras {
            if !self.raw.entries.is_empty() {
                for key in extras.exact.drain() {
                    self.raw.remove_amount(&key);
                }
                for (key, count) in extras.regular_removed.drain() {
                    self.raw.account(ItemOrExact::Item(key), count);
                }
                extras.predicates.clear();
            }
        }
    }

    fn account_extra(&mut self, stack: &S, count: i32) -> bool {
        let Some(extras) = &self.extras else {
            return false;
        };
        let exact = stack.exact_key();
        if extras.predicates.iter().any(|predicate| predicate(stack))
            || extras.exact.contains(&exact)
        {
            self.raw.account(exact, count);
            return true;
        }
        false
    }

    pub fn account_simple_stack(&mut self, stack: &S) {
        if !self.account_extra(stack, stack.count().min(stack.max_stack_size()))
            && stack.usable_for_crafting()
        {
            self.account_stack(stack, stack.max_stack_size());
        }
    }

    pub fn account_stack(&mut self, stack: &S, max_count: i32) {
        if stack.is_empty() {
            return;
        }
        let count = max_count.min(stack.count());
        if stack.components_patch_is_empty() || !self.account_extra(stack, count) {
            self.raw
                .account(ItemOrExact::Item(stack.item().clone()), count);
        }
    }

    pub fn can_craft(
        &self,
        ingredients: Option<&[impl IngredientInfo<StackKey<S>>]>,
        amount: i32,
        output: Option<&mut dyn FnMut(&StackKey<S>)>,
    ) -> bool {
        ingredients.is_some_and(|ingredients| self.raw.try_pick(ingredients, amount, output))
    }

    pub fn biggest_craftable_stack(
        &self,
        ingredients: &[impl IngredientInfo<StackKey<S>>],
        max_size: i32,
        output: Option<&mut dyn FnMut(&StackKey<S>)>,
    ) -> i32 {
        self.raw.try_pick_all(ingredients, max_size, output)
    }

    pub fn clear(&mut self) {
        self.raw.clear();
    }
}
