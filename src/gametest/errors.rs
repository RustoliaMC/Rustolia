use std::{error::Error, fmt};

use crate::{chat::Component, phys::BlockPos};

use super::messages::translated;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameTestAssertException {
    pub message: Component,
    pub tick: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameTestAssertPosException {
    pub assertion: GameTestAssertException,
    pub absolute_pos: BlockPos,
    pub relative_pos: BlockPos,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameTestTimeoutException(pub Component);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownGameTestException(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExhaustedAttemptsException {
    pub attempts: i32,
    pub successes: i32,
    pub required_successes: i32,
    pub max_attempts: i32,
    pub cause: GameTestException,
}

impl fmt::Display for ExhaustedAttemptsException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Not enough successes: {} out of {} attempts. Required successes: {}. max attempts: {}.",
            self.successes, self.attempts, self.required_successes, self.max_attempts
        )
    }
}
impl Error for ExhaustedAttemptsException {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.cause)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameTestException {
    Assert(Box<GameTestAssertException>),
    Position(Box<GameTestAssertPosException>),
    Timeout(Box<GameTestTimeoutException>),
    Unknown(UnknownGameTestException),
}

pub type TestResult<T = ()> = Result<T, GameTestException>;

impl GameTestException {
    pub fn assertion(message: Component, tick: i32) -> Self {
        Self::Assert(Box::new(GameTestAssertException { message, tick }))
    }

    pub fn position(
        message: Component,
        tick: i32,
        absolute_pos: BlockPos,
        relative_pos: BlockPos,
    ) -> Self {
        Self::Position(Box::new(GameTestAssertPosException {
            assertion: GameTestAssertException { message, tick },
            absolute_pos,
            relative_pos,
        }))
    }

    pub fn timeout(message: Component) -> Self {
        Self::Timeout(Box::new(GameTestTimeoutException(message)))
    }
    pub fn unknown(message: impl Into<String>) -> Self {
        Self::Unknown(UnknownGameTestException(message.into()))
    }

    pub fn is_assertion(&self) -> bool {
        matches!(self, Self::Assert(_) | Self::Position(_))
    }

    pub fn description(&self) -> Component {
        match self {
            Self::Assert(error) => translated(
                "test.error.tick",
                vec![error.message.clone().into(), i64::from(error.tick).into()],
            ),
            Self::Position(error) => {
                let mut args = vec![error.assertion.message.clone().into()];
                args.extend(
                    error
                        .absolute_pos
                        .into_iter()
                        .chain(error.relative_pos)
                        .chain([error.assertion.tick])
                        .map(|n| i64::from(n).into()),
                );
                translated("test.error.position", args)
            }
            Self::Timeout(error) => error.0.clone(),
            Self::Unknown(error) => translated("test.error.unknown", vec![error.0.clone().into()]),
        }
    }
}

impl fmt::Display for GameTestException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::Unknown(error) = self {
            return error.0.fmt(f);
        }
        self.description().get_string().fmt(f)
    }
}
impl Error for GameTestException {}
