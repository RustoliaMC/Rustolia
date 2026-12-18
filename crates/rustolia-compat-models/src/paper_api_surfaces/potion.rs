use super::{Key, Keyed};
use std::{
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

type Matcher<T> = Arc<dyn Fn(&T) -> bool + Send + Sync + 'static>;

#[derive(Clone)]
pub struct PredicateRecipeChoice<T>(pub Matcher<T>);

impl<T> PredicateRecipeChoice<T> {
    pub fn new(predicate: impl Fn(&T) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(predicate))
    }
    pub fn test(&self, value: &T) -> bool {
        (self.0)(value)
    }
    pub fn item_stack(&self) -> Result<T, NoRepresentative> {
        Err(NoRepresentative)
    }
}
impl<T> PartialEq for PredicateRecipeChoice<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl<T> Eq for PredicateRecipeChoice<T> {}
impl<T> Hash for PredicateRecipeChoice<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).cast::<()>().hash(state);
    }
}
impl<T> fmt::Debug for PredicateRecipeChoice<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PredicateRecipeChoice")
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoRepresentative;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RecipeChoice<T> {
    Exact(Vec<T>),
    Predicate {
        test: PredicateRecipeChoice<T>,
        icon: T,
    },
}

impl<T: PartialEq> RecipeChoice<T> {
    pub fn test(&self, value: &T) -> bool {
        match self {
            Self::Exact(items) => items.contains(value),
            Self::Predicate { test, .. } => test.test(value),
        }
    }
    pub fn representative(&self) -> Option<&T> {
        match self {
            Self::Exact(items) => items.first(),
            Self::Predicate { icon, .. } => Some(icon),
        }
    }
}

/// A keyed brewing recipe with independently owned copies of the API values.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PotionMix<T, C> {
    key: Key,
    result: T,
    input: C,
    ingredient: C,
}
impl<T: Clone, C: Clone> PotionMix<T, C> {
    pub fn new(key: Key, result: &T, input: &C, ingredient: &C) -> Self {
        Self {
            key,
            result: result.clone(),
            input: input.clone(),
            ingredient: ingredient.clone(),
        }
    }
    pub fn result(&self) -> T {
        self.result.clone()
    }
    pub fn input(&self) -> C {
        self.input.clone()
    }
    pub fn ingredient(&self) -> C {
        self.ingredient.clone()
    }
}

impl<T> PotionMix<T, RecipeChoice<T>> {
    pub fn create_predicate_choice(
        predicate: impl Fn(&T) -> bool + Send + Sync + 'static,
        create_stone: impl FnOnce() -> T,
    ) -> RecipeChoice<T> {
        RecipeChoice::Predicate {
            test: PredicateRecipeChoice::new(predicate),
            icon: create_stone(),
        }
    }
    pub fn matches(&self, input: &T, ingredient: &T) -> bool
    where
        T: PartialEq,
    {
        self.input.test(input) && self.ingredient.test(ingredient)
    }
}

impl<T: fmt::Debug, C: fmt::Debug> fmt::Display for PotionMix<T, C> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "PotionMix{{result={:?}, base={:?}, addition={:?}}}",
            self.result, self.input, self.ingredient
        )
    }
}

impl<T, C> Keyed for PotionMix<T, C> {
    fn key(&self) -> &Key {
        &self.key
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SuspiciousEffectEntry<E = Key> {
    pub effect: E,
    pub duration: i32,
}
impl<E> SuspiciousEffectEntry<E> {
    pub const fn new(effect: E, duration: i32) -> Self {
        Self { effect, duration }
    }
}
