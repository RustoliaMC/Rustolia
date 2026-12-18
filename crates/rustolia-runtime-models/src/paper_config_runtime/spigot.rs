//! The three remaining Spigot helpers present in the pinned server.

use std::{
    fmt,
    io::{self, Read},
    path::Path,
    process::Command,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByteBudget {
    quota: u64,
    used: u64,
}

impl ByteBudget {
    pub const fn new(quota: u64) -> Self {
        Self { quota, used: 0 }
    }
    pub const fn used(&self) -> u64 {
        self.used
    }

    pub fn account(&mut self, bytes: usize) -> io::Result<()> {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        self.used = self.used.checked_add(bytes).filter(|total| *total <= self.quota)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!(
                "Tried to read NBT tag that was too big; tried to allocate: {} + {bytes} bytes where max allowed: {}",
                self.used, self.quota
            )))?;
        Ok(())
    }
}

pub struct LimitStream<R> {
    reader: R,
    budget: ByteBudget,
}

impl<R> LimitStream<R> {
    pub fn new(reader: R, budget: ByteBudget) -> Self {
        Self { reader, budget }
    }
    pub fn budget(&self) -> &ByteBudget {
        &self.budget
    }
    pub fn into_parts(self) -> (R, ByteBudget) {
        (self.reader, self.budget)
    }
}

impl<R: Read> LimitStream<R> {
    pub fn read_byte(&mut self) -> io::Result<Option<u8>> {
        let mut byte = [0];
        Ok((self.read(&mut byte)? != 0).then_some(byte[0]))
    }

    /// Java's byte-array overload delegates through the offset/length overload.
    pub fn read_array(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.budget.account(buffer.len())?;
        self.read(buffer)
    }

    pub fn read_range(
        &mut self,
        buffer: &mut [u8],
        offset: usize,
        length: usize,
    ) -> io::Result<usize> {
        self.budget.account(length)?;
        let range = offset
            .checked_add(length)
            .and_then(|end| buffer.get_mut(offset..end))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid buffer range"))?;
        self.reader.read(range)
    }
}

impl<R: Read> Read for LimitStream<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.budget.account(buffer.len())?;
        self.reader.read(buffer)
    }
}

pub const RESTART_PERMISSION: &str = "bukkit.command.restart";
pub const SPIGOT_PERMISSION: &str = "bukkit.command.spigot";
pub const RELOAD_WARNING: &str = "Please note that this command is not supported and may cause issues.\nIf you encounter any issues please use the /stop command to restart your server.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Red,
    Green,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedCommand {
    Restart,
    ReloadSpigot,
}

pub trait CommandHost {
    fn has_permission(&mut self, permission: &str) -> bool;
    fn send(&mut self, message: &str, color: Color);
    fn broadcast(&mut self, message: &str, color: Color);
    fn enqueue(&mut self, command: QueuedCommand);
    fn reload_spigot_global(&mut self) -> io::Result<()>;
    fn reload_spigot_worlds(&mut self) -> io::Result<()>;
    fn increment_reload_count(&mut self);
}

pub struct RestartCommand;

impl RestartCommand {
    pub const DESCRIPTION: &str = "Restarts the server";
    pub const USAGE: &str = "/restart";

    pub fn execute(host: &mut impl CommandHost) -> bool {
        if host.has_permission(RESTART_PERMISSION) {
            host.enqueue(QueuedCommand::Restart);
        }
        true
    }

    pub fn restart() -> std::result::Result<(), RestartUnsupported> {
        Err(RestartUnsupported)
    }

    /// Build the separately callable shutdown hook used by server shutdown.
    pub fn shutdown_hook(script: &str, os_name: &str) -> Option<Command> {
        let first = script.split(' ').next()?;
        if !Path::new(first).is_file() {
            return None;
        }
        let windows = os_name.to_ascii_lowercase().contains("win");
        let mut command = Command::new(if windows { "cmd" } else { "sh" });
        if windows {
            command.args(["/c", "start"]);
        }
        command.args(
            script
                .split([' ', '\t', '\r', '\n', '\x0c'])
                .filter(|arg| !arg.is_empty()),
        );
        Some(command)
    }

    pub fn add_shutdown_hook(script: &str, os_name: &str, register: impl FnOnce(Command)) -> bool {
        let Some(command) = Self::shutdown_hook(script, os_name) else {
            return false;
        };
        register(command);
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartUnsupported;

impl fmt::Display for RestartUnsupported {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Unsupported in region threading")
    }
}

impl std::error::Error for RestartUnsupported {}

pub struct SpigotCommand;

impl SpigotCommand {
    pub const DESCRIPTION: &str = "Spigot related commands";
    pub const USAGE: &str = "/spigot reload";

    pub fn execute(host: &mut impl CommandHost, args: &[&str]) -> bool {
        if !host.has_permission(SPIGOT_PERMISSION) {
            return true;
        }
        if args != ["reload"] {
            host.send("Usage: /spigot reload", Color::Red);
            return false;
        }
        host.broadcast(RELOAD_WARNING, Color::Red);
        host.enqueue(QueuedCommand::ReloadSpigot);
        true
    }
}

impl QueuedCommand {
    pub fn run(self, host: &mut impl CommandHost) -> io::Result<()> {
        match self {
            Self::Restart => RestartCommand::restart()
                .map_err(|error| io::Error::new(io::ErrorKind::Unsupported, error)),
            Self::ReloadSpigot => {
                host.reload_spigot_global()?;
                host.reload_spigot_worlds()?;
                host.increment_reload_count();
                host.broadcast("Reload complete.", Color::Green);
                Ok(())
            }
        }
    }
}
