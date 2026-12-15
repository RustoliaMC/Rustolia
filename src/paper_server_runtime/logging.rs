use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

impl Stream {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Stdout => "[STDOUT] ",
            Self::Stderr => "[STDERR] ",
        }
    }
}

pub struct SysoutCatcher {
    pub suppress_nags: bool,
    pub timeout: Option<Duration>,
    pub interval: Option<u64>,
    records: HashMap<String, (Instant, u64)>,
}

impl Default for SysoutCatcher {
    fn default() -> Self {
        Self {
            suppress_nags: false,
            timeout: Some(Duration::from_secs(300)),
            interval: Some(200),
            records: HashMap::new(),
        }
    }
}

pub trait LogHost {
    fn write(&mut self, plugin: Option<&str>, stream: Stream, message: &str);
    fn nag(&mut self, plugin: &str);
    fn reset_loggers(&mut self);
    fn flush_appenders(&mut self);
    fn terminal_hooks(&mut self);
    fn close_terminal(&mut self);
}

impl SysoutCatcher {
    pub fn println(
        &mut self,
        host: &mut impl LogHost,
        source: Option<&str>,
        caller: &str,
        stream: Stream,
        message: &str,
        now: Instant,
    ) {
        let context = source.map_or_else(|| format!("[{caller}] "), |_| String::new());
        host.write(
            source,
            stream,
            &format!("{}{context}{message}", stream.prefix()),
        );
        let Some(plugin) = source.filter(|_| !self.suppress_nags) else {
            return;
        };
        let interval = self.interval.filter(|&value| value > 0);
        let timeout = self.timeout.filter(|value| !value.is_zero());
        if interval.is_none() && timeout.is_none() {
            host.nag(plugin);
            return;
        }
        match self.records.entry(plugin.into()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((now, 0));
                host.nag(plugin);
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                let (last, count) = entry.get_mut();
                *count = count.saturating_add(1);
                if interval.is_some_and(|limit| *count >= limit)
                    || timeout.is_some_and(|limit| now.saturating_duration_since(*last) >= limit)
                {
                    *last = now;
                    *count = 0;
                    host.nag(plugin);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogShutdown {
    #[default]
    Unregistered,
    Hooked,
    Unhooked,
    Complete,
}

impl LogShutdown {
    pub fn hook(&mut self) -> bool {
        if *self != Self::Unregistered {
            return false;
        }
        *self = Self::Hooked;
        true
    }
    pub fn unhook(&mut self) -> bool {
        if *self != Self::Hooked {
            return false;
        }
        *self = Self::Unhooked;
        true
    }
    pub fn shutdown(&mut self, host: &mut impl LogHost) {
        if *self == Self::Complete {
            return;
        }
        host.reset_loggers();
        host.flush_appenders();
        host.terminal_hooks();
        host.close_terminal();
        *self = Self::Complete;
    }
}
