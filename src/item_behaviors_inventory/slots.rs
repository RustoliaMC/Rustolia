use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{ItemProvider, ItemStack};

type Predicate<'a> = Rc<dyn Fn(&ItemStack) -> bool + 'a>;

#[derive(Clone)]
pub struct SlotSelector<'a> {
    predicate: Predicate<'a>,
    tracking: Vec<(Rc<Cell<usize>>, usize)>,
}

impl Default for SlotSelector<'_> {
    fn default() -> Self {
        Self::selecting(|_| true)
    }
}

impl<'a> SlotSelector<'a> {
    pub fn selecting(predicate: impl Fn(&ItemStack) -> bool + 'a) -> Self {
        Self {
            predicate: Rc::new(predicate),
            tracking: Vec::new(),
        }
    }

    pub fn empty() -> Self {
        Self::selecting(ItemStack::is_empty)
    }

    pub fn non_empty() -> Self {
        Self::selecting(|stack| !stack.is_empty())
    }

    pub fn tracking(mut self, count: Rc<Cell<usize>>) -> Self {
        self.tracking.push((count, usize::MAX));
        self
    }

    pub fn filter(self, predicate: impl Fn(&ItemStack) -> bool + 'a) -> Self {
        let previous = self.predicate;
        Self {
            predicate: Rc::new(move |stack| previous(stack) && predicate(stack)),
            tracking: self.tracking,
        }
    }

    pub fn limit(mut self, limit: usize) -> Self {
        if let Some((_, previous)) = self.tracking.last_mut() {
            *previous = (*previous).min(limit);
        } else {
            self.tracking.push((Rc::new(Cell::new(0)), limit));
        }
        self
    }

    pub fn try_select_slot(&self, stack: &ItemStack) -> bool {
        if self
            .tracking
            .iter()
            .rev()
            .any(|(count, limit)| count.get() >= *limit)
            || !(self.predicate)(stack)
        {
            return false;
        }
        for (count, _) in &self.tracking {
            count.set(count.get().saturating_add(1));
        }
        true
    }
}

pub trait SlotAccess {
    fn get(&self) -> ItemStack;
    fn set(&self, stack: ItemStack) -> bool;
}

/// A slot owning its stack, with a validator shared by all references to it.
pub struct OwnedSlot<'a> {
    stack: RefCell<ItemStack>,
    may_place: Predicate<'a>,
}

impl<'a> OwnedSlot<'a> {
    pub fn new(stack: ItemStack, may_place: impl Fn(&ItemStack) -> bool + 'a) -> Self {
        Self {
            stack: RefCell::new(stack),
            may_place: Rc::new(may_place),
        }
    }
}

impl SlotAccess for OwnedSlot<'_> {
    fn get(&self) -> ItemStack {
        self.stack.borrow().clone()
    }

    fn set(&self, stack: ItemStack) -> bool {
        if !(self.may_place)(&stack) {
            return false;
        }
        *self.stack.borrow_mut() = stack;
        true
    }
}

type SlotHandle<'a> = Rc<dyn SlotAccess + 'a>;
type SlotMapper<'a> = Rc<dyn Fn(&ItemStack) -> SlotCollection<'a> + 'a>;

#[derive(Clone)]
pub struct SlotCollection<'a>(Collection<'a>);

