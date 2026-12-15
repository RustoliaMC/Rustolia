//! Cross-world handoffs run on a connection thread. Neither region worker
//! ever waits for another owner, and no callback runs under both locks.
use super::*;
use crate::entity::DetachedEntity;
use std::io;

impl TickWorld {
    pub(crate) fn handoff_player(
        &self,
        to: &Self,
        detached: &DetachedEntity,
        target: ChunkPos,
    ) -> io::Result<RegionId> {
        if std::ptr::eq(self, to) {
            return Err(io::Error::other(
                "same-world transfer requires a local move",
            ));
        }
        if self.on_tick_owner() || to.on_tick_owner() {
            return Err(io::Error::from(io::ErrorKind::WouldBlock));
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // Opposite-direction transfers must acquire the two dispatcher
            // locks in the same order. Never wait on a claim with both held.
            let (mut source, mut destination) = if std::ptr::from_ref(self) < std::ptr::from_ref(to)
            {
                (self.lock(), to.lock())
            } else {
                let destination = to.lock();
                (self.lock(), destination)
            };
            if source.stopped || destination.stopped {
                return Err(io::Error::other(RegionError::Stopped));
            }
            let owner = source
                .world
                .handoff_player(&mut destination.world, detached, target)?;
            drop(destination);
            if let Some(region) = owner {
                drop(source);
                self.changed.notify_all();
                to.changed.notify_all();
                return Ok(region);
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            };
            let (guard, timeout) = self.changed.wait_timeout(source, left).unwrap();
            drop(guard);
            if timeout.timed_out() {
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
        }
    }
}

#[test]
fn handoff_keeps_player_identity_and_pauses_callbacks_until_placement() -> io::Result<()> {
    use std::sync::mpsc;
    let start = || {
        Scheduler::new(4, TickRate::new(100.).unwrap()).start(
            NonZeroUsize::MIN,
            NonZeroUsize::new(8).unwrap(),
            |_, _, _| {},
            |_, _| {},
        )
    };
    let first = start()?;
    let second = start()?;
    let a = first.handle();
    let b = second.handle();
    let here = ChunkPos::new(2, 2);
    let other = ChunkPos::new(20, 3);
    let (player, _samples) = a.spawn_player(here, NonZeroUsize::MIN).unwrap();
    let detached = player.detach().unwrap();
    let (tx, rx) = mpsc::channel();
    let (source, target) = (a.clone(), b.clone());
    assert!(player.execute(
        2,
        move |tick| {
            tx.send((
                tick.id,
                tick.number,
                tick.chunk,
                source.owns(tick.chunk),
                target.owns(tick.chunk),
            ))
            .unwrap();
        },
        None
    ));
    assert_eq!(player.pending(), 1);
    a.handoff_player(&b, &detached, here)?;
    assert_eq!(player.attached_chunk(), None);
    assert_eq!(player.current_tick(), 0);
    assert!(a.handoff_player(&b, &detached, other).is_err());
    // A rollback and a new attempt both use the same paused dispatcher.
    b.handoff_player(&a, &detached, here)?;
    a.handoff_player(&b, &detached, other)?;
    assert_eq!(player.chunk(), other);
    assert!(rx.try_recv().is_err());
    drop(detached);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        (player.id(), 2, other, false, true)
    );
    first.shutdown().unwrap();
    let actor = player.clone();
    let (tx, rx) = mpsc::channel();
    b.queue_or_execute(other, Priority::Normal, move || {
        tx.send(actor.detach()).unwrap();
    })
    .unwrap();
    let detached = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert!(b.handoff_player(&a, &detached, here).is_err());
    drop(detached);
    assert_eq!(player.attached_chunk(), Some(other));
    assert!(!player.is_retired());
    second.shutdown().unwrap();
    assert!(player.is_retired());
    Ok(())
}
