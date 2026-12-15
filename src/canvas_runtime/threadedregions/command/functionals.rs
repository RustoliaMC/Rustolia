//! Fallible command closures.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSyntaxError {
    pub message: String,
    pub cursor: Option<usize>,
}

impl fmt::Display for CommandSyntaxError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.message)
    }
}

impl std::error::Error for CommandSyntaxError {}

pub type CommandResult<T> = Result<T, CommandSyntaxError>;
pub type CseBiConsumer<A, B> = dyn FnMut(A, B) -> CommandResult<()>;
pub type CseFunction<A, B> = dyn FnMut(A) -> CommandResult<B>;
pub type CseRunnable = dyn FnMut() -> CommandResult<()>;
pub type CseSupplier<T> = dyn FnMut() -> CommandResult<T>;
pub type CseTriObject2IntFunction<A, B, C> = dyn FnMut(A, B, C) -> CommandResult<i32>;
