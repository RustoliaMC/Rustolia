use super::Key;

pub struct PaperPotionMix<I, Input, Ingredient> {
    pub result: I,
    pub input: Input,
    pub ingredient: Ingredient,
}

impl<I: Clone, Input: Fn(&I) -> bool, Ingredient: Fn(&I) -> bool>
    PaperPotionMix<I, Input, Ingredient>
{
    pub fn brew(&self, input: &I, ingredient: &I) -> Option<I> {
        ((self.input)(input) && (self.ingredient)(ingredient)).then(|| self.result.clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PotionError {
    AlreadyModified,
    UnknownType,
    WrongThread,
}

pub struct PaperPotionBrewer<T> {
    recipes: Vec<(Key, T)>,
}

impl<T> PaperPotionBrewer<T> {
    pub fn new(recipes: Vec<(Key, T)>) -> Self {
        Self { recipes }
    }

    pub fn recipes(&self) -> &[(Key, T)] {
        &self.recipes
    }

    pub fn reset(
        &mut self,
        global_tick_thread: bool,
        registry: impl IntoIterator<Item = (Key, T)>,
    ) -> Result<(), PotionError> {
        if !global_tick_thread {
            return Err(PotionError::WrongThread);
        }
        self.recipes = registry.into_iter().collect();
        Ok(())
    }
}

pub fn effects<'a, E: 'a>(
    key: &Key,
    upgraded: bool,
    extended: bool,
    lookup: impl FnOnce(&Key) -> Option<&'a [E]>,
) -> Result<&'a [E], PotionError> {
    let (namespace, path) = key.parts();
    if path.starts_with("strong_") || path.starts_with("long_") {
        return Err(PotionError::AlreadyModified);
    }
    let prefix = if upgraded {
        "strong_"
    } else if extended {
        "long_"
    } else {
        ""
    };
    let key =
        Key::parse(&format!("{namespace}:{prefix}{path}")).map_err(|_| PotionError::UnknownType)?;
    lookup(&key).ok_or(PotionError::UnknownType)
}
