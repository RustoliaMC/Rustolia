//! StopwatchCommand uses monotonic server uptime, including frozen ticks.
//! Run the supplier on the global owner before building any network reply.
use super::{Time, World};
use crate::commands::StopwatchCommand;
use crate::nbt::{Compound, Tag};
use crate::stopwatches::Stopwatches;
use std::io;

#[derive(Clone, Copy)]
enum Outcome {
    Created,
    Restarted,
    Removed,
    Query(f64),
    Exists,
    Missing,
}

pub(in crate::play) struct Reply {
    id: String,
    outcome: Outcome,
    result: Option<i32>,
}

// Java narrows to int after the multiplication. In particular, with a
// scale of 1000, a query after 1001 ms returns 1000, not 1001.
fn query(ms: i64, scale: f64) -> (f64, i32) {
    let seconds = ms as f64 / 1000.0;
    (seconds, (seconds * scale) as i32)
}

fn execute(watches: &mut Stopwatches, now: i64, action: &StopwatchCommand) -> Reply {
    use StopwatchCommand::*;
    let (id, outcome, result) = match action {
        Create(id) if watches.add(id, now) => (id, Outcome::Created, Some(1)),
        Create(id) => (id, Outcome::Exists, None),
        Restart(id) if watches.restart(id, now) => (id, Outcome::Restarted, Some(1)),
        Remove(id) if watches.remove(id) => (id, Outcome::Removed, Some(1)),
        Query(id, scale) if let Some(ms) = watches.elapsed_ms(id, now) => {
            let (seconds, result) = query(ms, *scale);
            (id, Outcome::Query(seconds), Some(result))
        }
        Query(id, _) | Restart(id) | Remove(id) => (id, Outcome::Missing, None),
    };
    Reply {
        id: id.clone(),
        outcome,
        result,
    }
}

impl Time {
    pub(in crate::play) fn stopwatch_matches(
        &self,
        id: &str,
        min: Option<f64>,
        max: Option<f64>,
    ) -> Option<bool> {
        let state = self.0.lock().unwrap();
        let ms = state.stopwatches.elapsed_ms(id, state.now_ms())?;
        let seconds = ms as f64 / 1000.0;
        Some(min.is_none_or(|min| seconds >= min) && max.is_none_or(|max| seconds <= max))
    }

    pub(in crate::play) fn stopwatch_snapshot(&self) -> Option<crate::stopwatches::Snapshot> {
        let state = self.0.lock().unwrap();
        state.stopwatches.snapshot(state.now_ms())
    }

    pub(in crate::play) fn stopwatch(
        &self,
        world: &World,
        action: StopwatchCommand,
    ) -> io::Result<Reply> {
        let apply = move |time: &Time| {
            let mut state = time.0.lock().unwrap();
            let now = state.now_ms();
            Ok(execute(&mut state.stopwatches, now, &action))
        };
        if world.live.owns_global() && !world.live.is_stopped() {
            return apply(self);
        }
        self.on_global(world, apply)
    }
}

impl Reply {
    pub(in crate::play) fn failed(&self) -> bool {
        matches!(self.outcome, Outcome::Exists | Outcome::Missing)
    }

    pub(in crate::play) fn component(self) -> Tag {
        if self.failed() {
            return super::global_failure(self.text());
        }
        let mut args = vec![Tag::String(self.id.into())];
        let key = match self.outcome {
            Outcome::Created => "commands.stopwatch.create.success",
            Outcome::Restarted => "commands.stopwatch.restart.success",
            Outcome::Removed => "commands.stopwatch.remove.success",
            Outcome::Query(seconds) => {
                args.push(Tag::Double(seconds.to_bits()));
                "commands.stopwatch.query"
            }
            Outcome::Exists | Outcome::Missing => unreachable!(),
        };
        let mut component = Compound::new();
        component.insert("translate", Tag::String(key.into()));
        component.insert("with", Tag::List(args));
        Tag::Compound(component)
    }

    fn text(&self) -> String {
        let id = &self.id;
        match self.outcome {
            Outcome::Created => format!("Created stopwatch '{id}'"),
            Outcome::Restarted => format!("Restarted stopwatch '{id}'"),
            Outcome::Removed => format!("Removed stopwatch '{id}'"),
            Outcome::Query(seconds) => {
                // The smallest nonzero duration is 0.001s. Java changes to
                // scientific notation at 10^7 and always shows a fraction.
                let duration = if seconds.abs() >= 1e7 {
                    let number = format!("{seconds:E}");
                    let (base, exponent) = number.split_once('E').unwrap();
                    if base.contains('.') {
                        number
                    } else {
                        format!("{base}.0E{exponent}")
                    }
                } else {
                    format!("{seconds:?}")
                };
                format!("Stopwatch '{id}' has run for {duration}s")
            }
            Outcome::Exists => format!("Stopwatch '{id}' already exists"),
            Outcome::Missing => format!("Stopwatch '{id}' does not exist"),
        }
    }

    pub(super) fn console_result(self, result: &mut Option<i32>) -> io::Result<String> {
        *result = self.result;
        self.console()
    }

    pub(super) fn console(self) -> io::Result<String> {
        let text = self.text();
        if self.failed() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, text));
        }
        Ok(text)
    }
}

#[cfg(test)]
mod comparison;
