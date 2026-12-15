//! Scoreboard argument parsing and execution-time lookup.

use super::{
    Argument, Reader, Result, SyntaxError,
    basic::java_uuid,
    selector::{EntitySelection, score_selector},
};
use crate::{
    commands::{ScoreCriterion, ScoreOperation, TEAM_COLORS},
    registry::RegistrySnapshot,
};

pub struct ObjectiveArgument;
pub struct ObjectiveCriteriaArgument<'a> {
    pub registry: &'a RegistrySnapshot,
}
pub struct TeamArgument;
pub struct TeamColorArgument;
pub struct ScoreboardSlotArgument;
pub struct OperationArgument;

impl Argument for ObjectiveArgument {
    type Output = String;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<String> {
        Ok(reader.read_unquoted().into())
    }
}

impl ObjectiveArgument {
    pub fn resolve<T>(
        name: &str,
        lookup: impl FnOnce(&str) -> Option<T>,
        is_read_only: impl FnOnce(&T) -> bool,
        writable: bool,
    ) -> Result<T> {
        let objective = lookup(name)
            .ok_or_else(|| SyntaxError::plain("arguments.objective.notFound", vec![name.into()]))?;
        if writable && is_read_only(&objective) {
            return Err(SyntaxError::plain(
                "arguments.objective.readonly",
                vec![name.into()],
            ));
        }
        Ok(objective)
    }
}

impl Argument for ObjectiveCriteriaArgument<'_> {
    type Output = String;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<String> {
        let start = reader.offset();
        let id = reader.take_while(|ch| ch != ' ');
        let statistics = self.registry.statistics();
        ScoreCriterion::parse(id, &statistics)
            .and_then(|criterion| criterion.canonical(id, &statistics))
            .ok_or_else(|| {
                reader.reset(start);
                reader.error("argument.criteria.invalid", vec![id.into()])
            })
    }
}

impl Argument for TeamArgument {
    type Output = String;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<String> {
        Ok(reader.read_unquoted().into())
    }
}

impl TeamArgument {
    pub fn resolve<T>(name: &str, lookup: impl FnOnce(&str) -> Option<T>) -> Result<T> {
        lookup(name).ok_or_else(|| SyntaxError::plain("team.notFound", vec![name.into()]))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TeamColor(u8);

impl TeamColor {
    pub fn name(self) -> &'static str {
        TEAM_COLORS[self.0 as usize]
    }

    pub fn id(self) -> u8 {
        self.0
    }

    pub fn by_name(name: &str) -> Option<Self> {
        TEAM_COLORS
            .iter()
            .position(|value| *value == name)
            .map(|id| Self(id as u8))
    }
}

impl Argument for TeamColorArgument {
    type Output = TeamColor;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<TeamColor> {
        let name = reader.read_unquoted();
        TeamColor::by_name(name)
            .ok_or_else(|| reader.error("argument.color.invalid", vec![name.into()]))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScoreboardSlot {
    List,
    Sidebar,
    BelowName,
    Team(TeamColor),
}

impl ScoreboardSlot {
    pub fn id(self) -> u8 {
        match self {
            Self::List => 0,
            Self::Sidebar => 1,
            Self::BelowName => 2,
            Self::Team(color) => 3 + color.id(),
        }
    }
}

impl Argument for ScoreboardSlotArgument {
    type Output = ScoreboardSlot;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ScoreboardSlot> {
        let name = reader.read_unquoted();
        match name {
            "list" => Ok(ScoreboardSlot::List),
            "sidebar" => Ok(ScoreboardSlot::Sidebar),
            "below_name" => Ok(ScoreboardSlot::BelowName),
            _ => name
                .strip_prefix("sidebar.team.")
                .and_then(TeamColor::by_name)
                .map(ScoreboardSlot::Team)
                .ok_or_else(|| {
                    reader.error("argument.scoreboardDisplaySlot.invalid", vec![name.into()])
                }),
        }
    }
}

impl OperationArgument {
    pub const OPERATIONS: [ScoreOperation; 9] = [
        ScoreOperation::Assign,
        ScoreOperation::Add,
        ScoreOperation::Subtract,
        ScoreOperation::Multiply,
        ScoreOperation::Divide,
        ScoreOperation::Modulo,
        ScoreOperation::Min,
        ScoreOperation::Max,
        ScoreOperation::Swap,
    ];

    pub fn apply(operation: ScoreOperation, target: &mut i32, source: &mut i32) -> Result<()> {
        if operation == ScoreOperation::Swap {
            std::mem::swap(target, source);
        } else {
            *target = operation
                .apply(*target, *source)
                .ok_or_else(|| SyntaxError::plain("arguments.operation.div0", vec![]))?;
        }
        Ok(())
    }
}

impl Argument for OperationArgument {
    type Output = ScoreOperation;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ScoreOperation> {
        if reader.peek().is_none() {
            return Err(reader.error("arguments.operation.invalid", vec![]));
        }
        let symbol = reader.take_while(|ch| ch != ' ');
        Self::OPERATIONS
            .into_iter()
            .find(|operation| operation.symbol() == symbol)
            .ok_or_else(|| SyntaxError::plain("arguments.operation.invalid", vec![]))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScoreHolderArgument {
    pub multiple: bool,
    pub allow_selectors: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScoreHolder {
    Selector(EntitySelection),
    Wildcard,
    Name(String),
    Uuid { id: [u8; 16], fallback: String },
}

impl ScoreHolder {
    pub fn resolve<T>(
        self,
        tracked: impl FnOnce() -> Vec<T>,
        select: impl FnOnce(EntitySelection) -> Result<Vec<T>>,
        by_uuid: impl FnOnce([u8; 16]) -> Vec<T>,
        by_name: impl FnOnce(&str) -> Option<T>,
        name_only: impl FnOnce(String) -> T,
    ) -> Result<Vec<T>> {
        match self {
            Self::Selector(selector) => {
                let matches = select(selector)?;
                if matches.is_empty() {
                    return Err(SyntaxError::plain(
                        "argument.entity.notfound.entity",
                        vec![],
                    ));
                }
                Ok(matches)
            }
            Self::Wildcard => {
                let matches = tracked();
                if matches.is_empty() {
                    return Err(SyntaxError::plain("argument.scoreHolder.empty", vec![]));
                }
                Ok(matches)
            }
            Self::Uuid { id, fallback } => {
                let matches = by_uuid(id);
                Ok(if matches.is_empty() {
                    vec![name_only(fallback)]
                } else {
                    matches
                })
            }
            Self::Name(name) => {
                let player = if name.starts_with('#') {
                    None
                } else {
                    by_name(&name)
                };
                Ok(vec![player.unwrap_or_else(|| name_only(name))])
            }
        }
    }
}

impl Argument for ScoreHolderArgument {
    type Output = ScoreHolder;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<ScoreHolder> {
        if reader.peek() == Some('@') {
            return score_selector(reader, self.multiple, self.allow_selectors)
                .map(ScoreHolder::Selector);
        }
        let name = reader.take_while(|ch| ch != ' ');
        if name == "*" {
            return Ok(ScoreHolder::Wildcard);
        }
        if let Some(id) = java_uuid(name) {
            return Ok(ScoreHolder::Uuid {
                id,
                fallback: name.into(),
            });
        }
        Ok(ScoreHolder::Name(name.into()))
    }
}
