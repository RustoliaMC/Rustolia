//! Per-connection state from Paper KeepAlive and the Canvas alternative.
//! Time inputs use the same monotonic epoch and are expressed in nanoseconds.
use std::{collections::VecDeque, time::Duration};

const SECOND: i64 = 1_000_000_000;
const MILLIS: i64 = 1_000_000;
const TIMEOUT: i64 = 30 * SECOND;
const MAX_PENDING: usize = 30;

#[derive(Default)]
struct Average {
    samples: VecDeque<(i64, i64)>,
    sum: i64,
}

impl Average {
    fn update(&mut self, tx: i64, now: i64, interval: i64) {
        let elapsed = now - tx;
        let index = self.samples.partition_point(|&(time, _)| time <= tx);
        self.samples.insert(index, (tx, elapsed));
        self.sum += elapsed;
        let latest = self.samples.back().unwrap().0;
        while self
            .samples
            .front()
            .is_some_and(|&(time, _)| latest - time > interval)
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
    /// Legacy result retained for callers comparing historical traces.
    OutOfOrder,
    /// Legacy result retained for callers comparing historical traces.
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
    last_reply: i64,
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
            last_reply: now,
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

    pub(crate) fn restart_timeout(&mut self, now: i64) {
        self.handoff();
        self.last_reply = now;
    }

    pub(crate) fn remaining(&self, now: i64) -> Duration {
        Duration::from_nanos((TIMEOUT - (now - self.last_reply)).max(0) as u64)
    }

    pub fn poll(&mut self, now: i64) -> Poll {
        if self.remaining(now).is_zero() {
            return Poll {
                challenge: None,
                disconnect: true,
            };
        }
        while self
            .pending
            .front()
            .is_some_and(|&(tx, _)| now - tx >= TIMEOUT)
        {
            self.pending.pop_front();
        }
        let mut challenge = None;
        if now - self.last_tx >= SECOND {
            self.last_tx = now;
            if self.pending.len() == MAX_PENDING {
                self.pending.pop_front();
            }
            let id = now / MILLIS;
            self.pending.push_back((now, id));
            challenge = Some(id);
        }
        Poll {
            challenge,
            disconnect: false,
        }
    }

    pub fn reply(&mut self, now: i64, id: i64) -> Reply {
        if self.remaining(now).is_zero() {
            return Reply::Ignored;
        }
        let Some(index) = self
            .pending
            .iter()
            .position(|&(_, candidate)| candidate == id)
        else {
            return Reply::Ignored;
        };
        let (tx, _) = self.pending.remove(index).unwrap();
        if now - tx >= TIMEOUT {
            return Reply::Ignored;
        }
        self.last_reply = now;
        if self.alternative {
            let ping = (now / MILLIS - id) as i32;
            self.latency = self.latency.wrapping_mul(3).wrapping_add(ping) / 4;
        } else {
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
    fn out_of_order_replies_update_latency_and_duplicates_are_ignored() {
        for alternate in [false, true] {
            let mut clock = KeepAlive::new(0, alternate);
            assert_eq!(clock.poll(SECOND - 1).challenge, None);
            assert_eq!(clock.poll(SECOND).challenge, Some(1000));
            assert_eq!(clock.poll(2 * SECOND).challenge, Some(2000));
            assert_eq!(clock.reply(2 * SECOND + 80 * MILLIS, 2000), Reply::Accepted);
            assert_eq!(clock.reply(2 * SECOND + 90 * MILLIS, 2000), Reply::Ignored);
            assert_eq!(
                clock.reply(2 * SECOND + 110 * MILLIS, 1000),
                Reply::Accepted
            );
            assert_eq!(clock.latency_ms(), if alternate { 292 } else { 595 });
        }
    }

    #[test]
    fn only_a_matching_reply_refreshes_the_timeout() {
        for alternate in [false, true] {
            let mut clock = KeepAlive::new(0, alternate);
            clock.poll(SECOND);
            assert_eq!(clock.reply(2 * SECOND, 1000), Reply::Accepted);
            assert!(!clock.poll(TIMEOUT).disconnect);
            assert_eq!(clock.reply(TIMEOUT, 1000), Reply::Ignored);
            assert_eq!(clock.reply(TIMEOUT + SECOND, -1), Reply::Ignored);
            assert!(!clock.poll(TIMEOUT + 2 * SECOND - 1).disconnect);
            assert!(clock.poll(TIMEOUT + 2 * SECOND).disconnect);
        }
    }

    #[test]
    fn thirty_seconds_of_silence_times_out_in_both_modes() {
        for alternate in [false, true] {
            let mut clock = KeepAlive::new(0, alternate);
            for n in 1..30 {
                assert!(!clock.poll(n * SECOND).disconnect);
            }
            assert_eq!(clock.reply(TIMEOUT, 1000), Reply::Ignored);
            assert_eq!(
                clock.poll(TIMEOUT),
                Poll {
                    challenge: None,
                    disconnect: true
                }
            );
        }
    }

    #[test]
    fn handoff_clears_pending_ids_and_preserves_the_liveness_deadline() {
        let mut clock = KeepAlive::new(0, false);
        clock.poll(SECOND);
        assert_eq!(clock.reply(2 * SECOND, 1000), Reply::Accepted);
        clock.poll(3 * SECOND);
        clock.handoff();
        assert_eq!(clock.reply(4 * SECOND, 3000), Reply::Ignored);
        assert_eq!(clock.latency_ms(), 1000);
        assert!(clock.poll(32 * SECOND).disconnect);
        clock.restart_timeout(32 * SECOND);
        assert!(!clock.poll(33 * SECOND).disconnect);
    }

    #[test]
    fn expired_challenge_is_ignored_while_a_newer_reply_keeps_the_session_alive() {
        for alternate in [false, true] {
            let mut clock = KeepAlive::new(0, alternate);
            clock.poll(SECOND);
            clock.poll(20 * SECOND);
            assert_eq!(clock.reply(21 * SECOND, 20_000), Reply::Accepted);
            assert_eq!(clock.reply(31 * SECOND, 1000), Reply::Ignored);
            assert!(clock.poll(51 * SECOND).disconnect);
        }
    }

    #[test]
    fn pending_challenges_are_bounded_while_valid_replies_keep_the_session_alive() {
        for alternate in [false, true] {
            let mut clock = KeepAlive::new(0, alternate);
            for n in 1..90 {
                let now = n * SECOND;
                let poll = clock.poll(now);
                assert!(!poll.disconnect);
                if n % 10 == 0 {
                    assert_eq!(clock.reply(now, poll.challenge.unwrap()), Reply::Accepted);
                }
                assert!(clock.pending.len() <= MAX_PENDING);
            }
            assert_eq!(clock.reply(90 * SECOND, 1000), Reply::Ignored);
        }
    }
}
