//! Per-connection state from Paper KeepAlive and the Canvas alternative.
//! Time inputs use the same monotonic epoch and are expressed in nanoseconds.
use std::collections::VecDeque;

const SECOND: i64 = 1_000_000_000;
const MILLIS: i64 = 1_000_000;
const TIMEOUT: i64 = 30 * SECOND;

#[derive(Default)]
struct Average {
    samples: VecDeque<(i64, i64)>,
    sum: i64,
}

impl Average {
    fn update(&mut self, tx: i64, now: i64, interval: i64) {
        let elapsed = now - tx;
        self.samples.push_back((tx, elapsed));
        self.sum += elapsed;
        while self
            .samples
            .front()
            .is_some_and(|&(time, _)| tx - time > interval)
        {
            self.sum -= self.samples.pop_front().unwrap().1;
        }
    }

    fn millis(&self) -> i32 {
        (self.sum.checked_div(self.samples.len() as i64).unwrap_or(0) / MILLIS) as i32
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Accepted,
    Ignored,
    OutOfOrder,
    Unexpected,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Poll {
    pub challenge: Option<i64>,
    pub disconnect: bool,
}

pub struct KeepAlive {
    alternative: bool,
    last_tx: i64,
    pending: VecDeque<(i64, i64)>,
    short: Average,
    minute: Average,
    latency: i32,
}

impl KeepAlive {
    pub fn new(now: i64, alternative: bool) -> Self {
        Self {
            alternative,
            last_tx: now,
            pending: VecDeque::new(),
            short: Average::default(),
            minute: Average::default(),
            latency: 0,
        }
    }
    pub fn latency_ms(&self) -> i32 {
        self.latency
    }
    pub fn minute_latency_ms(&self) -> i32 {
        self.minute.millis()
    }

    /// Paper's copyForListenerHandoff keeps the transmit clock and both
    /// averages. A reply to the previous listener is no longer expected.
    pub(crate) fn handoff(&mut self) {
        self.pending.clear();
    }

    /// The default listener sends before checking the oldest transmission.
    /// The alternate listener checks its queue length before sending.
    pub fn poll(&mut self, now: i64) -> Poll {
        let mut challenge = None;
        if now - self.last_tx >= SECOND {
            self.last_tx = now;
            if self.alternative && self.pending.len() >= 30 {
                return Poll {
                    challenge,
                    disconnect: true,
                };
            }
            let id = now / MILLIS;
            self.pending.push_back((now, id));
            challenge = Some(id);
        }
        let disconnect = !self.alternative
            && self
                .pending
                .front()
                .is_some_and(|&(tx, _)| now - tx > TIMEOUT);
        Poll {
            challenge,
            disconnect,
        }
    }

    pub fn reply(&mut self, now: i64, id: i64) -> Reply {
        if self.alternative {
            if !self.pending.iter().any(|&(_, candidate)| candidate == id) {
                return Reply::Ignored;
            }
            let ping = (now / MILLIS - id) as i32;
            self.latency = self.latency.wrapping_mul(3).wrapping_add(ping) / 4;
            self.pending.clear();
        } else {
            let Some(index) = self
                .pending
                .iter()
                .position(|&(_, candidate)| candidate == id)
            else {
                return Reply::Unexpected;
            };
            let (tx, _) = self.pending.remove(index).unwrap();
            if index != 0 {
                return Reply::OutOfOrder;
            }
            self.short.update(tx, now, 5 * SECOND);
            self.minute.update(tx, now, 60 * SECOND);
            self.latency = self.short.millis();
        }
        Reply::Accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_second_cadence_with_different_reply_order_and_expiry_rules() {
        for alternate in [false, true] {
            let mut clock = KeepAlive::new(0, alternate);
            assert_eq!(clock.poll(SECOND - 1).challenge, None);
            assert_eq!(clock.poll(SECOND).challenge, Some(1000));
            assert_eq!(clock.poll(2 * SECOND).challenge, Some(2000));
            assert_eq!(
                clock.reply(2 * SECOND + 80 * MILLIS, 2000),
                if alternate {
                    Reply::Accepted
                } else {
                    Reply::OutOfOrder
                }
            );
            assert_eq!(
                clock.reply(2 * SECOND + 110 * MILLIS, 1000),
                if alternate {
                    Reply::Ignored
                } else {
                    Reply::Accepted
                }
            );
            assert_eq!(clock.latency_ms(), if alternate { 20 } else { 1110 });
            let mut clock = KeepAlive::new(0, alternate);
            for n in 1..=30 {
                assert!(!clock.poll(n * SECOND).disconnect);
            }
            assert_eq!(clock.poll(31 * SECOND).disconnect, alternate);
            if !alternate {
                assert!(clock.poll(31 * SECOND + 1).disconnect);
            }
        }
    }
}