#[derive(Clone)]
enum Collection<'a> {
    Slots(Vec<SlotHandle<'a>>),
    Concat(Vec<SlotCollection<'a>>),
    Filtered(Box<SlotCollection<'a>>, Predicate<'a>),
    Limited(Box<SlotCollection<'a>>, usize),
    FlatMapped(Box<SlotCollection<'a>>, SlotMapper<'a>),
}

impl Default for SlotCollection<'_> {
    fn default() -> Self {
        Self::of(Vec::new())
    }
}

impl<'a> SlotCollection<'a> {
    pub fn of(slots: Vec<SlotHandle<'a>>) -> Self {
        Self(Collection::Slots(slots))
    }

    pub fn concat(terms: Vec<Self>) -> Self {
        Self(Collection::Concat(terms))
    }

    pub fn filter(self, predicate: impl Fn(&ItemStack) -> bool + 'a) -> Self {
        let predicate: Predicate<'a> = Rc::new(predicate);
        match self.0 {
            Collection::Filtered(inner, previous) => Self(Collection::Filtered(
                inner,
                Rc::new(move |stack| previous(stack) && predicate(stack)),
            )),
            inner => Self(Collection::Filtered(Box::new(Self(inner)), predicate)),
        }
    }

    pub fn limit(self, limit: usize) -> Self {
        match self.0 {
            Collection::Limited(inner, previous) => {
                Self(Collection::Limited(inner, previous.min(limit)))
            }
            inner => Self(Collection::Limited(Box::new(Self(inner)), limit)),
        }
    }

    pub fn flat_map(self, mapper: impl Fn(&ItemStack) -> Self + 'a) -> Self {
        Self(Collection::FlatMapped(Box::new(self), Rc::new(mapper)))
    }

    pub fn item_copies(&self) -> Box<dyn Iterator<Item = ItemStack> + '_> {
        match &self.0 {
            Collection::Slots(slots) => Box::new(slots.iter().map(|slot| slot.get())),
            Collection::Concat(terms) => Box::new(terms.iter().flat_map(Self::item_copies)),
            Collection::Filtered(inner, filter) => {
                Box::new(inner.item_copies().filter(move |stack| filter(stack)))
            }
            Collection::Limited(inner, limit) => Box::new(inner.item_copies().take(*limit)),
            Collection::FlatMapped(inner, mapper) => Box::new(
                inner
                    .item_copies()
                    .flat_map(move |stack| mapper(&stack).item_copies().collect::<Vec<_>>()),
            ),
        }
    }

    pub fn size(&self) -> usize {
        match &self.0 {
            Collection::Slots(slots) => slots.len(),
            Collection::Concat(terms) => {
                terms.iter().map(Self::size).fold(0, usize::saturating_add)
            }
            Collection::Limited(inner, limit) => inner.size().min(*limit),
            Collection::FlatMapped(inner, mapper) => inner
                .item_copies()
                .map(|stack| mapper(&stack).size())
                .fold(0, usize::saturating_add),
            Collection::Filtered(..) => self.item_copies().count(),
        }
    }

    pub fn replace_slot_items(
        &self,
        items: &mut dyn ItemProvider,
        selector: SlotSelector<'a>,
    ) -> usize {
        let mut count = 0;
        self.visit(selector, &mut |slot, selector| {
            if !items.has_next() {
                return false;
            }
            if selector.try_select_slot(&slot.get())
                && let Some(item) = items.next()
                && slot.set(item)
            {
                count += 1;
            }
            true
        });
        count
    }

    pub fn modify_slots(
        &self,
        selector: SlotSelector<'a>,
        mut modify: impl FnMut(&dyn SlotAccess),
    ) {
        self.visit(selector, &mut |slot, selector| {
            if selector.try_select_slot(&slot.get()) {
                modify(slot);
            }
            true
        });
    }

    fn visit(
        &self,
        selector: SlotSelector<'a>,
        visit: &mut dyn FnMut(&dyn SlotAccess, &SlotSelector<'a>) -> bool,
    ) -> bool {
        match &self.0 {
            Collection::Slots(slots) => slots.iter().all(|slot| visit(slot.as_ref(), &selector)),
            Collection::Concat(terms) => {
                terms.iter().all(|term| term.visit(selector.clone(), visit))
            }
            Collection::Filtered(inner, filter) => {
                let filter = Rc::clone(filter);
                inner.visit(selector.filter(move |stack| filter(stack)), visit)
            }
            Collection::Limited(inner, limit) => inner.visit(selector.limit(*limit), visit),
            Collection::FlatMapped(inner, mapper) => {
                inner.visit(SlotSelector::default(), &mut |slot, parent| {
                    !parent.try_select_slot(&slot.get())
                        || mapper(&slot.get()).visit(selector.clone(), visit)
                })
            }
        }
    }
}

pub struct CountingModifier<F> {
    modifier: F,
    updated_count: usize,
}

impl<F: FnMut(ItemStack) -> ItemStack> CountingModifier<F> {
    pub fn new(modifier: F) -> Self {
        Self {
            modifier,
            updated_count: 0,
        }
    }

    pub fn accept(&mut self, slot: &dyn SlotAccess) {
        if slot.set((self.modifier)(slot.get())) {
            self.updated_count += 1;
        }
    }

    pub fn updated_count(&self) -> usize {
        self.updated_count
    }
}

pub trait SlotSource<'a, C> {
    fn provide(&self, context: &C) -> SlotCollection<'a>;
}

impl<'a, C, F: Fn(&C) -> SlotCollection<'a>> SlotSource<'a, C> for F {
    fn provide(&self, context: &C) -> SlotCollection<'a> {
        self(context)
    }
}

pub struct TransformedSlotSource<S, F> {
    pub source: S,
    pub transform: F,
}

impl<'a, C, S: SlotSource<'a, C>, F: Fn(SlotCollection<'a>) -> SlotCollection<'a>> SlotSource<'a, C>
    for TransformedSlotSource<S, F>
{
    fn provide(&self, context: &C) -> SlotCollection<'a> {
        (self.transform)(self.source.provide(context))
    }
}
