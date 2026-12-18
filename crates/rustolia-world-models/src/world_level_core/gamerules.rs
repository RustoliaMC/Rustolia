//! Game-rule category registration and typed visitors.

use std::fmt;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct GameRuleCategory(String);

impl GameRuleCategory {
    pub const BUILTIN_NAMES: [&str; 7] = [
        "player", "mobs", "spawning", "drops", "updates", "chat", "misc",
    ];

    pub fn id(&self) -> &str {
        &self.0
    }

    pub fn label(&self) -> String {
        format!("gamerule.category.{}", self.0.replace(':', "."))
    }
}

#[derive(Clone, Debug)]
pub struct GameRuleCategories(Vec<GameRuleCategory>);

impl Default for GameRuleCategories {
    fn default() -> Self {
        Self(
            GameRuleCategory::BUILTIN_NAMES
                .map(|name| GameRuleCategory(format!("minecraft:{name}")))
                .into(),
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DuplicateCategory(pub String);

impl fmt::Display for DuplicateCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Category '{}' is already registered.", self.0)
    }
}

impl std::error::Error for DuplicateCategory {}

impl GameRuleCategories {
    pub fn register(
        &mut self,
        id: impl Into<String>,
    ) -> Result<GameRuleCategory, DuplicateCategory> {
        let id = id.into();
        let id = if id.contains(':') {
            id
        } else {
            format!("minecraft:{id}")
        };
        if self.0.iter().any(|category| category.id() == id) {
            return Err(DuplicateCategory(id));
        }
        let category = GameRuleCategory(id);
        self.0.push(category.clone());
        Ok(category)
    }

    pub fn categories(&self) -> &[GameRuleCategory] {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameRule<T> {
    pub id: String,
    pub category: GameRuleCategory,
    pub default: T,
}

pub trait GameRuleTypeVisitor {
    fn visit<T>(&mut self, _rule: &GameRule<T>) {}
    fn visit_boolean(&mut self, _rule: &GameRule<bool>) {}
    fn visit_integer(&mut self, _rule: &GameRule<i32>) {}
}

impl GameRule<bool> {
    pub fn accept(&self, visitor: &mut impl GameRuleTypeVisitor) {
        visitor.visit(self);
        visitor.visit_boolean(self);
    }
}

impl GameRule<i32> {
    pub fn accept(&self, visitor: &mut impl GameRuleTypeVisitor) {
        visitor.visit(self);
        visitor.visit_integer(self);
    }
}
