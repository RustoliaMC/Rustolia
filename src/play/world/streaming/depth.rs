//! Measure accepted stream work, without taking the receiver lock on a send
//! or looking up a worker from a metrics reader.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
    mpsc::{self, RecvError, TrySendError},
};

pub(super) struct Sender<T> {
    inner: mpsc::SyncSender<T>,
    accepted: usize,
    received: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

pub(super) struct Receiver<T> {
    inner: mpsc::Receiver<T>,
    received: Arc<AtomicUsize>,
}

pub(super) fn channel<T>(capacity: usize, peak: &Arc<AtomicUsize>) -> (Sender<T>, Receiver<T>) {
    let (input, queue) = mpsc::sync_channel(capacity);
    let received = Arc::new(AtomicUsize::new(0));
    (
        Sender {
            inner: input,
            accepted: 0,
            received: Arc::clone(&received),
            peak: Arc::clone(peak),
        },
        Receiver {
            inner: queue,
            received,
        },
    )
}

impl<T> Sender<T> {
    // The existing per-world sender lock serializes both kinds of work.
    // Only successful sends advance our cursor, even on saturation or shutdown.
    pub(super) fn try_send(&mut self, work: T) -> Result<(), TrySendError<T>> {
        self.inner.try_send(work)?;
        self.confirm();
        Ok(())
    }

    fn confirm(&mut self) {
        // A worker can acknowledge this item before try_send returns. A direct
        // handoff is one accepted job. The difference remains bounded across
        // cursor wrap because there is only one producer and a bounded channel.
        self.accepted = self.accepted.wrapping_add(1);
        let pending = self.accepted.wrapping_sub(self.received.load(Relaxed));
        self.peak.fetch_max(pending.max(1), Relaxed);
    }
}

impl<T> Receiver<T> {
    pub(super) fn recv(&self) -> Result<T, RecvError> {
        let work = self.inner.recv()?;
        // Still serialized by the existing receiver guard. No other receiver
        // can pick up work before this acknowledgement. No locks are added.
        self.received.fetch_add(1, Relaxed);
        Ok(work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_counts_accepted_work_until_first_pickup() {
        let peak = Arc::new(AtomicUsize::new(0));
        let (mut input, receiver) = channel(2, &peak);
        assert_eq!(peak.load(Relaxed), 0);
        input.try_send(1).unwrap();
        input.try_send(2).unwrap();
        assert_eq!(input.try_send(3), Err(TrySendError::Full(3)));
        assert_eq!(peak.load(Relaxed), 2);
        assert_eq!(receiver.recv().unwrap(), 1);
        input.try_send(4).unwrap();
        assert_eq!(receiver.recv().unwrap(), 2);
        assert_eq!(receiver.recv().unwrap(), 4);
        assert_eq!(peak.load(Relaxed), 2);
        drop(receiver);
        assert_eq!(input.try_send(5), Err(TrySendError::Disconnected(5)));
        assert_eq!(input.accepted, 3);
        assert_eq!(peak.load(Relaxed), 2);
    }

    #[test]
    fn acknowledgment_can_precede_sender_confirmation() {
        let peak = Arc::new(AtomicUsize::new(0));
        let (mut input, receiver) = channel(2, &peak);
        // Reproduce a preemption between the channel send and confirmation,
        // even when the counters wrap, without relying on scheduler timing.
        input.accepted = usize::MAX;
        input.received.store(usize::MAX, Relaxed);
        input.inner.try_send(1).unwrap();
        assert_eq!(receiver.recv().unwrap(), 1);
        input.confirm();
        assert_eq!(peak.load(Relaxed), 1);
        input.try_send(2).unwrap();
        assert_eq!(peak.load(Relaxed), 1);
        input.try_send(3).unwrap();
        assert_eq!(peak.load(Relaxed), 2);
    }
}
