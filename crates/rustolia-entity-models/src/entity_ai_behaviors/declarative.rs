//! Typed memory conditions and left-to-right trigger composition.

use super::{engine::*, world::Context};

pub trait Trigger {
    fn trigger(&mut self, context: &mut Context<'_>) -> bool;
}
impl<F: FnMut(&mut Context<'_>) -> bool> Trigger for F {
    fn trigger(&mut self, context: &mut Context<'_>) -> bool {
        self(context)
    }
}

pub struct OneShot {
    name: &'static str,
    status: Status,
    requirements: Vec<Requirement>,
    action: Box<dyn Trigger>,
}
impl Trigger for OneShot {
    fn trigger(&mut self, c: &mut Context<'_>) -> bool {
        self.action.trigger(c)
    }
}
impl BehaviorControl for OneShot {
    fn status(&self) -> Status {
        self.status
    }
    fn requirements(&self) -> Vec<Requirement> {
        self.requirements.clone()
    }
    fn try_start(&mut self, c: &mut Context<'_>) -> bool {
        if self.trigger(c) {
            self.status = Status::Running;
            true
        } else {
            false
        }
    }
    fn tick_or_stop(&mut self, c: &mut Context<'_>) {
        self.do_stop(c);
    }
    fn do_stop(&mut self, _: &mut Context<'_>) {
        self.status = Status::Stopped;
    }
    fn debug_string(&self) -> String {
        self.name.into()
    }
}

pub struct MemoryCondition<T> {
    key: MemoryKey<T>,
    requirement: Requirement,
}
impl<T: 'static> MemoryCondition<T> {
    pub fn present(key: MemoryKey<T>) -> Self {
        Self {
            key,
            requirement: key.present(),
        }
    }
    pub fn absent(key: MemoryKey<T>) -> Self {
        Self {
            key,
            requirement: key.absent(),
        }
    }
    pub fn registered(key: MemoryKey<T>) -> Self {
        Self {
            key,
            requirement: key.registered(),
        }
    }

    /// Captures the value used in this evaluation. Writes target the live slot.
    pub fn accessor(&self, memory: &Memories) -> Option<MemoryAccessor<T>>
    where
        T: Clone,
    {
        memory.check(self.requirement).then(|| MemoryAccessor {
            key: self.key,
            value: memory.get(self.key).cloned(),
        })
    }
}
pub struct MemoryAccessor<T> {
    key: MemoryKey<T>,
    value: Option<T>,
}
impl<T: 'static> MemoryAccessor<T> {
    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }
    pub fn set(&self, memory: &mut Memories, value: T) {
        memory.set(self.key, value);
    }
    pub fn set_or_erase(&self, memory: &mut Memories, value: Option<T>) {
        memory.set_or_erase(self.key, value);
    }
    pub fn set_with_expiry(&self, memory: &mut Memories, value: T, ttl: Tick) {
        memory.set_with_expiry(self.key, value, ttl);
    }
    pub fn erase(&self, memory: &mut Memories) {
        memory.erase(self.key);
    }
}

type Evaluation<T> = dyn FnMut(&mut Context<'_>) -> Option<T>;
pub struct BehaviorBuilder<T> {
    requirements: Vec<Requirement>,
    evaluate: Box<Evaluation<T>>,
}
impl<T: 'static> BehaviorBuilder<T> {
    pub fn point(value: T) -> Self
    where
        T: Clone,
    {
        Self {
            requirements: vec![],
            evaluate: Box::new(move |_| Some(value.clone())),
        }
    }
    pub fn from_fn(
        requirements: Vec<Requirement>,
        evaluate: impl FnMut(&mut Context<'_>) -> Option<T> + 'static,
    ) -> Self {
        Self {
            requirements,
            evaluate: Box::new(evaluate),
        }
    }
    pub fn run(&mut self, c: &mut Context<'_>) -> Option<T> {
        (self.evaluate)(c)
    }
    pub fn map<U: 'static>(mut self, mut f: impl FnMut(T) -> U + 'static) -> BehaviorBuilder<U> {
        BehaviorBuilder::from_fn(self.requirements.clone(), move |c| self.run(c).map(&mut f))
    }
    pub fn group<U: 'static>(mut self, mut rhs: BehaviorBuilder<U>) -> BehaviorBuilder<(T, U)> {
        let requirements = self
            .requirements
            .iter()
            .chain(&rhs.requirements)
            .copied()
            .collect();
        BehaviorBuilder::from_fn(requirements, move |c| Some((self.run(c)?, rhs.run(c)?)))
    }
    pub fn apply(
        mut self,
        name: &'static str,
        mut action: impl FnMut(T, &mut Context<'_>) -> bool + 'static,
    ) -> OneShot {
        OneShot {
            name,
            status: Status::Stopped,
            requirements: std::mem::take(&mut self.requirements),
            action: Box::new(move |c: &mut Context<'_>| {
                self.run(c).is_some_and(|value| action(value, c))
            }),
        }
    }
}
impl<T: Clone + 'static> BehaviorBuilder<MemoryAccessor<T>> {
    pub fn memory(condition: MemoryCondition<T>) -> Self {
        Self::from_fn(vec![condition.requirement], move |c| {
            condition.accessor(c.memory)
        })
    }
    pub fn present(key: MemoryKey<T>) -> Self {
        Self::memory(MemoryCondition::present(key))
    }
    pub fn absent(key: MemoryKey<T>) -> Self {
        Self::memory(MemoryCondition::absent(key))
    }
    pub fn registered(key: MemoryKey<T>) -> Self {
        Self::memory(MemoryCondition::registered(key))
    }
}
impl BehaviorBuilder<()> {
    pub fn if_triggered(mut trigger: impl Trigger + 'static) -> Self {
        Self::from_fn(vec![], move |c| trigger.trigger(c).then_some(()))
    }
    pub fn sequence(first: impl Trigger + 'static, mut second: OneShot) -> OneShot {
        let mut builder = Self::if_triggered(first);
        builder.requirements = second.requirements();
        builder.apply("Sequence", move |(), c| second.trigger(c))
    }
    pub fn trigger_if(predicate: impl FnMut(&mut Context<'_>) -> bool + 'static) -> OneShot {
        Self::if_triggered(predicate).apply("TriggerIf", |(), _| true)
    }
    pub fn checked(
        name: &'static str,
        requirements: impl IntoIterator<Item = Requirement>,
        mut action: impl FnMut(&mut Context<'_>) -> bool + 'static,
    ) -> OneShot {
        let requirements: Vec<_> = requirements.into_iter().collect();
        Self::from_fn(requirements.clone(), move |c| {
            requirements
                .iter()
                .all(|r| c.memory.check(*r))
                .then_some(())
        })
        .apply(name, move |(), c| action(c))
    }
}

pub type WeightedTriggers = ShufflingList<Box<dyn Trigger>>;
pub struct TriggerGate;
impl TriggerGate {
    pub fn trigger_one_shuffled(children: WeightedTriggers) -> OneShot {
        Self::create(children, OrderPolicy::Shuffled, RunningPolicy::RunOne)
    }
    pub fn create(
        mut children: WeightedTriggers,
        order: OrderPolicy,
        run: RunningPolicy,
    ) -> OneShot {
        BehaviorBuilder::checked("TriggerGate", [], move |c| {
            if order == OrderPolicy::Shuffled {
                // Canvas draws a sorted copy but traverses the original list.
                children.shuffled_order(c.world.shuffle_random());
            }
            for trigger in children.iter_mut() {
                if trigger.trigger(c) && run == RunningPolicy::RunOne {
                    break;
                }
            }
            true
        })
    }
}
